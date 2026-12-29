// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The last session: the tabs and place of every open window, kept as they change (in memory,
//! written at the moments `session_state.rs` names), so "New windows open to: Last tabs" brings
//! all of them back, like a browser.
//!
//! The session is what was open when Arke last quit. Closing one of several windows drops it from
//! the session but retains its pinned tabs on that desktop. The last window closing keeps it. Quit
//! in the notification area or shutting down Windows keeps all open windows.
//!
//! The windows are kept the one used last first, which is how they come back stacked, each with
//! its place in the taskbar, the order they opened in, which is how they come back opened (#1730).

use std::collections::BTreeMap;

use gpui::{AnyWindowHandle, App, Global, WeakEntity, WindowId};

use crate::settings::{Session, SessionTab, SessionWindow, SettingsStore, WindowPlace};
use crate::workspace::{LastActiveWindow, Workspace};

/// An open window's part of the session.
#[derive(Clone, PartialEq)]
struct Open {
    id: WindowId,
    /// The root is still alive during the close callback, even after its handle is removed.
    workspace: WeakEntity<Workspace>,
    /// The order it opened in ([`number_window`]).
    number: u64,
    saved: SessionWindow,
}

impl Open {
    fn replace_tabs(&mut self, mut session: Session) {
        if let Some(d) = desk(&self.saved) {
            session.other.insert(DESK.into(), d.into());
        }
        self.saved.session = session;
    }
}

/// The open windows' part of the session, the window used last first.
#[derive(Default, Clone, PartialEq)]
struct OpenWindows {
    windows: Vec<Open>,
    // Pins from closed windows belong to the saved session, never to a live tab strip.
    left: BTreeMap<Option<String>, Vec<SessionTab>>,
}

fn prepend_pins(front: &mut SessionWindow, pins: &[SessionTab]) {
    let missing = pins
        .iter()
        .filter(|pin| pin.page.is_none() || !front.session.tabs.iter().any(|t| t.page == pin.page));
    front.session.put_in_front(missing.cloned().collect());
}

impl OpenWindows {
    /// If this was the last window on a desktop, the entire window is parked there.
    /// Otherwise keep only its pins for the next restore, on the same desktop.
    fn close(&mut self, window: WindowId) -> Option<(String, SessionWindow)> {
        let ix = self.windows.iter().position(|w| w.id == window)?;
        let mut saved = self.windows.remove(ix).saved;
        let desktop = desk(&saved).map(str::to_owned);
        if let Some(id) = &desktop
            && !self.windows.iter().any(|w| desk(&w.saved) == Some(id))
        {
            if let Some(pins) = self.left.remove(&desktop) {
                prepend_pins(&mut saved, &pins);
            }
            return Some((id.clone(), saved));
        }
        let pins = saved
            .session
            .tabs
            .into_iter()
            .filter(SessionTab::pinned_or_legacy_lock);
        self.left.entry(desktop).or_default().extend(pins);
        None
    }

    fn restore_pins(&mut self, windows: &mut [SessionWindow]) {
        self.left.retain(|desktop, pins| {
            let here = |w: &SessionWindow| desk(w) == desktop.as_deref();
            let mut keep: Vec<SessionTab> = Vec::new();
            for tab in std::mem::take(pins) {
                let pinned = windows
                    .iter()
                    .filter(|w| here(w))
                    .flat_map(|w| &w.session.tabs)
                    .filter(|t| t.pinned_or_legacy_lock())
                    .chain(&keep)
                    .any(|t| t.same_pin(&tab));
                if !pinned {
                    keep.push(tab);
                }
            }
            if keep.is_empty() {
                return false;
            }
            if let Some(front) = windows.iter_mut().find(|w| here(w)) {
                prepend_pins(front, &keep);
            }
            *pins = keep;
            true
        });
    }
}

impl Global for OpenWindows {}

/// The number the last window that opened got.
#[derive(Default)]
struct Opened(u64);

impl Global for Opened {}

/// A number for a window that is opening, higher than any before it: the order the windows opened
/// in, which is the order of their buttons in the taskbar.
pub(crate) fn number_window(cx: &mut App) -> u64 {
    let opened = cx.default_global::<Opened>();
    opened.0 += 1;
    opened.0
}

/// Starts following windows closing, once per app, with the first window saved.
fn init(cx: &mut App) {
    if cx.has_global::<OpenWindows>() {
        return;
    }
    cx.set_global(OpenWindows::default());
    crate::tab_book::timer(cx);
    cx.on_window_closed(closed).detach();
    cx.on_app_quit(|cx| {
        // Refresh before the asynchronous quit handlers start writing the session.
        capture_unpainted(cx, None);
        async {}
    })
    .detach();
}

/// A window's tabs changed, or are saved for the first time: a window new to the session is the
/// one used last. `number` is the window's from [`number_window`], `place` where a new one is.
const DESK: &str = "isark_desktop";
fn desk(w: &SessionWindow) -> Option<&str> {
    w.session.other.get(DESK)?.as_str()
}

