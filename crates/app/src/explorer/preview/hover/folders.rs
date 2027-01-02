// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A directory chain is local to a pane. Only a deliberate click navigates.
//! Directory reads run off the UI thread. Dropping a level drops its receiver.
use super::{Explorer, SettingsStore, expandable};
use arke_core::archive_path::{ArchivePath, in_archive};

// Virtual member paths use the archive service's escaping, not Windows path separators.
fn child_path(dir: &std::path::Path, name: &str) -> PathBuf {
    match ArchivePath::from_path(dir) {
        Some(place) => place.join(name).to_path(),
        None => dir.join(name),
    }
}
use crate::{
    explorer::{ExplorerEvent, kind_icon},
    theme::{self, UiFont as _},
};
use arke_core::{
    Entry, NavKind,
    filetype::{FileKind, known_kind},
};
use gpui::{
    AnyElement, App, Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Task,
    Window, anchored, deferred, div, point, prelude::*, px, uniform_list,
};
use rust_i18n::t;
use std::{ops::Range, path::PathBuf};

fn context_pointer(fallback: Point<Pixels>) -> Point<Pixels> {
    #[cfg(all(windows, not(test)))]
    {
        let mut p = windows_sys::Win32::Foundation::POINT::default();
        // SAFETY: GetCursorPos writes only to this local POINT.
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) } != 0 {
            return point(px(p.x as f32), px(p.y as f32));
        }
    }
    fallback
}

pub(super) const HISTORY_ROOT: usize = usize::MAX - 20;
const CRUMB_ROOT: usize = usize::MAX - 22;
const SIDE_ROOT: usize = usize::MAX - 21;
const DRAG_ROOT: usize = usize::MAX - 23;
mod drag;
use crate::explorer::dnd::{DraggedFiles, DragPreview, TakesDrops};
const TAB_ROOT: usize = usize::MAX - 2;

mod gallery;
mod options;
mod pictures;
use options::MenuOptions;
mod transfer;
pub(in crate::explorer::preview) use gallery::Pages;
// Preserve priority for the folder/file split. Cluster secondary boundaries
// before they reach the scrollbar, which otherwise drops overlapping targets.
fn menu_markers(
    points: &[crate::explorer::jumps::Section],
    cols: usize,
    rows: usize,
    height: Pixels,
) -> Vec<(f32, bool, gpui::SharedString)> {
    let mut result: Vec<(f32, bool, gpui::SharedString)> = Vec::new();
    let extent = f32::from(height).max(1.);
    for (i, main, tip) in points {
        let f = (*i / cols) as f32 / rows as f32;
        if let Some((_, _, label)) = result
            .iter_mut()
            .find(|(at, _, _)| (*at - f).abs() * extent < 16.)
        {
            if !label.ends_with(" …") {
                *label = format!("{label} …").into();
            }
        } else {
            result.push((f, *main, tip.clone()));
        }
    }
    result
}
struct Level {
    selection: super::super::FolderSelection,
    ancestors: bool,
    pair: Option<(Point<Pixels>, bool)>,
    cover: Option<Task<()>>,
    scroll: gpui::UniformListScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
    gutter: std::rc::Rc<std::cell::Cell<bool>>,
    style: u8,
    points: Vec<crate::explorer::jumps::Section>,
    sorting: bool,
    sort_tip: String,
    order: arke_core::SortSpec,
    options: MenuOptions,
    order_scroll: gpui::ScrollHandle,
    order_drag: crate::scrollbar::ScrollbarDrag,
    // The background sort temporarily owns the entries. Keep the same row count meanwhile.
    sorting_len: usize,
    dir: PathBuf,
    anchor: Point<Pixels>,
    right: bool,
    entries: Option<std::sync::Arc<Vec<Entry>>>,
    failed: bool,
    width: Pixels,
    read: Option<Task<()>>,
    pictures: pictures::Viewport,
}
impl Level {
    fn icon(&self) -> Pixels {
        match self.style {
            1 => theme::scaled_px(24.),
            2 => theme::scaled_px(40.),
            3 => theme::scaled_px(64.),
            _ => theme::icon(),
        }
    }
    fn pitch(&self) -> Pixels {
        if self.style == 0 {
            row_h()
        } else {
            self.icon() + row_h()
        }
    }
    fn columns(&self, width: Pixels) -> usize {
        if self.style == 0 {
            1
        } else {
            (((width - theme::s_20()) / (self.icon() + theme::scaled_px(44.))).floor() as usize)
                .max(1)
        }
    }
}

pub(in crate::explorer::preview) struct Cascade {
    source: PathBuf,
    // The context popup is a different native window. Resume hover on the next real move.
    context_hold: Option<Point<Pixels>>,
    jump_grace: Option<std::time::Instant>,
    root: usize,
    // Far side of the pointer gap for a pair launched from a file row.
    cover_edge: Option<Pixels>,
    above_tab: bool,
    below_tab: bool,
    tab: Option<gpui::WeakEntity<Explorer>>,
    levels: Vec<Level>,
    inside: Option<usize>,
    pointed: Option<(usize, usize)>,
    delay: Option<Task<()>>,
    close: Option<Task<()>>,
}
fn row_h() -> Pixels {
    theme::h_ctl()
}
#[derive(Clone, Copy)]
struct MenuFrame {
    at: Point<Pixels>,
    width: Pixels,
    height: Pixels,
    right: bool,
}
// Capture the same font and spacing as the rows before leaving the UI thread.
struct MenuMeasure {
    text: std::sync::Arc<gpui::TextSystem>,
    font: gpui::Font,
    size: Pixels,
    fixed: Pixels,
    arrow: Pixels,
    base: Pixels,
    cap: Pixels,
}
impl MenuMeasure {
    fn new(cx: &App) -> Self {
        let (base, auto, max) = SettingsStore::try_global(cx).map_or((272, true, 480), |store| {
            let s = &store.read(cx).settings;
            (
                s.folder_menu_width.clamp(160, 600),
                s.folder_menu_fit,
                s.folder_menu_max_width.clamp(300, 1200),
            )
        });
        let base = theme::scaled_px(f32::from(base));
        Self {
            text: cx.text_system().clone(),
            font: theme::ui_font_at(gpui::FontWeight::NORMAL),
            size: theme::fs_14(),
            fixed: theme::s_4() * 2. + theme::s_8() * 3. + theme::icon() + theme::s_2(),
            arrow: theme::s_8() + theme::icon_sm(),
            base,
            cap: if auto {
                theme::scaled_px(f32::from(max)).max(base)
            } else {
                base
            },
        }
    }
    fn measure(&self, entries: &[Entry], options: MenuOptions, cancelled: impl Fn() -> bool) -> Pixels {
        let mut width = self.base;
        if self.cap <= width {
            return width;
        }
        // Keep the shaping cache bounded even for a folder with thousands of items.
        for batch in entries.chunks(128) {
            if cancelled() {
                break;
            }
            let metrics = gpui::WindowTextSystem::new(self.text.clone());
            for entry in batch {
                let name = options.name(entry);
                let run = gpui::TextRun {
                    len: name.len(),
                    font: self.font.clone(),
                    color: gpui::Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let text = metrics
                    .shape_line(name, self.size, &[run], None)
                    .width;
                let extra = if entry.is_dir_like() {
                    self.arrow
                } else {
                    px(0.)
                };
                width = width.max((text + self.fixed + extra).ceil());
                if width >= self.cap {
                    return self.cap;
                }
            }
        }
        width
    }
}
impl Cascade {
    fn begin_order_change(&mut self, cx: &Context<Explorer>) {
        self.pointed = None;
        self.delay = None;
        self.close = None;
        self.jump_grace = Some(cx.background_executor().now() + std::time::Duration::from_millis(200));
    }

