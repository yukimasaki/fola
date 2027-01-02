//! Bounded queues for explicit network refreshes and focus rechecks. A blocked
//! share cannot use every worker. First visits still get independent threads.
use parking_lot::{Condvar, Mutex};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

struct Task {
    key: usize,
    host: String,
    due: Instant,
    visible: bool,
    run: Box<dyn FnOnce() + Send>,
}

struct State {
    waiting: VecDeque<Task>,
    active: Vec<String>,
    workers: usize,
}

pub(super) struct Queue {
    state: Mutex<State>,
    ready: Condvar,
    total: usize,
    per_host: usize,
}

pub(super) static REFRESH: Queue = Queue::new(12, 8);
pub(super) static RECHECK: Queue = Queue::new(3, 2);
// Probing and opening a watcher may block independently of the directory
// read. Avoid starting two short-lived OS threads per expanded folder.
pub(super) static PROBE: Queue = Queue::new(4, 2);
pub(super) static WATCH: Queue = Queue::new(10, 8);

impl Queue {
    const fn new(total: usize, per_host: usize) -> Self {
        Self {
            state: Mutex::new(State {
                waiting: VecDeque::new(),
                active: Vec::new(),
                workers: 0,
            }),
            ready: Condvar::new(),
            total,
            per_host,
        }
    }

    // The closure keeps a strong or weak reference alive, so its allocation
    // address cannot be reused by an unrelated service while queued.
    pub(super) fn submit(
        &'static self,
        key: usize,
        host: String,
        due: Instant,
        run: impl FnOnce() + Send + 'static,
    ) {
        let mut state = self.state.lock();
        state.waiting.retain(|item| item.key != key);
        state.waiting.push_back(Task {
            key,
            host,
            due,
            visible: false,
            run: Box::new(run),
        });
        if state.workers < self.total && state.workers < state.waiting.len() + state.active.len() {
            match std::thread::Builder::new()
                .name("net-refresh".into())
                .spawn(move || self.worker())
            {
                Ok(_) => state.workers += 1,
                Err(e) => log::error!("starting network worker: {e}"),
            }
        }
        self.ready.notify_one();
    }

    // Keep FIFO order and the original deadlines. A change of viewport
    // affects only work still queued for the same tree, never active reads.
    pub(super) fn prioritize(&self, changes: &HashMap<usize, bool>) -> bool {
        let mut found = false;
        for item in &mut self.state.lock().waiting {
            if let Some(visible) = changes.get(&item.key) {
                item.visible = *visible;
                found = true;
            }
        }
        found
    }

    fn next(&self) -> Option<Task> {
        let mut state = self.state.lock();
        loop {
            let now = Instant::now();
            let mut wake = now + Duration::from_secs(30);
            let mut choice = None;
            let mut best = u8::MAX;
            for (i, task) in state.waiting.iter().enumerate() {
                if task.due > now {
                    wake = wake.min(task.due);
                    continue;
                }
                let running = state.active.iter().filter(|h| **h == task.host).count();
                if running >= self.per_host {
                    continue;
                }
                // Keep a free host first and stop allowing overtakes after a
                // second, even if the user scrolls continuously.
                let rank = 2 * u8::from(running != 0)
                    + u8::from(
                        !task.visible && now.duration_since(task.due) < Duration::from_secs(1),
                    );
                if rank < best {
                    best = rank;
                    choice = Some(i);
                    if rank == 0 {
                        break;
                    }
                }
            }
            if let Some(i) = choice {
                let task = state.waiting.remove(i)?;
                state.active.push(task.host.clone());
                return Some(task);
            }
            if self.ready.wait_until(&mut state, wake).timed_out() && state.waiting.is_empty() {
                state.workers -= 1;
                return None;
            }
        }
    }

    fn worker(&self) {
        while let Some(task) = self.next() {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task.run)).is_err() {
                log::error!("network refresh worker panicked");
            }
            let mut state = self.state.lock();
            if let Some(i) = state.active.iter().position(|h| h == &task.host) {
                state.active.swap_remove(i);
            }
            self.ready.notify_one();
        }
    }
}

#[cfg(test)]
#[test]
fn scroll_prioritizes_only_queued_work_and_preserves_old_waiters() {
    let q = Queue::new(0, 8);
    let now = Instant::now();
    for key in 1..=5 {
        let due = match key {
            1 => now - Duration::from_secs(2),
            5 => now + Duration::from_secs(10),
            _ => now,
        };
        q.state.lock().waiting.push_back(Task {
            key,
            host: "nas".into(),
            due,
            visible: false,
            run: Box::new(|| {}),
        });
    }
    assert!(q.prioritize(&HashMap::from([(3, true), (5, true)])));
    assert_eq!(q.next().unwrap().key, 1);
    assert!(q.prioritize(&HashMap::from([(3, false), (4, true)])));
    assert_eq!(q.next().unwrap().key, 4);
    assert!(!q.prioritize(&HashMap::from([(4, true)])));
    assert_eq!(q.next().unwrap().key, 2);
    assert_eq!(q.next().unwrap().key, 3);
    assert_eq!(q.state.lock().waiting.len(), 1);
}
