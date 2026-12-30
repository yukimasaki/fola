// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Shared, disposable Windows thumbnail store. Only the lookup token, approximate
//! age and ciphertext length are visible to SQLite. Never fall back to plaintext.
use crate::sqlite::Connection;
use arke_core::thumb_cache::SharedDisk;
use parking_lot::{Mutex, RwLock};
use std::collections::HashSet;

// A bounded scheduling hint so local hits do not queue behind the SMB read
// throttle. Never consult SQLite on the UI thread. Full tokens and GCM are
// checked in the worker even if another process has evicted an entry.
const MAX_HINTS: usize = 65536;
struct Hints {
    key: hmac::Key,
    set: HashSet<[u8; 8]>,
}
impl Hints {
    fn load(db: &Open) -> Result<Self> {
        let mut set = HashSet::new();
        let q = db
            .db
            .stmt("SELECT substr(token,1,8) FROM images LIMIT 65536")?;
        while q.next()? {
            if let Ok(token) = q.blob(0, 8)?.try_into() {
                set.insert(token);
            }
        }
        Ok(Self {
            key: db.lookup.clone(),
            set,
        })
    }
    fn token(&self, key: &[u8]) -> [u8; 8] {
        let mut prefix = [0; 8];
        prefix.copy_from_slice(&hmac::sign(&self.key, key).as_ref()[..8]);
        prefix
    }
}
use ring::{
    aead, hmac,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs,
    io::{self, Result},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};
use zeroize::{Zeroize, Zeroizing};

const LIMIT: usize = 8 << 20;
const UNKNOWN: u64 = u64::MAX;
fn invalid() -> io::Error {
    io::Error::other("thumbnail cache unavailable")
}