#[cfg(windows)]
pub(crate) fn note_desktop(window: &gpui::Window, cx: &mut App) {
    if cfg!(test) || !crate::plugins::PROFILES.active(cx) {
        return;
    }
    let Some(w) = crate::shell::window_ref(window) else {
        return;
    };
    let id = window.window_handle().window_id();
    cx.spawn(async move |cx| {
        if let Some(d) = cx
            .background_executor()
            .spawn(async move { crate::platform::sys::desktop_id(Some(w)) })
            .await
        {
            cx.update(|cx| {
                change(cx, |open| {
                    if let Some(o) = open.iter_mut().find(|o| o.id == id) {
                        o.saved.session.other.insert(DESK.into(), d.into());
                    }
                })
            });
        }
    })
    .detach();
}
#[cfg(windows)]
pub(crate) fn here(cx: &App) -> Option<SessionWindow> {
    if cfg!(test) || !crate::plugins::PROFILES.active(cx) {
        return None;
    }
    let s = &SettingsStore::try_global(cx)?.read(cx).settings;
    if s.desktop_sessions.is_empty() {
        return None;
    }
    let id = crate::platform::sys::desktop_id(None)?;
    s.desktop_sessions
        .iter()
        .find(|w| desk(w) == Some(&id))
        .cloned()
}

// Opening a window on a desktop is not proof that its parked tabs were
// restored. In particular, Labs places windows after the first render.
pub(crate) fn resumed(saved: &SessionWindow, cx: &mut App) {
    if desk(saved).is_none() {
        return;
    }
    SettingsStore::global(cx).update(cx, |store, cx| {
        store.update(|s| s.desktop_sessions.retain(|old| old != saved), cx)
    });
}
pub(crate) fn save_tabs(
    window: WindowId,
    workspace: WeakEntity<Workspace>,
    number: u64,
    session: Session,
    place: Option<WindowPlace>,
    cx: &mut App,
) {
    change(cx, |open| {
        if let Some(saved) = open.iter_mut().find(|w| w.id == window) {
            saved.replace_tabs(session);
        } else {
            let saved = SessionWindow {
                session,
                place,
                taskbar: None,
            };
            open.insert(
                0,
                Open {
                    id: window,
                    workspace,
                    number,
                    saved,
                },
            );
        }
    });
    SettingsStore::global(cx)
        .read(cx)
        .state
        .schedule_tab_save(cx);
}

/// A window moved or was resized. Asked on every step of a move: one that leaves the place as it
/// was copies nothing.
pub(crate) fn save_place(window: WindowId, place: WindowPlace, cx: &mut App) {
    let same = cx.try_global::<OpenWindows>().is_some_and(|open| {
        open.windows
            .iter()
            .any(|w| w.id == window && w.saved.place.as_ref() == Some(&place))
    });
    if same {
        return;
    }
    change(cx, |open| {
        if let Some(saved) = open.iter_mut().find(|w| w.id == window) {
            saved.saved.place = Some(place);
        }
    });
}

/// A window became the active one: it is where folders from outside go
/// ([`LastActiveWindow`]), and it comes first in the session, so a restore puts it in front again.
pub(crate) fn activated(handle: AnyWindowHandle, cx: &mut App) {
    cx.set_global(LastActiveWindow(Some(handle)));
    let window = handle.window_id();
    change(cx, |open| {
        if let Some(ix) = open.iter().position(|w| w.id == window)
            && ix > 0
        {
            let entry = open.remove(ix);
            open.insert(0, entry);
        }
    });
}

/// The last session's windows came back, `front_to_back` as they were stacked: they were used last
/// in that order, whatever order they opened and saved themselves in. Any other keeps its order
/// after them.
pub(crate) fn restored(front_to_back: &[AnyWindowHandle], cx: &mut App) {
    change(cx, |open| {
        open.sort_by_key(|w| {
            front_to_back
                .iter()
                .position(|h| h.window_id() == w.id)
                .unwrap_or(usize::MAX)
        });
    });
}

/// Every window is about to close for a quit (`finish_first.rs`): the saved session keeps them
/// all.
pub(crate) fn snapshot(cx: &App) -> Vec<SessionWindow> {
    cx.try_global::<OpenWindows>()
        .map(|o| in_session(&o.windows))
        .unwrap_or_default()
}

pub(crate) fn keep_all(cx: &mut App) {
    if cx.has_global::<OpenWindows>() {
        capture_unpainted(cx, None);
        crate::tab_book::capture(cx, snapshot(cx), None);
        *cx.global_mut::<OpenWindows>() = OpenWindows::default();
    }
}

