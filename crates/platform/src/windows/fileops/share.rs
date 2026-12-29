// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! SMB may leave a preallocated, apparently full-length file when a connection
//! breaks. Only publish a final name after the copy API has confirmed success.
//! The temporary sibling is private to one attempt. Never scavenge an unknown
//! .part file on reconnect: it might belong to another client.

use std::collections::HashSet;
use std::fs;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use arke_core::failure::FailReason;
use arke_core::path::verbatim;
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_INVALID_DATA};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MoveFileExW,
};
use windows::Win32::System::Com::CoCreateGuid;
use windows::core::{HSTRING, Result as WinResult};

use super::engine::EngineUndo;
use super::perform::{and_then, is_page, with_failures};
use crate::error::PlatformError;
use crate::types::{
    FileOp, ItemFailure, Landing, OpOutcome, OpProgress, Placed, PutBack, SettledOp, Undo,
};
use crate::windows::fast_copy::on_share;

fn name() -> WinResult<String> {
    // SAFETY: generates one new name, no arguments, no COM apartment required.
    let id = unsafe { CoCreateGuid()? };
    Ok(format!(".flutto-{:032x}.part", id.to_u128()))
}

fn plain(meta: &fs::Metadata) -> bool {
    (meta.is_file() || meta.is_dir())
        && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
}

/// MoveFileEx without COPY_ALLOWED never falls back to a second copy. An
/// unrelated file which takes the final name while copying must win.
fn commit(
    temp: &Path,
    target: &Path,
    size: Option<u64>,
    replace: bool,
    progress: &OpProgress,
) -> WinResult<()> {
    let meta = fs::symlink_metadata(temp)?;
    if !plain(&meta) || meta.is_file().then_some(meta.len()) != size {
        return Err(ERROR_INVALID_DATA.to_hresult().into());
    }
    if progress.cancel.load(Ordering::Relaxed) {
        return Err(ERROR_CANCELLED.to_hresult().into());
    }
    let flags = if replace {
        MOVEFILE_REPLACE_EXISTING
    } else {
        MOVE_FILE_FLAGS(0)
    };
    let src = HSTRING::from(temp.as_os_str());
    let dst = HSTRING::from(target.as_os_str());
    // SAFETY: two live NUL-terminated strings in the same destination folder.
    unsafe { MoveFileExW(&src, &dst, flags) }
}

/// The fast path always creates new files, also inside new folder trees.
pub(crate) fn copy(
    target: &Path,
    size: u64,
    progress: &OpProgress,
    write: impl FnOnce(&Path) -> WinResult<()>,
) -> WinResult<()> {
    let temp = target.with_file_name(name()?);
    write(&temp)?;
    progress.wait_if_paused();
    let done = commit(&temp, target, Some(size), false, progress);
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done
}

type Run = (Result<OpOutcome, PlatformError>, EngineUndo);

struct Pending<'a> {
    input: &'a Placed,
    target: PathBuf,
    temp: PathBuf,
    before: fs::Metadata,
}

impl Pending<'_> {
    fn publish(&self, guard: &super::Guard, progress: &OpProgress) -> Result<(), ItemFailure> {
        let src = &self.input.source;
        let fail = |reason| ItemFailure::new(src.clone(), reason, String::new());
        let temp = verbatim(&self.temp);
        let target = verbatim(&self.target);
        let replace = if self.input.landing == Landing::Replaces {
            let allowed = guard
                .replaced_at(&self.target)
                .map_or(&[][..], std::slice::from_ref);
            super::guard(
                allowed,
                None,
                self.target.parent(),
                self.target.file_name().and_then(|n| n.to_str()),
            )
            .map_err(|_taken| fail(FailReason::NameTaken))?
            .is_none()
        } else {
            false
        };
        let size = self.before.is_file().then_some(self.before.len());
        commit(&temp, &target, size, replace, progress)
            .map_err(|e| ItemFailure::io(src.clone(), &e.into()))
    }

    fn retire(&self, created: &HashSet<PathBuf>, progress: &OpProgress) -> Result<(), ItemFailure> {
        let src = &self.input.source;
        let busy = || ItemFailure::new(src.clone(), FailReason::StillBusy, String::new());
        let source = verbatim(src);
        let now = fs::symlink_metadata(&source).map_err(|e| ItemFailure::io(src.clone(), &e))?;
        if !plain(&now)
            || self.before.creation_time() != now.creation_time()
            || self.before.last_write_time() != now.last_write_time()
            || self.before.is_dir() != now.is_dir()
            || self.before.len() != now.len()
            || progress.cancel.load(Ordering::Relaxed)
        {
            return Err(busy());
        }
        if now.is_file() {
            return super::long_retry::remove_copied(
                &source,
                &verbatim(&self.target),
                &now,
                progress,
            );
        }
        let removed =
            super::long_retry::remove_confirmed(src, &self.target, progress, |path, meta| {
                plain(meta)
                    && path.strip_prefix(&source).is_ok_and(|rel| {
                        rel.as_os_str().is_empty() || created.contains(&self.temp.join(rel))
                    })
            });
        if let Some(err) = removed.kept.into_iter().next() {
            return Err(err);
        }
        if !matches!(fs::symlink_metadata(&source), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(busy());
        }
        Ok(())
    }
}

