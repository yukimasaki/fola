// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::explorer::preview::fast_picture;
use crate::media::archives::zip_cover::{ZipCover, rank};
use std::path::Path;
use std::sync::Arc;

pub(in crate::explorer::preview) struct Pages {
    dir: PathBuf,
    video: bool,
    items: Arc<Vec<Entry>>,
    order: Vec<usize>,
    pos: usize,
    pub(in crate::explorer::preview) thumb: Option<crate::media::MediaKey>,
    shown: usize,
    // A new direct hover creates new Pages and drops the previous browsing frame.
    pub(in crate::explorer::preview) frame: Option<gpui::Bounds<gpui::Pixels>>,
    warm: Option<Task<()>>,
    cancel: Arc<()>,
    token: Arc<()>,
}
fn gallery_item(dir: &Path, e: &Entry, video: bool) -> bool {
    !e.is_dir_like()
        && !e.is_cloud_placeholder()
        && (!in_archive(dir) || e.size <= 64 << 20)
        && known_kind(Path::new(&*e.name), e) == (if video { FileKind::Video } else { FileKind::Image })
}
impl Pages {
    fn new(dir: PathBuf, items: Arc<Vec<Entry>>, name: &str) -> Option<Self> {
        Self::for_kind(dir, items, name, false)
    }
    fn for_kind(dir: PathBuf, items: Arc<Vec<Entry>>, name: &str, video: bool) -> Option<Self> {
        let mut order: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, e)| gallery_item(&dir, e, video))
            .map(|(i, _)| i)
            .collect();
        if in_archive(&dir) {
            order.sort_by(|a, b| arke_core::sort::natural_cmp(&items[*a].name, &items[*b].name));
        }
        let pos = order.iter().position(|i| &*items[*i].name == name)?;
        Some(Self {
            thumb: None,
            video,
            dir,
            items,
            order,
            pos,
            shown: pos,
            frame: None,
            warm: None,
            cancel: Arc::new(()),
            token: Arc::new(()),
        })
    }
    fn item(&self, i: usize) -> (PathBuf, Entry) {
        let e = &self.items[self.order[i]];
        (child_path(&self.dir, &e.name), e.clone())
    }
    pub(in crate::explorer::preview) fn archived(&self) -> bool {
        !self.video && arke_core::archive_path::in_archive(&self.dir)
    }

    pub(super) fn current_path(&self) -> PathBuf {
        child_path(&self.dir, &self.items[self.order[self.shown]].name)
    }
    pub(in crate::explorer::preview) fn current(&self) -> (PathBuf, Entry) {
        self.item(self.shown)
    }
    pub(in crate::explorer::preview) fn count(&self) -> (usize, usize) {
        (if self.video { self.shown } else { self.pos }, self.order.len())
    }
    pub(in crate::explorer::preview) fn remove_current(&mut self) -> Option<(PathBuf,Entry)> {
        self.order.remove(self.shown);
        self.warm = None;
        self.thumb = None;
        self.shown = self.shown.min(self.order.len().checked_sub(1)?);
        self.pos = self.shown;
        Some(self.current())
    }
    fn preload(&mut self, fs: Arc<dyn arke_core::Fs>, cx: &mut Context<Explorer>) {
        if self.video { return; } // Never open adjacent videos for prefetch.
        self.warm = None;
        let neighbours = [self.shown.checked_sub(1), Some(self.shown + 1)]
            .into_iter()
            .flatten()
            .filter(|&i| i < self.order.len())
            .map(|i| self.item(i))
            .collect::<Vec<_>>();

        self.cancel = Arc::new(());
        let cancel = Arc::downgrade(&self.cancel);
        let token = Arc::downgrade(&self.token);
        self.warm = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(240))
                .await;
            crate::explorer::preview::spawn_thread("hover-neighbours", move || {
                fast_picture::warm(fs.as_ref(), neighbours, token, cancel);
            });
        }));
    }
}
impl Drop for Pages {
    fn drop(&mut self) {
        fast_picture::forget(&self.token);
    }
}