    fn origin(&self, cx: &Context<Explorer>) -> gpui::EntityId {
        self.tab.as_ref().map_or_else(|| cx.entity_id(), |tab| tab.entity_id())
    }

    // Resolve each child against the parent's current edge, including after a resize.
    fn frames<'a>(
        &'a self,
        size: gpui::Size<Pixels>,
        rating: bool,
        transfer: Pixels,
    ) -> impl Iterator<Item = MenuFrame> + 'a {
        self.levels
            .iter()
            .scan(None::<MenuFrame>, move |previous, level| {
                let mut width = level.width.min(size.width * 0.45);
                // Auto-fit may grow after loading. Keep the near edge off the pointer.
                if previous.is_none() && self.cover_edge.is_some() && level.right {
                    width = width.min((size.width - level.anchor.x).max(px(0.)));
                }
                let n = if level.ancestors {
                    arke_core::path::breadcrumbs(&level.dir).len().clamp(1, 12)
                } else {
                    // Scroll the picker inside the list's frame. Changing height here moves
                    // a bottom-aligned header out from under the pointer and closes the cascade.
                    level.entries.as_ref().map_or(level.sorting_len, |v| v.len())
                        .div_ceil(level.columns(width))
                        .clamp(1, 15)
                };
                // A multi-row strip can occupy more than the normal popup margin.
                // Scroll the contents rather than painting over the hovered tab.
                let available = if previous.is_none() && self.below_tab {
                    (size.height - level.anchor.y + row_h() * 1.5).max(row_h() * 2.)
                } else {
                    size.height
                };
                let pitch = if level.ancestors {
                    row_h()
                } else {
                    level.pitch()
                };
                let stars = if rating {
                    theme::scaled_px(16.)
                } else {
                    px(0.)
                };
                let extra = if previous.is_none() { transfer } else { px(0.) };
                let height = (pitch * n as f32 + row_h() + theme::s_8() + stars + extra)
                    .min(size.height * 0.84)
                    .min(available);
                let (x, right) = if let Some(parent) = *previous {
                    let left = parent.at.x;
                    let edge = left + parent.width;
                    let space = (size.width - edge).max(px(0.));
                    // Continue outward rather than covering the preceding menu when both sides fit.
                    let right = if parent.right { space >= width || space >= left }
                        else { left < width && space > left };
                    width = width.min(if right { space } else { left });
                    (if right { edge } else { left - width }, right)
                } else {
                    let x = if level.right {
                        level.anchor.x
                    } else {
                        level.anchor.x - width
                    };
                    (x.clamp(px(0.), size.width - width), level.right)
                };
                let at = point(
                    x,
                    (level.anchor.y
                        - if previous.is_none() && self.above_tab {
                            height
                        } else {
                            row_h() * 1.5
                        })
                    .clamp(px(0.), size.height - height),
                );
                let frame = MenuFrame {
                    at,
                    width,
                    height,
                    right,
                };
                *previous = Some(frame);
                Some(frame)
            })
    }
}
impl Explorer {
    pub(in crate::explorer::preview) fn folder_rating(
        &self,
    ) -> Option<(&std::path::Path, crate::labs::rating::Stars)> {
        // Never redirect a key meant for a file (even an ineligible or still loading one)
        // to its containing folder.
        if self.picker.is_some() || self.quick_look.open || self.quick_look.hover.visible.is_some()
        {
            return None;
        }
        let chain = self.quick_look.folders.as_ref()?;
        let level = chain.levels.last()?;
        let path = level.dir.as_path();
        if in_archive(path) {
            return None;
        }
        Some((path, crate::labs::rating::for_preview(path, true)?))
    }

