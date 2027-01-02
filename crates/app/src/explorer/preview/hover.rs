// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! One pending row timer per pane. The preview borrows Quick Look's rendering,
//! but never changes the file selection or the keyboard cursor.
use super::Explorer;
mod aim;
mod folders;
use crate::{plugins::HOVER, settings::SettingsStore};
use arke_core::filetype::{FileKind, known_kind};
pub(super) use folders::Cascade;
use gpui::{App, AppContext, Context, MouseMoveEvent, Pixels, Point, Task, Window};
use std::{path::PathBuf, time::Duration};

fn expandable(path: &std::path::Path, entry: &arke_core::Entry) -> Option<PathBuf> {
    if entry.is_dir_like() {
        Some(path.to_owned())
    } else {
        super::hover_archive(path).map(|root| root.to_path())
    }
}

impl Explorer {
    fn detail_name_edge(&self, ix: usize, at: Point<Pixels>) -> Option<Pixels> {
        self.measured.cols.as_ref()?;
        Some(self.measured.name_edges.right(ix, at.y, self.list_bounds.get()).unwrap_or(at.x))
    }
}

pub(super) struct Placement {
    pub right: bool,
    pub x: Pixels,
    pub width: Pixels,
}

// Prefer the end of the displayed label. If neither side fits, use the larger
// pointer-safe area. History and nested previews retain their prescribed side.
pub(super) fn placement(
    pointer: Pixels, edge: Option<Pixels>, screen: Pixels, target: Pixels, side: Option<bool>,
) -> Placement {
    use gpui::px;
    let gap = if edge.is_some() { px(16.) } else { px(8.) };
    let near = pointer + gap;
    let preferred = edge.map_or(near, |end| near.max(end + px(8.)));
    let left = pointer - gap;
    let free = screen - near;
    let right = side.unwrap_or(preferred + target <= screen || (left < target && free >= left));
    // If neither side fits at full width, preserve the name when there is
    // still room for the image controls. Never shrink a narrow popup for it.
    let room = if !right {
        left
    } else if edge.is_some() && screen - preferred >= px(320.) {
        screen - preferred
    } else {
        free
    };
    let width = target.min(room).max(px(1.));
    let x = if right { preferred.min(screen - width) } else { left - width };
    Placement { right, x: x.max(px(0.)), width }
}

const PANE_ROW: usize = usize::MAX - 1;

#[derive(Default)]
pub(in crate::explorer) struct Hover {
    pub(in crate::explorer) tree_stop: Option<Point<Pixels>>,
    aim: aim::Aim,
    pub(super) pages: Option<folders::Pages>,
    pub(in crate::explorer) enlarged: bool,
    pub(super) restored_at: Option<Point<Pixels>>,
    pub(super) turning: Option<Task<()>>,
    pub(super) pinned: Option<(PathBuf, arke_core::Entry)>,
    pub(super) origin: Option<Point<Pixels>>,
    pub(super) floating: Option<(gpui::Entity<()>, gpui::Size<Pixels>)>,
    grab: Option<Point<Pixels>>,
    crumb: Option<(PathBuf, Task<()>)>,
    tile: Option<(usize, gpui::Bounds<Pixels>)>,
    pub(super) name_edge: Option<Pixels>,
    pub(super) source: Option<gpui::Bounds<Pixels>>,
    pane_pending: Option<PathBuf>,
    pub(super) history: Option<(PathBuf, arke_core::Entry)>,
    pub(super) right: bool,
    pub(super) pending: Option<(usize, Task<()>)>,
    pub(super) visible: Option<(usize, PathBuf, Point<Pixels>)>,
    pub(super) close: Option<Task<()>>,
    over_card: bool,
    over_row: bool,
    pub(super) dismissed: Option<(usize, Point<Pixels>, std::time::Instant)>,
}