/// An open or navigation can be accepted just before close, without another render.
/// Reuse the normal change path for filtering, ordering and unknown fields. Only a
/// workspace which already saved after startup participates (never a picker).
fn capture_unpainted(cx: &mut App, closing: Option<WindowId>) {
    let changed: Vec<_> = cx
        .global::<OpenWindows>()
        .windows
        .iter()
        .filter(|w| closing.is_none_or(|id| w.id == id))
        .filter_map(|w| {
            let root = w.workspace.upgrade()?;
            let ws = root.read(cx);
            Some((w.id, ws.unpainted_session(cx)?, ws.followed(cx)))
        })
        .collect();
    if !changed.is_empty() {
        for (_, _, followed) in &changed {
            if let Some((name, tabs)) = followed {
                crate::saved_workspaces::WorkspaceStore::global(cx)
                    .update(cx, |store, _| store.follow(name, tabs));
            }
        }
        change(cx, |open| {
            for (id, tabs, _) in changed {
                if let Some(w) = open.iter_mut().find(|w| w.id == id) {
                    w.replace_tabs(tabs);
                }
            }
        });
    }
}

fn closed(cx: &mut App, window: WindowId) {
    capture_unpainted(cx, Some(window));
    if let Some(w) = cx
        .global::<OpenWindows>()
        .windows
        .iter()
        .find(|w| w.id == window)
    {
        crate::tab_book::capture(cx, snapshot(cx), Some(w.saved.clone()));
    }
    let others = cx.windows().iter().any(|w| {
        w.downcast::<Workspace>().is_some() && !crate::workspace::picker::is_picker(w.window_id())
    });
    if others {
        let mut parked = None;
        change_state(cx, |open| parked = open.close(window));
        if let Some((d, saved)) = parked {
            SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(
                    |s| {
                        let mut list = vec![saved];
                        s.history_policy.filter(&mut list);
                        s.desktop_sessions.retain(|old| desk(old) != Some(&d));
                        s.desktop_sessions.splice(0..0, list);
                        s.desktop_sessions.truncate(16);
                    },
                    cx,
                )
            });
        }
    } else {
        // The last window: the saved session keeps it. The next window to save starts the session
        // anew, so this one isn't saved beside it.
        *cx.global_mut::<OpenWindows>() = OpenWindows::default();
    }
    // A window closing is a moment the session is written at (`session_state.rs`).
    crate::session_state::save_soon(cx);
}

/// The open windows as the session keeps them: the one used last first, each with its place in
/// the taskbar.
fn in_session(open: &[Open]) -> Vec<SessionWindow> {
    let mut numbers: Vec<u64> = open.iter().map(|w| w.number).collect();
    numbers.sort_unstable();
    open.iter()
        .map(|w| SessionWindow {
            taskbar: numbers
                .binary_search(&w.number)
                .ok()
                .and_then(|ix| u32::try_from(ix).ok()),
            ..w.saved.clone()
        })
        .collect()
}

/// Applies `f` to the open windows and puts the session in the session state if that changed
/// anything. Nothing is written here, and no one is notified.
fn change(cx: &mut App, f: impl FnOnce(&mut Vec<Open>)) {
    change_state(cx, |open| f(&mut open.windows));
}

fn change_state(cx: &mut App, f: impl FnOnce(&mut OpenWindows)) {
    init(cx);
    let open = cx.global_mut::<OpenWindows>();
    let before = open.clone();
    f(open);
    if *open == before || open.windows.is_empty() {
        return;
    }
    let mut windows = in_session(&open.windows);
    open.restore_pins(&mut windows);
    SettingsStore::global(cx)
        .read(cx)
        .settings
        .history_policy
        .filter(&mut windows);
    SettingsStore::global(cx).read(cx).state.change(|st| {
        // Built from what is on screen: keep the unknown keys the saved session had.
        SessionWindow::keep_unknown_keys_of(&mut windows, &st.session_windows);
        st.session_windows = windows;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn retained_pins_stay_on_their_desktop_and_shift_all_tab_indices() {
        let mut front: SessionWindow = serde_json::from_value(json!({
            "isark_desktop": "two", "tabs": [{"panes": ["B"]}, {"panes": ["C"]}],
            "active": 1, "workspace": {"name": "work", "tabs": [0, 1]},
            "split": {"right_from": 1, "shown": [0, 1]}
        }))
        .unwrap();
        let mut other = front.clone();
        other.session.other.insert(DESK.into(), "one".into());
        let pin: SessionTab = serde_json::from_value(json!({
            "panes": ["A"], "pinned": true, "isark_color": "red"
        }))
        .unwrap();
        other.session.tabs[0] = pin.clone();
        let mut open = OpenWindows::default();
        open.left
            .insert(Some("two".into()), vec![pin.clone(), pin.clone()]);
        let mut saved = [other.clone(), front.clone()];
        open.restore_pins(&mut saved);
        assert_eq!(saved[0], other);
        let s = &saved[1].session;
        assert_eq!(s.tabs[0], pin);
        assert_eq!(s.tabs.len(), 3);
        assert_eq!(s.active, 2);
        assert_eq!(s.split.as_ref().unwrap().right_from, 2);
        assert_eq!(s.split.as_ref().unwrap().shown, [1, 2]);
        assert_eq!(s.workspace.as_ref().unwrap().tabs, [1, 2]);
        front.session.tabs[0] = pin;
        open.restore_pins(&mut [front]);
        assert!(open.left.is_empty());
    }
}
