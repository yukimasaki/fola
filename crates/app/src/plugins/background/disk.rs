// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! One encrypted, lossless background per profile. It is disposable and
//! deliberately separate from the shared thumbnail database.

use super::White;
use arke_core::thumbs::Thumbnail;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub(super) type Size = (u32, u32);
pub(super) type Stamp = [u8; 32];
pub(super) const MAX_EDGE: u32 = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Resolution {
    pub(super) original: Size,
    pub(super) pixels: Size,
}

impl Resolution {
    pub(super) fn covers(self, (width, height): Size) -> bool {
        let (w, h) = self.pixels;
        (w >= width && h >= height) || self.pixels == self.original || w.max(h) >= MAX_EDGE
    }
}

pub(super) fn stamp(path: &Path, white: White) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let mut hash = Sha256::new();
    hash.update(b"Flutto backdrop 1");
    hash.update([white.tolerance, u8::from(white.edges)]);
    hash.update(meta.len().to_le_bytes());
    hash.update(modified.as_nanos().to_le_bytes());
    hash.update(path.as_os_str().as_encoded_bytes());
    Some(hash.finalize().into())
}

pub(super) fn location() -> Option<PathBuf> {
    if cfg!(test) || !cfg!(windows) || crate::paths::profile_id() == "guest" {
        return None;
    }
    Some(
        crate::paths::local_dir()?
            .join("Background")
            .join("current.webp.enc"),
    )
}

/// Only background writers serialize the final replace/remove. UI changes just
/// bump an atomic counter, including when a network read is still in progress.
static WRITER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

#[derive(Clone)]
pub(super) struct Job {
    epoch: Arc<AtomicU64>,
    ticket: u64,
}

impl Job {
    pub(super) fn next(epoch: &Arc<AtomicU64>) -> Self {
        Self {
            epoch: Arc::clone(epoch),
            ticket: epoch.fetch_add(1, Ordering::SeqCst) + 1,
        }
    }

    pub(super) fn current(&self) -> bool {
        self.epoch.load(Ordering::SeqCst) == self.ticket
    }

    pub(super) fn remove(&self, file: &Path) {
        let _writer = WRITER.lock();
        if self.current() {
            let _ = fs::remove_file(file);
            let _ = fs::remove_file(file.with_extension("tmp"));
        }
    }

    #[cfg(windows)]
    pub(super) fn store(
        &self,
        file: &Path,
        key: Stamp,
        original: Size,
        thumb: &Thumbnail,
    ) -> Option<()> {
        if !self.current() {
            return None;
        }
        let encoded = arke_core::thumb_cache::encode_lossless(thumb)?;
        if !self.current() {
            return None;
        }
        let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(48 + encoded.len()));
        bytes.extend(key);
        for dim in [original.0, original.1, thumb.width, thumb.height] {
            bytes.extend(dim.to_le_bytes());
        }
        bytes.extend(encoded);
        let encrypted = crate::media::protect_cache(&bytes, true).ok()?;
        drop(bytes);
        let _writer = WRITER.lock();
        if !self.current() {
            return None;
        }
        fs::create_dir_all(file.parent()?).ok()?;
        let tmp = file.with_extension("tmp");
        let result = arke_core::fs::replace_file(file, &tmp, encrypted.as_slice());
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.ok()
    }
}

#[cfg(windows)]
pub(super) fn load(file: &Path, key: Stamp, area: Size) -> Option<(Thumbnail, Resolution)> {
    // Reject an oversized or truncated file before giving it to DPAPI.
    let len = fs::metadata(file).ok()?.len();
    if !(48..=(300 << 20)).contains(&len) {
        return None;
    }
    let bytes = crate::media::protect_cache(&fs::read(file).ok()?, false).ok()?;
    if bytes.get(..32)? != key {
        return None;
    }
    let size = |at| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let res = Resolution {
        original: (size(32)?, size(36)?),
        pixels: (size(40)?, size(44)?),
    };
    if !res.covers(area) || res.pixels.0.max(res.pixels.1) > MAX_EDGE {
        return None;
    }
    let thumb = arke_core::thumb_cache::decode(bytes.get(48..)?)?;
    ((thumb.width, thumb.height) == res.pixels).then_some((thumb, res))
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;

    #[test]
    fn one_encrypted_original_per_profile_with_stale_and_damage_checks() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("sample.png");
        let file = temp.path().join("Background").join("current.webp.enc");
        fs::write(&source, b"original").unwrap();
        let white = White {
            tolerance: 12,
            edges: true,
        };
        let key = stamp(&source, white).unwrap();
        let thumb = Thumbnail {
            width: 3,
            height: 2,
            rgba: [255, 200, 90, 200, 0, 0, 0, 0, 0, 7, 22, 255].repeat(2),
        };
        let epoch = Arc::default();
        let first = Job::next(&epoch);
        first.store(&file, key, (30, 20), &thumb).unwrap();
        assert_eq!(load(&file, key, (2, 2)).unwrap().0, thumb);
        assert!(load(&file, key, (4, 2)).is_none());
        assert!(
            load(
                &file,
                stamp(
                    &source,
                    White {
                        edges: false,
                        ..white
                    }
                )
                .unwrap(),
                (2, 2)
            )
            .is_none()
        );
        assert!(
            load(
                &file,
                stamp(
                    &source,
                    White {
                        tolerance: 0,
                        ..white
                    }
                )
                .unwrap(),
                (2, 2)
            )
            .is_none()
        );
        let encrypted = fs::read(&file).unwrap();
        assert!(!encrypted.windows(4).any(|w| w == b"WEBP"));
        assert_eq!(
            &crate::media::protect_cache(&encrypted, false).unwrap()[56..60],
            b"WEBP"
        );
        fs::write(&source, b"new content").unwrap();
        let changed = stamp(&source, white).unwrap();
        assert!(load(&file, changed, (2, 2)).is_none());
        let latest = Job::next(&epoch);
        latest.store(&file, changed, (3, 2), &thumb).unwrap();
        assert!(first.store(&file, key, (30, 20), &thumb).is_none());
        first.remove(&file);
        assert_eq!(load(&file, changed, (300, 400)).unwrap().0, thumb);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        fs::write(&file, b"broken").unwrap();
        assert!(load(&file, changed, (2, 2)).is_none());
        latest.remove(&file);
        assert!(!file.exists());
        assert_eq!(fs::read(source).unwrap(), b"new content");
    }
}
