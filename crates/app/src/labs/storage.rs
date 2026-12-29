// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Ratings belong to one profile. Only background jobs use the connection.
//! The UI reads bounded folder snapshots and posts misses without waiting on SQL.
#[cfg(feature="labs")]
pub(crate) mod bench;
mod sql;
#[cfg(test)]
mod tests;
use super::*;
use parking_lot::Mutex;
use sql::Connection;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Weak,
        atomic::{AtomicUsize, Ordering},
    },
};
pub(super) const ID: &str = "star-rating";
pub(super) type Names = HashMap<String, u8>;
pub(super) type Request = (Weak<Store>, PathBuf, u64);
pub(crate) struct Cached;
impl gpui::Global for Cached {}
#[derive(Default)]
struct Cache {
    epoch: u64,
    folders: VecDeque<(PathBuf, Arc<Names>)>,
    pending: BTreeSet<PathBuf>,
}
pub(super) struct Store {
    sql: Mutex<Connection>,
    cache: Mutex<Cache>,
    pub(super) count: AtomicUsize,
}
static STORES: crate::plugins::cache::Instances<Store> =
    crate::plugins::cache::Instances::new("Flutto rating folders", Store::discard);

impl Store {
    fn discard(&self) {
        // Do not wait for the SQLite worker. Its request carries the old generation.
        let old = {
            let mut cache = self.cache.lock();
            let old = std::mem::take(&mut *cache);
            cache.epoch = old.epoch.wrapping_add(1);
            old
        };
        drop(old);
    }

