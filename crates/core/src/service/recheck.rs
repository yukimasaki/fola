//! Focus-triggered verification. The shared queue holds only weak references.
use super::{Entry, IoEvent, Job, NET_RECHECK_COST_FACTOR};
use crate::model::Delta;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};

type Fingerprint = (u8, u64, Option<SystemTime>, u32);

fn fingerprint(e: &Entry) -> Fingerprint {
    let kind = match e.kind {
        crate::entry::EntryKind::Dir => 0,
        crate::entry::EntryKind::File => 1,
        crate::entry::EntryKind::Link { .. } => 2,
    };
    (kind, e.size, e.modified, e.attributes)
}

// A long-lived folder may see millions of distinct temporary file names.
// After losing the exact history only a complete relist can reconcile the UI.
const MAX_NOTIFIED: usize = 16_384;

enum Snapshot {
    First(Arc<Vec<Entry>>),
    Seen(HashMap<Arc<str>, Fingerprint>),
}

struct State {
    due: Instant,
    queued: bool,
    running: bool,
    again: bool,
    // Changes sent by the watch since the last comparison, including additions
    // whose later removal might have been missed while offline.
    overflow: bool,
    notified: HashMap<Arc<str>, Option<Fingerprint>>,
}

// Only live network listings keep a server alive. No timers probe a
// disconnected host. A successful explicit listing always bypasses the gate.
static HOSTS: Mutex<Vec<Weak<Host>>> = Mutex::new(Vec::new());

struct Host {
    name: String,
    status: Mutex<Health>,
}

#[derive(Default)]
struct Health {
    paused: bool,
    probing: bool,
    revision: u64,
    next_probe: Option<Instant>,
    folders: Vec<Weak<Recheck>>,
}

impl Host {
    fn for_server(name: String) -> Arc<Self> {
        let mut hosts = HOSTS.lock();
        hosts.retain(|h| h.strong_count() != 0);
        if let Some(host) = hosts
            .iter()
            .filter_map(Weak::upgrade)
            .find(|h| h.name.eq_ignore_ascii_case(&name))
        {
            return host;
        }
        let host = Arc::new(Self {
            name,
            status: Mutex::default(),
        });
        hosts.push(Arc::downgrade(&host));
        host
    }

    fn failed(&self, job: &Job, err: &std::io::Error) {
        let Some(probe) = &job.probe else { return };
        if self.name.is_empty()
            || crate::net::describe(err, true).1 != crate::net::FailKind::Offline
            || !crate::net::probe_trusted(&self.name)
        {
            return;
        }
        let revision = {
            let mut status = self.status.lock();
            if status.paused
                || status.probing
                || status.next_probe.is_some_and(|due| due > Instant::now())
            {
                return;
            }
            status.probing = true;
            status.revision
        };
        let reach = probe.reach(&self.name);
        let mut status = self.status.lock();
        status.probing = false;
        // A successful listing during this probe wins, even if SMB is
        // allowed through a firewall which rejects direct probes.
        if !job.is_stale()
            && revision == status.revision
            && crate::net::probe_trusted(&self.name)
            && matches!(
                reach,
                crate::net::Reach::Down | crate::net::Reach::NoSuchHost
            )
        {
            status.paused = true;
        }
        status.next_probe = Some(Instant::now() + Duration::from_secs(3));
    }

    fn online(&self) {
        let waiting = {
            let mut status = self.status.lock();
            status.revision = status.revision.wrapping_add(1);
            if !std::mem::take(&mut status.paused) {
                return;
            }
            status.next_probe = None;
            status.folders.clone()
        };
        for task in waiting.iter().filter_map(Weak::upgrade) {
            if task.job.is_stale() {
                continue;
            }
            if task.job.cache.lock().watch.is_none() {
                // One reconciliation after opening the subscription covers
                // both the outage and the registration gap.
                task.schedule_watch(None);
            } else {
                task.request();
            }
        }
    }
}

