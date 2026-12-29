// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A cover for ZIP, CBZ and RAR files, loaded only in thumbnail views.
pub(crate) mod zip_cover;
use std::path::Path;
pub(crate) use zip_cover::ZipCover;
pub(crate) use zip_cover::load as zip_thumbnail;
pub(super) fn indexed(ext: &str) -> bool {
    matches!(ext, "zip" | "cbz")
}
fn picture(ext: &str) -> bool {
    matches!(
        ext,
        "jpg" | "jpeg" | "jfif" | "png" | "webp" | "bmp" | "gif" | "avif"
    )
}

use arke_core::archive_path::ArchivePath;
use arke_core::thumbs::{Thumbnail, decode_thumbnail};
use arke_core::{Entry, Fs};

// A cover should not turn browsing into a recursive extraction job.
const MAX_DIRS: usize = 8;
const MAX_ENTRIES: usize = 4096;
const MAX_TRIES: usize = 3;
const MAX_IMAGE: u64 = 16 << 20;

pub(super) fn supported(ext: &str) -> bool {
    indexed(ext) || ext == "rar"
}

fn rank(entry: &Entry) -> u8 {
    let base = entry
        .name
        .rsplit_once('.')
        .map_or(&*entry.name, |(base, _)| base);
    if base.eq_ignore_ascii_case("cover") {
        0
    } else if base.eq_ignore_ascii_case("front") || base.eq_ignore_ascii_case("folder") {
        1
    } else {
        2
    }
}

/// RoutingFs's plain read_dir/read use the archive service's quiet path.
/// Never ask for a password or hand a member to the Windows shell here.
pub(crate) fn cover(fs: &dyn Fs, file: &Path, side: u32) -> Option<Thumbnail> {
    let root = ArchivePath::new(file, "")?;
    let mut queue = std::collections::VecDeque::from([root]);
    let mut left = MAX_ENTRIES;
    let mut tries = 0;
    for _ in 0..MAX_DIRS {
        let dir = queue.pop_front()?;
        let Ok(list) = fs.read_dir(&dir.to_path()) else {
            continue;
        };
        let mut entries = Vec::new();
        for item in list.take(left) {
            left -= 1;
            let Ok(item) = item else { continue };
            if item.is_link()
                || item.dimmed()
                || item.name.starts_with('.')
                || item.name.eq_ignore_ascii_case("__MACOSX")
            {
                continue;
            }
            if item.is_dir_like()
                || (item.size > 0 && item.size <= MAX_IMAGE && picture(item.extension()))
            {
                entries.push(item);
            }
        }
        entries.sort_unstable_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| arke_core::sort::natural_cmp(&a.name, &b.name))
        });
        for item in entries {
            if item.is_dir_like() {
                if queue.len() < MAX_DIRS {
                    queue.push_back(dir.join(&item.name));
                }
                continue;
            }
            let member = dir.join(&item.name).to_path();
            if let Ok(bytes) = fs.read(&member, MAX_IMAGE)
                && let Ok(image) = decode_thumbnail(&bytes, side.max(1))
            {
                return Some(image);
            }
            tries += 1;
            if tries == MAX_TRIES {
                return None;
            }
        }
        if left == 0 {
            break;
        }
    }
    None
}
