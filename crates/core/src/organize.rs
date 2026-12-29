// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Planning, non-overwriting moves and inverse operations for the folder organizer.
//! This module does blocking I/O. Run only on a worker, including for UNC paths.
mod rules;
pub use rules::Rule;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Folder operation chosen by the user.
pub enum Mode {
    /// Move the immediate children up one level.
    Unwrap,
    /// Collect files inside each root separately.
    Gather,
    /// Promote leaf directories and retain intermediate files in place.
    Leaves,
    /// Apply a manually reviewed plan.
    Rules,
}

impl Mode {
    /// Stable shortcut identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Unwrap => "folder_unwrap",
            Self::Gather => "folder_gather",
            Self::Leaves => "folder_leaves",
            Self::Rules => "folder_rules",
        }
    }
    /// Command translation key.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unwrap => "cmd.folder_unwrap",
            Self::Gather => "cmd.folder_gather",
            Self::Leaves => "cmd.folder_leaves",
            Self::Rules => "tools.rules",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    dir: bool,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
    size: u64,
}
fn inspect(p: &Path) -> io::Result<Stamp> {
    let m = fs::symlink_metadata(p)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if m.file_attributes() & 0x400 != 0 {
            return Err(io::ErrorKind::Unsupported.into());
        }
    }
    if !(m.is_dir() || m.is_file()) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(Stamp {
        dir: m.is_dir(),
        created: m.created().ok(),
        modified: m.modified().ok(),
        size: m.len(),
    })
}

