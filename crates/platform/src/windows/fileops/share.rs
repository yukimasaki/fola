// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! SMB writes use the final name from the outset. A preallocated file alone
//! never proves completion. For copy-based moves, only a confirmed copy can
//! authorize checking and then removing the corresponding source.

use std::collections::HashSet;
use std::fs;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use arke_core::failure::FailReason;
use arke_core::path::{key, verbatim};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_INVALID_DATA};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::core::Result as WinResult;

use super::engine::EngineUndo;
use super::perform::{and_then, is_page, with_failures};
use crate::error::PlatformError;
use crate::types::{
    FileOp, ItemFailure, Landing, OpOutcome, OpProgress, Placed, PutBack, SettledOp, Undo,
};
use crate::windows::fast_copy::on_share;

fn plain(meta: &fs::Metadata) -> bool {
    (meta.is_file() || meta.is_dir())
        && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
}

/// Only call after the copy API has confirmed completion.
pub(crate) fn check_target(
    target: &Path,
    size: Option<u64>,
    progress: &OpProgress,
) -> WinResult<()> {
    progress.wait_if_paused();
    if progress.cancel.load(Ordering::Relaxed) {
        return Err(ERROR_CANCELLED.to_hresult().into());
    }
    let meta = fs::symlink_metadata(target)?;
    if !plain(&meta) || meta.is_file().then_some(meta.len()) != size {
        return Err(ERROR_INVALID_DATA.to_hresult().into());
    }
    Ok(())
}

type Run = (Result<OpOutcome, PlatformError>, EngineUndo);

struct Pending<'a> {
    input: &'a Placed,
    target: PathBuf,
    before: fs::Metadata,
}

