// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Network drives' free space, for their usage bar in the sidebar and on Home like a local
//! drive's (#939, #863).
//!
//! A server that doesn't answer can keep a free-space query waiting for as long as Windows gives
//! it (half a minute or more), so the drive list never asks a network drive itself. Each drive is
//! asked here on a thread of its own, after the list is in: one that takes longer than [`WAIT`] is
//! left without a bar this time, its read finishes by itself, and the drive isn't asked again until
//! it has.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long a network drive may take to say how full it is.
pub(crate) const WAIT: Duration = Duration::from_secs(3);

// Reserve a drive before spawning so that a second window (or a refresh
// during startup) joins the original request, including before its timeout.
type Answer = (PathBuf, Option<(u64, u64)>);
struct Reading {
    root: PathBuf,
    slow: Arc<AtomicBool>,
    waiting: Vec<flume::Sender<Answer>>,
}

static READING: parking_lot::Mutex<Vec<Reading>> = parking_lot::Mutex::new(Vec::new());

/// Release the slot even if the worker thread could not be started.
struct Reply {
    root: PathBuf,
    space: Option<(u64, u64)>,
}

impl Drop for Reply {
    fn drop(&mut self) {
        let request = {
            let mut active = READING.lock();
            let Some(index) = active.iter().position(|r| r.root == self.root) else {
                return;
            };
            active.swap_remove(index)
        };
        for tx in request.waiting {
            let _ = tx.send((self.root.clone(), self.space));
        }
    }
}

/// What reads one drive's free and total bytes (`Shell::disk_spaces` for one root).
pub(crate) type ReadSpace = Arc<dyn Fn(&Path) -> Option<(u64, u64)> + Send + Sync>;

/// Free and total bytes of each of `roots` that answers within `wait`, read by `read` on a
/// thread per drive. Runs on a background thread: it waits up to `wait`.
pub(crate) fn read_all(
    roots: &[PathBuf],
    read: &ReadSpace,
    wait: Duration,
) -> Vec<(PathBuf, (u64, u64))> {
    debug_assert!(!arke_core::fs::is_ui_thread());
    let (tx, rx) = flume::unbounded::<Answer>();
    let mut pending: Vec<(PathBuf, Arc<AtomicBool>)> = Vec::new();
    for root in roots {
        if pending.iter().any(|(r, _)| r == root) {
            continue;
        }
        let mut active = READING.lock();
        if let Some(r) = active.iter_mut().find(|r| r.root == *root) {
            if !r.slow.load(Ordering::Relaxed) {
                r.waiting.push(tx.clone());
                pending.push((root.clone(), Arc::clone(&r.slow)));
            }
            continue;
        }
        let slow = Arc::new(AtomicBool::new(false));
        pending.push((root.clone(), Arc::clone(&slow)));
        active.push(Reading {
            root: root.clone(),
            slow,
            waiting: vec![tx.clone()],
        });
        drop(active);
        let read = Arc::clone(read);
        let mut reply = Reply {
            root: root.clone(),
            space: None,
        };
        crate::explorer::spawn_thread("net-space", move || {
            reply.space = read(&reply.root);
            drop(reply);
        });
    }
    drop(tx);
    let deadline = Instant::now() + wait;
    let mut out = Vec::new();
    while !pending.is_empty() {
        let Ok((root, space)) = rx.recv_deadline(deadline) else {
            break;
        };
        pending.retain(|(r, _)| *r != root);
        if let Some(space) = space {
            out.push((root, space));
        }
    }
    for (root, slow) in pending {
        if !slow.swap(true, Ordering::Relaxed) {
            log::info!(
                "{} didn't say its free space within {} s; not asked again until it does",
                root.display(),
                wait.as_secs()
            );
        }
    }
    out
}

