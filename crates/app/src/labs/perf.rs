// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use rust_i18n::t;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Stats {
    baseline: Option<i64>,
    listing: Option<Duration>,
    tasks: BTreeMap<String, (u64, Duration, Duration)>,
}
thread_local! {static STATS: RefCell<Option<Stats>> = const { RefCell::new(None) };}
thread_local! {static FIRST: std::cell::Cell<Option<Duration>> = const {std::cell::Cell::new(None)};}
pub(crate) fn startup(d: Duration) {
    if FIRST.get().is_none() {
        FIRST.set(Some(d))
    }
}
pub(crate) fn tab(window: &mut gpui::Window, key: &'static str) {
    if let Some(at) = start() {
        window.on_next_frame(move |_, _| end(key, Some(at)));
    }
}
#[cfg(windows)]
fn memory() -> Option<i64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut info = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: get a borrowed pseudo handle to this process.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the pseudo handle is valid and the buffer size matches the structure.
    let ok = unsafe {
        GetProcessMemoryInfo(
            process,
            &raw mut info,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    (ok != 0).then_some(info.WorkingSetSize as i64)
}
#[cfg(not(windows))]
fn memory() -> Option<i64> {
    None
}
pub(crate) fn enabled() -> bool {
    STATS.with_borrow(Option::is_some)
}
pub(crate) fn toggle(on: bool) {
    STATS.set(on.then(|| Stats {
        baseline: memory(),
        ..Default::default()
    }))
}
pub(crate) fn listing(d: Duration) {
    STATS.with_borrow_mut(|s| {
        if let Some(s) = s {
            s.listing = Some(d)
        }
    })
}
pub(crate) fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}
pub(crate) fn end(key: &str, start: Option<Instant>) {
    if let Some(i) = start {
        let elapsed = i.elapsed();
        STATS.with_borrow_mut(|s| {
            if let Some(s) = s {
                if !s.tasks.contains_key(key) {
                    s.tasks.insert(key.to_string(), Default::default());
                }
                let (count, total, last) = s.tasks.get_mut(key).unwrap();
                *count += 1;
                *total += elapsed;
                *last = elapsed;
            }
        })
    }
}
pub(crate) fn report() -> Vec<String> {
    STATS.with_borrow(|s| {
        let Some(s) = s else { return vec![] };
        let mut out = Vec::new();
        if let (Some(a), Some(b)) = (s.baseline, memory()) {
            out.push(format!(
                "{}   {:.1} MiB  ({:+.1} MiB)",
                t!("tools.memory"),
                b as f64 / 1048576.,
                (b - a) as f64 / 1048576.
            ));
        }
        if let Some(d) = s.listing {
            out.push(format!(
                "{}   {:.2} ms",
                t!("tools.listing"),
                d.as_secs_f64() * 1000.
            ));
        }
        if let Some(d) = FIRST.get() {
            out.push(format!(
                "{}   {:.2} ms",
                t!("tools.startup"),
                d.as_secs_f64() * 1000.
            ));
        }
        #[cfg(feature = "labs")]
        super::view(|r| {
            let count: usize = r.data.values.values().map(|v| v.len()).sum::<usize>()
                + r.data.tags.len()
                + r.data
                    .db
                    .as_ref()
                    .map_or(0, |db| db.count.load(std::sync::atomic::Ordering::Relaxed));
            out.push(format!(
                "{}   {}  ·  {:.2} KiB",
                t!("labs.cache"),
                count,
                r.bytes as f64 / 1024.
            ));
        });
        #[cfg(feature = "labs")]
        out.push(format!(
            "{}   {}",
            t!("labs.media"),
            crate::explorer::labs_media::count()
        ));
        out.push(t!("tools.metrics").into_owned());
        for (k, (n, total, last)) in &s.tasks {
            out.push(format!(
                "{k}   {n} ×    {:.3} ms   /   {:.3} ms",
                last.as_secs_f64() * 1000.,
                total.as_secs_f64() * 1000. / *n as f64
            ));
        }
        out
    })
}
#[cfg(test)]
mod tests {
    #[test]
    fn measured_only_when_requested() {
        super::toggle(true);
        super::end("sample", super::start());
        super::listing(std::time::Duration::from_millis(7));
        let lines = super::report();
        assert!(lines.iter().any(|l| l.contains("sample   1")));
        assert!(lines.iter().any(|l| l.contains("7.00 ms")));
        super::toggle(false);
        assert!(super::report().is_empty());
    }
}