    pub(super) fn folders_enabled(cx: &App) -> bool {
        SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.hover_folders)
    }
    pub(super) fn start_folders(
        &mut self,
        ix: usize,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.quick_look.hover.aim.reset();
        let mut at = window.mouse_position();
        let width = window.viewport_size().width;
        let edge = self.detail_name_edge(ix, at);
        let side = edge.is_none().then_some(at.x <= width * 0.5);
        let base = MenuMeasure::new(cx).base.min(width * 0.45);
        let placement = super::placement(at.x, edge, width, base, side);
        let right = placement.right;
        let gap = if edge.is_some() { px(16.) } else { px(8.) };
        let cover_edge = if right { at.x - gap } else { at.x + gap };
        at.x = if right { placement.x } else { placement.x + placement.width };
        self.start_at(ix, path, at, right, cx);
        if let Some(chain) = self.quick_look.folders.as_mut() {
            chain.cover_edge = Some(cover_edge);
        }
    }
    pub(super) fn start_at(
        &mut self,
        ix: usize,
        path: PathBuf,
        at: Point<Pixels>,
        right: bool,
        cx: &mut Context<Self>,
    ) {
        self.quick_look.folders = Some(Cascade {
            source: path.clone(),
            context_hold: None,
            jump_grace: None,
            root: ix,
            cover_edge: None,
            above_tab: false,
            below_tab: false,
            tab: None,
            levels: vec![],
            inside: None,
            pointed: None,
            delay: None,
            close: None,
        });
        self.load_level(path, at, right, cx);
    }
    pub(crate) fn show_tab_folder(
        &mut self,
        source: gpui::WeakEntity<Explorer>,
        path: PathBuf,
        bounds: gpui::Bounds<Pixels>,
        horizontal: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let dragging = cx.has_active_drag();
        if (if dragging { !self.allows_drag_menu(cx) } else { self.hover_wait(cx).is_none() })
            || (self.quick_look.open && self.quick_look.hover.visible.is_none())
        {
            return;
        }
        self.cancel_hover_timer();
        self.dismiss_folders(cx);
        if self.quick_look.hover.visible.is_some() {
            self.close_quick_look(cx);
        }
        let mouse = window.mouse_position();
        let size = window.viewport_size();
        let above = horizontal
            && bounds.bottom() + row_h() * 2. + theme::s_8() > size.height
            && bounds.top() > size.height - bounds.bottom();
        let right = horizontal
            || size.width - bounds.right() >= MenuMeasure::new(cx).base.min(size.width * 0.45)
            || size.width - bounds.right() >= bounds.left();
        let anchor = if horizontal {
            point(
                bounds.left(),
                if above {
                    bounds.top()
                } else {
                    bounds.bottom() + row_h() * 1.5
                },
            )
        } else {
            point(if right { bounds.right() } else { bounds.left() }, mouse.y)
        };
        self.quick_look.folders = Some(Cascade {
            source: path.clone(),
            context_hold: None,
            jump_grace: None,
            root: if dragging { DRAG_ROOT } else { TAB_ROOT },
            cover_edge: None,
            above_tab: above,
            below_tab: horizontal && !above,
            tab: Some(source),
            levels: vec![],
            inside: None,
            pointed: None,
            delay: None,
            close: None,
        });
        self.load_level(path, anchor, right, cx);
    }

    pub(in crate::explorer) fn in_history_folder(&self) -> bool {
        self.quick_look
            .folders
            .as_ref()
            .is_some_and(|c| c.root == HISTORY_ROOT && c.inside.is_some())
    }

    pub(in crate::explorer::preview) fn history_folder_open(&self) -> bool {
        self.quick_look
            .folders
            .as_ref()
            .is_some_and(|c| c.root == HISTORY_ROOT)
    }
    pub(in crate::explorer) fn hover_crumb(
        &mut self,
        path: &std::path::Path,
        over: bool,
        bounds: gpui::Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self.quick_look.folders.as_ref().is_some_and(|c| {
            c.root == CRUMB_ROOT && c.levels.first().is_some_and(|l| l.dir == path)
        });
        if !over {
            if self
                .quick_look
                .hover
                .crumb
                .as_ref()
                .is_some_and(|(p, _)| p == path)
            {
                self.quick_look.hover.crumb = None;
            }
            if same {
                self.folder_root_leave(CRUMB_ROOT, cx);
            }
            return;
        }
        if same {
            self.folder_root_move(CRUMB_ROOT);
            return;
        }
        let Some(wait) = self.hover_wait(cx) else {
            return;
        };
        if !Self::folders_enabled(cx)
            || arke_core::site::off_disk(path)
            || arke_core::archive_path::in_archive(path)
            || self.path_bar.editing
        {
            return;
        }
        let dir = path.to_path_buf();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !bounds.contains(&window.mouse_position())
                    || this.path_bar.editing
                    || !crate::explorer::hover_allowed(window, cx)
                    || !Self::folders_enabled(cx)
                    || this.hover_wait(cx) != Some(wait)
                    || !this
                        .display_path()
                        .is_some_and(|here| here.starts_with(&dir))
                    || (this.quick_look.open && this.quick_look.hover.visible.is_none())
                {
                    return;
                }
                this.show_tab_folder(cx.entity().downgrade(), dir, bounds, true, window, cx);
                if let Some(c) = this.quick_look.folders.as_mut() {
                    c.root = CRUMB_ROOT;
                }
            });
        });
        self.quick_look.hover.crumb = Some((path.to_owned(), task));
    }

    pub(crate) fn show_side_folder(
        &mut self,
        path: PathBuf,
        bounds: gpui::Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !Self::folders_enabled(cx)
            || self.hover_wait(cx).is_none()
            || (self.quick_look.open && self.quick_look.hover.visible.is_none())
        {
            return;
        }
        self.show_tab_folder(cx.entity().downgrade(), path, bounds, false, window, cx);
        if let Some(c) = self.quick_look.folders.as_mut() {
            c.root = SIDE_ROOT;
        }
    }
    pub(crate) fn tab_folder_open(&self) -> bool {
        self.quick_look
            .folders
            .as_ref()
            .is_some_and(|c| c.root != DRAG_ROOT && c.tab.is_some())
    }

    pub(crate) fn tab_folder_approach(&self, cx: &gpui::App) -> impl Future<Output = ()> + use<> {
        let aim = self.tab_folder_open().then(|| self.quick_look.hover.aim.clone());
        let executor = cx.background_executor().clone();
        async move {
            if let Some(aim) = aim {
                aim.settle(&executor).await;
            }
        }
    }

    pub(crate) fn leave_tab_folder(&mut self, cancel: bool, cx: &mut Context<Self>) {
        if self.tab_folder_open() && !self.holding_folder_menu() {
            if cancel && !self.folder_scroll_busy() {
                self.dismiss_folders(cx);
            } else {
                if let Some(c) = &self.quick_look.folders {
                    self.folder_root_leave(c.root, cx);
                }
            }
        }
    }

    fn load_level(
        &mut self,
        dir: PathBuf,
        anchor: Point<Pixels>,
        right: bool,
        cx: &mut Context<Self>,
    ) {
        self.read_folder_level(dir, anchor, right, None, cx);
    }

    // Re-read only affected directories. Keep scroll positions and unrelated descendants.
    pub(in crate::explorer) fn refresh_preview_levels(
        &mut self, gone: &[PathBuf], dest: Option<&std::path::Path>, cx: &mut Context<Self>,
    ) {
        let Some(chain) = self.quick_look.folders.as_mut() else { return };
        if let Some(depth) = chain.levels.iter().position(|l| gone.iter().any(|p| l.dir.starts_with(p))) {
            if depth == 0 {
                self.dismiss_folders(cx);
                return;
            }
            chain.levels.truncate(depth);
            chain.inside = chain.inside.filter(|i| *i < depth);
        }
        let jobs: Vec<_> = chain.levels.iter().enumerate().filter(|(_, l)| {
            dest == Some(l.dir.as_path()) || gone.iter().any(|p| p.parent() == Some(l.dir.as_path()))
        }).map(|(depth, l)| (depth, l.dir.clone(), l.anchor, l.right)).collect();
        if !jobs.is_empty() {
            chain.pointed = None;
            chain.delay = None;
        }
        for (depth, dir, anchor, right) in jobs {
            self.read_folder_level(dir, anchor, right, Some(depth), cx);
        }
    }

    fn read_folder_level(
        &mut self, dir: PathBuf, anchor: Point<Pixels>, right: bool,
        refresh: Option<usize>, cx: &mut Context<Self>,
    ) {
        let fs = self.services.fs.clone();
        let visibility = self.display.visibility.for_preview(&dir);
        let sort = self.menu_sort(&dir, cx);
        let prefs = SettingsStore::global(cx);
        let settings = &prefs.read(cx).settings;
        let sort_tip = sort.tip();
        let options = MenuOptions::read(settings, &dir);
        let style = settings.hover_grid.min(3);
        let days = crate::explorer::groups::day_buckets(self.services.shell.as_ref());
        let measure = MenuMeasure::new(cx);
        let base = measure.base;
        let Some(chain) = self.quick_look.folders.as_mut() else {
            return;
        };
        let depth = refresh.unwrap_or(chain.levels.len());
        let path = dir.clone();
        let (tx, rx) = flume::bounded(1);
        super::super::spawn_thread("hover-folder", move || {
            let Ok(iter) = fs.read_dir(&path) else { return };
            let mut items = Vec::new();
            for e in iter {
                if tx.is_disconnected() {
                    return;
                }
                if let Ok(e) = e
                    && !visibility.conceals(&e)
                {
                    items.push(e);
                }
            }
            sort.apply(&mut items);
            let width = measure.measure(&items, options, || tx.is_disconnected());
            let points = crate::explorer::jumps::sections(&items, sort.0, options.markers, days);
            let _ = tx.send((items, width, points));
        });
        let read = cx.spawn(async move |this, cx| {
            let entries = rx.recv_async().await.ok();
            let _ = this.update(cx, |this, cx| {
                if let Some(level) = this
                    .quick_look
                    .folders
                    .as_mut()
                    .and_then(|c| c.levels.get_mut(depth))
                {
                    level.selection = Default::default();
                    level.sorting_len = 0;
                    level.pictures = Default::default();
                    level.failed = entries.is_none();
                    if level.failed { level.entries = None; }
                    if let Some((items, width, points)) = entries {
                        level.points = points;
                        level.entries = Some(std::sync::Arc::new(items));
                        level.width = width;
                        level.options = options;
                        level.order = sort.0;
                    }
                    level.read = None;
                    this.sync_popup_options(cx);
                    this.offer_cover(depth, cx);
                    cx.notify();
                }
            });
        });
        if let Some(index) = refresh {
            chain.levels[index].read = Some(read);
            cx.notify();
            return;
        }
        chain.levels.push(Level {
            selection: Default::default(),
            style,
            scroll: Default::default(),
            bar: Default::default(),
            gutter: Default::default(),
            points: vec![],
            sorting: false,
            sort_tip,
            order: sort.0,
            options,
            order_scroll: Default::default(),
            order_drag: Default::default(),
            sorting_len: 0,
            ancestors: false,
            pair: None,
            cover: None,
            dir,
            anchor,
            right,
            entries: None,
            failed: false,
            width: base,
            read: Some(read),
            pictures: Default::default(),
        });
        cx.notify();
    }
    pub(super) fn folder_scroll_busy(&self) -> bool {
        self.quick_look.folders.as_ref().is_some_and(|c| c.levels.iter().any(|l|
            l.bar.dragging() || l.order_drag.dragging() || l.gutter.get()
        ))
    }

    pub(in crate::explorer) fn dismiss_folders(&mut self, cx: &mut Context<Self>) -> bool {
        if self.quick_look.folders.take().is_none() {
            return false;
        }
        self.quick_look.hover.aim.reset();
        if self.quick_look.hover.history.is_some() {
            self.close_quick_look(cx);
        }
        cx.notify();
        true
    }
    // The native popup receives the pointer events while it is open. On dismiss
    // the owner may never receive another move, especially after an outside click.
    pub(in crate::explorer) fn resume_folder_after_popup(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.holding_folder_menu() { return; }
        let screen = context_pointer(window.mouse_position());
        let pos = window.mouse_position();
        #[cfg(all(windows, not(test)))]
        let pos = if let Some(parent) = crate::shell::window_ref(window) {
            use windows_sys::Win32::{Foundation::POINT, Graphics::Gdi::ClientToScreen};
            let mut origin = POINT::default();
            // SAFETY: the owner is live and origin is local to this call.
            if unsafe { ClientToScreen(parent.raw() as _, &mut origin) } != 0 {
                let delta = screen - point(px(origin.x as f32), px(origin.y as f32));
                point(delta.x / window.scale_factor(), delta.y / window.scale_factor())
            } else { pos }
        } else { pos };
        let rating = self.folder_rating_visible();
        let Some(chain) = self.quick_look.folders.as_mut() else { return };
        let transfer = chain.transfer_height(cx);
        let inside = chain.frames(window.viewport_size(), rating, transfer)
            .position(|f| gpui::Bounds::new(f.at, gpui::size(f.width, f.height)).contains(&pos));
        chain.inside = inside;
        // Ignore synthetic moves on the original item, but start normal dismissal
        // immediately if the pointer already left all levels.
        chain.context_hold = inside.map(|_| screen);
        if inside.is_none() {
            chain.jump_grace = Some(cx.background_executor().now() + std::time::Duration::from_millis(260));
            self.close_folders_later(cx);
        }
    }

    fn folder_rating_visible(&self) -> bool {
        self.picker.is_none()
            && crate::labs::rating::options().is_some_and(|s| s.preview && s.kinds[3])
    }

    pub(super) fn holding_folder_menu(&self) -> bool {
        self.quick_look.folders.as_ref().is_some_and(|c| c.context_hold.is_some())
    }

    pub(super) fn validate_folders(&mut self, cx: &mut Context<Self>) {
        if self.holding_folder_menu() { return; }
        if self.quick_look.folders.as_ref().is_some_and(|c| c.root == DRAG_ROOT) {
            if !cx.has_active_drag() || !self.allows_drag_menu(cx) {
                self.close_drag_menu(cx);
            }
            return;
        }
        if let Some(c) = &self.quick_look.folders
            && (self.hover_wait(cx).is_none()
                || (self.quick_look.open && self.quick_look.hover.history.is_none())
                || if c.root == CRUMB_ROOT {
                    !Self::folders_enabled(cx)
                        || self.path_bar.editing
                        || !self
                            .display_path()
                            .is_some_and(|here| here.starts_with(&c.source))
                } else if c.root == SIDE_ROOT {
                    !Self::folders_enabled(cx)
                        || !SettingsStore::try_global(cx)
                            .is_some_and(|s| s.read(cx).settings.hover_sidebar)
                } else if let Some(source) = &c.tab {
                    !SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.hover_tabs)
                        || !source.upgrade().is_some_and(|v| {
                            let view = if v.entity_id() == cx.entity_id() {
                                &*self
                            } else {
                                v.read(cx)
                            };
                            view.display_path() == Some(c.source.as_path())
                        })
                } else if c.root == HISTORY_ROOT {
                    if in_archive(&c.source) {
                        SettingsStore::global(cx).read(cx).settings.hover_disabled_types & 32 != 0
                    } else {
                        !Self::folders_enabled(cx)
                    }
                } else {
                    !self
                            .hover_item(c.root)
                            .is_some_and(|(p, e)| super::allowed(&p, &e, cx) && expandable(&p, &e).as_ref() == Some(&c.source))
                })
        {
            self.dismiss_folders(cx);
        }
    }
    pub(super) fn folder_root_move(&mut self, ix: usize) -> bool {
        if self.folder_scroll_busy() {
            return true;
        }
        if let Some(c) = self.quick_look.folders.as_mut()
            && c.root == ix
        {
            c.close = None;
            self.quick_look.hover.pending = None;
            return true;
        }
        false
    }
    pub(in crate::explorer) fn folder_root_leave(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self
            .quick_look
            .folders
            .as_ref()
            .is_some_and(|c| c.root == ix && c.inside.is_none())
        {
            self.close_folders_later(cx);
        }
    }
    pub(super) fn folder_card(&mut self, over: bool, cx: &mut Context<Self>) {
        if let Some(c) = self.quick_look.folders.as_mut() {
            if over {
                c.close = None;
            } else if c.inside.is_none() {
                self.close_folders_later(cx);
            }
        }
    }
    fn close_folders_later(&mut self, cx: &mut Context<Self>) {
        if self.holding_folder_menu() { return; }
        if cx.has_active_drag() && self.quick_look.folders.as_ref().is_some_and(|c| c.root == DRAG_ROOT) {
            return;
        }
        if let Some(c) = self.quick_look.folders.as_mut() {
            let delay = SettingsStore::try_global(cx)
                .map_or(0, |s| s.read(cx).settings.folder_close_delay_ms.min(3000));
            // Even at zero, let enter handlers on the same move cancel closing.
            let delay = if c.levels.iter().any(|l| l.pair.is_some()) {
                delay.max(200)
            } else if matches!(c.root, TAB_ROOT | SIDE_ROOT | CRUMB_ROOT) {
                delay.max(90)
            } else if c.root == HISTORY_ROOT {
                delay.max(220)
            } else {
                delay
            };
            let delay = delay.max(c.jump_grace.map_or(0, |until| {
                until
                    .saturating_duration_since(cx.background_executor().now())
                    .as_millis() as u16
            }));
            let aim = self.quick_look.hover.aim.clone();
            c.close = Some(cx.spawn(async move |this, cx| {
                if delay > 0 {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(u64::from(delay)))
                        .await;
                }
                aim.settle(cx.background_executor()).await;
                while this
                    .update(cx, |this, _| this.folder_scroll_busy())
                    .unwrap_or(false)
                {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(32))
                        .await;
                }
                let _ = this.update(cx, |this, cx| {
                    if !this.preview.read(cx).large_video() && !this.quick_look.hover.over_card {
                        this.dismiss_folders(cx);
                    }
                });
            }));
        }
    }
    fn enter_level(&mut self, depth: usize) {
        if let Some(c) = self.quick_look.folders.as_mut() {
            self.quick_look.hover.pending = None;
            c.inside = Some(depth);
            c.close = None;
        }
    }
    fn point_child(&mut self, depth: usize, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_level(depth);
        if self.holding_folder_menu() { return; }
        let Some(wait) = self.hover_wait(cx) else {
            return;
        };
        let Some(c) = self.quick_look.folders.as_mut() else {
            return;
        };
        if c.levels.iter().any(|l| l.bar.dragging() || l.order_drag.dragging()) || c.pointed == Some((depth, i)) {
            return;
        }
        c.pointed = Some((depth, i));
        // Re-entering the playing file from its controls keeps the video session.
        if let Some((shown, _)) = &self.quick_look.hover.history
            && let Some(level) = c.levels.get(depth)
            && let Some(item) = level.entries.as_ref().and_then(|rows| rows.get(i))
            && child_path(&level.dir, &item.name) == *shown
        {
            self.quick_look.hover.over_row = true;
            self.quick_look.hover.close = None;
            c.delay = None;
            return;
        }
        let y = window.mouse_position().y;
        let aim = self.quick_look.hover.aim.clone();
        c.delay = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            aim.settle(cx.background_executor()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !crate::explorer::hover_allowed(window, cx) || this.hover_wait(cx).is_none() {
                    return;
                }
                let Some(c) = this.quick_look.folders.as_mut() else {
                    return;
                };
                if c.levels.iter().any(|l| l.bar.dragging() || l.order_drag.dragging()) || c.pointed != Some((depth, i)) {
                    return;
                }
                let Some(level) = c.levels.get(depth) else {
                    return;
                };
                let Some(entry) = level.entries.as_ref().and_then(|v| v.get(i)).cloned() else {
                    return;
                };
                let path = child_path(&level.dir, &entry.name);
                let Some(frame) = c
                    .frames(
                        window.viewport_size(),
                        crate::labs::rating::options().is_some_and(|s| s.preview && s.kinds[3]),
                        c.transfer_height(cx),
                    )
                    .nth(depth)
                else {
                    return;
                };
                let x = frame.at.x;
                let w = frame.width;
                let remaining = window.viewport_size().width - x - w;
                let right = if !entry.is_dir_like() && remaining.min(x) < px(400.) {
                    remaining >= x
                } else if frame.right && remaining >= w {
                    true
                } else if !frame.right && x >= w {
                    false
                } else {
                    remaining >= x
                };
                let at = point(if right { x + w } else { x }, y);
                let next = expandable(&path, &entry);
                if c.levels
                    .get(depth + 1)
                    .is_some_and(|l| Some(&l.dir) == next.as_ref())
                {
                    return;
                }
                c.levels.truncate(depth + 1);
                let paired = this.paired_anchor(depth);
                if paired.is_none() || next.is_none() {
                    this.close_quick_look(cx);
                }
                cx.notify();
                if entry.is_cloud_placeholder() || !super::allowed(&path, &entry, cx) {
                    return;
                }
                if let Some(dir) = next {
                    this.load_level(dir, at, right, cx);
                } else if in_archive(&path) && !super::super::member_hoverable(&path, &entry) {
                    return;
                } else if matches!(
                    known_kind(&path, &entry),
                    FileKind::Image
                        | FileKind::Pdf
                        | FileKind::Video | FileKind::Audio | FileKind::Font
                        | FileKind::Text
                        | FileKind::Code
                        | FileKind::Document
                        | FileKind::Spreadsheet
                        | FileKind::Presentation
                ) {
                    let h = &mut this.quick_look.hover;
                    let (at, right) = paired
                        .filter(|_| known_kind(&path, &entry) == FileKind::Image)
                        .unwrap_or((at, right));
                    h.history = Some((path.clone(), entry));
                    // Quick Look adds 8 px of clearance. Keep the card flush with
                    // the menu so crossing to the player never leaves both.
                    let at = point(at.x + if right { px(-8.) } else { px(8.) }, at.y);
                    h.visible = Some((usize::MAX, path, at));
                    h.right = right;
                    h.over_row = true;
                    this.toggle_quick_look(cx);
                }
            });
        }));
        // A virtualized row may disappear before it receives a leave event.
        // Retire its preview even when the new row's enter event runs first.
        if self.quick_look.hover.history.is_some()
            && self.quick_look.hover.over_row
            && !self.paired_chain()
        {
            self.leave_history_row(cx);
        }
    }
    fn trail_button(
        &self,
        d: usize,
        i: usize,
        name: String,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let middle = path.clone();
        div()
            .id(("ancestor", i))
            .debug_selector(move || format!("cascade-ancestor-{d}-{i}"))
            .cursor_pointer()
            .rounded(theme::r_4())
            .px(theme::s_2())
            .hover(|el| el.bg(theme::wash_strong()).text_color(theme::text()))
            .child(name)
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if this.history_folder_open() {
                        cx.emit(ExplorerEvent::HistoryChosen);
                    }
                    this.dismiss_folders(cx);
                    cx.emit(ExplorerEvent::OpenInNewTab {
                        force: crate::plugins::tab_actions::force_middle(e.modifiers, cx),
                        path: middle.clone(),
                        activate: crate::plugins::tab_actions::middle(e.modifiers, cx),
                    });
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if i >= 10000
                    && let Some(c) = this.quick_look.folders.as_mut()
                    && let Some(l) = c.levels.get_mut(d)
                {
                    let y = window.mouse_position().y;
                    l.anchor.y = if d == 0 && c.above_tab {
                        y + row_h() * 0.5
                    } else {
                        y
                    };
                }
                this.jump_level(d, path.clone(), cx);
            }))
    }
    fn jump_level(&mut self, d: usize, path: PathBuf, cx: &mut Context<Self>) {
        let Some(c) = self.quick_look.folders.as_mut() else {
            return;
        };
        let Some(level) = c.levels.get_mut(d) else {
            return;
        };
        c.pointed = None;
        c.delay = None;
        c.close = None;
        c.jump_grace = Some(cx.background_executor().now() + std::time::Duration::from_millis(450));
        level.ancestors = false;
        level.sorting = false;
        let (at, right, same) = (level.anchor, level.right, level.dir == path);
        c.levels.truncate(d + usize::from(same));
        self.close_quick_look(cx);
        if !same {
            self.load_level(path, at, right, cx);
        }
        cx.notify();
    }
    fn trail_header(
        &self,
        d: usize,
        trail: &[(String, PathBuf)],
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut line = div().flex().items_center().min_w_0().overflow_hidden();
        let n = trail.len();
        let dragging = cx.has_active_drag();
        let shown = if dragging || width < theme::scaled_px(215.) { 1 } else { 2 };
        if n > shown {
            line = line.child(
                div()
                    .id(("trail", d))
                    .debug_selector(move || format!("cascade-trail-{d}"))
                    .flex_none()
                    .px(theme::s_4())
                    .cursor_pointer()
                    .hover(|el| el.bg(theme::wash_strong()))
                    .child("…")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(c) = this.quick_look.folders.as_mut() {
                            c.delay = None;
                            c.pointed = None;
                            c.levels.truncate(d + 1);
                            if let Some(l) = c.levels.get_mut(d) {
                                l.sorting = false;
                                l.ancestors = !l.ancestors;
                            }
                            this.close_quick_look(cx);
                            cx.notify();
                        }
                    })),
            );
        }
        for (i, (name, path)) in trail.iter().enumerate().skip(n.saturating_sub(shown)) {
            if i > n.saturating_sub(shown) {
                line = line.child("›");
            }
            line = line.child(
                self.trail_button(d, i, name.clone(), path.clone(), cx)
                    .min_w_0()
                    .truncate()
                    .when(i + 1 < n, |el| el.max_w(width * 0.32)),
            );
        }
        if dragging {
            // Reserve both transfer controls even before the header is hovered.
            line = line.child(div().flex_none().w(px(68.)));
        }
        if n > 1 {
            let path = trail[n - 2].1.clone();
            line = line.child(div().flex_1()).child(
                div()
                    .id(("cascade-up", d))
                    .debug_selector(move || format!("cascade-up-{d}"))
                    .flex_none()
                    .size(theme::s_24())
                    .flex()
                    .justify_center()
                    .items_center()
                    .cursor_pointer()
                    .tooltip(crate::workspace::tooltip(t!("nav.up").into_owned()))
                    .hover(|el| el.bg(theme::wash_strong()))
                    .child(
                        gpui::svg()
                            .path(crate::assets::Icon::ArrowUp.path())
                            .size(theme::icon_sm())
                            .text_color(theme::text()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.jump_level(d, path.clone(), cx);
                    })),
            );
        }
        line
    }
    fn trail_menu(
        &self,
        d: usize,
        trail: &[(String, PathBuf)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(("cascade-parents", d))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(trail.iter().enumerate().map(|(i, (name, path))| {
                self.trail_button(d, i + 10000, name.clone(), path.clone(), cx)
                    .w_full()
                    .min_h(row_h())
                    .pl(theme::s_4() * (i.min(5) + 1) as f32)
                    .when(i + 1 == trail.len(), |el| el.bg(theme::wash()))
            }))
            .into_any_element()
    }
    fn select_popup_row(&mut self, d: usize, i: usize, mods: gpui::Modifiers, cx: &mut Context<Self>) {
        let Some(c) = self.quick_look.folders.as_mut() else { return };
        let Some(level) = c.levels.get_mut(d) else { return };
        let Some(entries) = &level.entries else { return };
        level.selection.modify(entries, i, mods, |name| child_path(&level.dir, name));
        c.delay = None;
        c.levels.truncate(d+1);
        cx.notify();
    }

    fn folder_rows(
        &self,
        d: usize,
        range: Range<usize>,
        pictures: &mut impl Iterator<Item = Option<crate::media::ItemPicture>>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(c) = &self.quick_look.folders else {
            return vec![];
        };
        let Some(level) = c.levels.get(d) else {
            return vec![];
        };
        let Some(entries) = &level.entries else {
            return vec![];
        };
        let numbers = level.options.numbers(entries, cx);
        range
            .filter_map(|i| {
                let entry = entries.get(i)?;
                let folder = entry.is_dir_like();
                let path = child_path(&level.dir, &entry.name);
                let selected = self
                    .quick_look
                    .hover
                    .pages
                    .as_ref()
                    .is_some_and(|p| p.current_path() == path)
                    || c.levels.get(d + 1).is_some_and(|l| {
                        l.dir == path
                            || super::super::hover_archive(&path)
                                .is_some_and(|a| a.to_path() == l.dir)
                    });
                let name = level.options.name(entry);
                let marked = level.selection.indices.contains(&i);
                let selectable = !arke_core::site::off_disk(&path) && self.picker.is_none();
                let middle = path.clone();
                let menu = path.clone();
                let icon = if folder {
                    FileKind::Folder
                } else {
                    known_kind(&path, entry)
                };
                Some(
                    div()
                        .id(("cascade-item", i))
                        .when(selectable, |el| {
                            let item = DraggedFiles::from_popup(cx.weak_entity(), path.clone(), icon, c.origin(cx));
                            let item = if marked && level.selection.items.len() > 1 {
                                item.popup_selection(&level.selection.items)
                            } else { item };
                            el.on_drag(item, |dragged, grab, _, cx| {
                                let preview = DragPreview::start(dragged, grab, cx);
                                if let Some(owner) = dragged.source.upgrade() {
                                    owner.update(cx, |e, cx| e.start_menu_drag(cx));
                                }
                                cx.new(|_| preview)
                            })
                            .when(folder && !entry.is_cloud_placeholder(), |el| {
                                el.drop_target(Self::menu_target(&path, d, false, c.origin(cx), cx))
                            })
                        })
                        .debug_selector(move || format!("cascade-{d}-{i}"))
                        .flex()
                        .items_center()
                        .h(level.pitch())
                        .when(level.style == 0, |el| el.w_full())
                        .when(level.style != 0, |el| {
                            el.flex_col()
                                .justify_center()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                        })
                        .px(if level.style == 0 {
                            theme::s_8()
                        } else {
                            theme::s_2()
                        })
                        .gap(if level.style == 0 {
                            theme::s_8()
                        } else {
                            theme::s_2()
                        })
                        .rounded(theme::r_4())
                        .cursor_pointer()
                        .when(selected, |el| el.bg(theme::wash()))
                        .when(marked, |el| el.relative().bg(theme::wash_strong()).child(
                            div().absolute().top_0().left_0().text_size(theme::fs_12()).child("✓")
                        ))
                        .hover(|el| el.bg(theme::wash_strong()))
                        .child(match pictures.next().flatten() {
                            Some(image) => crate::explorer::view::cells::entry_visual(
                                entry, Some(image), level.icon(), level.icon(), self.measured.ui_scale,
                            ),
                            None => kind_icon(icon, level.icon()),
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(match numbers.as_ref().and_then(|map| map.get(&i)) {
                                    Some(n) => gpui::SharedString::from(format!("{name}  ({n})")),
                                    None => name,
                                }),
                        )
                        .when(
                            level.style == 0
                                && (folder || super::super::hover_archive(&path).is_some()),
                            |el| {
                                el.child(
                                    gpui::svg()
                                        .path(crate::assets::Icon::ChevronRight.path())
                                        .size(theme::icon_sm())
                                        .text_color(theme::text_muted()),
                                )
                            },
                        )
                        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
                            if e.pressed_button.is_none() {
                                this.point_child(d, i, window, cx);
                            }
                        }))
                        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                        .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                            // Scrolling changes the hit row without a MouseMove.
                            // point_child deduplicates the normal move + enter pair.
                            if *over {
                                this.point_child(d, i, window, cx);
                            } else if let Some(c) = this.quick_look.folders.as_mut()
                                && c.pointed == Some((d, i))
                            {
                                c.pointed = None;
                                c.delay = None;
                                if this.quick_look.hover.history.is_some()
                                    && !this.paired_chain()
                                {
                                    this.leave_history_row(cx);
                                }
                            }
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.cancel_hover_timer();
                                if this.quick_look.hover.history.is_some() {
                                    this.close_quick_look(cx);
                                }
                                let Some(chain) = this.quick_look.folders.as_mut() else { return };
                                let Some(level) = chain.levels.get_mut(d) else { return };
                                let targets = if level.selection.indices.contains(&i) {
                                    level.selection.items.as_ref().clone()
                                } else {
                                    level.selection = Default::default();
                                    vec![(menu.clone(), folder)]
                                };
                                chain.begin_order_change(cx);
                                chain.context_hold = Some(context_pointer(e.position));
                                cx.emit(ExplorerEvent::PreviewItemMenu { targets, position: e.position });
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if folder {
                                    let activate =
                                        crate::plugins::tab_actions::middle(e.modifiers, cx);
                                    if this.history_folder_open() {
                                        cx.emit(ExplorerEvent::HistoryChosen);
                                    }
                                    this.dismiss_folders(cx);
                                    cx.emit(ExplorerEvent::OpenInNewTab {
                                        force: crate::plugins::tab_actions::force_middle(
                                            e.modifiers,
                                            cx,
                                        ),
                                        path: middle.clone(),
                                        activate,
                                    });
                                }
                            }),
                        )
                        .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                            cx.stop_propagation();
                            let mods = e.modifiers();
                            if selectable && (mods.control || mods.shift) {
                                this.select_popup_row(d, i, mods, cx);
                                return;
                            }
                            if this.history_folder_open() {
                                cx.emit(ExplorerEvent::HistoryChosen);
                            }
                            this.dismiss_folders(cx);
                            if folder {
                                this.navigate(path.clone(), NavKind::New, cx);
                            } else {
                                this.open_file_elsewhere(path.clone(), cx);
                            }
                        }))
                        .into_any_element(),
                )
            })
            .collect()
    }
    pub(in crate::explorer) fn folder_popups(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let chain = self.quick_look.folders.as_ref()?;
        if self.preview.read(cx).large_video() {
            return None;
        }
        // Reserve the same header even when a child or a file becomes the rating
        // target. Moving the rows under a stationary pointer cancels its hover.
        let rating = self.folder_rating_visible();
        let title_height = row_h()
            + if rating {
                theme::scaled_px(16.)
            } else {
                px(0.)
            };
        let transfer = chain.transfer_height(cx);
        let frames = chain.frames(window.viewport_size(), rating, transfer).collect::<Vec<_>>();
        if chain.root == DRAG_ROOT && cx.has_active_drag() {
            let areas = frames.iter().map(|f| {
                gpui::Bounds::new(f.at, gpui::size(f.width, f.height))
            }).collect();
            crate::spring::menu_frames(cx.weak_entity(), window, areas, cx);
        }
        let resume = chain.context_hold.filter(|_| self.context_menu.open.is_none()
            && !self.confirm_dialog.is_open()).map(|start| {
            let owner = cx.weak_entity();
            let areas: Vec<_> = frames.iter().map(|f| {
                gpui::Bounds::new(f.at, gpui::size(f.width, f.height))
            }).collect();
            gpui::canvas(|_, _, _| (), move |_, _, window, _| {
                let owner_down = owner.clone();
                let hit = move |p| areas.iter().any(|b| b.contains(&p));
                let hit_down = hit.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture || context_pointer(e.position) == start { return; }
                    let _ = owner.update(cx, |this, cx| {
                        if !this.holding_folder_menu() || this.context_menu.open.is_some() { return; }
                        if let Some(c) = this.quick_look.folders.as_mut() {
                            c.context_hold = None;
                            c.jump_grace = Some(cx.background_executor().now() + std::time::Duration::from_millis(260));
                        }
                        if !hit(e.position) { this.close_folders_later(cx); }
                        cx.notify();
                    });
                });
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture { return; }
                    let _ = owner_down.update(cx, |this, cx| {
                        if !this.holding_folder_menu() || this.context_menu.open.is_some() { return; }
                        if !hit_down(e.position) { this.dismiss_folders(cx); }
                        else if let Some(c) = this.quick_look.folders.as_mut() { c.context_hold = None; }
                    });
                });
            }).absolute().size_0()
        });
        let panels = chain
            .levels
            .iter()
            .zip(frames)
            .enumerate()
            .map(|(d, (l, frame))| {
                let MenuFrame {
                    at,
                    height: h,
                    width,
                    ..
                } = frame;
                let extra = if d == 0 { transfer } else { px(0.) };
                let len = l.entries.as_ref().map_or(0, |v| v.len());
                let trail = arke_core::path::breadcrumbs(&l.dir);
                let body = if l.sorting {
                    self.order_picker(d, l, cx)
                } else if l.ancestors {
                    self.trail_menu(d, &trail, cx)
                } else if len == 0 {
                    let text = if l.failed {
                        t!("hover.failed")
                    } else if l.entries.is_none() {
                        t!("hover.reading")
                    } else {
                        t!("hover.empty")
                    };
                    div()
                        .id(("cascade-empty", d))
                        .debug_selector(move || format!("cascade-empty-{d}"))
                        .flex_1()
                        .when(l.entries.is_some() && !arke_core::site::off_disk(&l.dir) && self.picker.is_none(), |el| {
                            el.drop_target(Self::menu_target(&l.dir, d, true, chain.origin(cx), cx))
                        })
                        .px(theme::s_8())
                        .text_color(theme::text_muted())
                        .child(text.into_owned())
                        .into_any_element()
                } else {
                    let cols = l.columns(width);
                    let rows = len.div_ceil(cols);
                    let pitch = l.pitch();
                    let base = l.scroll.0.borrow().base_handle.clone();
                    let jumps =
                        menu_markers(&l.points, cols, rows, h - title_height - extra - theme::s_8());
                    let viewport = h - title_height - extra - theme::s_8();
                    let scroll = base.clone();
                    let list = uniform_list(
                        ("cascade-list", d),
                        rows,
                        cx.processor(move |this, r: Range<usize>, _, cx| {
                            // GPUI also asks for row zero to measure layout. Never
                            // let that off-screen probe reset a pending scroll timer.
                            let measuring = r == (0..1) && rows > 1
                                && (viewport > pitch || -scroll.offset().y >= pitch);
                            let mut images = if measuring {
                                Vec::new()
                            } else {
                                this.popup_pictures(d, r.start * cols..(r.end * cols).min(len), cx)
                            }.into_iter();
                            if cols == 1 {
                                return this.folder_rows(d, r, &mut images, cx);
                            }
                            r.map(|row| {
                                let start = row * cols;
                                let end = (start + cols).min(len);
                                div()
                                    .flex()
                                    .w_full()
                                    .h(pitch)
                                    .children(this.folder_rows(d, start..end, &mut images, cx))
                                    .children((end..start + cols).map(|_| div().flex_1()))
                                    .into_any_element()
                            })
                            .collect()
                        }),
                    )
                    .track_scroll(&l.scroll)
                    .flex_1()
                    .min_h_0();
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .when(
                            pitch * rows as f32 > h - title_height - extra - theme::s_8(),
                            |el| el.pr(theme::s_12()),
                        )
                        .child(list)
                        .children(crate::explorer::dnd::edge_scroller(base.clone(), crate::explorer::dnd::ScrollAxis::Vertical,cx))
                        .child(crate::scrollbar::marked_bar(
                            base,
                            l.bar.clone(),
                            jumps,
                            SettingsStore::global(cx).read(cx).settings.scroll_ends,
                        ))
                        .into_any_element()
                };
                let label = self.trail_header(d, &trail, width, cx);
                let label = if rating
                    && !in_archive(&l.dir)
                    && let path = l.dir.as_path()
                    && let Some(stars) = crate::labs::rating::for_preview(path, true)
                    && stars.options.preview
                {
                    div()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .child(label.w_full())
                        .child(stars.render_at(path, true, None, 76., d))
                } else {
                    label
                };
                let panel = div()
                    .id(("cascade", d))
                    .when(chain.root != DRAG_ROOT, |el| {
                        let gutter = l.gutter.clone();
                        let left = !frame.right;
                        el.child(gpui::canvas(|bounds, _, _| bounds, move |_, bounds, window, _| {
                            let near = move |p: Point<Pixels>| {
                                p.y >= bounds.top() && p.y < bounds.bottom()
                                    && ((p.x >= bounds.right() && p.x < bounds.right() + px(12.))
                                    || (left && p.x < bounds.left() && p.x >= bounds.left() - px(12.)))
                            };
                            gutter.set(near(window.mouse_position()));
                            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, _| {
                                if phase == gpui::DispatchPhase::Capture {
                                    gutter.set(near(e.position));
                                }
                            });
                        }).absolute().inset_0().size_full())
                    })
                    .debug_selector(move || format!("cascade-menu-{d}"))
                    .when(
                        d + 1 == chain.levels.len() && self.quick_look.hover.visible.is_none(),
                        |el| {
                            let aim = self.quick_look.hover.aim.clone();
                            el.child(
                                gpui::canvas(
                                    |bounds, _, _| bounds,
                                    move |_, bounds, window, _| {
                                        let start = window.mouse_position();
                                        window.on_mouse_event(
                                            move |e: &MouseMoveEvent, phase, _, cx| {
                                                if phase == gpui::DispatchPhase::Capture {
                                                    aim.track(
                                                        start,
                                                        e.position,
                                                        bounds,
                                                        cx.background_executor().now(),
                                                    );
                                                }
                                            },
                                        );
                                    },
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            )
                        },
                    )
                    .occlude()
                    .flex()
                    .flex_col()
                    .w(width)
                    .h(h)
                    .p(theme::s_4())
                    .rounded(theme::r_8())
                    .bg(theme::overlay())
                    .shadow(theme::elev_3())
                    .ui_font()
                    .text_size(theme::fs_14())
                    .text_color(theme::text())
                    .on_mouse_move(
                        cx.listener(move |this, _: &MouseMoveEvent, _, _| this.enter_level(d)),
                    )
                    .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.enter_level(d);
                        } else if let Some(c) = this.quick_look.folders.as_mut()
                            && c.inside == Some(d)
                        {
                            c.inside = None;
                            this.close_folders_later(cx);
                        }
                    }))
                    .children(if extra > px(0.) { chain.transfer_header(cx) } else { None })
                    .child(
                        div()
                            .id("cascade-title")
                            .debug_selector(move || format!("cascade-title-{d}"))
                            .when(!arke_core::site::off_disk(&l.dir) && self.picker.is_none(), |el| {
                                el.drop_target(Self::menu_target(&l.dir, d, true, chain.origin(cx), cx).menu_header())
                            })
                            .flex_none()
                            .h(title_height)
                            .px(theme::s_8())
                            .flex()
                            .items_center()
                            .text_color(theme::text_muted())
                            .cursor_pointer()
                            .child(label.flex_1().min_w_0())
                            .child(
                                div()
                                    .id(("cascade-order", d))
                                    .debug_selector(move || format!("cascade-order-{d}"))
                                    .flex_none()
                                    .size(row_h())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(crate::workspace::tooltip(
                                        l.sort_tip.clone(),
                                    ))
                                    .hover(|el| el.bg(theme::text_muted().opacity(0.12)))
                                    .child(
                                        gpui::svg()
                                            .path(crate::assets::Icon::Sort.path())
                                            .size(theme::icon())
                                            .text_color(theme::text()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(c) = this.quick_look.folders.as_mut() {
                                            if c.levels
                                                .iter()
                                                .any(|l| l.entries.is_none() && !l.failed)
                                            {
                                                return;
                                            }
                                            c.begin_order_change(cx);
                                            c.levels.truncate(d + 1);
                                            if let Some(level) = c.levels.get_mut(d) {
                                                level.sorting = !level.sorting;
                                                level.order_scroll.set_offset(point(px(0.), px(0.)));
                                            }
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .child(body);
                deferred(anchored().position(at).child(panel)).with_priority(1)
            });
        Some(div().absolute().children(resume).children(panels).into_any_element())
    }
}

use super::super::folder_order::Listing as MenuSort;
impl MenuSort {
    fn for_hover(mut spec: arke_core::SortSpec, s: &crate::settings::Settings) -> Self {
        use arke_core::SortColumn::*;
        spec.sections = None;
        spec.group = None;
        if let Some(column) =
            [Name, Modified, Type, Size].get(usize::from(s.hover_order).wrapping_sub(1))
        {
            spec = arke_core::SortSpec::by(*column, !s.hover_reverse, spec.mixed)
                .with_always_first(spec.always_first);
        }
        Self::new(spec, s.hover_placement)
    }
}
impl Explorer {
    fn menu_sort(&self, dir: &std::path::Path, cx: &mut Context<Self>) -> MenuSort {
        let spec = self.cascade_sort(dir, cx);
        MenuSort::for_hover(spec, &SettingsStore::global(cx).read(cx).settings)
    }
    fn order_picker(&self, d: usize, level: &Level, cx: &mut Context<Self>) -> AnyElement {
        let store = SettingsStore::global(cx);
        let s = &store.read(cx).settings;
        let picked = [s.hover_order, u8::from(s.hover_reverse), s.hover_placement];
        let groups = [
            vec![
                t!("hover.follow"),
                t!("col.name"),
                t!("col.modified"),
                t!("col.type"),
                t!("col.size"),
            ],
            vec![t!("settings.ascending"), t!("settings.descending")],
            vec![
                t!("hover.follow_placement"),
                t!("settings.folders_always_first"),
                t!("hover.last"),
                t!("settings.folders_mixed"),
            ],
        ];
        let mut list = div()
            .id(("cascade-order-list", d))
            .size_full()
            .pr(theme::s_12())
            .track_scroll(&level.order_scroll)
            .overflow_y_scroll();
        for (group, options) in groups.into_iter().enumerate() {
            if group == 1 && picked[0] == 0 {
                continue;
            }
            if group == 2 {
                list = list.child(
                    div()
                        .h(row_h())
                        .px(theme::s_8())
                        .text_color(theme::text_muted())
                        .child(t!("hover.placement").into_owned()),
                );
            }
            for (i, label) in options.into_iter().enumerate() {
                let selected = picked[group] == i as u8;
                list = list.child(
                    div()
                        .id(("cascade-pick", group * 10 + i))
                        .debug_selector(move || format!("cascade-pick-{d}-{group}-{i}"))
                        .cursor_pointer()
                        .h(row_h())
                        .px(theme::s_8())
                        .flex()
                        .items_center()
                        .hover(|el| el.bg(theme::text_muted().opacity(0.12)))
                        .child(div().w(theme::scaled_px(18.)).child(if selected {
                            "✓"
                        } else {
                            ""
                        }))
                        .child(div().truncate().child(label.into_owned()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            SettingsStore::global(cx).update(cx, |store, cx| {
                                store.update(
                                    |s| match group {
                                        0 => s.hover_order = i as u8,
                                        1 => s.hover_reverse = i != 0,
                                        _ => s.hover_placement = i as u8,
                                    },
                                    cx,
                                )
                            });
                            this.resort_levels(cx);
                        })),
                );
            }
        }
        crate::scrollbar::nested(list, &level.order_scroll, level.order_drag.clone())
            .flex_1().min_h_0().into_any_element()
    }
    fn resort_levels(&mut self, cx: &mut Context<Self>) {
        let Some(mut c) = self.quick_look.folders.take() else {
            return;
        };
        c.begin_order_change(cx);
        for (depth, l) in c.levels.iter_mut().enumerate() {
            l.sorting = false;
            let sort = self.menu_sort(&l.dir, cx);
            l.sort_tip = sort.tip();
            let mode = SettingsStore::global(cx).read(cx).settings.jumps_for(Some(&l.dir));
            let days = crate::explorer::groups::day_buckets(self.services.shell.as_ref());
            if let Some(entries) = l.entries.take() {
                l.sorting_len = entries.len();
                let job = cx.background_executor().spawn(async move {
                    let mut entries = std::sync::Arc::unwrap_or_clone(entries);
                    sort.apply(&mut entries);
                    let points = crate::explorer::jumps::sections(&entries, sort.0, mode, days);
                    (entries, points)
                });
                l.read = Some(cx.spawn(async move |this, cx| {
                    let (items, points) = job.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(level) = this
                            .quick_look
                            .folders
                            .as_mut()
                            .and_then(|c| c.levels.get_mut(depth))
                        {
                            level.selection = Default::default();
                            level.sorting_len = 0;
                            level.entries = Some(std::sync::Arc::new(items));
                            level.points = points;
                            level.order = sort.0;
                            level.options.markers = mode;
                            level.scroll = Default::default();
                            level.read = None;
                            this.sync_popup_options(cx);
                            cx.notify();
                        }
                    });
                }));
            }
        }
        self.quick_look.folders = Some(c);
        cx.notify();
    }
}
#[cfg(test)]
#[test]
fn menu_order_is_natural_and_independent_of_parent() {
    use arke_core::{EntryKind, SortColumn, SortSpec};
    let mut s = crate::settings::Settings::default();
    let spec = SortSpec::by(SortColumn::Name, false, false);
    let mut entries = [
        Entry::new("10.jpg", EntryKind::File, 2, None, 0),
        Entry::new("2.jpg", EntryKind::File, 3, None, 0),
        Entry::new("z", EntryKind::Dir, 0, None, 0),
    ];
    assert_eq!(MenuSort::for_hover(spec, &s).0, spec);
    s.hover_order = 1;
    s.hover_placement = 1;
    MenuSort::for_hover(spec, &s).apply(&mut entries);
    assert_eq!(entries[0].name.as_ref(), "z");
    assert_eq!(entries[1].name.as_ref(), "2.jpg");
    s.hover_placement = 2;
    s.hover_reverse = true;
    MenuSort::for_hover(spec, &s).apply(&mut entries);
    assert_eq!(entries[0].name.as_ref(), "10.jpg");
    assert_eq!(entries[2].name.as_ref(), "z");
    s.hover_order = 0;
    s.hover_placement = 0;
    assert_eq!(MenuSort::for_hover(spec, &s).0, spec);
}
