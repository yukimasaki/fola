// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A single, bounded seekable stream. Inspect central-directory metadata without
//! opening each local header over SMB. No extraction paths or shell handlers.
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use arke_core::Fs;
use arke_core::thumbs::{Thumbnail, decode_thumbnail};
use serde::{Deserialize, Serialize};

use super::{MAX_IMAGE, MAX_TRIES};

const READ_LIMIT: u64 = 16 << 20;
const ENTRY_LIMIT: usize = 65_536;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(crate) enum ZipCover {
    #[default]
    Prefer,
    First,
    Only,
}

static MODE: AtomicU8 = AtomicU8::new(ZipCover::Prefer as u8);

impl ZipCover {
    pub(crate) fn activate(self) {
        MODE.store(self as u8, Ordering::Relaxed);
    }

    pub(crate) fn current() -> Self {
        match MODE.load(Ordering::Relaxed) {
            1 => Self::First,
            2 => Self::Only,
            _ => Self::Prefer,
        }
    }
}

struct Budget<R> {
    inner: R,
    remaining: u64,
}

impl<R: Read> Read for Budget<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 && !buf.is_empty() {
            return Err(io::Error::other("ZIP thumbnail read limit"));
        }
        let len = buf.len().min(self.remaining as usize);
        let n = self.inner.read(&mut buf[..len])?;
        self.remaining -= n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Budget<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

pub(crate) fn rank(path: &str, mode: ZipCover) -> Option<u8> {
    if path
        .split(['/', '\\'])
        .any(|s| s.starts_with('.') || s.eq_ignore_ascii_case("__MACOSX"))
    {
        return None;
    }
    let name = path.rsplit(['/', '\\']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if !super::picture(&ext.to_ascii_lowercase()) {
        return None;
    }
    let priority = if stem.eq_ignore_ascii_case("cover") {
        0
    } else if ["front", "folder", "thumb", "表紙"]
        .iter()
        .any(|s| stem.eq_ignore_ascii_case(s))
    {
        1
    } else {
        2
    };
    match mode {
        ZipCover::Only if priority == 2 => None,
        ZipCover::First => Some(0),
        _ => Some(priority),
    }
}

pub(crate) fn load(fs: &dyn Fs, file: &Path, side: u32, mode: ZipCover) -> Option<Thumbnail> {
    let source = fs.open(file).ok()?;
    let mut input = Budget {
        inner: source,
        remaining: READ_LIMIT,
    };
    generate(&mut input, side, mode)
}

fn generate(input: &mut (impl Read + Seek), side: u32, mode: ZipCover) -> Option<Thumbnail> {
    let mut zip = zip::ZipArchive::new(arke_core::archive::DirectoryReader::new(input).ok()?).ok()?;
    if zip.len() > ENTRY_LIMIT {
        return None;
    }
    // Keep just three indices even for books with thousands of pages. Never
    // look up a decoded legacy filename again: the raw name may not round-trip.
    let mut best: Vec<(u8, String, usize)> = Vec::with_capacity(MAX_TRIES);
    for i in 0..zip.len() {
        let Ok(item) = zip.by_index_data(i) else {
            continue;
        };
        if item.is_dir()
            || item.is_symlink()
            || item.encrypted()
            || !(1..=MAX_IMAGE).contains(&item.size())
            || item.compressed_size() > READ_LIMIT
        {
            continue;
        }
        let name = String::from_utf8_lossy(item.name_raw());
        let Some(priority) = rank(&name, mode) else {
            continue;
        };
        let at = best.partition_point(|(r, n, _)| {
            r.cmp(&priority)
                .then_with(|| arke_core::sort::natural_cmp(n, &name))
                .is_le()
        });
        if at < MAX_TRIES {
            if best.len() == MAX_TRIES {
                best.pop();
            }
            best.insert(at, (priority, name.into_owned(), i));
        }
    }
    for (_, _, index) in best {
        let Ok(entry) = zip.by_index(index) else {
            continue;
        };
        let size = entry.size();
        let mut data = Vec::with_capacity(size as usize);
        if entry.take(size + 1).read_to_end(&mut data).is_ok()
            && data.len() as u64 == size
            && let Ok(image) = decode_thumbnail(&data, side.max(1))
        {
            return Some(image);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeks_do_not_reset_the_zip_read_budget() {
        let mut file = Budget {
            inner: io::Cursor::new([1, 2, 3, 4]),
            remaining: 3,
        };
        let mut buf = [0; 4];
        assert_eq!(file.read(&mut buf).unwrap(), 3);
        file.rewind().unwrap();
        assert!(file.read(&mut buf).is_err());
    }
}
