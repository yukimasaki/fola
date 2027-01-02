// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A bounded, short-lived cache of scaled pixels. No GPU handles or source files.
use arke_core::{Entry, Fs, thumbs::Photo};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

const TTL: Duration = Duration::from_secs(10);
const BUDGET: usize = 8 * 1024 * 1024;
type Key = (PathBuf, SystemTime, u64, u32);
type Entries = VecDeque<(Instant, Key, Arc<HoverPhoto>)>;

/// Keep only CPU pixels in display order. Creating a new RenderImage per
/// preview keeps GPU ownership and eviction independent across windows.
#[derive(Clone)]
pub(super) struct HoverPhoto {
    bgra: image::RgbaImage,
    width: u32,
    height: u32,
    info: Option<arke_core::exif::PhotoInfo>,
}

impl HoverPhoto {
    fn new(photo: Photo) -> Option<Self> {
        Some(Self {
            bgra: crate::media::display_pixels(photo.image)?,
            width: photo.width,
            height: photo.height,
            info: photo.info,
        })
    }

    pub(super) fn into_preview(self) -> super::PreviewData {
        super::PreviewData::Image {
            image: crate::media::render_bgra(self.bgra),
            width: self.width,
            height: self.height,
            info: self.info,
        }
    }
}

static RECENT: crate::plugins::cache::Cache<Entries> =
    crate::plugins::cache::Cache::new("Flutto hover pictures");

pub(super) fn prepare(cx: &mut gpui::Context<super::pane::PreviewPane>) -> (u64, Instant) {
    let start = Instant::now();
    let epoch = RECENT.generation();
    cx.spawn(async move |_, cx| {
        cx.background_executor().timer(TTL).await;
        if let Some(mut q) = RECENT.publish(epoch) {
            q.retain(|(at, _, _)| at.elapsed() < TTL);
        }
    })
    .detach();
    (epoch, start)
}

pub(super) fn eligible(path: &Path, entry: &Entry) -> bool {
    entry.size >= 512 * 1024
        && entry.size <= arke_core::filetype::MAX_THUMBNAIL_SOURCE
        && !entry.is_cloud_placeholder()
        && !arke_core::site::off_disk(path)
        && !arke_core::archive_path::in_archive(path)
        && matches!(
            entry.extension().to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "bmp"
        )
}

pub(super) fn read(
    fs: &dyn Fs,
    path: &Path,
    entry: &Entry,
    side: u32,
    (epoch, now): (u64, Instant),
    keep: impl Fn() -> bool,
    mut early: impl FnMut(u32, u32, Option<arke_core::thumbs::Thumbnail>),
) -> Option<HoverPhoto> {
    let key = entry
        .modified
        .map(|m| (path.to_owned(), m, entry.size, side));

    if let Some(k) = key.as_ref() {
        let hit = RECENT
            .lock()
            .iter()
            .find(|(at, x, _)| x == k && at.elapsed() < TTL)
            .map(|(_, _, p)| p.clone());
        if let Some(photo) = hit {
            return Some((*photo).clone());
        }
    }
    if !keep() {
        return None;
    }
    let head = fs.read_head(path, 128 * 1024).ok()?;
    if !keep() {
        return None;
    }
    if let Some(h) = arke_core::photo_header::read(&mut std::io::Cursor::new(&head)) {
        early(
            h.width,
            h.height,
            arke_core::thumbs::exif_preview(&head, 320),
        );
    }
    let bytes = arke_core::fs::read_rest(
        fs,
        path,
        head,
        arke_core::filetype::MAX_THUMBNAIL_SOURCE,
        &keep,
    )
    .ok()?;
    if !keep() {
        return None;
    }
    let decoded = arke_core::thumbs::decode_photo(&bytes, side).ok()?;
    if !keep() {
        return None;
    }
    let photo = HoverPhoto::new(decoded)?;
    if keep()
        && now.elapsed() < TTL
        && let Some(k) = key
        && photo.bgra.len() <= BUDGET
    {
        // Copy the pixels outside the cache lock, then recheck the epoch.
        let saved = Arc::new(photo.clone());
        let Some(mut q) = RECENT.publish(epoch) else {
            return Some(photo);
        };
        q.retain(|(at, x, _)| *x != k && at.elapsed() < TTL);
        q.push_front((now, k, saved));
        while q.len() > 4 || q.iter().map(|(_, _, p)| p.bgra.len()).sum::<usize>() > BUDGET {
            q.pop_back();
        }
    }
    Some(photo)
}

// Two short-lived, local-only input buffers. A dropped gallery invalidates
// outstanding reads and evicts its pages without holding the lock across I/O.
type Warm = (
    std::sync::Weak<()>,
    PathBuf,
    Option<SystemTime>,
    u64,
    Vec<u8>,
);
static ADJACENT: crate::plugins::cache::Cache<Vec<Warm>> =
    crate::plugins::cache::Cache::new("Flutto adjacent pages");
pub(super) fn forget(token: &Arc<()>) {
    let weak = Arc::downgrade(token);
    ADJACENT
        .lock()
        .retain(|x| x.0.strong_count() > 0 && !x.0.ptr_eq(&weak));
}
pub(super) fn warm(
    fs: &dyn Fs,
    items: Vec<(PathBuf, Entry)>,
    token: std::sync::Weak<()>,
    cancel: std::sync::Weak<()>,
) {
    let generation = ADJACENT.generation();
    for (path, e) in items {
        if cancel.strong_count() == 0 || token.strong_count() == 0 {
            return;
        }
        if e.size > 4 << 20
            || e.size == 0
            || e.is_cloud_placeholder()
            || !matches!(
                e.extension().to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png"
            )
        {
            continue;
        }
        let disk = arke_core::archive_path::holding_file(&path);
        if arke_core::site::off_disk(&disk) || crate::platform::sys::is_network_path(&disk) {
            return;
        }
        let Ok(bytes) = fs.read(&path, 4 << 20) else {
            continue;
        };
        if let Some(mut q) = ADJACENT.publish(generation)
            && cancel.strong_count() > 0
            && token.strong_count() > 0
        {
            q.retain(|x| x.0.strong_count() > 0);
            if q.len() >= 2 {
                q.remove(0);
            }
            q.push((token.clone(), path, e.modified, e.size, bytes));
        }
    }
}
pub(super) fn take_warm(path: &Path, e: &Entry) -> Option<Vec<u8>> {
    let mut q = ADJACENT.lock();
    let i = q.iter().position(|x| {
        x.1 == path && x.2 == e.modified && x.3 == e.size && x.0.strong_count() > 0
    })?;
    Some(q.swap_remove(i).4)
}

#[test]
fn hover_cache_uses_display_order_once_and_retains_no_gpu_handle() {
    let t = arke_core::thumbs::Thumbnail {
        width: 2, height: 1, rgba: vec![1, 2, 3, 4, 100, 50, 12, 255],
    };
    let reference = crate::media::to_render_image(t.clone()).unwrap();
    let cached = HoverPhoto::new(Photo { width: 400, height: 200, info: None, image: t }).unwrap();
    assert_eq!(cached.bgra.len(), 8);
    for _ in 0..3 {
        let super::PreviewData::Image { image, width, height, .. } = cached.clone().into_preview()
            else { panic!("expected image") };
        assert_eq!((width, height), (400, 200));
        assert_eq!(image.as_bytes(0), reference.as_bytes(0));
        assert_eq!(image.as_bytes(0).unwrap(), &[3, 2, 1, 4, 12, 50, 100, 255]);
    }
}