/// The network drives among `places`, whose free space [`read_all`] reads.
pub(crate) fn network_drives(places: &[crate::shell::Place]) -> Vec<PathBuf> {
    places
        .iter()
        .filter(|p| matches!(p.kind, crate::shell::PlaceKind::Drive { remote: true, .. }))
        .map(|p| p.path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_answer_reaches_both_waiting_windows() {
        let (release, wait) = flume::bounded::<()>(1);
        let read: ReadSpace = Arc::new(move |_| {
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Some((7, 10))
        });
        let roots = [PathBuf::from("two-subscribers")];
        std::thread::scope(|scope| {
            let ask = || read_all(&roots, &read, Duration::from_secs(5));
            let first = scope.spawn(ask);
            let second = scope.spawn(ask);
            let due = Instant::now() + Duration::from_secs(4);
            while !READING
                .lock()
                .iter()
                .any(|r| r.root == roots[0] && r.waiting.len() == 2)
            {
                assert!(Instant::now() < due);
                std::thread::sleep(Duration::from_millis(5));
            }
            release.send(()).unwrap();
            for job in [first, second] {
                assert_eq!(job.join().unwrap(), [(roots[0].clone(), (7, 10))]);
            }
        });
    }

    #[test]
    fn two_windows_do_not_start_two_reads_before_the_first_timeout() {
        use std::sync::atomic::AtomicUsize;

        let (entered, ready) = flume::bounded(1);
        let (release, wait) = flume::bounded::<()>(1);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let read: ReadSpace = Arc::new(move |_| {
            if counter.fetch_add(1, Ordering::Relaxed) == 0 {
                entered.send(()).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(10));
            }
            Some((42, 99))
        });
        let roots = [PathBuf::from("shared-drive")];
        std::thread::scope(|scope| {
            let first = scope.spawn(|| read_all(&roots, &read, Duration::from_secs(5)));
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            let second = read_all(&roots, &read, Duration::from_millis(50));
            release.send(()).unwrap();
            assert_eq!(first.join().unwrap(), [(roots[0].clone(), (42, 99))]);
            assert_eq!(calls.load(Ordering::Relaxed), 1);
            assert!(second.is_empty());
        });
        assert_eq!(read_all(&roots, &read, Duration::from_secs(5)).len(), 1);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    /// A drive that answers comes back; one that takes too long is left out, and isn't asked
    /// again while its read still runs; once it has ended, it is asked again.
    #[test]
    fn a_slow_drive_is_left_out_and_not_asked_twice() {
        let (release_tx, release_rx) = flume::bounded::<()>(1);
        let asked = Arc::new(parking_lot::Mutex::new(Vec::<PathBuf>::new()));
        let seen = Arc::clone(&asked);
        let read: ReadSpace = Arc::new(move |root: &Path| {
            let times = {
                let mut seen = seen.lock();
                seen.push(root.to_path_buf());
                seen.iter().filter(|r| r.as_path() == root).count()
            };
            if root == Path::new(r"Y:\") && times == 1 {
                // The server that doesn't answer the first time, until the test lets it.
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
            }
            Some((1, 2))
        });
        let roots = [PathBuf::from(r"X:\"), PathBuf::from(r"Y:\")];
        let first = read_all(&roots, &read, Duration::from_millis(200));
        assert_eq!(first, [(PathBuf::from(r"X:\"), (1, 2))]);
        let again = read_all(&roots, &read, Duration::from_millis(200));
        assert_eq!(again, [(PathBuf::from(r"X:\"), (1, 2))]);
        assert_eq!(
            asked
                .lock()
                .iter()
                .filter(|r| r.as_path() == Path::new(r"Y:\"))
                .count(),
            1,
            "the slow drive is asked once while its read runs"
        );
        let _ = release_tx.send(());
        // Its read ends; then it is asked again.
        let deadline = Instant::now() + Duration::from_secs(10);
        while READING.lock().iter().any(|r| r.root == Path::new(r"Y:\")) {
            assert!(Instant::now() < deadline, "the slow read never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        let later = read_all(&roots, &read, Duration::from_secs(5));
        assert_eq!(later.len(), 2, "{later:?}");
    }
}