fn check_dir(dir: &Path) -> io::Result<()> {
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for p in dir.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if !inspect(p)?.dir {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    Ok(())
}
fn changed() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn unused(p: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
        Ok(_) => Ok(false),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Transfer {
    from: PathBuf,
    to: PathBuf,
    stamp: Stamp,
}
#[derive(Debug, Clone, PartialEq, Eq)]
/// Immutable preview, also used as the undo record.
pub struct Plan {
    /// Selected operation.
    pub mode: Mode,
    roots: Vec<PathBuf>,
    moves: Vec<Transfer>,
    create: Vec<PathBuf>,
    rules: Vec<Rule>,
    remove: Vec<PathBuf>,
    /// Number of generated alternate names.
    pub conflicts: usize,
}
#[derive(Default)]
struct Names {
    reserved: HashSet<String>,
    next: HashMap<String, u32>,
}
impl Names {
    fn destination(&mut self, parent: &Path, source: &Path, dir: bool) -> io::Result<PathBuf> {
        let file = source.file_name().ok_or_else(changed)?;
        let name = file.to_str().ok_or_else(changed)?;
        let mut path = parent.join(file);
        let stem = if dir {
            name
        } else {
            source
                .file_stem()
                .and_then(|v| v.to_str())
                .ok_or_else(changed)?
        };
        let ext = &name[stem.len()..];
        loop {
            let key = path.to_str().ok_or_else(changed)?.to_lowercase();
            if self.reserved.insert(key) && unused(&path)? {
                return Ok(path);
            }
            let n = self
                .next
                .entry(parent.join(file).to_string_lossy().to_lowercase())
                .or_insert(1);
            *n += 1;
            path = parent.join(format!("{stem} ({n}){ext}"));
        }
    }
}
impl Plan {
    /// Inspect selected sibling directories without modifying them.
    pub fn build(mode: Mode, mut roots: Vec<PathBuf>) -> io::Result<Self> {
        if mode == Mode::Rules {
            return Err(changed());
        }
        roots.sort();
        let parent = roots
            .first()
            .and_then(|r| r.parent())
            .ok_or_else(changed)?
            .to_owned();
        check_dir(&parent)?;
        let mut seen = HashSet::new();
        let mut plan = Self {
            mode,
            roots: roots.clone(),
            moves: Vec::new(),
            create: Vec::new(),
            rules: Vec::new(),
            remove: Vec::new(),
            conflicts: 0,
        };
        let mut names = Names::default();
        for root in roots {
            if root.parent() != Some(&parent)
                || !seen.insert(root.to_string_lossy().to_lowercase())
                || !inspect(&root)?.dir
            {
                return Err(changed());
            }
            let target = if mode == Mode::Gather { &root } else { &parent };
            plan.visit(&root, target, 0, &mut names)?;
        }
        Ok(plan)
    }

    // True if this directory is removed or moved away. A file at an intermediate
    // level keeps its own directory, and every parent needed to reach it, in place.
    fn visit(
        &mut self,
        dir: &Path,
        target: &Path,
        depth: usize,
        names: &mut Names,
    ) -> io::Result<bool> {
        if depth > 256 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut entries = fs::read_dir(dir)?
            .map(|e| {
                let p = e?.path();
                let meta = inspect(&p)?;
                Ok((p, meta))
            })
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        if self.mode == Mode::Leaves && !entries.iter().any(|(_, m)| m.dir) {
            if depth == 0 {
                return Ok(false);
            }
            self.add(dir, target, inspect(dir)?, names)?;
            return Ok(true);
        }
        let mut empty = true;
        for (path, stamp) in entries {
            match self.mode {
                Mode::Unwrap => self.add(&path, target, stamp, names)?,
                _ if stamp.dir => empty &= self.visit(&path, target, depth + 1, names)?,
                Mode::Gather if depth != 0 => self.add(&path, target, stamp, names)?,
                _ => empty = false,
            }
        }
        if empty && !(self.mode == Mode::Gather && depth == 0) {
            self.remove.push(dir.to_owned());
            return Ok(true);
        }
        Ok(false)
    }
    fn add(
        &mut self,
        from: &Path,
        parent: &Path,
        stamp: Stamp,
        names: &mut Names,
    ) -> io::Result<()> {
        let to = names.destination(parent, from, stamp.dir)?;
        self.conflicts += usize::from(from.file_name() != to.file_name());
        self.moves.push(Transfer {
            from: from.to_owned(),
            to,
            stamp,
        });
        Ok(())
    }
    /// Count selected roots.
    pub fn selected(&self) -> usize {
        self.roots.len()
    }
    /// Count moves, counting a whole folder as one item.
    pub fn moved(&self) -> usize {
        self.moves.len()
    }
    /// Count directories to remove if empty.
    pub fn removed(&self) -> usize {
        self.remove.len()
    }
    /// Containing directory shared by the selection.
    pub fn parent(&self) -> Option<&Path> {
        if self.mode == Mode::Rules {
            return Some(&self.roots[0]);
        }
        self.roots.first()?.parent()
    }
    /// First name change for the confirmation dialog.
    pub fn example(&self) -> Option<String> {
        self.moves
            .iter()
            .find(|m| m.from.file_name() != m.to.file_name())
            .map(|m| {
                format!(
                    "{} → {}",
                    m.from.file_name().unwrap_or_default().to_string_lossy(),
                    m.to.file_name().unwrap_or_default().to_string_lossy()
                )
            })
    }
    /// Apply or undo this plan, compensating completed steps on failure.
    pub fn run(&self, undo: bool) -> Result<(), Failure> {
        let mut journal = Vec::new();
        let result = self.execute(undo, &mut journal);
        result.map_err(|error| {
            let mut incomplete = false;
            for step in journal.into_iter().rev() {
                if let Err(e) = step.perform() {
                    log::error!("Organizer rollback failed: {e}");
                    incomplete = true;
                }
            }
            Failure { error, incomplete }
        })
    }
    fn execute<'a>(&'a self, undo: bool, journal: &mut Vec<Step<'a>>) -> io::Result<()> {
        if undo {
            check_dir(self.parent().ok_or_else(changed)?)?;
            for dir in &self.remove {
                if !unused(dir)? {
                    return Err(changed());
                }
            }
            for m in &self.moves {
                if !unused(&m.from)? || inspect(&m.to)? != m.stamp {
                    return Err(changed());
                }
            }
            for dir in self.remove.iter().rev() {
                Step::Create(dir).perform()?;
                journal.push(Step::Remove(dir));
            }
        } else if self.mode == Mode::Rules {
            if &Self::for_rules(&self.roots[0], self.rules.clone())? != self {
                return Err(changed());
            }
            for dir in &self.create {
                Step::Create(dir).perform()?;
                journal.push(Step::Remove(dir));
            }
        } else if &Self::build(self.mode, self.roots.clone())? != self {
            return Err(changed());
        }
        for m in &self.moves {
            let (from, to) = if undo {
                (&m.to, &m.from)
            } else {
                (&m.from, &m.to)
            };
            Step::Move(from, to, &m.stamp).perform()?;
            journal.push(Step::Move(to, from, &m.stamp));
        }
        if undo {
            for dir in self.create.iter().rev() {
                Step::Remove(dir).perform()?;
                journal.push(Step::Create(dir));
            }
        } else {
            for dir in &self.remove {
                Step::Remove(dir).perform()?;
                journal.push(Step::Create(dir));
            }
        }
        Ok(())
    }
}
#[derive(Debug)]
/// Operation failure and rollback status.
pub struct Failure {
    /// Cause of the original failure.
    pub error: io::Error,
    /// At least one compensating action failed.
    pub incomplete: bool,
}
enum Step<'a> {
    Create(&'a Path),
    Remove(&'a Path),
    Move(&'a Path, &'a Path, &'a Stamp),
}
impl Step<'_> {
    fn perform(self) -> io::Result<()> {
        match self {
            Self::Create(p) => {
                check_dir(p.parent().ok_or_else(changed)?)?;
                fs::create_dir(p)
            }
            Self::Remove(p) => {
                check_dir(p)?;
                fs::remove_dir(p)
            }
            Self::Move(a, b, stamp) => {
                check_dir(a.parent().ok_or_else(changed)?)?;
                check_dir(b.parent().ok_or_else(changed)?)?;
                if &inspect(a)? != stamp {
                    return Err(changed());
                }
                move_new(a, b)
            }
        }
    }
}

#[cfg(windows)]
fn move_new(a: &Path, b: &Path) -> io::Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW},
        core::PCWSTR,
    };
    let a = crate::wide::wide(a);
    let b = crate::wide::wide(b);
    // SAFETY: both buffers are NUL-terminated and live for this call. Flags zero
    // prohibits replacing the target and prohibits fallback to copy-and-delete.
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }
        .map_err(io::Error::from)
}