/// Preserve the Windows copy engine, including when fast copying is disabled.
/// Cross-drive moves become copies until the final name has been committed.
/// Keep same-server moves, duplicates, link semantics and paired web pages
/// with the shell. It must pick the final name of a duplicate itself.
pub(super) fn engine(
    op: &SettledOp,
    progress: &OpProgress,
    mut run: impl FnMut(&SettledOp) -> Run,
) -> Option<Run> {
    let (FileOp::Copy { dest, .. } | FileOp::Move { dest, .. }) = &op.op else {
        return None;
    };
    if !on_share(dest) {
        return None;
    }
    let mut pending = Vec::new();
    let mut items = Vec::new();
    let mut rest = Vec::new();
    for item in &op.items {
        let eligible = !is_page(item) && (!op.is_move() || !on_share(&item.source));
        let Some((target, before)) = item.target().filter(|_| eligible).and_then(|target| {
            let meta = fs::symlink_metadata(verbatim(&item.source)).ok()?;
            (plain(&meta) && (!meta.is_dir() || item.landing != Landing::Replaces))
                .then_some((target, meta))
        }) else {
            rest.push(item.clone());
            continue;
        };
        let temp = match name() {
            Ok(temp) => temp,
            Err(e) => return Some((Err(e.into()), EngineUndo::Recorded(None))),
        };
        pending.push(Pending {
            input: item,
            target,
            temp: item.folder.join(&temp),
            before,
        });
        items.push(Placed {
            source: item.source.clone(),
            folder: item.folder.clone(),
            landing: Landing::Renamed(temp),
        });
    }
    if pending.is_empty() {
        return None;
    }
    let sources = items.iter().map(|x| x.source.clone()).collect();
    let stage = SettledOp {
        items,
        drop_properties: op.drop_properties,
        ..SettledOp::plain(FileOp::Copy {
            sources,
            dest: dest.clone(),
        })
    };
    let (result, undo) = finish(op, progress, pending, run(&stage));
    if !rest.is_empty()
        && matches!(
            result,
            Ok(OpOutcome::Done) | Err(PlatformError::Items { .. })
        )
    {
        let (next, more) = run(&op.with_items(rest));
        Some((and_then(result, next), undo.and(more)))
    } else {
        Some((result, undo))
    }
}