impl Pending<'_> {
    fn retire(&self, created: &HashSet<PathBuf>, progress: &OpProgress) -> Result<(), ItemFailure> {
        let src = &self.input.source;
        let busy = || ItemFailure::new(src.clone(), FailReason::Verification, String::new());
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
                        rel.as_os_str().is_empty() || created.contains(&self.target.join(rel))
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

/// Resolve mapped drives and mount points. Leave renames within one volume
/// with Windows, including a mapped drive and its equivalent UNC path.
fn volume(dir: &Path) -> Option<String> {
    let real = fs::canonicalize(verbatim(dir)).ok()?;
    crate::windows::fast_copy::volume_root(&real).map(|root| key(&root))
}

pub(super) fn engine(
    op: &SettledOp,
    progress: &OpProgress,
    mut run: impl FnMut(&SettledOp) -> Run,
) -> Option<Run> {
    let (FileOp::Copy { dest, .. } | FileOp::Move { dest, .. }) = &op.op else {
        return None;
    };
    let network = on_share(dest);
    let verifying = op.is_move() && progress.verify_move.load(Ordering::Relaxed);
    if !network && !verifying {
        return None;
    }
    let mut pending = Vec::new();
    let mut rest = Vec::new();
    let mut failed = Vec::new();
    let mut volumes = std::collections::HashMap::new();
    let mut root = |p: &Path| {
        volumes
            .entry(p.to_owned())
            .or_insert_with(|| volume(p))
            .clone()
    };
    for item in &op.items {
        if progress.cancel.load(Ordering::Relaxed) {
            return Some((Ok(OpOutcome::Cancelled), EngineUndo::Recorded(None)));
        }
        // Cross-volume moves used to remove their source in the shell.
        // Ask for a copy instead, preserving the user's landing and overwrite approval.
        let needs_copy = if !op.is_move() {
            !is_page(item)
        } else if verifying {
            let from = item.source.parent().and_then(&mut root);
            let to = root(&item.folder);
            !matches!((from, to), (Some(a), Some(b)) if a == b)
        } else {
            !on_share(&item.source) && !is_page(item)
        };
        let Some(target) = item.target().filter(|_| needs_copy) else {
            rest.push(item.clone());
            continue;
        };
        let before = match fs::symlink_metadata(verbatim(&item.source)) {
            Ok(m) => m,
            Err(e) => {
                failed.push(ItemFailure::io(item.source.clone(), &e));
                continue;
            }
        };
        if !plain(&before) || (before.is_dir() && item.landing == Landing::Replaces) {
            // Link moves must retain shell semantics; never walk their targets.
            rest.push(item.clone());
            continue;
        }
        pending.push(Pending {
            input: item,
            target,
            before,
        });
    }
    if pending.is_empty() && failed.is_empty() {
        return None;
    }
    let (result, undo) = if pending.is_empty() {
        (Ok(OpOutcome::Done), EngineUndo::Recorded(None))
    } else {
        let mut direct = op.with_items(pending.iter().map(|f| f.input.clone()).collect());
        direct.op = FileOp::Copy {
            sources: direct.items.iter().map(|x| x.source.clone()).collect(),
            dest: dest.clone(),
        };
        direct.emptied.clear();
        finish(op, progress, pending, run(&direct))
    };
    let result = with_failures(result, failed);
    if !rest.is_empty()
        && !progress.cancel.load(Ordering::Relaxed)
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
    let created: HashSet<_> = match undo {
        EngineUndo::Recorded(Some(Undo::Remove(files))) => files.into_iter().collect(),
        _ => HashSet::new(),
    };
    let mut failed = Vec::new();
    let mut copies = Vec::new();
    let mut moves = Vec::new();
    for file in pending {
        progress.wait_if_paused();
        if progress.cancel.load(Ordering::Relaxed)
            || !matches!(
                result,
                Ok(OpOutcome::Done) | Err(PlatformError::Items { .. })
            )
        {
            break;
        }
        // Existence and length alone are never proof of a completed copy.
        if !created.contains(&file.target) {
            if matches!(result, Ok(OpOutcome::Done)) {
                failed.push(ItemFailure::new(
                    file.input.source.clone(),
                    FailReason::Verification,
                    String::new(),
                ));
            }
            continue;
        }
        // Windows announces the root before it has copied the children.
        if file.before.is_dir() && !matches!(result, Ok(OpOutcome::Done)) {
            failed.push(ItemFailure::new(
                file.input.source.clone(),
                FailReason::Verification,
                String::new(),
            ));
            continue;
        }
        if !op.is_move() {
            let size = file.before.is_file().then_some(file.before.len());
            if let Err(error) = check_target(&verbatim(&file.target), size, progress) {
                log::warn!("copy not confirmed: {error}");
                failed.push(ItemFailure::new(
                    file.input.source.clone(),
                    FailReason::Verification,
                    String::new(),
                ));
                continue;
            }
            copies.push(file.target);
        } else {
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
        }
    }
    progress.verifying.store(false, Ordering::Relaxed);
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
    use tempfile::tempdir;

    fn moving(src: &Path, dst: &Path) -> SettledOp {
        SettledOp::unchecked(FileOp::Move {
            sources: vec![src.to_owned()],
            dest: dst.to_owned(),
        })
    }
    fn recorded(target: &Path) -> Run {
        (
            Ok(OpOutcome::Done),
            EngineUndo::Recorded(Some(Undo::Remove(vec![target.to_owned()]))),
        )
    }
    fn pending(op: &SettledOp) -> Vec<Pending<'_>> {
        let input = &op.items[0];
        vec![Pending {
            input,
            before: input.source.metadata().unwrap(),
            target: input.target().unwrap(),
        }]
    }
    #[test]
    fn cancellation_during_retirement_keeps_the_source_even_with_an_empty_comparison() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        fs::write(&src, b"abc").unwrap();
        fs::copy(&src, &dst).unwrap();
        let progress = OpProgress::default();
        progress.verify_move.store(true, Ordering::Relaxed);
        progress.request_cancel();
        let kept = super::super::long_retry::remove_copied(
            &src,
            &dst,
            &src.metadata().unwrap(),
            &progress,
        );
        assert!(kept.is_err());
        assert_eq!(fs::read(src).unwrap(), b"abc");
    }

    #[test]
    fn preallocated_or_skipped_is_not_a_finished_move() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let src = dir.path().join("movie.mp4");
        fs::write(&src, b"abc").unwrap();
        let op = moving(&src, &dest);
        let target = op.items[0].target().unwrap();
        fs::File::create_new(&target).unwrap().set_len(3).unwrap();
        let p = OpProgress::default();
        let (r, u) = finish(
            &op,
            &p,
            pending(&op),
            (Ok(OpOutcome::Done), EngineUndo::Recorded(None)),
        );
        assert!(r.is_err() && u.recorded().is_none());
        assert!(src.exists());
        assert!(check_target(&target, Some(4), &p).is_err());
        p.request_cancel();
        assert!(check_target(&target, Some(3), &p).is_err());
        let (r, u) = finish(&op, &p, pending(&op), recorded(&target));
        assert!(matches!(r, Ok(OpOutcome::Cancelled)) && u.recorded().is_none());
        assert!(src.exists());
    }
    #[test]
    fn move_verification_checks_equal_size_and_equal_time_before_deleting() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let src = dir.path().join("frame.jpg");
        fs::write(&src, b"abc").unwrap();
        let op = moving(&src, &dest);
        let target = op.items[0].target().unwrap();
        fs::write(&target, b"abd").unwrap();
        fs::File::options()
            .write(true)
            .open(&target)
            .unwrap()
            .set_modified(src.metadata().unwrap().modified().unwrap())
            .unwrap();
        assert_eq!(
            src.metadata().unwrap().modified().unwrap(),
            target.metadata().unwrap().modified().unwrap()
        );
        let p = OpProgress::default();
        p.verify_move.store(true, Ordering::Relaxed);
        let (r, u) = finish(&op, &p, pending(&op), recorded(&target));
        assert!(
            matches!(r,Err(PlatformError::Items { failed }) if failed[0].reason==FailReason::Verification)
        );
        assert!(u.recorded().is_none());
        assert_eq!(fs::read(&src).unwrap(), b"abc");
        assert!(!p.verifying.load(Ordering::Relaxed));
        fs::copy(&src, &target).unwrap();
        let (r, u) = finish(&op, &p, pending(&op), recorded(&target));
        assert!(matches!(r, Ok(OpOutcome::Done)));
        assert!(matches!(u.recorded(),Some(Undo::PutBack(v)) if v.len()==1));
        assert!(!src.exists());
        assert_eq!(fs::read(&target).unwrap(), b"abc");
    }
    #[test]
    fn a_move_leaves_unrecorded_entries_in_the_source_tree() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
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
            target: dst.clone(),
        };
        let created = HashSet::from([dst.join("done"), dst]);
        assert!(file.retire(&created, &OpProgress::default()).is_err());
        assert!(!src.join("done").exists());
        assert_eq!(fs::read(src.join("unconfirmed")).unwrap(), b"bytes");
    }
    #[test]
    fn changed_source_and_incomplete_transfer_are_never_retired() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let src = dir.path().join("src");
        fs::write(&src, b"first").unwrap();
        let op = moving(&src, &dest);
        let target = op.items[0].target().unwrap();
        let before = pending(&op);
        fs::copy(&src, &target).unwrap();
        fs::write(&src, b"changed").unwrap();
        let p = OpProgress::default();
        let (r, u) = finish(&op, &p, before, recorded(&target));
        assert!(r.is_err() && u.recorded().is_none());
        assert_eq!(fs::read(&src).unwrap(), b"changed");
        assert!(engine(&op, &p, |_| panic!("unexpected copy")).is_none());
        p.verify_move.store(true, Ordering::Relaxed);
        assert!(engine(&op, &p, |_| panic!("same volume should rename")).is_none());
    }
}
