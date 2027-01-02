use super::*;
use crate::media::{FileVisuals, ItemPicture};
use std::time::Duration;

/// The task belongs to the popup, not the tab. Moving the viewport replaces
/// it and dismissing a level drops it; neither leaves a pending request.
#[derive(Default)]
pub(super) struct Viewport {
    range: Range<usize>,
    pending: Option<Task<()>>,
}

impl Viewport {
    fn ready(
        &mut self,
        depth: usize,
        visible: &Range<usize>,
        local: bool,
        cx: &mut Context<Explorer>,
    ) -> bool {
        if self.range != *visible {
            let immediate = local && self.range.is_empty();
            self.range = visible.clone();
            if !immediate {
                let delay = Duration::from_millis(if local { 65 } else { 130 });
                self.pending = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(level) = this
                            .quick_look
                            .folders
                            .as_mut()
                            .and_then(|c| c.levels.get_mut(depth))
                        {
                            level.pictures.pending = None;
                            cx.notify();
                        }
                    });
                }));
            }
        }
        self.pending.is_none()
    }
}

impl Explorer {
    /// A single low-priority batch for the visible cells of the entire grid.
    /// During scrolling use cached images, without probing shortcut targets.
    pub(super) fn popup_pictures(
        &mut self,
        depth: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<Option<ItemPicture>> {
        let Some(level) = self
            .quick_look
            .folders
            .as_ref()
            .and_then(|c| c.levels.get(depth))
        else {
            return Vec::new();
        };
        if range.is_empty() || !self.media_ok(&level.dir, cx) {
            return Vec::new();
        }
        let local = self.media_is_local(&level.dir, cx);
        let Some(level) = self
            .quick_look
            .folders
            .as_mut()
            .and_then(|c| c.levels.get_mut(depth))
        else {
            return Vec::new();
        };
        let Some(entries) = level.entries.clone() else {
            return Vec::new();
        };
        let ready = level.pictures.ready(depth, &range, local, cx);
        let dir = level.dir.clone();
        let side = f32::from(level.icon());
        let scale = self.measured.ui_scale;
        let store = SettingsStore::global(cx);
        let settings = &store.read(cx).settings;
        let visuals = FileVisuals::from(settings);
        let thumb_px = (visuals.start <= level.style + 1 && level.options.thumbnails)
        .then(|| arke_core::thumbs::source_size(side, scale));
        let px = crate::media::icon_source_px(side, scale);
        let probes = if ready && local { range.clone() } else { 0..0 };
        let key = self.listing_keys(&dir, &entries, probes, visuals, (thumb_px, px, px), |_| true, cx);
        let keys = range.map(key).collect::<Vec<_>>();
        self.side_images(&keys, ready, cx)
    }
}