// Bit order is persisted and shared with the status menu. Folders keep
// their existing setting. Archive members also obey their own media switch.
pub(in crate::explorer) fn allowed(
    path: &std::path::Path,
    entry: &arke_core::Entry,
    cx: &App,
) -> bool {
    let Some(store) = SettingsStore::try_global(cx) else {
        return false;
    };
    let s = &store.read(cx).settings;
    let mask = s.hover_disabled_types;
    let archived = arke_core::archive_path::in_archive(path);
    if archived && mask & 32 != 0 {
        return false;
    }
    if entry.is_dir_like() {
        return archived || s.hover_folders;
    }
    if super::hover_archive(path).is_some() {
        return mask & 32 == 0;
    }
    let bit = match known_kind(path, entry) {
        FileKind::Image => 1,
        FileKind::Video => 2,
        FileKind::Audio => return mask & 64 != 0, // Explicit opt-in, including older profiles.
        FileKind::Font => 128,
        FileKind::Pdf | FileKind::Document | FileKind::Presentation | FileKind::Spreadsheet => 4,
        FileKind::Text | FileKind::Code => 8,
        _ => return true,
    };
    mask & bit == 0
}

impl Explorer {
    pub(crate) fn hover_pinned(&self) -> bool {
        self.quick_look.hover.pinned.is_some()
    }

    pub(crate) fn toggle_hover_preview(
        &mut self, _: &crate::explorer::ToggleHoverPreview, window: &mut Window, cx: &mut Context<Self>,
    ) {
        self.switch_hover(cx);
        if let Some((ix, at)) = self.quick_look.hover_candidate
            && at == window.mouse_position() && self.hover_wait(cx).is_some()
        {
            self.hover_enter(ix, window, cx);
        }
    }

