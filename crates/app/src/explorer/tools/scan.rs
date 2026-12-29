// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Read-only, cancellable traversal. Sizes are logical, never predicted savings.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Default)]
pub(super) struct Report {
    pub rows: Vec<Row>,
    pub skipped: usize,
    pub bytes: u64,
}
pub(super) struct Row {
    pub path: PathBuf,
    pub bytes: u64,
    pub group: usize,
    pub dir: bool,
}
fn check(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}
fn meta(path: &Path) -> io::Result<fs::Metadata> {
    let m = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
            return Err(io::ErrorKind::Unsupported.into());
        }
    }
    if !m.is_file() && !m.is_dir() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(m)
}
fn open(p: &Path, len: u64) -> io::Result<File> {
    let m = meta(p)?;
    if !m.is_file() || m.len() != len {
        return Err(io::ErrorKind::InvalidData.into());
    }
    File::open(p)
}
fn digest(path: &Path, len: u64, stop: &AtomicBool) -> io::Result<[u8; 32]> {
    let mut file = open(path, len)?;
    let mut buf = [0; 65536];
    let mut hash = Sha256::new();
    let mut got = 0;
    loop {
        check(stop)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        got += n as u64;
        hash.update(&buf[..n]);
    }
    if got != len {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(hash.finalize().into())
}
fn same(a: &Path, b: &Path, mut len: u64, stop: &AtomicBool) -> io::Result<bool> {
    let (mut a, mut b) = (open(a, len)?, open(b, len)?);
    let (mut x, mut y) = ([0; 32768], [0; 32768]);
    while len > 0 {
        check(stop)?;
        let n = len.min(32768) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        len -= n as u64;
    }
    Ok(a.read(&mut x)? == 0 && b.read(&mut y)? == 0)
}
pub(super) fn scan(root: &Path, duplicates: bool, stop: &AtomicBool) -> io::Result<Report> {
    let mut r = Report::default();
    let mut sizes = BTreeMap::<u64, Vec<PathBuf>>::new();
    meta(root)?;
    let mut todo = vec![(root.to_owned(), None::<usize>)];
    while let Some((p, parent)) = todo.pop() {
        check(stop)?;
        let entries = match meta(&p).and_then(|_| fs::read_dir(&p)) {
            Ok(d) => d,
            Err(e) if p == root => return Err(e),
            Err(_) => {
                r.skipped += 1;
                continue;
            }
        };
        for entry in entries {
            check(stop)?;
            let Ok(path) = entry.map(|e| e.path()) else {
                r.skipped += 1;
                continue;
            };
            let Ok(m) = meta(&path) else {
                r.skipped += 1;
                continue;
            };
            let ix = if duplicates {
                0
            } else {
                parent.unwrap_or_else(|| {
                    r.rows.push(Row {
                        path: path.clone(),
                        bytes: 0,
                        dir: m.is_dir(),
                        group: 0,
                    });
                    r.rows.len() - 1
                })
            };
            if m.is_dir() {
                todo.push((path, Some(ix)));
                continue;
            }
            let len = m.len();
            r.bytes = r.bytes.saturating_add(len);
            if duplicates {
                sizes.entry(len).or_default().push(path)
            } else {
                r.rows[ix].bytes = r.rows[ix].bytes.saturating_add(len)
            }
        }
    }
    if duplicates {
        let mut group = 0;
        for (len, files) in sizes.into_iter().rev() {
            check(stop)?;
            if files.len() < 2 {
                continue;
            }
            let mut hashes = BTreeMap::<[u8; 32], Vec<PathBuf>>::new();
            for p in files {
                check(stop)?;
                match digest(&p, len, stop) {
                    Ok(hash) => hashes.entry(hash).or_default().push(p),
                    Err(_) => r.skipped += 1,
                }
            }
            for mut paths in hashes.into_values().filter(|v| v.len() > 1) {
                paths.sort();
                let mut matched = false;
                for path in &paths[1..] {
                    check(stop)?;
                    match same(&paths[0], path, len, stop) {
                        Ok(true) => {
                            if !matched {
                                matched = true;
                                group += 1;
                                r.rows.push(Row {
                                    path: paths[0].clone(),
                                    bytes: len,
                                    group,
                                    dir: false,
                                })
                            }
                            r.rows.push(Row {
                                path: path.clone(),
                                bytes: len,
                                group,
                                dir: false,
                            });
                        }
                        _ => r.skipped += 1,
                    }
                }
            }
        }
    } else {
        r.rows
            .sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)))
    }
    check(stop)?;
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recursive_sizes_and_real_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::create_dir(p.join("child")).unwrap();
        for (n, data) in [
            ("a", "alpha"),
            ("child/b", "alpha"),
            ("c", "bravo"),
            ("d", "solo"),
        ] {
            fs::write(p.join(n), data).unwrap()
        }
        let stop = AtomicBool::new(false);
        let r = scan(p, false, &stop).unwrap();
        assert_eq!(r.bytes, 19);
        assert_eq!(r.rows.iter().find(|e| e.dir).unwrap().bytes, 5);
        let r = scan(p, true, &stop).unwrap();
        assert_eq!(r.rows.len(), 2);
        assert!(r.rows.iter().all(|e| e.group == 1 && e.bytes == 5));
        stop.store(true, Ordering::Release);
        assert!(scan(p, true, &stop).is_err());
    }
}
