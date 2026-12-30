// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Quitting never cuts off a file operation (#1078): Arke goes on without a window until they are
//! done, then quits, as File Explorer does.
//!
//! What an operation still has to say once the tab that started it is gone (names taken in the
//! destination, items that failed) goes to the window used last, or to one opened for it.

use std::time::Duration;

use gpui::{App, Global, Window, WindowId};

use crate::op_center::{JobState, OpCenter};

use crate::app_windows::{bring_to_front, last_window, open_explorer};
use crate::explorer::{AppEvent, Explorer, Services};
use crate::update_quiet::{QuitReason, ops_running, quit_now};

/// How often a waiting quit looks whether the operations are done.
pub(crate) const POLL: Duration = Duration::from_millis(500);

/// Takes what an operation reports after its tab closed ([`deliver`]).
static TABLESS: parking_lot::RwLock<Option<flume::Sender<AppEvent>>> =
    parking_lot::RwLock::new(None);

/// A quit waiting for the file operations that run.
#[derive(Default)]
pub(crate) struct Waiting {
    reason: Option<QuitReason>,
    visible: Option<VisibleQuit>,
    monitoring: bool,
    /// The other end of [`TABLESS`]: what is still in it needs a window, not a quit.
    reports: Option<flume::Receiver<AppEvent>>,
}

impl Global for Waiting {}

/// A portable copy must keep the last window usable. Starting other work or
/// opening another workspace is a decision to stay. Old errors don't block exit.
struct VisibleQuit {
    windows: Vec<WindowId>,
    running: Vec<u64>,
    last_job: u64,
}

fn workspaces(cx: &App) -> impl Iterator<Item = WindowId> {
    cx.windows().into_iter()
        .filter_map(|w| w.downcast::<crate::workspace::Workspace>())
        .map(|w| w.window_id())
        .filter(|id| !crate::workspace::picker::is_picker(*id))
}

pub(crate) fn close(window: &mut Window, cx: &mut App) {
    if !hold_last(cx) {
        window.remove_window();
    }
}

pub(crate) fn hold_last(cx: &mut App) -> bool {
    if !crate::paths::is_portable() || !busy(cx) || workspaces(cx).nth(1).is_some() {
        return false;
    }
    portable_wait(QuitReason::User, cx);
    true
}

pub(crate) fn eject(cx: &mut App) {
    if busy(cx) {
        // Don't install an update or restart from the volume being ejected.
        portable_wait(QuitReason::Other, cx);
    } else {
        quit_now(QuitReason::Other, cx);
    }
}

pub(crate) fn visible(cx: &App) -> bool {
    cx.try_global::<Waiting>().is_some_and(|w| w.visible.is_some())
}

pub(crate) fn stay(cx: &mut App) {
    if visible(cx) {
        let wait = cx.default_global::<Waiting>();
        wait.visible = None;
        wait.reason = None;
    }
}

pub(crate) fn portable_wait(reason: QuitReason, cx: &mut App) {
    let jobs = OpCenter::jobs(cx);
    let snapshot = VisibleQuit {
        windows: workspaces(cx).collect(),
        running: jobs.iter().filter(|job| job.running()).map(|job| job.id).collect(),
        last_job: jobs.iter().map(|job| job.id).max().unwrap_or_default(),
    };
    cx.default_global::<Waiting>().visible = Some(snapshot);
    // Title-bar and tab actions may still be updating this workspace.
    cx.defer(|cx| {
        if let Some(w) = last_window(cx) {
            let _ = w.update(cx, |workspace, window, cx| {
                workspace.active_view().clone().update(cx, |view, cx| view.open_ops(cx));
                bring_to_front(window, None);
            });
        }
    });
    wait_for(reason, cx);
}

/// Starts taking what operations report after their tab closed.
pub(crate) fn init(services: Services, cx: &mut App) {
    let (tx, rx) = flume::unbounded();
    {
        // The receiver belongs to the App. Don't retain a dead sender when a
        // test creates another application in the same process.
        let mut sink = TABLESS.write();
        if sink.as_ref().is_some_and(|tx| !tx.is_disconnected()) && !cfg!(test) {
            return;
        }
        *sink = Some(tx);
    }
    cx.default_global::<Waiting>().reports = Some(rx.clone());
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv_async().await {
            cx.update(|cx| show(event, &services, cx));
        }
    })
    .detach();
}