/// Translate only confirmed final names into undo actions.
fn finish(
    op: &SettledOp,
    progress: &OpProgress,
    pending: Vec<Pending<'_>>,
    (result, undo): Run,
) -> Run {
    let guard = super::Guard::new(op.replaced.clone());
    let created: HashSet<_> = match undo {
        EngineUndo::Recorded(Some(Undo::Remove(files))) => files.into_iter().collect(),
        _ => HashSet::new(),
    };
    let mut failed = Vec::new();
    let mut copies = Vec::new();
    let mut moves = Vec::new();
    for file in pending {
        progress.wait_if_paused();
        // Existence and length alone are never proof of a completed copy.
        if !created.contains(&file.temp) {
            if matches!(result, Ok(OpOutcome::Done)) {
                failed.push(ItemFailure::new(
                    file.input.source.clone(),
                    FailReason::StillBusy,
                    String::new(),
                ));
            }
            continue;
        }
        // Windows announces the root before it has copied the children.
        if file.before.is_dir() && !matches!(result, Ok(OpOutcome::Done)) {
            failed.push(ItemFailure::new(
                file.input.source.clone(),
                FailReason::StillBusy,
                String::new(),
            ));
            continue;
        }
        if let Err(e) = file.publish(&guard, progress) {
            if file.before.is_file() {
                let _ = fs::remove_file(verbatim(&file.temp));
            }
            failed.push(e);
        } else if op.is_move() {
            if let Err(e) = file.retire(&created, progress) {
                failed.push(e);
                continue;
            }
            let from = &file.input.source;
            if let (Some(parent), Some(name)) = (from.parent(), from.file_name()) {
                moves.push(PutBack {
                    now: file.target.to_string_lossy().into_owned(),
                    parent: parent.to_path_buf(),
                    name: name.to_string_lossy().into_owned(),
                });
            }
        } else {
            copies.push(file.target);
        }
    }
    let undo = EngineUndo::Recorded(if op.is_move() {
        (!moves.is_empty()).then_some(Undo::PutBack(moves))
    } else {
        (!copies.is_empty()).then_some(Undo::Remove(copies))
    });
    let result = if progress.cancel.load(Ordering::Relaxed) && matches!(result, Ok(OpOutcome::Done))
    {
        Ok(OpOutcome::Cancelled)
    } else {
        with_failures(result, failed)
    };
    (result, undo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Seen;
    use tempfile::tempdir;

    #[test]
    fn a_preallocated_but_interrupted_copy_is_never_published() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("movie.mp4");
        let progress = OpProgress::default();
        let result = copy(&target, 1024, &progress, |temp| {
            assert_ne!(temp, target);
            fs::File::create_new(temp)?.set_len(1024)?;
            Err(ERROR_INVALID_DATA.to_hresult().into())
        });
        assert!(result.is_err());
        assert!(!target.exists());
    }

    #[test]
    fn a_new_destination_is_checked_at_commit_and_cancel_wins() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("frame.jpg");
        let p = OpProgress::default();
        assert!(
            copy(&target, 3, &p, |temp| {
                fs::write(temp, b"ab")?;
                Ok(())
            })
            .is_err()
        );
        assert!(!target.exists());
        assert!(
            copy(&target, 3, &p, |temp| {
                fs::write(temp, b"abc")?;
                fs::write(&target, b"taken")?;
                Ok(())
            })
            .is_err()
        );
        assert_eq!(fs::read(&target).unwrap(), b"taken");
        let to = dir.path().join("other.jpg");
        assert!(
            copy(&to, 3, &p, |temp| {
                fs::write(temp, b"abc")?;
                p.request_cancel();
                Ok(())
            })
            .is_err()
        );
        assert!(!to.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_approved_replacement_is_rechecked_after_staging() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("src");
        let target = dir.path().join("dst");
        let temp = dir.path().join(name().unwrap());
        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        let seen = Seen {
            path: target.clone(),
            size: 3,
            modified: target.metadata().unwrap().modified().ok(),
        };
        let item = Placed {
            source: source.clone(),
            landing: Landing::Replaces,
            folder: dir.path().to_path_buf(),
        };
        let file = Pending {
            input: &item,
            before: source.metadata().unwrap(),
            target: target.clone(),
            temp: temp.clone(),
        };
        fs::copy(&source, &temp).unwrap();
        let progress = OpProgress::default();
        fs::write(&target, b"someone else").unwrap();
        assert!(
            file.publish(&super::super::Guard::new(vec![seen]), &progress)
                .is_err()
        );
        assert_eq!(fs::read(&target).unwrap(), b"someone else");
        assert_eq!(fs::read(&source).unwrap(), b"new");
        assert_eq!(fs::read(&temp).unwrap(), b"new");
    }

    #[test]
    fn a_move_leaves_unrecorded_entries_in_the_source_tree() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        let tmp = dir.path().join(name().unwrap());
        let item = Placed {
            source: src.clone(),
            folder: dir.path().to_path_buf(),
            landing: Landing::Free,
        };
        for name in ["done", "unconfirmed"] {
            fs::write(src.join(name), b"bytes").unwrap();
            fs::copy(src.join(name), dst.join(name)).unwrap();
        }
        let file = Pending {
            input: &item,
            before: src.metadata().unwrap(),
            target: dst,
            temp: tmp.clone(),
        };
        let created = HashSet::from([tmp.join("done"), tmp]);
        assert!(file.retire(&created, &OpProgress::default()).is_err());
        assert!(!src.join("done").exists());
        assert_eq!(fs::read(src.join("unconfirmed")).unwrap(), b"bytes");
    }
}