    pub(in crate::explorer) fn switch_hover(&mut self, cx: &mut Context<Self>) {
        if !HOVER.active(cx) { return; }
        let store = SettingsStore::global(cx);
        let on = !store.read(cx).settings.hover_enabled;
        store.update(cx, |s, cx| s.update(|s| s.hover_enabled = on, cx));
        if !on {
            self.cancel_hover_timer();
            self.dismiss_folders(cx);
            if self.quick_look.hover.visible.is_some() {
                self.close_quick_look(cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn pin_hover_preview(
        &mut self, _: &crate::explorer::PinHoverPreview, window: &mut Window, cx: &mut Context<Self>,
    ) {
        self.toggle_hover_pin(window, None, cx);
    }

    pub(super) fn toggle_hover_pin(&mut self, window: &mut Window, drag: Option<(u32, Point<Pixels>)>, cx: &mut Context<Self>) {
        if !HOVER.active(cx) || self.quick_look.hover.visible.is_none() { return; }
        if self.hover_pinned() {
            let h = &mut self.quick_look.hover;
            if h.floating.take().is_some() {
                self.close_quick_look(cx);
                return;
            }
            h.pinned = None;
            h.grab = None;
            self.hover_exit(cx);
        } else if let Some(target) = self.preview_target() {
            #[cfg(windows)]
            if !self.can_pin(window, &target.0, cx) {
                return;
            }
            // Detach from the cascade without closing the existing decoder or changing selection.
            self.quick_look.folders = None;
            self.cancel_hover_timer();
            let h = &mut self.quick_look.hover;
            h.pinned = Some(target);
            h.close = None;
            h.aim.reset();
            #[cfg(windows)]
            self.float_preview(window, drag, cx);
            #[cfg(not(windows))]
            let _ = (window, drag);
        }
        cx.notify();
    }

    pub(super) fn grab_hover(&mut self, offset: Option<Point<Pixels>>) {
        self.quick_look.hover.grab = offset;
    }

    pub(super) fn move_hover(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let h = &mut self.quick_look.hover;
        if let Some(grab) = h.grab && h.pinned.is_some() {
            h.origin = Some(pos - grab);
            cx.notify();
        }
    }

    pub(in crate::explorer) fn leave_hover_part(&mut self, ix: usize) {
        if self.quick_look.hover_candidate.is_some_and(|(i, _)| i == ix) {
            self.quick_look.hover_candidate = None;
        }
        let h = &mut self.quick_look.hover;
        if h.pending.as_ref().is_some_and(|p| p.0 == ix) {
            h.pending = None;
        }
    }

    pub(in crate::explorer) fn retain_item_hover(&mut self, ix: usize, retain_folder: bool) {
        if self.hover_pinned() || (retain_folder && self.folder_root_move(ix)) { return; }
        let h = &mut self.quick_look.hover;
        if h.visible.as_ref().is_some_and(|v| v.0 == ix) {
            h.over_row = true;
            h.close = None;
        }
    }

    fn pane_parent_visible(&self, path: &std::path::Path,cx:&gpui::App) -> bool {
        let pane=self.quick_look.side_folder.as_ref().map(|p|&p.0).unwrap_or(&self.preview).read(cx);
        (self.preview_shown() || self.hosts_shared_preview())
            && self.selection.len() <= 1
            && self.item_target(false).is_some_and(|(dir, entry)| {
                (entry.is_dir_like() && pane.parents.first().is_none_or(|(root,_)|root==&dir)
                    && pane.preview.as_ref().is_some_and(|p|Some(p.path.as_path())==path.parent()))
                    || (!entry.is_dir_like() && super::hover_archive(&dir).is_some()
                        && arke_core::archive_path::ArchivePath::from_path(path)
                            .is_some_and(|p| !p.is_nested() && p.file() == dir))
            })
    }

    pub(super) fn pane_hover(
        &mut self,
        path: &std::path::Path,
        entry: Option<&arke_core::Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = entry else {
            if self.quick_look.hover.pane_pending.as_deref() == Some(path) {
                self.quick_look.hover.pane_pending = None;
                if self
                    .quick_look
                    .hover
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.0 == PANE_ROW)
                {
                    self.cancel_hover_timer();
                }
            }
            if self.quick_look.side_folder.is_some()
                && self
                    .quick_look
                    .hover
                    .visible
                    .as_ref()
                    .is_some_and(|v| v.1 == path)
            {
                self.quick_look.hover.over_row = false;
                self.hover_exit(cx);
            }
            return;
        };
        let Some(wait) = self.hover_wait(cx) else {
            return;
        };
        if (self.quick_look.open && self.quick_look.side_folder.is_none())
            || !allowed(path, entry, cx)
            || !self.pane_parent_visible(path,cx)
            || crate::platform::sys::pointer_is_touch_or_pen()
        {
            return;
        }
        if self
            .quick_look
            .hover
            .visible
            .as_ref()
            .is_some_and(|v| v.1 == path)
        {
            let h = &mut self.quick_look.hover;
            h.close = None;
            h.pending = None;
            h.over_row = true;
            return;
        }
        let path = path.to_owned();
        let entry = entry.clone();
        self.quick_look.hover.pane_pending = Some(path.clone());
        let aim = self.quick_look.hover.aim.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            aim.settle(cx.background_executor()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !crate::explorer::hover_allowed(window, cx)
                    || this.hover_wait(cx) != Some(wait)
                    || !allowed(&path, &entry, cx)
                    || !this.pane_parent_visible(&path,cx)
                    || this.preview.read(cx).large_video()
                    || (this.quick_look.open && this.quick_look.side_folder.is_none())
                {
                    return;
                }
                this.close_quick_look(cx);
                this.quick_look.hover.pane_pending = None;
                let mut at = window.mouse_position();
                at.x = (window.viewport_size().width - this.preview_w()).min(at.x);
                let popup = cx.new(|cx| {
                    super::PreviewPane::new(this.services.clone(), this.events_tx.clone(), cx)
                });
                let sub = cx.subscribe_in(&popup, window, Self::on_preview_event);
                let folder = std::mem::replace(&mut this.preview, popup);
                this.quick_look.side_folder = Some((folder, sub));
                let h = &mut this.quick_look.hover;
                h.history = Some((path.clone(), entry));
                h.visible = Some((PANE_ROW, path, at));
                h.right = false;
                h.over_row = true;
                this.toggle_quick_look(cx);
            });
        });
        self.quick_look.hover.pending = Some((PANE_ROW, task));
    }