/// Sends what an operation reports to its tab, or past it when the tab is gone. `false` when
/// nobody is left to see it. Any thread.
pub(crate) fn deliver(tab: &flume::Sender<AppEvent>, event: AppEvent) -> bool {
    match tab.send(event) {
        Ok(()) => true,
        Err(flume::SendError(event)) => TABLESS.read().as_ref().is_some_and(|tx| tx.send(event).is_ok()),
    }
}

/// Shows what an operation whose tab is gone needs the user for. One that simply ended needs
/// nothing: the operation center notices by itself.
fn show(event: AppEvent, services: &Services, cx: &mut App) {
    if !Explorer::needs_user(&event) {
        return;
    }
    let open = last_window(cx);
    if open.is_none() && waiting_for(cx).is_some_and(|reason| reason != QuitReason::User) {
        log::warn!("an operation failed while Flutto was asked to quit");
        return;
    }
    let window = open.or_else(|| {
        log::info!("an operation without a window needs the user: opening one");
        open_explorer(cx, services, None, None, std::time::Instant::now())
            .then(|| last_window(cx))
            .flatten()
    });
    let Some(window) = window else {
        return;
    };
    let opened = open.is_none();
    let _ = window.update(cx, |workspace, window, cx| {
        workspace
            .active_view()
            .clone()
            .update(cx, |view, cx| view.adopt(event, opened, cx));
        if opened {
            bring_to_front(window, None);
        }
    });
}

/// Why Arke quits once the operations are done; `None` when no quit waits.
fn waiting_for(cx: &App) -> Option<QuitReason> {
    cx.try_global::<Waiting>().and_then(|w| w.reason)
}

/// Whether a quit waits for file operations.
pub(crate) fn waiting(cx: &App) -> bool {
    waiting_for(cx).is_some()
}

/// Whether something must end before Arke may quit.
pub(crate) fn busy(cx: &App) -> bool {
    ops_running(cx)
        || cx
            .try_global::<Waiting>()
            .and_then(|w| w.reports.as_ref())
            .is_some_and(|reports| !reports.is_empty())
}

/// Quits once the file operations are done. The user's own quit closes the windows now, and is
/// off when one opens again meanwhile. Any other (the installer, an update) leaves them open, so
/// the operation stays in sight, and goes ahead with them open.
pub(crate) fn quit_after(reason: QuitReason, cx: &mut App) {
    if crate::paths::is_portable() && reason == QuitReason::User {
        portable_wait(reason, cx);
    } else {
        wait_for(reason, cx);
    }
}

fn wait_for(reason: QuitReason, cx: &mut App) {
    let waiting = cx.default_global::<Waiting>();
    let started = std::mem::replace(&mut waiting.monitoring, true);
    if waiting.reason.is_none() || waiting.reason == Some(QuitReason::User) {
        waiting.reason = Some(reason);
    }
    if waiting.visible.is_none() && reason == QuitReason::User && !cx.windows().is_empty() {
        // Like quitting at once, which closes no window one by one: all of them come back.
        crate::session::keep_all(cx);
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
    if started {
        return;
    }
    log::info!("file operations are running: quitting once they are done ({reason:?})");
    cx.spawn(async |cx| {
        loop {
            cx.background_executor().timer(POLL).await;
            if cx.update(|cx| {
                let done = step(cx);
                if done {
                    cx.default_global::<Waiting>().monitoring = false;
                }
                done
            }) {
                break;
            }
        }
    })
    .detach();
}

/// One look of a waiting quit; `true` once it is over.
fn step(cx: &mut App) -> bool {
    let Some(reason) = waiting_for(cx) else {
        return true;
    };
    let windows = !cx.windows().is_empty();
    if let Some(snapshot) = cx.global::<Waiting>().visible.as_ref() {
        if workspaces(cx).any(|id| !snapshot.windows.contains(&id))
            || OpCenter::jobs(cx).iter().any(|job| {
                job.id > snapshot.last_job
                    || (snapshot.running.contains(&job.id)
                        && (matches!(job.state, JobState::Failed(_)) || job.asks_admin()))
            })
        {
            stay(cx);
            return true;
        }
    } else if windows && reason == QuitReason::User {
        log::info!("a window opened again: not quitting");
        cx.default_global::<Waiting>().reason = None;
        return true;
    }
    if busy(cx) {
        // With no window, nobody could let a paused queue, or a paused job, go on.
        if !windows {
            if crate::op_queue::paused() {
                crate::op_queue::set_paused(false);
            }
            crate::op_center::OpCenter::resume_all(cx);
        }
        return false;
    }
    let waiting = cx.default_global::<Waiting>();
    waiting.reason = None;
    waiting.visible = None;
    quit_now(reason, cx);
    true
}
