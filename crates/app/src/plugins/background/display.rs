// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Shared across the profile's windows. UI state owns the current texture,
//! like explorer::backdrop. Only the small unprocessed preview is cached.

use super::{
    White,
    disk::{self, Job, Resolution, Size, Stamp},
};
use crate::settings::Settings;
use arke_core::thumbs::Thumbnail;
use gpui::{App, Global, RenderImage, SvgRenderer, Window};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{Arc, atomic::AtomicU64},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    path: PathBuf,
    white: White,
}

struct Frame {
    target: Target,
    key: Option<Stamp>,
    res: Resolution,
    texture: Arc<RenderImage>,
}

#[derive(Default)]
pub(crate) struct Display {
    epoch: Arc<AtomicU64>,
    target: Option<Target>,
    area: Size,
    zoom: u16,
    frame: Option<Frame>,
    dragging: Weak<Cell<bool>>,
    checked: Option<Instant>,
    pending: bool,
}

impl Global for Display {}

pub(crate) fn track_drag(cx: &mut App, drag: &Rc<Cell<bool>>) {
    let weak = Rc::downgrade(drag);
    if !cx.try_global::<Display>().is_some_and(|d| d.dragging.ptr_eq(&weak)) {
        cx.default_global::<Display>().dragging = weak;
    }
}

fn discard(cx: &mut App) {
    let display = cx.default_global::<Display>();
    Job::next(&display.epoch);
    display.pending = false;
    display.checked = None;
    display.area = (0, 0);
    if let Some(old) = display.frame.take() {
        crate::media::drop_image_later(old.texture, cx);
    }
}

/// Called from the settings observer, including while a settings page hides
/// the list. A change of placement or opacity does not invalidate the pixels.
pub(crate) fn configure(s: &Settings, window: &Window, cx: &mut App) {
    let target = s
        .background_image
        .as_ref()
        .zip(White::from_settings(s))
        .map(|(path, white)| Target {
            path: path.clone(),
            white,
        });
    let first = !cx.has_global::<Display>();
    if first {
        crate::droppable::register(cx, "Isark background texture", |cx, _| {
            if cx.windows().is_empty() {
                discard(cx);
            }
        });
    }
    if first || cx.global::<Display>().target != target {
        let display = cx.default_global::<Display>();
        let replace = display.target.as_ref().map(|t| &t.path) != target.as_ref().map(|t| &t.path);
        display.target = target;
        display.checked = None;
        display.area = (0, 0);
        display.pending = false;
        Job::next(&display.epoch);
        if replace || display.target.is_none() {
            discard(cx);
        }
        if cx.global::<Display>().target.is_none() {
            if let Some(file) = disk::location() {
                let job = Job::next(&cx.global::<Display>().epoch);
                arke_platform::spawn_thread("background-clear", move || job.remove(&file));
            }
            return;
        }
    }
    if cx.global::<Display>().target.is_some() {
        let zoom = s.background_scale.clamp(10, 300);
        if cx.global::<Display>().zoom != zoom {
            let display = cx.global_mut::<Display>();
            display.zoom = zoom;
            display.area = (0, 0);
        }
        request(window, cx);
    }
}

/// Outer None uses the original unfiltered renderer. The inner None means
/// the masked first frame is still loading.
pub(crate) fn image(
    path: &Path,
    window: &Window,
    cx: &mut App,
) -> Option<Option<Arc<RenderImage>>> {
    if cx.try_global::<Display>()?.target.as_ref()?.path != path {
        return None;
    }
    request(window, cx);
    Some(
        cx.global::<Display>()
            .frame
            .as_ref()
            .map(|f| Arc::clone(&f.texture)),
    )
}