/// Resume listings for this server after a successful connection or explicit refresh.
pub fn server_reconnected(server: &str) {
    let host = HOSTS
        .lock()
        .iter()
        .filter_map(Weak::upgrade)
        .find(|h| h.name.eq_ignore_ascii_case(server));
    if let Some(host) = host {
        host.online();
    }
}

type Slot = Mutex<Option<Arc<Recheck>>>;
pub(super) struct Recheck {
    host: Arc<Host>,
    slot: Weak<Slot>,
    job: Job,
    dir: PathBuf,
    show_hidden: bool,
    state: Mutex<State>,
    snapshot: Mutex<Snapshot>,
}

impl Recheck {
    pub(super) fn new(
        mut job: Job,
        dir: PathBuf,
        first: Arc<Vec<Entry>>,
        show_hidden: bool,
    ) -> Arc<Self> {
        // The service slot owns the task. Never retain it through its own job.
        let slot = Arc::downgrade(&job.recheck);
        job.recheck = Arc::default();
        let name = job
            .cache
            .lock()
            .last
            .as_ref()
            .map(|(_, host, _)| host.clone())
            .unwrap_or_default();
        let host = Host::for_server(name);
        let task = Arc::new(Self {
            host: Arc::clone(&host),
            slot,
            job,
            dir,
            show_hidden,
            state: Mutex::new(State {
                due: Instant::now(),
                queued: false,
                running: false,
                again: false,
                overflow: false,
                notified: HashMap::new(),
            }),
            snapshot: Mutex::new(Snapshot::First(first)),
        });
        let mut status = host.status.lock();
        if status.folders.len() == status.folders.capacity() {
            status.folders.retain(|p| p.strong_count() != 0);
        }
        status.folders.push(Arc::downgrade(&task));
        task
    }

    pub(super) fn retry_watch(self: &Arc<Self>, attempt: usize) {
        self.schedule_watch(Some(attempt));
    }

    pub(super) fn watch_error(&self, err: &std::io::Error) {
        if !self.job.is_stale() {
            self.host.failed(&self.job, err);
        }
    }

    fn schedule_watch(self: &Arc<Self>, attempt: Option<usize>) {
        let seconds = match attempt {
            None => 0,
            Some(n) => {
                let Some(&delay) = [3, 10, 30].get(n) else {
                    return;
                };
                delay
            }
        };
        let weak = Arc::downgrade(self);
        // A different key from the service's initial registration. A
        // delayed retry must never replace the next navigation's job.
        super::network::WATCH.submit(
            weak.as_ptr() as usize,
            self.host.name.clone(),
            Instant::now() + Duration::from_secs(seconds),
            move || {
                let Some(task) = weak.upgrade() else {
                    return;
                };
                if task.job.is_stale()
                    || task.host.status.lock().paused
                    || task.job.cache.lock().watch.is_some()
                {
                    return;
                }
                let Some(slot) = task.slot.upgrade() else {
                    return;
                };
                let mut job = task.job.clone();
                job.recheck = slot;
                if job.watch_dir(&task.dir, task.show_hidden, None, true) {
                    task.request();
                } else if !task.job.is_stale() {
                    if attempt.is_none() {
                        task.request();
                    }
                    if !task.host.status.lock().paused {
                        task.retry_watch(attempt.map_or(0, |n| n + 1));
                    }
                }
            },
        );
    }

    fn enqueue(self: &Arc<Self>, due: Instant) {
        let host = self.host.name.clone();
        let weak = Arc::downgrade(self);
        super::network::RECHECK.submit(weak.as_ptr() as usize, host, due, move || {
            if let Some(task) = weak.upgrade() {
                task.run();
            }
        });
    }

    pub(super) fn request(self: &Arc<Self>) {
        if self.host.status.lock().paused {
            return;
        }
        let mut state = self.state.lock();
        if state.running {
            state.again = true;
        } else if !state.queued {
            state.queued = true;
            self.enqueue(state.due);
        }
    }

