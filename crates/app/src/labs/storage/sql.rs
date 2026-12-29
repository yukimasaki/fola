// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Ratings schema and queries. Keep non-Unicode paths out of the text index.
pub(super) use crate::sqlite::Connection;
use crate::sqlite::{Statement, text};
use std::{
    io::Result,
    path::{Path, PathBuf},
};
fn parts(p: &Path) -> Result<(&str, &str)> {
    match (p.parent(), p.file_name()) {
        (Some(d), Some(n)) => Ok((text(d)?, text(Path::new(n))?)),
        _ => Ok((text(p)?, "")),
    }
}
impl Statement<'_> {
    fn execute(&self, p: &Path, n: u8) -> Result<()> {
        let (d, k) = parts(p)?;
        if n == 0 {
            self.args(&[d, k])?;
        } else {
            self.args(&[d, k, &n.to_string()])?;
        }
        self.next()?;
        Ok(())
    }
}
impl Connection {
    pub(super) fn open(path: &Path, create: bool) -> Result<Self> {
        let db = Self::connect(path, create)?;
        for q in [
            "PRAGMA busy_timeout=3000",
            "PRAGMA journal_mode=WAL",
            "PRAGMA synchronous=FULL",
            "PRAGMA cache_size=-256",
            "PRAGMA mmap_size=0",
        ] {
            db.exec(q)?
        }
        if create {
            db.exec("CREATE TABLE IF NOT EXISTS r(dir TEXT NOT NULL,name TEXT NOT NULL,v INTEGER NOT NULL CHECK(v BETWEEN 1 AND 5),PRIMARY KEY(dir,name)) WITHOUT ROWID")?;
            db.exec("CREATE INDEX IF NOT EXISTS stars ON r(v)")?;
        }
        db.stmt("SELECT dir,name,v FROM r LIMIT 0")?;
        Ok(db)
    }
    pub(super) fn count(&self) -> Result<usize> {
        let s = self.stmt("SELECT count(*) FROM r")?;
        s.next()?;
        Ok(s.number(0) as usize)
    }
    pub(super) fn value(&self, p: &Path) -> Result<u8> {
        let (d, k) = parts(p)?;
        let s = self.stmt("SELECT v FROM r WHERE dir=? AND name=?")?;
        s.args(&[d, k])?;
        Ok(if s.next()? { s.number(0) as u8 } else { 0 })
    }
    pub(super) fn put<'a>(
        &self,
        items: impl Iterator<Item = (&'a Path, u8)>,
        keep: bool,
    ) -> Result<()> {
        let add = self.stmt(if keep {
            "INSERT INTO r VALUES(?,?,?) ON CONFLICT(dir,name) DO NOTHING"
        } else {
            "INSERT INTO r VALUES(?,?,?) ON CONFLICT(dir,name) DO UPDATE SET v=excluded.v"
        })?;
        let del = self.stmt("DELETE FROM r WHERE dir=? AND name=?")?;
        for (p, v) in items {
            if v == 0 {
                del.execute(p, v)?
            } else {
                add.execute(p, v)?
            }
        }
        Ok(())
    }
    pub(super) fn folder(&self, d: &Path) -> Result<super::Names> {
        let s = self.stmt("SELECT name,v FROM r WHERE dir=?")?;
        s.args(&[text(d)?])?;
        let mut out = super::Names::new();
        while s.next()? {
            out.insert(s.string(0)?, s.number(1) as u8);
        }
        Ok(out)
    }
    pub(super) fn scan(
        &self,
        lo: u8,
        hi: u8,
        mut visit: impl FnMut(PathBuf, u8) -> bool,
    ) -> Result<()> {
        let s = self.stmt("SELECT dir,name,v FROM r WHERE v BETWEEN ? AND ?")?;
        s.args(&[&lo.to_string(), &hi.to_string()])?;
        while s.next()? {
            let mut p = PathBuf::from(s.string(0)?);
            let k = s.string(1)?;
            if !k.is_empty() {
                p.push(k);
            }
            if !visit(p, s.number(2) as u8) {
                break;
            }
        }
        Ok(())
    }
    pub(super) fn under(&self, from: &Path, mut visit: impl FnMut(PathBuf, u8)) -> Result<()> {
        let (d, k) = parts(from)?;
        let src = text(from)?;
        let mut low = src.to_string();
        if !low.ends_with('\\') {
            low.push('\\');
        }
        let high = format!("{}]", low.trim_end_matches('\\'));
        let s = self.stmt(
            "SELECT dir,name,v FROM r WHERE (dir=? AND name=?) OR dir=? OR (dir>=? AND dir<?)",
        )?;
        s.args(&[d, k, src, &low, &high])?;
        while s.next()? {
            let mut p = PathBuf::from(s.string(0)?);
            let k = s.string(1)?;
            if !k.is_empty() {
                p.push(k);
            }
            visit(p, s.number(2) as u8);
        }
        Ok(())
    }
}