    fn new(dir: &Path, data: &mut Data) -> io::Result<Arc<Self>> {
        fs::create_dir_all(dir)?;
        let path = dir.join("ratings.sqlite3");
        let db = Connection::open(&path, !data.rating_db)?;
        if let Some(rows) = data.values.get(ID).filter(|v| !v.is_empty()) {
            let old = dir.join("data.json");
            let backup = dir.join("data.before-ratings-sqlite.json");
            let original = fs::read(&old)?;
            if !backup.try_exists()? {
                let mut file = fs::File::create_new(&backup)?;
                std::io::Write::write_all(&mut file, &original)?;
                file.sync_all()?;
            }
            if fs::read(&backup)? != original {
                return Err(io::Error::other(
                    "Ratings migration backup differs from current data",
                ));
            }
            db.transaction(|| {
                db.put(rows.iter().map(|(p, &v)| (p.as_path(), v)), true)?;
                for (p, &v) in rows {
                    if !(1..=5).contains(&v) || db.value(p)? != v {
                        return Err(io::Error::other("Rating migration conflict"));
                    }
                }
                Ok(())
            })?;
        }
        let count = db.count()?;
        data.values.remove(ID);
        data.rating_db = true;
        let store = Arc::new(Self {
            sql: Mutex::new(db),
            cache: Mutex::default(),
            count: AtomicUsize::new(count),
        });
        STORES.add(&store);
        Ok(store)
    }
    pub(super) fn attach(dir: &Path, data: &mut Data) -> io::Result<()> {
        if !data.enabled.contains(ID) {
            data.db = None;
            return Ok(());
        }
        if data.db.is_none() {
            let persist = !data.rating_db || data.values.contains_key(ID);
            let db = Self::new(dir, data)?;
            data.db = Some(db);
            // Only retire the legacy map after its transaction has committed and verified.
            if persist {
                save(dir, data)?;
            }
        }
        Ok(())
    }
    pub(super) fn read(&self, p: &Path) -> io::Result<u8> {
        self.sql.lock().value(p)
    }
    pub(super) fn load(&self, d: &Path) -> io::Result<Names> {
        self.sql.lock().folder(d)
    }
    pub(super) fn scan(&self, a: u8, b: u8, f: impl FnMut(PathBuf, u8) -> bool) -> io::Result<()> {
        self.sql.lock().scan(a, b, f)
    }
    #[cfg(any(test, feature = "labs"))]
    fn fill(&self, d: &Path) -> io::Result<()> {
        let epoch = self.cache.lock().epoch;
        self.fill_at(d, epoch)
    }
    fn fill_at(&self, d: &Path, epoch: u64) -> io::Result<()> {
        if self.cache.lock().epoch != epoch { return Ok(()); }
        let sql = self.sql.lock();
        let rows = sql.folder(d);
        let mut c = self.cache.lock();
        if c.epoch != epoch { return Ok(()); }
        c.pending.remove(d);
        let rows = Arc::new(rows?);
        c.folders.retain(|(p, _)| p != d);
        c.folders.push_front((d.into(), rows));
        while c.folders.len() > 16
            || (c.folders.len() > 4
                && c.folders.iter().map(|(_, m)| m.len()).sum::<usize>() > 16384)
        {
            c.folders.pop_back();
        }
        Ok(())
    }
    pub(super) fn cached(self: &Arc<Self>, d: &Path) -> Option<Arc<Names>> {
        if self.count.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let mut cache = self.cache.lock();
        if let Some((_, rows)) = cache.folders.iter().find(|(p, _)| p == d) {
            return Some(rows.clone());
        }
        if cache.pending.contains(d) {
            return None;
        }
        let sender = HOST.with_borrow(|h| h.loader.clone());
        if let Some(tx) = sender {
            if tx.try_send((Arc::downgrade(self), d.into(), cache.epoch)).is_ok() {
                cache.pending.insert(d.into());
            }
            return None;
        }
        // Headless unit tests do not have an application event loop.
        drop(cache);
        #[cfg(test)]
        {
            self.fill(d).ok()?;
            return self.cache.lock().folders.front().map(|(_, m)| m.clone());
        }
        #[cfg(not(test))]
        None
    }
    pub(super) fn value(self: &Arc<Self>, p: &Path) -> u8 {
        let dir = p.parent().unwrap_or(p);
        self.cached(dir)
            .and_then(|m| {
                m.get(p.file_name().and_then(|k| k.to_str()).unwrap_or_default())
                    .copied()
            })
            .unwrap_or(0)
    }
    pub(super) fn write(&self, items: &[(PathBuf, u8)], keep: bool) -> io::Result<()> {
        let db = self.sql.lock();
        let mut diff = 0isize;
        db.transaction(|| {
            if items.len() == 1 {
                let (p, v) = &items[0];
                let was = db.value(p)?;
                diff = (*v > 0) as isize - (was > 0) as isize;
            }
            db.put(items.iter().map(|(p, v)| (p.as_path(), *v)), keep)
        })?;
        if items.len() == 1 {
            self.count.fetch_add(diff as usize, Ordering::Relaxed);
        } else {
            self.count.store(db.count()?, Ordering::Relaxed);
        }
        let mut cache = self.cache.lock();
        if keep || items.len() > 256 {
            cache.folders.clear();
            return Ok(());
        }
        for (p, v) in items {
            let d = p.parent().unwrap_or(p);
            if let Some((_, names)) = cache.folders.iter_mut().find(|(dir, _)| dir == d) {
                let key = p.file_name().and_then(|k| k.to_str()).unwrap_or_default();
                if *v == 0 {
                    Arc::make_mut(names).remove(key);
                } else {
                    Arc::make_mut(names).insert(key.into(), *v);
                }
            }
        }
        Ok(())
    }
    pub(super) fn follow(
        &self,
        sources: &[PathBuf],
        batch: &crate::workspace::Renames,
    ) -> io::Result<bool> {
        if self.count.load(Ordering::Relaxed) == 0 {
            return Ok(false);
        }
        let db = self.sql.lock();
        let mut old = BTreeMap::new();
        for src in sources {
            db.under(src, |p, v| {
                if let Some(to) = batch.rebased(&p)
                    && to != p
                {
                    old.insert(p, (to, v));
                }
            })?;
        }
        if old.is_empty() {
            return Ok(false);
        }
        db.transaction(|| {
            db.put(old.keys().map(|p| (p.as_path(), 0)), false)?;
            db.put(old.values().map(|(p, v)| (p.as_path(), *v)), false)
        })?;
        self.cache.lock().folders.clear();
        self.count.store(db.count()?, Ordering::Relaxed);
        Ok(true)
    }
}
pub(super) fn install(cx: &mut App) {
    let (tx, rx) = flume::unbounded::<Request>();
    HOST.with_borrow_mut(|h| h.loader = Some(tx));
    cx.spawn(async move |cx| {
        while let Ok((weak, d, epoch)) = rx.recv_async().await {
            let Some(db) = weak.upgrade() else { continue };
            let job = db.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.fill_at(&d, epoch) })
                .await;
            if db.cache.lock().epoch != epoch { continue; }
            cx.update(|cx| {
                let active = HOST.with_borrow_mut(|h| {
                    if !h
                        .active
                        .data
                        .db
                        .as_ref()
                        .is_some_and(|a| Arc::ptr_eq(a, &db))
                    {
                        return false;
                    }
                    if let Err(err) = result {
                        h.active.errors = vec![err.to_string()];
                        return false;
                    }
                    h.revision = h.revision.wrapping_add(1);
                    true
                });
                if active {
                    cx.set_global(Cached);
                }
            });
        }
    })
    .detach();
}