#[cfg(target_os = "linux")]
fn move_new(a: &Path, b: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt as _};
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: both paths are valid for the duration of the syscall.
    let r = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
fn move_new(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    fn file(p: &Path, name: &str) {
        let path = p.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }
    #[test]
    fn unwrap_batch_and_restore() {
        let t = tempdir().unwrap();
        let p = t.path();
        for n in ["a/x.jpg", "a/b/c/d", "e/x.jpg", "x.jpg"] {
            file(p, n)
        }
        let plan = Plan::build(Mode::Unwrap, vec![p.join("a"), p.join("e")]).unwrap();
        assert_eq!((plan.moved(), plan.removed(), plan.conflicts), (3, 2, 2));
        plan.run(false).unwrap();
        assert!(p.join("b/c/d").is_file());
        assert!(!p.join("a").exists());
        assert_eq!(fs::read_to_string(p.join("x.jpg")).unwrap(), "x.jpg");
        assert_eq!(fs::read_to_string(p.join("x (3).jpg")).unwrap(), "e/x.jpg");
        plan.run(true).unwrap();
        for n in ["a/x.jpg", "a/b/c/d", "e/x.jpg", "x.jpg"] {
            assert_eq!(fs::read_to_string(p.join(n)).unwrap(), n);
        }
    }
    #[test]
    fn gather_keeps_separate_roots() {
        let t = tempdir().unwrap();
        let p = t.path();
        for n in ["a/x", "a/b/c/x", "d/b/c/x"] {
            file(p, n)
        }
        let plan = Plan::build(Mode::Gather, vec![p.join("a"), p.join("d")]).unwrap();
        plan.run(false).unwrap();
        assert!(p.join("a/x (2)").exists() && p.join("d/x").exists() && !p.join("x").exists());
        assert!(!p.join("d/b").exists());
        plan.run(true).unwrap();
        assert!(p.join("a/b/c/x").exists() && p.join("d/b/c/x").exists());
    }
    #[test]
    fn leaves_keep_intermediate_files() {
        let t = tempdir().unwrap();
        let p = t.path();
        for n in ["a/b/c/x", "a/d/y", "a/b/keep", "e/z"] {
            file(p, n)
        }
        fs::create_dir(p.join("a/empty")).unwrap();
        let plan = Plan::build(Mode::Leaves, vec![p.join("a"), p.join("e")]).unwrap();
        plan.run(false).unwrap();
        assert!(p.join("empty").is_dir() && p.join("c/x").exists() && p.join("d/y").exists());
        assert!(p.join("a/b/keep").exists() && p.join("e/z").exists());
        plan.run(true).unwrap();
        assert!(p.join("a/b/c/x").exists() && p.join("a/empty").is_dir());
    }
    #[test]
    fn stale_plans_and_undo_do_not_overwrite() {
        let t = tempdir().unwrap();
        let p = t.path();
        file(p, "a/b/x");
        let plan = Plan::build(Mode::Gather, vec![p.join("a")]).unwrap();
        file(p, "a/x");
        assert!(plan.run(false).is_err());
        assert!(p.join("a/b/x").exists());
        let plan = Plan::build(Mode::Gather, vec![p.join("a")]).unwrap();
        plan.run(false).unwrap();
        file(p, "a/b/new");
        assert!(plan.run(true).is_err());
        assert!(p.join("a/b/new").exists());
        assert!(p.join("a/x (2)").exists());
    }
    #[test]
    fn no_overwrite_and_empty_only() {
        let t = tempdir().unwrap();
        let p = t.path();
        file(p, "a/b");
        file(p, "b");
        assert!(move_new(&p.join("a/b"), &p.join("b")).is_err());
        assert!(Step::Remove(&p.join("a")).perform().is_err());
        assert_eq!(fs::read_to_string(p.join("b")).unwrap(), "b");
        assert!(Plan::build(Mode::Gather, vec![p.join("a"), p.join("a/b")]).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn locked_second_file_rolls_back_first() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let t = tempdir().unwrap();
        let p = t.path();
        file(p, "a/x");
        file(p, "a/y");
        let plan = Plan::build(Mode::Unwrap, vec![p.join("a")]).unwrap();
        let _busy = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(p.join("a/y"))
            .unwrap();
        assert!(!plan.run(false).unwrap_err().incomplete);
        assert!(p.join("a/x").is_file() && !p.join("x").exists());
    }
}