fn zip(dir: &Path) -> bool {
    ArchivePath::from_path(dir).is_some_and(|a| {
        a.file()
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("cbz"))
    })
}
fn pick(dir: &Path, items: &[Entry], mode: ZipCover) -> Option<String> {
    items
        .iter()
        .filter(|e| {
            !e.is_dir_like() && e.size > 0 && e.size <= 16 << 20 && !e.is_cloud_placeholder()
        })
        .filter_map(|e| Some((rank(&e.name, mode)?, e.name.to_string())))
        .min_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| arke_core::sort::natural_cmp(&a.1, &b.1))
        })
        .map(|v| v.1)
        .filter(|_| zip(dir))
}
impl Cascade {
    // Reserve space only once a cover is available. The excluded span contains
    // both the menu and its trigger (the pointer gap or the parent menu).
    fn cover_position(
        &mut self, depth: usize, size: gpui::Size<Pixels>, cx: &App,
    ) -> Option<(Point<Pixels>, bool)> {
        let transfer = self.transfer_height(cx);
        let (parent, mut menu) = {
            let mut frames = self.frames(size, false, transfer).skip(depth.saturating_sub(1));
            let parent = if depth == 0 { None } else { Some(frames.next()?) };
            (parent, frames.next()?)
        };
        let trigger = parent.map(|p| (p.at.x, p.at.x + p.width))
            .or_else(|| self.cover_edge.map(|x| (x, x)));
        let margins = |m: MenuFrame| {
            let left = m.at.x;
            let end = left + m.width;
            let (a, b) = trigger.unwrap_or((left, end));
            (left.min(a), size.width - end.max(b))
        };
        let min_cover = theme::scaled_px(204.);
        let (mut left, mut right) = margins(menu);
        if left.max(right) < min_cover {
            // Trim the far edge, leaving the edge facing the pointer fixed.
            // This is local to this cascade and never changes the preference.
            let outer = if menu.right { right } else { left };
            let limit = (menu.width + outer - min_cover).max(theme::scaled_px(160.));
            if limit < menu.width {
                self.levels[depth].width = limit;
                menu = self.frames(size, false, transfer).nth(depth)?;
                (left, right) = margins(menu);
            }
        }
        // Prefer the side opposite a file row, or continue a nested cascade
        // outward. On small windows 204 px is a target, not a visibility gate.
        let prefer_right = if depth == 0 { !menu.right } else { menu.right };
        let to_right = if left.max(right) < min_cover {
            right > left
        } else if prefer_right {
            right >= min_cover
        } else {
            left < min_cover
        };
        let x = if to_right { size.width - right } else { left };
        Some((point(x, self.levels[depth].anchor.y), to_right))
    }
}

impl Explorer {
    // A child menu can reverse direction after its entries arrive. Use the
    // same frames as painting, including ancestors and auto-fitted widths.
    pub(in crate::explorer::preview) fn place_archive_card(
        &self, props: &mut crate::explorer::preview::PreviewProps, cx: &App,
    ) {
        let Some(chain) = self.quick_look.folders.as_ref() else { return };
        let Some(at) = props.hover_at else { return };
        if !props.look_open || props.hover_pinned || props.enlarged || props.floating.is_some()
            || props.hover_origin.is_some() || !self.quick_look.hover.history.as_ref()
                .is_some_and(|(path, _)| zip(path))
        {
            return;
        }
        let size = props.screen.0;
        let mut frames = chain.frames(size, self.folder_rating_visible(), chain.transfer_height(cx));
        let Some(first) = frames.next() else { return };
        let mut left = first.at.x;
        let mut end = left + first.width;
        let mut top = first.at.y;
        let mut bottom = top + first.height;
        for m in frames {
            left = left.min(m.at.x);
            end = end.max(m.at.x + m.width);
            top = top.min(m.at.y);
            bottom = bottom.max(m.at.y + m.height);
        }
        if let Some(x) = chain.cover_edge {
            left = left.min(x);
            end = end.max(x);
        }
        let right = size.width - end;
        let prefer = props.history_anchor.unwrap_or(true);
        let target = theme::scaled_px(204.);
        let below = size.height - bottom;
        props.hover_tile = None;
        props.restored_at = None;
        if left.max(right) < target && top.max(below) >= theme::scaled_px(220.)
            && props.archive_gallery
        {
            let width = props.hover_media_width.min(size.width).min(theme::scaled_px(420.));
            let height = top.max(below).min(size.height * 0.8);
            let x = (first.at.x + (first.width - width) * 0.5).clamp(px(0.), size.width - width);
            let y = if top >= below { top - height } else { bottom };
            props.gallery_frame = Some(gpui::Bounds::new(point(x, y), gpui::size(width, height)));
            return;
        }
        // When the menus occupy the entire viewport keep them usable. The
        // current page returns automatically as soon as the cascade retracts.
        if left.max(right) < theme::scaled_px(120.) {
            props.archive_obstructed = true;
            return;
        }
        let to_right = if (if prefer { right } else { left }) >= target {
            prefer
        } else {
            right > left
        };
        props.history_anchor = Some(to_right);
        props.hover_at = Some(point(if to_right { end - px(8.) } else { left + px(8.) }, at.y));
        if let Some(frame) = props.gallery_frame.as_mut() {
            frame.size.width = frame.size.width.min(if to_right { right } else { left });
            frame.origin.x = if to_right { end } else { left - frame.size.width };
        }
    }

