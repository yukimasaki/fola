// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Where a path is: on this PC's file system, on a server or phone, or inside an archive.
//!
//! Paths of all three kinds travel through Arke as `PathBuf`s, and only the first kind is one to
//! the system. So code that takes a path apart, reads it itself or hands it to someone else
//! (Windows' shell, another program, the search index, the integration API) asks here first:
//!
//! - [`off_disk`]: "is this something other than a path on this PC's file system?" What the
//!   system must never see, and what is only done with files that are there.
//! - [`site_of`]: which of them it is, where each is handled in its own way. Matching on
//!   [`Site`] leaves none out.
//! - [`crate::remote::is_remote`]: "is it on a server or a phone?", only where that is the
//!   question: signing in, the connection, what a download costs. Its "no" does not mean "on the
//!   disk". A source check in the app (`source_checks.rs`) lists every use with its reason.

use std::path::{Path, PathBuf};

use crate::archive_path::{ArchivePath, in_archive};
use crate::remote::RemoteUrl;

/// Where a path is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Site {
    /// On this PC's file system, shares and mapped drives included. Relative paths too.
    Disk,
    /// On a server Arke connects to itself, or on a phone.
    Server(RemoteUrl),
    /// Inside an archive file.
    Archive(ArchivePath),
    /// Nowhere: it starts like one of the other two but can't be read as one (`sftp://`, the
    /// "parent" of an archive's root). Not a path on the disk either.
    Unknown,
}

/// Whether `path` isn't one on this PC's file system ([`Site::Disk`]): on a server, on a phone,
/// inside an archive, or written like one of these.
///
/// Asked for every row in some places, so a path on the disk is told by its first two bytes
/// (`C:`, `\\`, `/`), without allocating.
pub fn off_disk(path: &Path) -> bool {
    match path.as_os_str().as_encoded_bytes() {
        [b'/' | b'\\', ..] | [_, b':', ..] => false,
        _ => in_archive(path) || crate::remote::is_remote(path),
    }
}

/// Where `path` is. As cheap as [`off_disk`] for one on the disk; any other is read in full.
pub fn site_of(path: &Path) -> Site {
    if !off_disk(path) {
        return Site::Disk;
    }
    if in_archive(path) {
        return ArchivePath::from_path(path).map_or(Site::Unknown, Site::Archive);
    }
    RemoteUrl::from_path(path).map_or(Site::Unknown, Site::Server)
}

/// `path` in the one spelling of its kind, for comparing it: `Path::join` adds the system's
/// separator to a URL. Normalize separators in absolute Windows drive and UNC names too.
pub fn canonical(path: PathBuf) -> PathBuf {
    match site_of(&path) {
        Site::Server(url) => url.to_path(),
        Site::Archive(place) => place.to_path(),
        #[cfg(windows)]
        Site::Disk => match windows_separators(&path) {
            std::borrow::Cow::Borrowed(_) => path,
            std::borrow::Cow::Owned(p) => p,
        },
        #[cfg(not(windows))]
        Site::Disk => path,
        Site::Unknown => path,
    }
}

/// Shell parsing rejects mixed separators even when enumeration succeeds.
/// Keep verbatim/device paths, URLs and unpaired UTF-16 units intact.
#[cfg(windows)]
pub fn windows_separators(path: &Path) -> std::borrow::Cow<'_, Path> {
    use std::borrow::Cow;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let bytes = path.as_os_str().as_encoded_bytes();
    if !bytes.contains(&b'/')
        || !matches!(bytes, [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..]
            | [b'/' | b'\\', b'/' | b'\\', ..])
        || matches!(bytes, [b'/' | b'\\', b'/' | b'\\', b'?' | b'.', b'/' | b'\\', ..])
    {
        return Cow::Borrowed(path);
    }
    let units = path.as_os_str().encode_wide()
        .map(|u| if u == u16::from(b'/') { u16::from(b'\\') } else { u })
        .collect::<Vec<_>>();
    Cow::Owned(PathBuf::from(OsString::from_wide(&units)))
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn windows_drive_and_share_separators_survive_restore_and_join() {
        for (raw, expected) in [
            ("C:/work/reports", r"C:\work\reports"),
            (r"c:\work/../reports", r"c:\work\..\reports"),
            ("//nas/share/images", r"\\nas\share\images"),
            (r"\\nas\share/a", r"\\nas\share\a"),
            (r"\\?\C:\literal/a", r"\\?\C:\literal/a"),
            ("relative/a", "relative/a"),
        ] {
            let got = canonical(PathBuf::from(raw));
            assert_eq!(got.as_os_str(), std::ffi::OsStr::new(expected));
            assert_eq!(canonical(got).as_os_str(), std::ffi::OsStr::new(expected));
        }
    }
    use super::*;

    /// What the system may be given is told from everything that only travels as a path.
    #[test]
    fn only_paths_on_the_disk_are_on_the_disk() {
        for disk in [
            r"C:\Users\me",
            "c:/users",
            "C:",
            r"\\nas\share\pack.zip",
            "//nas/share",
            r"\\?\C:\x",
            "/home/me/sftp:/x",
            "relative/archive:/x",
            "archive",
            "archive:/x",
            "",
        ] {
            assert!(!off_disk(Path::new(disk)), "{disk}");
            assert_eq!(site_of(Path::new(disk)), Site::Disk, "{disk}");
        }
        for elsewhere in [
            "sftp://u@h/x",
            r"sftp:\\h\x",
            "HTTPS://h",
            "mtp://phone/DCIM",
            "archive://C:/docs/pack.zip!/a.txt",
            r"archive:\\C:\docs\pack.zip!\a.txt",
            "Archive:///home/pack.zip!",
            // Not readable as what they look like, but no paths on the disk for that.
            "sftp://",
            "archive://",
            "archive://C:/docs",
        ] {
            assert!(off_disk(Path::new(elsewhere)), "{elsewhere}");
            assert_ne!(site_of(Path::new(elsewhere)), Site::Disk, "{elsewhere}");
        }
        for nowhere in ["sftp://", "archive://", "archive://C:/docs"] {
            assert_eq!(site_of(Path::new(nowhere)), Site::Unknown, "{nowhere}");
        }
    }

    /// Joined with the system's separator, places off the disk come back in one spelling.
    #[test]
    fn every_kind_has_one_spelling() {
        let file = if cfg!(windows) {
            "archive://C:/docs/pack.zip!"
        } else {
            "archive:///docs/pack.zip!"
        };
        for root in [file, "sftp://u@h/docs"] {
            let joined = Path::new(root).join("a b").join("c.txt");
            assert_eq!(
                canonical(joined).to_str(),
                Some(format!("{root}/a b/c.txt").as_str())
            );
        }
        for same in [r"C:\docs\..\x", "sftp://", "relative"] {
            assert_eq!(canonical(PathBuf::from(same)).to_str(), Some(same));
        }
    }
}
