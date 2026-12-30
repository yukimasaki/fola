// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Undoing an extraction: the new folder it made goes to the Recycle Bin, and only while
//! everything in it is still as the extraction left it.
//!
//! Extracted into a folder that was there already, what it made can't be told from the rest later
//! on. That is recorded too ([`UndoHistory::push_blocked`]): Ctrl+Z then says the extraction can't
//! be undone, and doesn't undo the operation before it in its place.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;

use super::Explorer;
use super::ops::UndoHistory;
use crate::shell::Undo;

const VERB: &str = "op.extract";

/// A compact record of an extraction or copy. Undo::Remove owns the actual list
/// of roots. Never read file contents or descend through a junction on a share.
pub(crate) struct Made {
    items: Option<HashSet<u64>>,
}

impl Made {
    pub(super) fn copied(paths: &[PathBuf]) -> Self {
        let items = fingerprints(paths, true)
            .map_err(|e| {
                log::warn!("copy: unable to record files for undo: {e}");
            })
            .ok();
        Self { items }
    }

    /// Missing items need no deletion. A new, changed or unreadable item blocks
    /// the entire undo, including any other roots in the same operation.
    pub(super) fn untouched(&self, paths: &[PathBuf]) -> bool {
        self.items
            .as_ref()
            .is_some_and(|before| fingerprints(paths, true).is_ok_and(|now| now.is_subset(before)))
    }
}

fn fingerprints(roots: &[PathBuf], allow_missing: bool) -> io::Result<HashSet<u64>> {
    let mut found = HashSet::new();
    let mut folders = Vec::new();
    let mut record = |path: PathBuf, meta: std::fs::Metadata, dirs: &mut Vec<PathBuf>| {
        let mut hash = DefaultHasher::new();
        path.hash(&mut hash);
        meta.file_type().hash(&mut hash);
        meta.created().ok().hash(&mut hash);
        #[cfg(windows)]
        let link = {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
        };
        #[cfg(not(windows))]
        let link = meta.is_symlink();
        link.hash(&mut hash);
        if !meta.is_dir() || link {
            meta.len().hash(&mut hash);
            meta.modified()?.hash(&mut hash);
        }
        if found.insert(hash.finish()) && meta.is_dir() && !link {
            dirs.push(path);
        }
        Ok::<_, io::Error>(())
    };
    for root in roots {
        let path = arke_core::path::verbatim(root);
        match std::fs::symlink_metadata(&path) {
            Err(e) if allow_missing && e.kind() == io::ErrorKind::NotFound => continue,
            result => record(path, result?, &mut folders)?,
        }
    }
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            record(entry.path(), entry.metadata()?, &mut folders)?;
        }
    }
    Ok(found)
}

/// What an extraction left to undo.
pub(crate) enum ExtractUndo {
    /// The new folder it made.
    Folder(PathBuf, Made),
    /// It made no folder that is still there: there is nothing to undo.
    Nothing,
    /// What it made can't be told from what was there.
    Mixed,
}

/// `folder`, if an extraction about to go into it will be the one to make it. Background thread.
pub(super) fn new_folder(folder: &Path) -> Option<PathBuf> {
    let there = std::fs::symlink_metadata(folder);
    there
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        .then(|| folder.to_path_buf())
}

impl ExtractUndo {
    /// Once the extraction is over, however it ended: `made` is the folder it made
    /// ([`new_folder`]). Background thread.
    pub(super) fn of(made: Option<PathBuf>) -> Self {
        let Some(folder) = made else {
            return Self::Mixed;
        };
        match fingerprints(std::slice::from_ref(&folder), false) {
            Ok(items) => Self::Folder(folder, Made { items: Some(items) }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::Nothing,
            Err(e) => {
                log::warn!("extract: what was extracted can't be read, so it can't be undone: {e}");
                Self::Mixed
            }
        }
    }
}

impl Explorer {
    /// Records how to undo the extraction that the operation center's `job` was, for Ctrl+Z and
    /// its row there; `files` is how many files it made.
    pub(super) fn record_extraction(
        &self,
        job: u64,
        undo: ExtractUndo,
        files: u64,
        cx: &mut Context<Self>,
    ) {
        match undo {
            ExtractUndo::Nothing => {}
            ExtractUndo::Mixed if files == 0 => {}
            // Where there is no Recycle Bin, undoing would delete for good.
            ExtractUndo::Folder(folder, made) if self.services.shell.has_recycle_bin(&folder) => {
                let undo = Undo::Remove(vec![folder]);
                let id = UndoHistory::push_checked(cx, VERB, undo, Arc::new(made));
                crate::op_center::OpCenter::set_undo(cx, job, id);
            }
            ExtractUndo::Folder(..) | ExtractUndo::Mixed => UndoHistory::push_blocked(cx, VERB),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Made;
    use std::fs;

    #[test]
    fn copy_guard_checks_every_root_and_descendant() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("dir");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("inside");
        let other = temp.path().join("other");
        fs::write(&file, b"a").unwrap();
        fs::write(&other, b"b").unwrap();
        let paths = vec![dir.clone(), file.clone(), other.clone()];
        let before = Made::copied(&paths);
        assert!(before.untouched(&paths));
        let late = dir.join("late");
        fs::write(&late, b"new").unwrap();
        assert!(!before.untouched(&paths));
        fs::remove_file(late).unwrap();
        assert!(before.untouched(&paths));
        fs::write(&file, b"changed").unwrap();
        assert!(!before.untouched(&paths));
        let before = Made::copied(&paths);
        fs::remove_file(&other).unwrap();
        assert!(before.untouched(&paths));
        fs::write(&other, b"replacement").unwrap();
        assert!(!before.untouched(&paths));
        assert!(!Made { items: None }.untouched(&paths));
    }
}