    // The ZIP trigger belongs to the parent level. Both that row and the
    // member rows share the cascade's exit timer, including across occlusion.
    pub(in crate::explorer::preview) fn paired_chain(&self) -> bool {
        self.quick_look.folders.as_ref().is_some_and(|c| c.levels.iter().any(|l| l.pair.is_some()))
    }

    pub(super) fn paired_anchor(&self, depth: usize) -> Option<(Point<Pixels>, bool)> {
        let c = self.quick_look.folders.as_ref()?;
        c.levels.iter().take(depth + 1).find_map(|l| l.pair)
    }
    pub(super) fn offer_cover(&mut self, d: usize, cx: &mut Context<Self>) {
        let settings = &SettingsStore::global(cx).read(cx).settings;
        if settings.hover_disabled_types & 33 != 0 || !settings.hover_archive_pair || self.quick_look.open || self.hover_pinned() {
            return;
        }
        let Some(c) = self.quick_look.folders.as_mut() else {
            return;
        };
        if c.levels.len() != d + 1 {
            return;
        }
        let Some(level) = c.levels.get(d) else { return };
        if !zip(&level.dir) || !ArchivePath::from_path(&level.dir).is_some_and(|a| a.is_root()) {
            return;
        }
        let Some(items) = level.entries.clone() else {
            return;
        };
        let dir = level.dir.clone();
        let mode = settings.zip_cover;
        let vis = self.display.visibility.for_preview(&dir);
        let fs = self.services.fs.clone();
        let (tx, rx) = flume::bounded(1);
        crate::explorer::preview::spawn_thread("hover-cover", move || {
            if let Some(name) = pick(&dir, &items, mode) {
                if let Some(pages) = Pages::new(dir, items, &name) {
                    let _ = tx.send(pages);
                }
                return;
            }
            // One bounded level for collections arranged by volume.
            let mut dirs: Vec<_> = items
                .iter()
                .filter(|e| e.is_dir_like() && !e.is_cloud_placeholder())
                .collect();
            dirs.sort_by(|a, b| arke_core::sort::natural_cmp(&a.name, &b.name));
            for e in dirs.into_iter().take(3) {
                if tx.is_disconnected() {
                    return;
                }
                let child = child_path(&dir, &e.name);
                let Ok(iter) = fs.read_dir(&child) else {
                    continue;
                };
                let children = Arc::new(
                    iter.flatten()
                        .take(4096)
                        .filter(|e| !vis.conceals(e))
                        .collect::<Vec<_>>(),
                );
                if let Some(name) = pick(&child, &children, mode) {
                    if let Some(pages) = Pages::new(child, children, &name) {
                        let _ = tx.send(pages);
                    }
                    return;
                }
            }
        });
        c.levels[d].cover = Some(cx.spawn(async move |this, cx| {
            let Ok(mut pages) = rx.recv_async().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.quick_look.open || this.hover_wait(cx).is_none() {
                    return;
                }
                let thumb = this.quick_look.folders.as_ref().and_then(|chain| {
                    if chain.root >= usize::MAX - 32 || d != 0 {
                        return None;
                    }
                    let (path, entry) = this.hover_item(chain.root)?;
                    crate::media::MediaKey::at(path, &entry, Some(256))
                        .filter(|k| k.kind.is_picture())
                });
                let Some(c) = this.quick_look.folders.as_mut() else {
                    return;
                };
                if c.levels.len() != d + 1 || c.levels[d].ancestors || c.levels[d].sorting {
                    return;
                }
                let Some((at, right)) = c.cover_position(d, this.measured.screen.0, cx) else {
                    return;
                };
                pages.thumb = thumb;
                let (path, e) = pages.current();
                c.levels[d].pair = Some((at, right));
                let h = &mut this.quick_look.hover;
                h.close = None;
                // Match the member hover offset: no jump when switching pages.
                let flush = point(at.x + if right { px(-8.) } else { px(8.) }, at.y);
                h.visible = Some((usize::MAX, path.clone(), flush));
                h.history = Some((path, e));
                h.right = right;
                h.over_row = true;
                h.pages = Some(pages);
                this.toggle_quick_look(cx);
            });
        }));
    }
    pub(in crate::explorer::preview) fn prepare_gallery(&mut self, cx: &mut Context<Self>) {
        if self.quick_look.hover.pages.is_none() {
            let Some((ix, path, _)) = self.quick_look.hover.visible.clone() else {
                return;
            };
            let Some((_, e)) = self.hover_item(ix) else {
                return;
            };
            let video = match known_kind(&path, &e) {
                FileKind::Image => false,
                FileKind::Video => true,
                _ => return,
            };
            let source = if let Some(c) = self.quick_look.folders.as_ref() {
                c.levels
                    .iter()
                    .rev()
                    .find(|l| child_path(&l.dir, &e.name) == path)
                    .and_then(|l| Some((l.dir.clone(), l.entries.clone()?)))
            } else if ix < usize::MAX - 1 && !self.search.mode {
                self.model
                    .as_ref()
                    .and_then(|m| Some((m.path.clone(), self.view()?)))
            } else {
                None
            };
            let Some((dir, items)) = source else { return };
            if items.len() > 512 {
                let job = cx
                    .background_executor()
                    .spawn(async move { Pages::for_kind(dir, items, &e.name, video) });
                self.quick_look.hover.turning = Some(cx.spawn(async move |this, cx| {
                    let Some(mut pages) = job.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        if this
                            .quick_look
                            .hover
                            .visible
                            .as_ref()
                            .is_some_and(|v| v.1 == path)
                        {
                            pages.preload(this.services.fs.clone(), cx);
                            this.quick_look.hover.pages = Some(pages);
                            cx.notify();
                        }
                    });
                }));
                return;
            }
            self.quick_look.hover.pages = Pages::for_kind(dir, items, &e.name, video);
        }
        if let Some(p) = self.quick_look.hover.pages.as_mut() {
            p.preload(self.services.fs.clone(), cx);
        }
    }
    pub(in crate::explorer) fn turn_hover_image(
        &mut self,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // Left/right keyboard commands still seek in a video.
        if self.quick_look.hover.pages.as_ref().is_some_and(|p| p.video) { return false; }
        self.turn_hover_media(forward != self.gallery_rtl(cx), cx)
    }

    pub(in crate::explorer::preview) fn gallery_rtl(&self, cx: &gpui::App) -> bool {
        let Some(p) = self.quick_look.hover.pages.as_ref() else { return false; };
        if p.video { return false; }
        let archive = p.archived();
        crate::settings::SettingsStore::try_global(cx).map_or(archive, |store| {
            let s = &store.read(cx).settings;
            if archive { s.archive_rtl } else { s.image_rtl }
        })
    }

    pub(in crate::explorer::preview) fn turn_hover_media(
        &mut self,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let h = &mut self.quick_look.hover;
        let Some(p) = h.pages.as_mut() else {
            return false;
        };
        let next = if forward {
            p.pos + 1
        } else {
            p.pos.saturating_sub(1)
        };
        self.seek_hover_page(next, cx)
    }

    pub(in crate::explorer::preview) fn seek_hover_page(&mut self, next: usize, cx: &mut Context<Self>) -> bool {
        let h = &mut self.quick_look.hover;
        let Some(p) = h.pages.as_mut() else { return false; };
        if next >= p.order.len() || next == p.pos {
            return true;
        }
        if p.frame.is_none() && h.floating.is_none() && !h.enlarged {
            p.frame = self.preview.read(cx).card_bounds.get();
        }
        p.pos = next;
        let pane = self.preview.entity_id();
        h.turning = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(48))
                .await;
            let _ = this.update(cx, |this, cx| this.with_preview(pane, cx, |this, cx| {
                let Some(p) = this.quick_look.hover.pages.as_mut() else {
                    return;
                };
                p.shown = p.pos;
                p.thumb = None;
                let target = p.current();
                p.preload(this.services.fs.clone(), cx);
                if let Some(c) = this.quick_look.folders.as_ref()
                    && let Some(l) = c.levels.iter().find(|l| l.dir == p.dir)
                    && let Some(i) = l
                        .entries
                        .as_ref()
                        .and_then(|v| v.iter().position(|e| e.name == target.1.name))
                {
                    let cols = l.columns(l.width.min(this.measured.screen.0.width * 0.45));
                    l.scroll
                        .scroll_to_item(i / cols, gpui::ScrollStrategy::Nearest);
                }
                if this.hover_pinned() {
                    this.preview.update(cx, |p, cx| p.show(target.0.clone(), target.1.clone(), cx));
                    this.quick_look.hover.pinned = Some(target);
                }
                this.push_preview_props(cx);
                cx.notify();
            }));
        }));
        true
    }
}
