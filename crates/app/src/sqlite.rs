// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A connection owns its dynamically loaded library. Only workers touch SQLite.
//! Bind UTF-8 explicitly; lossy path conversion could transfer an unrelated rating.
use libloading::Library;
use std::{
    ffi::{CStr, c_char, c_void},
    io,
    path::Path,
    ptr::null_mut,
};

type Ptr = *mut c_void;
type Result<T> = io::Result<T>;
const ROW: i32 = 100;
const DONE: i32 = 101;
struct Api {
    open: unsafe extern "C" fn(*const c_char, *mut Ptr, i32, *const c_char) -> i32,
    close: unsafe extern "C" fn(Ptr) -> i32,
    error: unsafe extern "C" fn(Ptr) -> *const c_char,
    prepare: unsafe extern "C" fn(Ptr, *const c_char, i32, *mut Ptr, *mut *const c_char) -> i32,
    bind: unsafe extern "C" fn(Ptr, i32, *const c_char, i32, isize) -> i32,
    step: unsafe extern "C" fn(Ptr) -> i32,
    reset: unsafe extern "C" fn(Ptr) -> i32,
    finish: unsafe extern "C" fn(Ptr) -> i32,
    text: unsafe extern "C" fn(Ptr, i32) -> *const c_char,
    int: unsafe extern "C" fn(Ptr, i32) -> i32,
    #[cfg(windows)]
    bind_blob: unsafe extern "C" fn(Ptr, i32, *const c_void, i32, isize) -> i32,
    #[cfg(windows)]
    blob: unsafe extern "C" fn(Ptr, i32) -> *const c_void,
    #[cfg(windows)]
    bytes: unsafe extern "C" fn(Ptr, i32) -> i32,
    _lib: Library,
}
impl Api {
    fn load() -> Result<Self> {
        // SAFETY: load only the Windows system module. Function pointers use the
        // sqlite3 C ABI and never outlive _lib. No static SQLite import at startup.
        #[cfg(windows)]
        let lib: Library =
            unsafe { libloading::os::windows::Library::load_with_flags("winsqlite3.dll", 0x800) }
                .map_err(io::Error::other)?
                .into();
        #[cfg(not(windows))]
        // SAFETY: SQLite's shared library is held for the lifetime of this API.
        let lib = unsafe { Library::new("libsqlite3.so.0") }.map_err(io::Error::other)?;
        macro_rules! get {
            ($n:literal) => {
                // SAFETY: The field specifies the exported C signature. The library stays in Api.
                unsafe {
                    *lib.get(concat!("sqlite3_", $n, "\0").as_bytes())
                        .map_err(io::Error::other)?
                }
            };
        }
        Ok(Self {
            open: get!("open_v2"),
            close: get!("close_v2"),
            error: get!("errmsg"),
            prepare: get!("prepare_v2"),
            bind: get!("bind_text"),
            step: get!("step"),
            reset: get!("reset"),
            finish: get!("finalize"),
            text: get!("column_text"),
            int: get!("column_int"),
            #[cfg(windows)]
            bind_blob: get!("bind_blob"),
            #[cfg(windows)]
            blob: get!("column_blob"),
            #[cfg(windows)]
            bytes: get!("column_bytes"),
            _lib: lib,
        })
    }
}
pub(crate) struct Connection {
    api: Api,
    raw: Ptr,
}
// SAFETY: FULLMUTEX plus a Rust mutex; no statement can outlive its connection.
unsafe impl Send for Connection {}
impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: Connection exclusively owns this live database handle.
        unsafe {
            (self.api.close)(self.raw);
        }
    }
}
pub(crate) struct Statement<'a> {
    db: &'a Connection,
    raw: Ptr,
}
impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: Only this wrapper finalizes the statement, before its connection drops.
        unsafe {
            (self.db.api.finish)(self.raw);
        }
    }
}
pub(crate) fn text(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| io::Error::other("Invalid Unicode path"))
}
impl Statement<'_> {
    #[cfg(windows)]
    pub(crate) fn bind_blob(&self, i: i32, bytes: &[u8]) -> Result<()> {
        let len = i32::try_from(bytes.len()).map_err(io::Error::other)?;
        // SAFETY: SQLITE_TRANSIENT copies this slice before the call returns.
        self.db
            .check(unsafe { (self.db.api.bind_blob)(self.raw, i, bytes.as_ptr().cast(), len, -1) })
    }
    #[cfg(windows)]
    pub(crate) fn blob(&self, i: i32, limit: usize) -> Result<Vec<u8>> {
        // SAFETY: copy before advancing, converting or finalizing the statement.
        let p = unsafe { (self.db.api.blob)(self.raw, i) };
        // SAFETY: Query the same BLOB's byte length without converting its storage.
        let n = unsafe { (self.db.api.bytes)(self.raw, i) } as usize;
        if p.is_null() || n == 0 || n > limit {
            return Err(io::Error::other("invalid cache record"));
        }
        // SAFETY: The BLOB pointer is non-null and valid for n bytes until the next step.
        Ok(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), n) }.to_vec())
    }

    pub(crate) fn args(&self, args: &[&str]) -> Result<()> {
        // SAFETY: This live statement belongs to the connection borrowed by self.
        self.db.check(unsafe { (self.db.api.reset)(self.raw) })?;
        for (i, s) in args.iter().enumerate() {
            // SQLITE_TRANSIENT (-1) makes SQLite copy before returning.
            // SAFETY: Both the UTF-8 slice and statement remain live for this transient bind.
            self.db.check(unsafe {
                (self.db.api.bind)(
                    self.raw,
                    i32::try_from(i + 1).map_err(io::Error::other)?,
                    s.as_ptr().cast(),
                    i32::try_from(s.len()).map_err(io::Error::other)?,
                    -1,
                )
            })?;
        }
        Ok(())
    }
    pub(crate) fn next(&self) -> Result<bool> {
        // SAFETY: The statement is live and is only stepped on this worker.
        match unsafe { (self.db.api.step)(self.raw) } {
            ROW => Ok(true),
            DONE => Ok(false),
            _ => Err(self.db.error()),
        }
    }
    pub(crate) fn string(&self, i: i32) -> Result<String> {
        // SAFETY: Read the current row before stepping or resetting the statement.
        let ptr = unsafe { (self.db.api.text)(self.raw, i) };
        if ptr.is_null() {
            return Err(self.db.error());
        }
        // SAFETY: SQLite returned a non-null, terminated UTF-8 buffer, copied immediately.
        Ok(unsafe { CStr::from_ptr(ptr) }
            .to_str()
            .map_err(io::Error::other)?
            .to_owned())
    }
    pub(crate) fn number(&self, i: i32) -> i32 {
        // SAFETY: The current row and statement remain live during column access.
        unsafe { (self.db.api.int)(self.raw, i) }
    }
}
impl Connection {
    fn error(&self) -> io::Error {
        // SAFETY: Connection owns the handle and keeps SQLite loaded.
        let message = unsafe { (self.api.error)(self.raw) };
        if message.is_null() {
            return io::Error::other("SQLite: error message unavailable");
        }
        // SAFETY: sqlite3_errmsg returns terminated text, valid until the next call.
        let s = unsafe { CStr::from_ptr(message) };
        io::Error::other(format!("SQLite: {}", s.to_string_lossy()))
    }
    fn check(&self, rc: i32) -> Result<()> {
        if rc == 0 { Ok(()) } else { Err(self.error()) }
    }
    pub(crate) fn stmt(&self, q: &str) -> Result<Statement<'_>> {
        let mut raw = null_mut();
        // SAFETY: The database and SQL buffer are live. SQLite writes the new statement to raw.
        self.check(unsafe {
            (self.api.prepare)(
                self.raw,
                q.as_ptr().cast(),
                i32::try_from(q.len()).map_err(io::Error::other)?,
                &raw mut raw,
                null_mut(),
            )
        })?;
        // An empty or comment-only query can return SQLITE_OK without a statement.
        if raw.is_null() {
            return Err(io::Error::other("SQLite: empty statement"));
        }
        Ok(Statement { db: self, raw })
    }
    pub(crate) fn exec(&self, q: &str) -> Result<()> {
        let s = self.stmt(q)?;
        while s.next()? {}
        Ok(())
    }
    pub(crate) fn connect(path: &Path, create: bool) -> Result<Self> {
        let api = Api::load()?;
        let file = std::ffi::CString::new(text(path)?).map_err(io::Error::other)?;
        let mut raw = null_mut();
        let flags = 0x10000 | 2 | if create { 4 } else { 0 };
        // SAFETY: The file is NUL-terminated and raw is writable. SQLite selects its default VFS.
        let rc = unsafe { (api.open)(file.as_ptr(), &raw mut raw, flags, null_mut()) };
        if raw.is_null() {
            return Err(io::Error::other("SQLite: open failed"));
        }
        let db = Self { api, raw };
        db.check(rc)?;
        Ok(db)
    }
    pub(crate) fn transaction<T>(&self, job: impl FnOnce() -> Result<T>) -> Result<T> {
        self.exec("BEGIN IMMEDIATE")?;
        let value = job().and_then(|v| {
            self.exec("COMMIT")?;
            Ok(v)
        });
        if value.is_err() {
            let _ = self.exec("ROLLBACK");
        }
        value
    }
}

#[test]
fn sqlite_requires_a_live_statement_and_can_reuse_a_connection_after_an_error() {
    let db = Connection::connect(Path::new(":memory:"), true).unwrap();
    assert!(db.stmt("-- only a comment").is_err());
    assert!(db.stmt("SELECT FROM").is_err());
    let row = db.stmt("SELECT ?1, 42").unwrap();
    let sample = "🚀 λ";
    row.args(&[sample]).unwrap();
    assert!(row.next().unwrap());
    assert_eq!(row.string(0).unwrap(), sample);
    assert_eq!(row.number(1), 42);
    assert!(!row.next().unwrap());
}