    // History items can live outside this folder. Resolve only after the delay,
    // off the UI thread, and reuse the normal Quick Look reader and player.
    pub(crate) fn history_hover(
        &mut self,
        path: PathBuf,
        at: Point<Pixels>,
        right: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(delay) = self.hover_wait(cx) else {
            return;
        };
        if self.quick_look.open && self.quick_look.hover.history.is_none() {
            return;
        }
        if self
            .quick_look
            .hover
            .history
            .as_ref()
            .is_some_and(|v| v.0 == path)
        {
            let h = &mut self.quick_look.hover;
            h.over_row = true;
            h.close = None;
            h.pending = None;
            return;
        }
        let fs = self.services.fs.clone();
        let aim = self.quick_look.hover.aim.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            aim.settle(cx.background_executor()).await;
            let probe = path.clone();
            let (tx, rx) = flume::bounded(1);
            super::spawn_thread("history-stat", move || {
                let _ = tx.send(fs.stat(&probe));
            });
            let Ok(Ok(entry)) = rx.recv_async().await else {
                return;
            };
            if entry.is_cloud_placeholder() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if !crate::explorer::hover_allowed(window, cx)
                    || this.hover_wait(cx) != Some(delay)
                    || !allowed(&path, &entry, cx)
                    || !crate::plugins::HISTORY.active(cx)
                {
                    return;
                }
                if this.quick_look.open && this.quick_look.hover.history.is_none() {
                    return;
                }
                if let Some(path) = expandable(&path, &entry) {
                    this.close_quick_look(cx);
                    this.start_at(folders::HISTORY_ROOT, path, at, right, cx);
                    return;
                }
                if this.history_folder_open() {
                    this.dismiss_folders(cx);
                }
                this.close_quick_look(cx);
                let h = &mut this.quick_look.hover;
                h.history = Some((path.clone(), entry));
                h.right = right;
                h.visible = Some((usize::MAX, path, at));
                h.over_row = true;
                this.toggle_quick_look(cx);
            });
        });
        self.quick_look.hover.pending = Some((usize::MAX, task));
    }
    pub(crate) fn leave_history_row(&mut self, cx: &mut Context<Self>) {
        self.folder_root_leave(folders::HISTORY_ROOT, cx);
        self.hover_left(usize::MAX, cx);
    }
    pub(crate) fn end_history_hover(&mut self, cx: &mut Context<Self>) {
        if self.hover_pinned() { return; }
        if self.history_folder_open() {
            self.dismiss_folders(cx);
        }
        self.leave_history_row(cx);
        if self.quick_look.hover.history.is_some() {
            self.close_quick_look(cx);
        }
    }

    // A zero-delay cover must not replace the pane after a deliberate click.
    // Reuse the existing same-row jitter guard until the pointer moves again.
    pub(in crate::explorer) fn archive_press(&mut self,ix:usize,at:Point<Pixels>,cx:&mut Context<Self>){
        if !self.display.preview_pane || self.hover_pinned()
            || !self.hover_item(ix).is_some_and(|(path,_)|super::hover_archive(&path).is_some()){return;}
        self.cancel_hover_timer();
        if self.quick_look.folders.is_some(){self.dismiss_folders(cx);}
        if self.quick_look.hover.visible.is_some(){self.close_quick_look(cx);}
        self.quick_look.hover.dismissed=Some((ix,at,cx.background_executor().now()+Duration::from_millis(150)));
    }

    pub(in crate::explorer) fn tree_hover_stop(&mut self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.cancel_hover_timer();
        self.quick_look.hover_candidate = None;
        if self.quick_look.hover.visible.is_some() && !self.hover_pinned() {
            self.close_quick_look(cx);
        }
        if self.quick_look.folders.is_some() && !self.hover_pinned() {
            self.dismiss_folders(cx);
        }
        self.quick_look.hover.tree_stop = Some(at);
    }

    pub(in crate::explorer) fn cancel_hover_timer(&mut self) {
        self.quick_look.hover.crumb = None;
        self.quick_look.hover.pending = None;
    }

    fn hover_wait(&self, cx: &App) -> Option<Duration> {
        if self.holding_folder_menu() || self.hover_pinned() || self.renaming.is_some()
            || self.marquee.is_some()
            || self.context_menu.open.is_some()
            || self.confirm_dialog.is_open()
            || cx.has_active_drag()
            || !HOVER.active(cx)
        {
            return None;
        }
        let s = &SettingsStore::try_global(cx)?.read(cx).settings;
        s.hover_enabled
            .then(|| Duration::from_millis(u64::from(s.hover_delay_ms.min(3000))))
    }
    pub(super) fn hover_item(&self, ix: usize) -> Option<(PathBuf, arke_core::Entry)> {
        if ix == usize::MAX || (ix == PANE_ROW && self.quick_look.side_folder.is_some()) {
            return self.quick_look.hover.history.clone();
        }
        if self.tree_active() && self.tree_row(ix).expanded {
            return None;
        }
        let (path, entry) = if self.search.mode {
            let hit = self.search_hit(Some(ix))?;
            (
                self.search.results.as_ref()?.root.join(&*hit.rel),
                hit.entry.clone(),
            )
        } else {
            let view = self.view()?;
            let entry = view.get(ix)?;
            (self.model.as_ref()?.path.join(&*entry.name), entry.clone())
        };
        if entry.is_cloud_placeholder()
            || arke_core::site::off_disk(&path)
            || arke_core::archive_path::in_archive(&path)
            || (!entry.is_dir_like() && super::hover_archive(&path).is_none()
                && !matches!(
                    known_kind(&path, &entry),
                    FileKind::Image
                        | FileKind::Pdf
                        | FileKind::Video | FileKind::Audio | FileKind::Font
                        | FileKind::Text
                        | FileKind::Code
                        | FileKind::Document
                        | FileKind::Spreadsheet
                        | FileKind::Presentation
                ))
        {
            return None;
        }
        Some((path, entry))
    }
    // A newly visible tab can already be under a stationary pointer.
    pub(in crate::explorer) fn hover_tile(&mut self, ix: usize, rect: gpui::Bounds<Pixels>) {
        self.quick_look.hover.tile = Some((ix, rect));
    }

    pub(in crate::explorer) fn hover_enter(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = MouseMoveEvent {
            position: window.mouse_position(),
            modifiers: gpui::Modifiers::none(),
            ..Default::default()
        };
        self.hover_move(ix, &event, window, cx);
    }

    pub(in crate::explorer) fn hover_move(
        &mut self,
        ix: usize,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tree_active() {
            if self.quick_look.hover.tree_stop == Some(event.position) || self.tree_row(ix).expanded {
                self.cancel_hover_timer();
                return;
            }
            self.quick_look.hover.tree_stop = None;
        }
        self.quick_look.hover_candidate = Some((ix, event.position));
        let m = event.modifiers;
        if self.folder_scroll_busy() || event.pressed_button.is_some()
            || m.control
            || m.alt
            || m.shift
            || m.platform
            || crate::platform::sys::pointer_is_touch_or_pen()
        {
            self.quick_look.hover.pending = None;
            return;
        }
        if self.quick_look.open && self.quick_look.hover.visible.is_none() {
            return;
        }
        let Some(wait) = self.hover_wait(cx) else {
            return;
        };
        // Ignore the closing motion and incidental jitter. A deliberate new
        // movement on the same tile may start a fresh, full hover delay.
        if let Some((row, at, until)) = self.quick_look.hover.dismissed {
            let delta = event.position - at;
            if row == ix
                && (cx.background_executor().now() < until
                    || delta.x.abs().max(delta.y.abs()) < gpui::px(4.))
            {
                return;
            }
            self.quick_look.hover.dismissed = None;
        }
        if self.folder_root_move(ix) {
            return;
        }
        let h = &mut self.quick_look.hover;
        if h.visible.as_ref().is_some_and(|v| v.0 == ix) {
            h.over_row = true;
            h.close = None;
            h.pending = None;
            return;
        }
        if h.pending.as_ref().is_some_and(|p| p.0 == ix) {
            return;
        }
        h.pending = None;
        let Some((path, entry)) = self.hover_item(ix) else {
            return;
        };
        let folder = expandable(&path, &entry);
        if !allowed(&path, &entry, cx) {
            return;
        }
        let aim = self.quick_look.hover.aim.clone();
        #[cfg(feature = "labs")]
        let began = crate::labs::perf::start();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            aim.settle(cx.background_executor()).await;
            // A tab switch can temporarily leave modifier state or hit testing stale.
            // Leaving the row drops this task, including during the bounded retry.
            for _ in 0..3 {
                let ready = this.update_in(cx, |_, window, cx| {
                    let m = window.modifiers();
                    !m.control
                        && !m.alt
                        && !m.shift
                        && !m.platform
                        && crate::explorer::hover_allowed(window, cx)
                });
                if !matches!(ready, Ok(false)) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.quick_look.hover.pending = None;
                let m = window.modifiers();
                if m.control
                    || m.alt
                    || m.shift
                    || m.platform
                    || !crate::explorer::hover_allowed(window, cx)
                    || this.hover_wait(cx) != Some(wait)
                    || (this.quick_look.open
                        && (this.quick_look.hover.visible.is_none()
                            || this.preview.read(cx).large_video()))
                    || !allowed(&path, &entry, cx)
                    || !this.hover_item(ix).is_some_and(|(p, _)| p == path)
                {
                    #[cfg(feature = "labs")]
                    crate::labs::perf::end("hover/blocked", began);
                    return;
                }
                #[cfg(feature = "labs")]
                crate::labs::perf::end(
                    if window.is_window_active() {
                        "hover/active"
                    } else {
                        "hover/inactive"
                    },
                    began,
                );
                let source = this
                    .quick_look
                    .hover
                    .tile
                    .filter(|(id, b)| {
                        *id == ix
                            && this.measured.cols.is_none()
                            && b.contains(&window.mouse_position())
                    })
                    .map(|(_, b)| b)
                    .or_else(|| this.grid_hover_bounds(ix, window.mouse_position()));
                if this.quick_look.open {
                    this.toggle_quick_look(cx);
                }
                this.dismiss_folders(cx);
                if let Some(path) = folder {
                    this.start_folders(ix, path, window, cx);
                    return;
                }
                // Freeze the measured edge along with the pointer, not on every media frame.
                this.quick_look.hover.name_edge = this.detail_name_edge(ix, window.mouse_position());
                this.quick_look.hover.source = source;
                this.quick_look.hover.visible = Some((ix, path, window.mouse_position()));
                this.quick_look.hover.over_row = true;
                this.toggle_quick_look(cx);
            });
        });
        self.quick_look.hover.pending = Some((ix, task));
    }
    pub(in crate::explorer) fn hover_left(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.leave_hover_part(ix);
        if self.quick_look.hover.dismissed.is_some_and(|d| d.0 == ix) {
            self.quick_look.hover.dismissed = None;
        }
        self.folder_root_leave(ix, cx);
        let h = &mut self.quick_look.hover;
        if h.pending.as_ref().is_some_and(|p| p.0 == ix) {
            h.pending = None;
        }
        if h.visible.as_ref().is_some_and(|v| v.0 == ix) {
            h.over_row = false;
            self.hover_exit(cx);
        }
    }
    pub(super) fn aim_card(
        &mut self,
        start: Point<Pixels>,
        pos: Point<Pixels>,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.hover_pinned() || self.quick_look.hover.enlarged { return; }
        let h = &self.quick_look.hover;
        if let Some((ix, _, anchor)) = h.visible.as_ref()
            && *ix < PANE_ROW
            && !h.over_card
            && !self.preview.read(cx).large_video()
            // Only a restricted trigger needs a safe path across the rest of
            // the item. Whole-tile mode retains its immediate reverse exit.
            && !(h.source.is_some_and(|tile| tile.contains(&pos))
                && SettingsStore::try_global(cx).is_some_and(|store| {
                    let s = &store.read(cx).settings;
                    (self.flow_active() && s.hover_list == 1)
                        || (self.view_mode == crate::explorer::ViewMode::Icons && s.hover_icons != 0)
                }))
            && aim::moving_away(*anchor, pos, bounds)
        {
            let skip = h.over_row.then_some((
                *ix,
                pos,
                cx.background_executor().now() + Duration::from_millis(200),
            ));
            self.finish_hover_exit(cx);
            self.quick_look.hover.dismissed = skip;
            return;
        }
        self.quick_look
            .hover
            .aim
            .track(start, pos, bounds, cx.background_executor().now());
    }

    pub(super) fn hover_card(&mut self, over: bool, cx: &mut Context<Self>) {
        self.folder_card(over, cx);
        let h = &mut self.quick_look.hover;
        if h.over_card == over {
            return;
        }
        h.over_card = over;
        if over {
            h.close = None;
            h.pending = None;
        } else {
            self.hover_exit(cx);
        }
    }
    fn finish_hover_exit(&mut self, cx: &mut Context<Self>) {
        let next = self.quick_look.hover.pending.take();
        let pane_pending = self.quick_look.hover.pane_pending.take();
        self.toggle_quick_look(cx);
        self.quick_look.hover.pending = next;
        self.quick_look.hover.pane_pending = pane_pending;
    }

    fn hover_exit(&mut self, cx: &mut Context<Self>) {
        if self.paired_chain() { return; }
        let h = &mut self.quick_look.hover;
        if h.enlarged || h.pinned.is_some() || h.over_row || h.over_card || h.visible.is_none() {
            return;
        }
        let aim = h.aim.clone();
        h.close = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(140))
                .await;
            aim.settle(cx.background_executor()).await;
            let _ = this.update(cx, |this, cx| {
                if !this.paired_chain() && !this.preview.read(cx).large_video() && this.quick_look.hover.visible.is_some() {
                    // Recheck the rendered card after the grace period. A layout
                    // change may have put it under the pointer since row leave.
                    let h = &this.quick_look.hover;
                    if h.over_row || h.over_card || h.enlarged || h.pinned.is_some() {
                        return;
                    }
                    if this.preview.read(cx).card_hit.get() {
                        this.hover_card(true, cx);
                        return;
                    }
                    // A new row's delay can outlast the old popup's exit grace.
                    // Preserve its identity too, so leaving that row still cancels it.
                    this.finish_hover_exit(cx);
                }
            });
        }));
    }
    pub(super) fn validate_hover(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if !self.pins.is_empty() && (!HOVER.active(cx) || !SettingsStore::global(cx).read(cx).settings.hover_enabled) {
            self.pins.clear();
        }
        if self.hover_pinned() {
            if !HOVER.active(cx) || !SettingsStore::global(cx).read(cx).settings.hover_enabled {
                self.close_quick_look(cx);
            }
            return;
        }
        self.validate_folders(cx);
        if let Some((ix, path, _)) = &self.quick_look.hover.visible
            && (self.hover_wait(cx).is_none()
                || (self.quick_look.side_folder.is_some() && !self.pane_parent_visible(path,cx))
                || !self.hover_item(*ix).is_some_and(|(p, _)| p == *path))
        {
            self.close_quick_look(cx);
        }
    }
}