    pub(super) fn watched(&self, delta: &Delta) {
        self.host.online();
        let mut state = self.state.lock();
        if state.overflow {
            return;
        }
        for (name, fp) in delta.removed.iter().map(|n| (n, None)).chain(
            delta
                .upserts
                .iter()
                .map(|e| (&e.name, Some(fingerprint(e)))),
        ) {
            state.notified.insert(Arc::clone(name), fp);
            if state.notified.len() > MAX_NOTIFIED {
                state.notified = HashMap::new();
                state.overflow = true;
                break;
            }
        }
    }

    fn run(self: &Arc<Self>) {
        if self.job.is_stale() {
            return;
        }
        self.job.woke();
        let changes = {
            let mut state = self.state.lock();
            state.queued = false;
            let health = self.host.status.lock();
            if health.paused {
                return;
            }
            if health.probing {
                drop(health);
                state.queued = true;
                self.enqueue(Instant::now() + Duration::from_millis(250));
                return;
            }
            drop(health);
            if state.overflow {
                drop(state);
                self.job.send(IoEvent::NeedsRescan {
                    generation: self.job.generation,
                });
                return;
            }
            state.running = true;
            std::mem::take(&mut state.notified)
        };
        let mut snapshot = self.snapshot.lock();
        if let Snapshot::First(list) = &*snapshot {
            *snapshot = Snapshot::Seen(
                list.iter()
                    .map(|e| (Arc::clone(&e.name), fingerprint(e)))
                    .collect(),
            );
        }
        let Snapshot::Seen(last) = &mut *snapshot else {
            unreachable!()
        };
        for (name, value) in changes {
            if let Some(fp) = value {
                last.insert(name, fp);
            } else {
                last.remove(&name);
            }
        }
        let started = Instant::now();
        let result = match self.compare(last) {
            Ok(diff) => {
                self.host.online();
                Some(diff)
            }
            Err(e) => {
                if !self.job.is_stale() {
                    self.host.failed(&self.job, &e);
                }
                None
            }
        };
        let mut state = self.state.lock();
        let delay = started.elapsed().saturating_mul(NET_RECHECK_COST_FACTOR);
        state.due = Instant::now()
            + if result.is_some() {
                delay
            } else {
                delay.min(Duration::from_millis(200))
            };
        if state.overflow {
            state.running = false;
            state.again = false;
            drop(state);
            self.job.send(IoEvent::NeedsRescan {
                generation: self.job.generation,
            });
            return;
        }
        if let Some((now, mut delta)) = result {
            // Notifications received during the scan win over the older listing.
            delta
                .upserts
                .retain(|e| !state.notified.contains_key(&e.name));
            delta.removed.retain(|n| !state.notified.contains_key(n));
            *last = now;
            if !delta.is_empty() {
                self.job.send(IoEvent::Delta {
                    generation: self.job.generation,
                    delta,
                });
            }
        }
        state.running = false;
        if std::mem::take(&mut state.again) && !self.job.is_stale() {
            state.queued = true;
            self.enqueue(state.due);
        }
    }

    // A broken read proves nothing about removed files. Keep the previous snapshot.
    fn compare(
        &self,
        last: &HashMap<Arc<str>, Fingerprint>,
    ) -> std::io::Result<(HashMap<Arc<str>, Fingerprint>, Delta)> {
        let mut now = HashMap::with_capacity(last.len());
        let mut upserts = Vec::new();
        for item in self.job.fs.read_dir(&self.dir)? {
            if self.job.is_stale() {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let entry = item?;
            if entry.concealed(self.show_hidden) {
                continue;
            }
            let fp = fingerprint(&entry);
            now.insert(Arc::clone(&entry.name), fp);
            if last.get(&entry.name) != Some(&fp) {
                upserts.push(entry);
            }
        }
        let removed = last
            .keys()
            .filter(|n| !now.contains_key(*n))
            .cloned()
            .collect();
        Ok((now, Delta { upserts, removed }))
    }
}