fn request(window: &Window, cx: &mut App) {
    // A mutable global notifies all observing views. Keep the common paint path read-only.
    let display = cx.global::<Display>();
    let Some(target) = display.target.as_ref() else {
        return;
    };
    let view = window.viewport_size();
    let scale = window.scale_factor() * f32::from(display.zoom) / 100.;
    let side = |v| (f32::from(v) * scale).ceil().max(1.) as u32;
    let area = (
        side(view.width).max(display.area.0),
        side(view.height).max(display.area.1),
    );
    if area == display.area && display.pending {
        return;
    }
    let sufficient = display
        .frame
        .as_ref()
        .filter(|f| &f.target == target && f.res.covers(area));
    let fresh = display
        .checked
        .is_some_and(|t| t.elapsed() < Duration::from_secs(30));
    if fresh && (sufficient.is_some() || (!display.pending && area == display.area)) {
        if !display.pending && area == display.area { return; }
        let display = cx.global_mut::<Display>();
        if display.pending {
            Job::next(&display.epoch);
            display.pending = false;
        }
        display.area = area;
        return;
    }
    let previous = sufficient.and_then(|f| f.key);
    let target = target.clone();
    let display = cx.global_mut::<Display>();
    let job = Job::next(&display.epoch);
    display.area = area;
    display.pending = true;
    // Leave the existing texture in place during resizing and slider input.
    // Repeated requests are cheap and cancel before opening the original.
    let settling = display.frame.is_some() || display.dragging.strong_count() > 0;
    let svg = cx.svg_renderer();
    cx.spawn(async move |cx| {
        if settling {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
        }
        while job.current()
            && cx.update(|cx| {
                cx.global::<Display>()
                    .dragging
                    .upgrade()
                    .is_some_and(|d| d.get())
            })
        {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
        }
        if !job.current() {
            return;
        }
        let (tx, rx) = flume::bounded(1);
        let worker = job.clone();
        arke_platform::spawn_thread("background-filter", move || {
            let loaded = load(&target, area, previous, &svg, &worker);
            if !worker.current() {
                return;
            }
            let Some((pixels, res, key, save)) = loaded else {
                let _ = tx.send(None);
                return;
            };
            let file = disk::location().filter(|_| save);
            let to_write = file.as_ref().and_then(|_| key).map(|k| (k, pixels.clone()));
            let frame = crate::media::to_render_image(pixels).map(|texture| Frame {
                target,
                res,
                key,
                texture,
            });
            if tx.send(frame).is_err() {
                return;
            }
            #[cfg(windows)]
            if let (Some(file), Some((key, thumb))) = (file, to_write) {
                let _ = worker.store(&file, key, res.original, &thumb);
            }
        });
        let frame = rx.recv_async().await.ok().flatten();
        if !job.current() {
            return;
        }
        cx.update(|cx| {
            let display = cx.default_global::<Display>();
            display.checked = Some(Instant::now());
            display.pending = false;
            if let Some(frame) = frame {
                if let Some(old) = display.frame.replace(frame) {
                    crate::media::drop_image_later(old.texture, cx);
                }
            }
        });
    })
    .detach();
}

/// Resolve metadata and read from a NAS only on the worker. A malformed
/// cache, another Windows user, or a missing DPAPI key is an ordinary miss.
fn load(
    target: &Target,
    area: Size,
    previous: Option<Stamp>,
    svg: &SvgRenderer,
    job: &Job,
) -> Option<(Thumbnail, Resolution, Option<Stamp>, bool)> {
    let key = disk::stamp(&target.path, target.white);
    if !job.current() || (previous.is_some() && previous == key) {
        return None;
    }
    #[cfg(windows)]
    if let Some(file) = disk::location() {
        if let Some(key) = key
            && let Some((pixels, res)) = disk::load(&file, key, area)
        {
            return Some((pixels, res, Some(key), false));
        }
        job.remove(&file);
    }
    if !job.current() {
        return None;
    }
    let bytes = std::fs::read(&target.path).ok()?;
    if !job.current() {
        return None;
    }
    let (mut thumb, original) =
        match arke_core::thumbs::decode_cover_photo(&bytes, area, disk::MAX_EDGE) {
            Ok(photo) => (photo.image, (photo.width, photo.height)),
            Err(_) => {
                let thumb = crate::media::render_svg_thumbnail(
                    svg,
                    &bytes,
                    area.0.max(area.1).min(disk::MAX_EDGE),
                )?;
                (thumb, (disk::MAX_EDGE, disk::MAX_EDGE))
            }
        };
    drop(bytes);
    if !job.current() {
        return None;
    }
    target.white.apply(&mut thumb);
    let res = Resolution {
        original,
        pixels: (thumb.width, thumb.height),
    };
    if disk::stamp(&target.path, target.white) != key {
        return None;
    }
    Some((thumb, res, key, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlarging_restarts_from_the_original_and_shrinking_keeps_the_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.png");
        let mut original = image::RgbaImage::from_pixel(300, 180, image::Rgba([255_u8; 4]));
        original.put_pixel(152, 78, image::Rgba([40, 30, 60, 255]));
        original.save(&path).unwrap();
        let target = Target {
            path,
            white: White {
                tolerance: 12,
                edges: true,
            },
        };
        let svg = SvgRenderer::new(Arc::new(()));
        let epoch = Arc::default();
        let job = Job::next(&epoch);
        let (small, res, key, _) = load(&target, (50, 30), None, &svg, &job).unwrap();
        assert!(res.covers((40, 20)));
        assert!(!res.covers((200, 100)));
        assert!(load(&target, (40, 20), key, &svg, &job).is_none());
        assert!(small.rgba.chunks_exact(4).all(|p| p[3] != 255));
        let (large, res, _, _) = load(&target, (500, 200), None, &svg, &job).unwrap();
        assert!(res.covers((600, 350)));
        assert_eq!(res.pixels, (300, 180));
        let i = (78 * 300 + 152) * 4;
        assert_eq!(&large.rgba[i..i + 4], &[40, 30, 60, 255]);
        assert_eq!(large.rgba[3], 0);
        let newer = Job::next(&epoch);
        assert!(load(&target, (500, 200), None, &svg, &job).is_none());
        image::RgbaImage::from_pixel(120, 80, image::Rgba([32u8, 61, 73, 255]))
            .save(&target.path)
            .unwrap();
        let (changed, res, changed_key, _) = load(&target, (40, 20), key, &svg, &newer).unwrap();
        assert_ne!(changed_key, key);
        assert_eq!(res.original, (120, 80));
        assert_eq!(&changed.rgba[..4], &[32, 61, 73, 255]);
    }
}