pub(crate) fn protect(input: &[u8], seal: bool) -> Result<Zeroizing<Vec<u8>>> {
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(io::Error::other)?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    use std::ptr::{null, null_mut};
    let ok = if seal {
        // SAFETY: input is read-only. DPAPI allocates output under the current user.
        unsafe {
            CryptProtectData(
                &raw const src,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut out,
            )
        }
    } else {
        // SAFETY: the input buffer is live. No description or optional data is requested.
        unsafe {
            CryptUnprotectData(
                &raw const src,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful call gave us exclusive ownership of cbData bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let copy = Zeroizing::new(bytes.to_vec());
    bytes.zeroize();
    // SAFETY: release the DPAPI allocation once, after its final use.
    unsafe { LocalFree(out.pbData.cast()) };
    Ok(copy)
}
struct Open {
    db: Connection,
    cipher: aead::LessSafeKey,
    lookup: hmac::Key,
}

impl Open {
    fn new(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let db = Connection::connect(&dir.join("cache.db"), true)?;
        for q in [
            "PRAGMA busy_timeout=500",
            "PRAGMA trusted_schema=OFF",
            "PRAGMA auto_vacuum=INCREMENTAL",
            "PRAGMA journal_mode=WAL",
            "PRAGMA synchronous=NORMAL",
            "PRAGMA cache_size=-512",
            "PRAGMA wal_autocheckpoint=256",
            "PRAGMA journal_size_limit=1048576",
        ] {
            db.exec(q)?;
        }
        // One transaction elects a single key even on simultaneous first use.
        let keys = db.transaction(|| {
            db.exec("CREATE TABLE IF NOT EXISTS secret(
                id INTEGER PRIMARY KEY CHECK(id=1), wrapped BLOB NOT NULL)")?;
            db.exec("CREATE TABLE IF NOT EXISTS images(
                token BLOB PRIMARY KEY, body BLOB NOT NULL, age INTEGER NOT NULL)")?;
            db.exec("CREATE INDEX IF NOT EXISTS by_age ON images(age)")?;
            let q = db.stmt("SELECT wrapped FROM secret WHERE id=1")?;
            if q.next()? {
                return protect(&q.blob(0, 16384)?, false);
            }
            let mut keys = Zeroizing::new(vec![0u8; 64]);
            SystemRandom::new().fill(&mut keys).map_err(|_| invalid())?;
            let insert = db.stmt("INSERT INTO secret VALUES(1,?)")?;
            insert.bind_blob(1, &protect(&keys, true)?)?;
            insert.next()?;
            Ok(keys)
        })?;
        if keys.len() != 64 {
            return Err(invalid());
        }
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &keys[..32]).map_err(|_| invalid())?;
        Ok(Self {
            db,
            cipher: aead::LessSafeKey::new(key),
            lookup: hmac::Key::new(hmac::HMAC_SHA256, &keys[32..]),
        })
    }

    fn read(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let token = hmac::sign(&self.lookup, key);
        let q = self.db.stmt("SELECT body,age < CAST(strftime('%s','now') AS INTEGER)-86400
            FROM images WHERE token=?")?;
        q.bind_blob(1, token.as_ref())?;
        if !q.next()? {
            return Ok(None);
        }
        let mut body = q.blob(0, LIMIT + 28)?;
        let touch = q.number(1) != 0;
        drop(q);
        if body.len() < 28 {
            return Err(invalid());
        }
        let nonce = aead::Nonce::try_assume_unique_for_key(&body[..12]).map_err(|_| invalid())?;
        let len = self
            .cipher
            .open_in_place(nonce, aead::Aad::from(token.as_ref()), &mut body[12..])
            .map_err(|_| invalid())?
            .len();
        body.copy_within(12..12 + len, 0);
        body.truncate(len);
        if touch
            && let Ok(update) = self
                .db
                .stmt("UPDATE images SET age=strftime('%s','now') WHERE token=?")
        {
            let _ = update
                .bind_blob(1, token.as_ref())
                .and_then(|()| update.next());
        }
        Ok(Some(body))
    }
    fn write(&self, key: &[u8], bytes: &[u8]) -> Result<()> {
        let token = hmac::sign(&self.lookup, key);
        let mut nonce = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| invalid())?;
        let mut body = Vec::with_capacity(28 + bytes.len());
        body.extend_from_slice(&nonce);
        body.extend_from_slice(bytes);
        let tag = self
            .cipher
            .seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(token.as_ref()),
                &mut body[12..],
            )
            .map_err(|_| invalid())?;
        body.extend_from_slice(tag.as_ref());
        let insert = self
            .db
            .stmt("INSERT OR REPLACE INTO images VALUES(?,?,strftime('%s','now'))")?;
        insert.bind_blob(1, token.as_ref())?;
        insert.bind_blob(2, &body)?;
        insert.next()?;
        Ok(())
    }
    fn size(&self) -> Result<u64> {
        let q = self.db.stmt("SELECT (page_count-freelist_count)*page_size
            FROM pragma_page_count,pragma_freelist_count,pragma_page_size")?;
        if !q.next()? {
            return Err(invalid());
        }
        u64::try_from(q.number(0)).map_err(|_| invalid())
    }
    fn trim(&self, cap: u64) -> Result<u64> {
        let mut size = self.size()?;
        if size > cap {
            self.db.transaction(|| {
                size = self.size()?;
                while size > cap * 9 / 10 {
                    self.db.exec("DELETE FROM images WHERE rowid IN (
                        SELECT rowid FROM images ORDER BY age,rowid LIMIT 128)")?;
                    let next = self.size()?;
                    if next >= size && !self.db.stmt("SELECT 1 FROM images LIMIT 1")?.next()? {
                        break;
                    }
                    size = next;
                }
                Ok(())
            })?;
            self.db.exec("PRAGMA incremental_vacuum(128)")?;
        }
        Ok(size)
    }
}

#[derive(Default)]
struct State {
    open: Option<Open>,
    retry: Option<Instant>,
}
pub(super) struct Store {
    dir: PathBuf,
    cap: u64,
    state: Mutex<State>,
    size: AtomicU64,
    hints: RwLock<Option<Hints>>,
}
impl Store {
    pub(super) fn new(dir: PathBuf, cap: u64) -> Self {
        Self {
            dir,
            cap,
            hints: RwLock::default(),
            state: Mutex::default(),
            size: AtomicU64::new(UNKNOWN),
        }
    }
    fn access<T>(&self, f: impl FnOnce(&Open) -> Result<T>) -> Result<T> {
        let mut state = self.state.lock();
        if state.open.is_none() {
            if state.retry.is_some_and(|t| Instant::now() < t) {
                return Err(invalid());
            }
            state.retry = Some(Instant::now() + Duration::from_secs(5));
            let db = Open::new(&self.dir)
                .inspect_err(|e| log::warn!("Thumbnail store unavailable; using RAM: {e}"))?;
            self.size.store(db.trim(self.cap)?, Ordering::Relaxed);
            let hints = Hints::load(&db).ok();
            *self.hints.write() = hints;
            state.open = Some(db);
            state.retry = None;
        }
        f(state.open.as_ref().ok_or_else(invalid)?)
    }
}
impl SharedDisk for Store {
    fn holds(&self, key: &[u8]) -> bool {
        self.hints
            .try_read()
            .is_some_and(|h| h.as_ref().is_some_and(|h| h.set.contains(&h.token(key))))
    }
    fn read(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.access(|db| db.read(key)).ok().flatten()
    }
    fn write(&self, key: &[u8], bytes: &[u8]) {
        if bytes.len() > LIMIT {
            return;
        }
        if let Err(err) = self.access(|db| {
            db.write(key, bytes)?;
            let size = db.trim(self.cap)?;
            let prev = self.size.swap(size, Ordering::Relaxed);
            if size < prev {
                let hints = Hints::load(db).ok();
                *self.hints.write() = hints;
            } else if let Some(h) = self.hints.write().as_mut()
                && h.set.len() < MAX_HINTS
            {
                h.set.insert(h.token(key));
            }
            Ok(())
        }) {
            log::debug!("Thumbnail not persisted: {err}");
        }
    }
    fn count(&self) -> u64 {
        let Ok(n) = self.access(|db| db.size()) else {
            self.size.store(0, Ordering::Relaxed);
            return 0;
        };
        // This runs on a worker, outside the connection lock. Retry skipped
        // (still in-use) legacy stores on the next launch.
        if self.dir.ends_with("thumbs-v2")
            && let Some(root) = self.dir.parent()
        {
            retire_legacy(root);
        }
        self.size.store(n, Ordering::Relaxed);
        n
    }
    fn counted_bytes(&self) -> Option<u64> {
        let n = self.size.load(Ordering::Relaxed);
        (n != UNKNOWN).then_some(n)
    }
    fn dir(&self) -> &Path {
        &self.dir
    }
    fn clear(&self) -> Result<()> {
        self.access(|db| {
            db.db.exec("DELETE FROM images")?;
            if let Some(h) = self.hints.write().as_mut() {
                h.set.clear();
            }
            self.size.store(0, Ordering::Relaxed);
            db.db.exec("PRAGMA incremental_vacuum")?;
            db.db.exec("PRAGMA wal_checkpoint(TRUNCATE)")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arke_core::thumb_cache::{ThumbCache, ThumbKey};
    use std::sync::{Arc, Barrier};

    fn cache(dir: &Path) -> ThumbCache {
        ThumbCache::shared(65536, Arc::new(Store::new(dir.to_owned(), 2 << 20)))
    }
    fn key() -> ThumbKey {
        ThumbKey {
            path: PathBuf::from(r"F:\secret-folder\photo92.jpg"),
            modified: Some(std::time::UNIX_EPOCH),
            size: 10,
            px: 192,
        }
    }
    #[test]
    fn legacy_cleanup_respects_locks_and_unknown_files() {
        let tmp = tempfile::tempdir().unwrap();
        let legacy = tmp
            .path()
            .join("Profiles")
            .join("a".repeat(32))
            .join("thumbs");
        fs::create_dir_all(&legacy).unwrap();
        let lock = fs::File::create(legacy.join("thumbs.lock")).unwrap();
        lock.lock().unwrap();
        let cache = legacy.join("thumbs-00000001.pack");
        let unknown = legacy.join("thumbs-00000002.pack");
        let other = legacy.join("other.pack");
        fs::write(&cache, b"ARKTSEG1old").unwrap();
        fs::write(&unknown, b"ordinary file").unwrap();
        fs::write(&other, b"ARKTSEG1other").unwrap();
        retire_legacy(tmp.path());
        assert!(cache.exists());
        drop(lock);
        retire_legacy(tmp.path());
        assert!(!cache.exists());
        assert!(unknown.exists() && other.exists());
    }
    #[test]
    fn two_clients_restart_and_clear() {
        let tmp = tempfile::tempdir().unwrap();
        let a = cache(tmp.path());
        let b = cache(tmp.path());
        let k = key();
        let image = b"nonpublic-thumbnail-payload";
        a.load_record(&k, || Some(image.to_vec())).unwrap();
        assert!(a.holds(&k));
        b.disk_bytes();
        assert!(b.holds(&k));
        assert!(b.in_memory(&k).is_none());
        assert_eq!(
            &*b.load_record(&k, || panic!("read source again")).unwrap(),
            image
        );
        for change in 0..4 {
            let mut changed = k.clone();
            match change {
                0 => changed.path = PathBuf::from(r"C:\secret-folder\photo92.jpg"),
                1 => changed.size += 1,
                2 => changed.modified = None,
                _ => changed.px += 1,
            }
            assert!(b.load_record(&changed, || None).is_none());
        }
        for file in fs::read_dir(tmp.path()).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            for needle in [image.as_slice(), b"secret-folder", b"photo92.jpg"] {
                assert!(!bytes.windows(needle.len()).any(|w| w == needle));
            }
        }
        drop(a);
        drop(b);
        let c = cache(tmp.path());
        assert_eq!(&*c.load_record(&k, || None).unwrap(), image);
        let d = cache(tmp.path());
        d.clear().unwrap();
        c.release_memory();
        assert!(c.load_record(&k, || None).is_none());
    }
    #[test]
    fn stale_or_substituted_ciphertext_is_a_miss() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_owned(), 2 << 20);
        store.write(b"one", b"first");
        store.write(b"two", b"second");
        store
            .access(|db| {
                db.db
                    .exec("UPDATE images SET body=(SELECT body FROM images ORDER BY rowid LIMIT 1)")
            })
            .unwrap();
        assert!(store.read(b"two").is_none());
        store.write(b"two", b"regenerated");
        assert_eq!(store.read(b"two").unwrap(), b"regenerated");
        store
            .access(|db| db.db.exec("UPDATE images SET body=zeroblob(60)"))
            .unwrap();
        assert!(store.read(b"one").is_none());
        drop(store);
        let db = Connection::connect(&tmp.path().join("cache.db"), false).unwrap();
        db.exec("UPDATE secret SET wrapped=zeroblob(120)").unwrap();
        drop(db);
        let c = cache(tmp.path());
        c.load_record(&key(), || Some(b"ram only".to_vec()))
            .unwrap();
        assert!(c.in_memory(&key()).is_some());
        c.release_memory();
        assert!(c.load_record(&key(), || None).is_none());
    }
    #[test]
    fn parallel_creation_writes_and_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let gate = Barrier::new(2);
        std::thread::scope(|s| {
            for id in 0..2 {
                let gate = &gate;
                let dir = tmp.path();
                s.spawn(move || {
                    let c = Store::new(dir.to_owned(), 2 << 20);
                    gate.wait();
                    for i in 0..64 {
                        c.write(&[id, i], &[i; 512]);
                    }
                });
            }
        });
        let c = Store::new(tmp.path().to_owned(), 2 << 20);
        for id in 0..2 {
            for i in 0..64 {
                assert_eq!(c.read(&[id, i]).unwrap(), [i; 512]);
            }
        }
        for i in 0..150u8 {
            c.write(&[i], &[i; 16384]);
        }
        assert!(c.count() <= 2 << 20);
        assert!(c.read(&[0, 0]).is_none());
        assert!(c.read(&[149]).is_some());
    }
}

// Discard only disposable packs from the old layout. Don't follow junctions,
// touch unknown files or race an older process that still owns its cache.
fn retire_legacy(root: &Path) {
    use std::io::Read;
    use std::os::windows::fs::MetadataExt;
    fn plain(path: &Path, directory: bool) -> bool {
        path.symlink_metadata().is_ok_and(|m| {
            m.file_attributes() & 0x400 == 0 && if directory { m.is_dir() } else { m.is_file() }
        })
    }
    fn retire(dir: &Path) {
        let lock = dir.join("thumbs.lock");
        if !plain(dir, true) || !plain(&lock, false) {
            return;
        }
        let Ok(guard) = fs::OpenOptions::new().write(true).open(&lock) else {
            return;
        };
        if guard.try_lock().is_err() {
            return;
        }
        let Ok(entries) = dir.read_dir() else {
            return;
        };
        for item in entries.flatten() {
            let path = item.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let expected = if name == "thumbs.index" {
                b"ARKTIDX1"
            } else if name
                .strip_prefix("thumbs-")
                .and_then(|n| n.strip_suffix(".pack"))
                .is_some_and(|n| n.len() >= 8 && n.bytes().all(|b| b.is_ascii_digit()))
            {
                b"ARKTSEG1"
            } else {
                continue;
            };
            let mut header = [0; 8];
            if plain(&path, false)
                && fs::File::open(&path)
                    .and_then(|mut f| f.read_exact(&mut header))
                    .is_ok()
                && header == *expected
                && fs::remove_file(&path).is_err()
            {
                log::warn!("Could not retire a legacy thumbnail cache file");
            }
        }
    }
    if !plain(root, true) {
        return;
    }
    retire(&root.join("thumbs"));
    let profiles = root.join("Profiles");
    if !plain(&profiles, true) {
        return;
    }
    if let Ok(items) = profiles.read_dir() {
        for item in items.flatten() {
            if item.file_name().to_str().is_some_and(|s| {
                s == "guest" || (s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            }) && plain(&item.path(), true)
            {
                retire(&item.path().join("thumbs"));
            }
        }
    }
}
