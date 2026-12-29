// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Standalone synthetic benchmark. Never open a user profile.
mod journal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    ffi::{CStr, CString, c_char, c_void},
    fs,
    hint::black_box,
    io::Write,
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::Arc,
    time::Instant,
};

type Handle = *mut c_void;
#[repr(C)]
#[derive(Default, Clone, Copy, Serialize)]
struct Mem {
    size: u32,
    faults: u32,
    peak_ws: usize,
    ws: usize,
    pp: usize,
    p: usize,
    pnp: usize,
    np: usize,
    page: usize,
    peak_commit: usize,
    private: usize,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn K32GetProcessMemoryInfo(h: Handle, m: *mut Mem, n: u32) -> i32;
    fn GetProcessIoCounters(h: Handle, c: *mut [u64; 6]) -> i32;
}
fn mem() -> Mem {
    let mut m = Mem::default();
    let n = size_of::<Mem>() as u32;
    m.size = n;
    unsafe { assert_ne!(K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, n), 0) }
    m
}
fn written() -> u64 {
    let mut a = [0; 6];
    unsafe { assert_ne!(GetProcessIoCounters(GetCurrentProcess(), &mut a), 0) }
    a[4]
}
#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "C" {
    fn sqlite3_open(f: *const c_char, h: *mut Handle) -> i32;
    fn sqlite3_exec(
        h: Handle,
        s: *const c_char,
        cb: Option<unsafe extern "C" fn(Handle, i32, *mut *mut c_char, *mut *mut c_char) -> i32>,
        ctx: Handle,
        msg: *mut *mut c_char,
    ) -> i32;
    fn sqlite3_errmsg(h: Handle) -> *const c_char;
    fn sqlite3_progress_handler(
        db: Handle,
        n: i32,
        f: Option<unsafe extern "C" fn(Handle) -> i32>,
        arg: Handle,
    );
    fn sqlite3_close(h: Handle) -> i32;
}
struct Db(Handle, bool);
impl Drop for Db {
    fn drop(&mut self) {
        unsafe { assert_eq!(sqlite3_close(self.0), 0) }
    }
}
type Rows = Vec<(String, u8)>;
unsafe extern "C" fn collect(ctx: Handle, n: i32, v: *mut *mut c_char, _: *mut *mut c_char) -> i32 {
    if n != 2 {
        return 1;
    }
    unsafe {
        let rows = &mut *ctx.cast::<Rows>();
        if (*v).is_null() || (*v.add(1)).is_null() {
            return 1;
        }
        let name = CStr::from_ptr(*v).to_string_lossy().into_owned();
        let val = CStr::from_ptr(*v.add(1)).to_bytes();
        if val.len() != 1 || !(b'0'..=b'5').contains(&val[0]) {
            return 1;
        }
        rows.push((name, val[0] - b'0'));
    }
    0
}
impl Db {
    fn open(mode: &str) -> Self {
        let compact = mode == "compact";
        let mut h = null_mut();
        unsafe {
            assert_eq!(
                sqlite3_open(
                    if compact {
                        c"compact.db"
                    } else {
                        c"ratings.db"
                    }
                    .as_ptr(),
                    &mut h
                ),
                0
            )
        }
        let db = Db(h, compact);
        let cache = if mode != "normal" { 256 } else { 2048 };
        db.run(&format!("PRAGMA journal_mode=WAL;PRAGMA synchronous=FULL;PRAGMA cache_size=-{cache}; PRAGMA mmap_size=0;"),false);
        db
    }
    // All SQL here is generated exclusively from fixed fixtures and integer counters.
    fn key(&self, d: &str) -> String {
        if self.1 {
            format!("(SELECT id FROM dirs WHERE path='{d}')")
        } else {
            format!("'{d}'")
        }
    }
    fn run(&self, s: &str, read: bool) -> Rows {
        let mut rows = Rows::new();
        let sql = CString::new(s).unwrap();
        unsafe {
            let rc = sqlite3_exec(
                self.0,
                sql.as_ptr(),
                if read { Some(collect) } else { None },
                (&mut rows as *mut Rows).cast(),
                null_mut(),
            );
            assert_eq!(rc, 0, "{:?}", CStr::from_ptr(sqlite3_errmsg(self.0)));
        }
        rows
    }
}
const KEY: &str = "star-rating";
const LIMIT: usize = 8 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
struct Data {
    enabled: Vec<String>,
    tags: BTreeMap<PathBuf, Vec<String>>,
    labels: Vec<String>,
    write: bool,
    tags_initialized: bool,
    rating: serde_json::Value,
    values: BTreeMap<String, BTreeMap<PathBuf, u8>>,
}
fn empty() -> Data {
    Data {
        enabled: vec![KEY.into(), "tags".into()],
        tags: BTreeMap::new(),
        labels: vec![],
        write: false,
        tags_initialized: true,
        rating: json!({"kinds":[true,true,true,true,true,true,true],"extensions":"","empty":false,"preview":true,"keys":true,"click":true}),
        values: BTreeMap::from([(KEY.into(), BTreeMap::new())]),
    }
}
fn dir(i: usize) -> String {
    match i % 3 {
        0 => format!(r"C:\Users\Sample\Pictures\旅行写真\2026年\取材フォルダ_{i:06}"),
        1 => format!(r"Z:\共有資料\プロジェクト\撮影データ\写真素材_{i:06}"),
        _ => format!(r"\\NAS\Archive\作品集\保存用フォルダ\シリーズ_{i:06}"),
    }
}
fn name(i: usize) -> String {
    format!(
        "第{:03}巻_素材_{i:06}{}",
        i % 98,
        if i % 10 == 0 {
            ""
        } else if i % 7 == 0 {
            ".mp4"
        } else {
            ".jpg"
        }
    )
}
fn row(i: usize, density: usize) -> (String, String, u8) {
    (
        dir(i / density),
        name(i % density),
        ((i * 17 + 1) % 5 + 1) as u8,
    )
}
fn seed(n: usize, compact: bool, density: usize) {
    let mut data = empty();
    let db = Db::open(if compact { "compact" } else { "small" });
    if compact {
        db.run("CREATE TABLE dirs(id INTEGER PRIMARY KEY,path TEXT UNIQUE NOT NULL);CREATE TABLE r(dir INTEGER NOT NULL,name TEXT NOT NULL,v INTEGER NOT NULL,PRIMARY KEY(dir,name)) WITHOUT ROWID; CREATE INDEX stars ON r(v);BEGIN;",false);
    } else {
        db.run("CREATE TABLE r(dir TEXT NOT NULL,name TEXT NOT NULL,v INTEGER NOT NULL,PRIMARY KEY(dir,name)) WITHOUT ROWID;CREATE INDEX stars ON r(v);BEGIN;",false);
    }
    for i in 0..n {
        let (d, k, v) = row(i, density);
        data.values
            .get_mut(KEY)
            .unwrap()
            .insert(PathBuf::from(&d).join(&k), v);
        if compact && i % density == 0 {
            db.run(&format!("INSERT INTO dirs(path) VALUES('{d}');"), false);
        }
        let key = db.key(&d);
        db.run(&format!("INSERT INTO r VALUES({key},'{k}',{v});"), false);
    }
    db.run("COMMIT;", false);
    fs::write("data.json", serde_json::to_vec(&data).unwrap()).unwrap();
}
enum Store {
    Log(journal::Log),
    Json(Arc<Data>),
    Sql(Db),
}
impl Store {
    fn open(mode: &str) -> Self {
        if matches!(mode, "text" | "bin") {
            Self::Log(journal::Log::open(mode == "bin"))
        } else if mode == "json" {
            let s = fs::read_to_string("data.json").unwrap();
            assert!(s.len() <= LIMIT);
            let data: Data = serde_json::from_str(&s).unwrap();
            black_box(serde_json::to_vec(&data).unwrap().len());
            Self::Json(Arc::new(data))
        } else {
            Self::Sql(Db::open(mode))
        }
    }
    fn folder(&self, d: &str) -> HashMap<String, u8> {
        match self {
            Self::Log(l) => l.folder(d),
            Self::Json(data) => {
                let path = Path::new(d);
                data.values[KEY]
                    .range(path.to_owned()..)
                    .take_while(|(p, _)| p.starts_with(path))
                    .filter(|(p, _)| p.parent() == Some(path))
                    .map(|(p, v)| (p.file_name().unwrap().to_str().unwrap().to_owned(), *v))
                    .collect()
            }
            Self::Sql(db) => db
                .run(
                    &format!("SELECT name,v FROM r WHERE dir={}", db.key(d)),
                    true,
                )
                .into_iter()
                .collect(),
        }
    }
    fn find(&self, limit: usize) -> Vec<PathBuf> {
        match self {
            Self::Log(l) => l.find(limit),
            Self::Json(data) => data.values[KEY]
                .iter()
                .filter(|(_, v)| **v >= 4)
                .take(limit)
                .map(|(p, _)| p.clone())
                .collect(),
            Self::Sql(db) => {
                let select = if db.1 {
                    r"SELECT path||'\'||name,v FROM r JOIN dirs ON dirs.id=r.dir WHERE v>=4"
                } else {
                    r"SELECT dir||'\'||name,v FROM r WHERE v>=4"
                };
                db.run(&format!("{select} LIMIT {limit}"), true)
            }
            .into_iter()
            .map(|(p, _)| PathBuf::from(p))
            .collect(),
        }
    }
    fn save(&mut self, changes: &[(String, String, u8)]) {
        match self {
            Self::Log(l) => l.append(changes, false),
            Self::Json(old) => {
                let mut next = old.clone();
                let m = Arc::make_mut(&mut next).values.get_mut(KEY).unwrap();
                for (d, k, v) in changes {
                    let p = Path::new(d).join(k);
                    if *v == 0 {
                        m.remove(&p);
                    } else {
                        m.insert(p, *v);
                    }
                }
                let bytes = serde_json::to_vec(&*next).unwrap();
                assert!(bytes.len() <= LIMIT);
                let mut f = fs::File::create("data.tmp").unwrap();
                f.write_all(&bytes).unwrap();
                f.sync_all().unwrap();
                drop(f);
                drop(bytes);
                fs::rename("data.tmp", "data.json").unwrap();
                black_box(serde_json::to_vec(&*next).unwrap().len());
                *old = next;
            }
            Self::Sql(db) => {
                let mut sql = String::from("BEGIN IMMEDIATE;");
                for (d, k, v) in changes {
                    let key = db.key(d);
                    if *v == 0 {
                        sql += &format!("DELETE FROM r WHERE dir={key} AND name='{k}';")
                    } else {
                        sql += &format!(
                            "INSERT INTO r VALUES({key},'{k}',{v}) ON CONFLICT(dir,name) DO UPDATE SET v=excluded.v;"
                        )
                    }
                }
                sql += "COMMIT;";
                db.run(&sql, false);
            }
        }
    }
}
fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}
fn stop_here() -> ! {
    println!("STOP");
    std::io::stdout().flush().unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
    }
}
unsafe extern "C" fn pause_vacuum(_: Handle) -> i32 {
    stop_here()
}
fn maintenance(db: Store, interrupt: bool) {
    match db {
        Store::Log(l) => l.compact(interrupt),
        Store::Sql(db) => {
            if interrupt {
                unsafe {
                    sqlite3_progress_handler(db.0, 10000, Some(pause_vacuum), null_mut());
                }
            }
            db.run("VACUUM;", false);
        }
        _ => unreachable!(),
    }
}
fn scenario(mode: &str, n: usize, density: usize, op: &str) {
    let mut db = Store::open(mode);
    let mut a = row(0, density);
    a.2 = 5;
    let second: Vec<_> = (1..11)
        .map(|i| {
            let (d, k, v) = row(i, density);
            (d, k, v % 5 + 1)
        })
        .collect();
    if op == "stress" {
        let at = Instant::now();
        let mut times = vec![];
        for j in 0..1000 {
            let batch: Vec<_> = (0..10)
                .map(|i| {
                    let (d, k, v) = row((j % 100) * 10 + i, density);
                    (d, k, (v + 2 * (j / 100) as u8) % 5 + 1)
                })
                .collect();
            let t = Instant::now();
            db.save(&batch);
            times.push(ms(t));
        }
        let total = ms(at);
        drop(db);
        let size = || {
            fs::metadata(match mode {
                "small" => "ratings.db",
                "bin" => "ratings.bin",
                _ => "ratings.txt",
            })
            .unwrap()
            .len()
        };
        let bytes = size();
        let t = Instant::now();
        let db = Store::open(mode);
        let reopen = ms(t);
        let t = Instant::now();
        maintenance(db, false);
        let clean = ms(t);
        let after = size();
        let t = Instant::now();
        let db = Store::open(mode);
        let again = ms(t);
        let map = db.folder(&dir(0));
        for i in 0..1000 {
            let (_, k, v) = row(i, density);
            assert_eq!(map[&k], (v + 18) % 5 + 1);
        }
        println!(
            "{}",
            json!({"total":total,"bytes":bytes,"clean":clean,"after":after,"reopen":reopen,"again":again,"times":times})
        );
        return;
    }
    if op.starts_with("verify") {
        let mut got = Vec::new();
        for i in 0..n / density {
            let d = dir(i);
            let map = db.folder(&d);
            assert_eq!(map.len(), density);
            for j in 0..density {
                let id = i * density + j;
                let (_, k, v) = row(id, density);
                let actual = map[&k];
                if id == 0 {
                    assert_eq!(actual, 5);
                } else if id <= 10 {
                    got.push(actual == v % 5 + 1);
                    assert!(actual == v || actual == v % 5 + 1);
                } else {
                    assert_eq!(actual, v);
                }
            }
        }
        let all = got.iter().all(|&x| x);
        assert!(all || got.iter().all(|&x| !x));
        assert_eq!(all, op == "verify-all");
        if let Store::Sql(s) = &db {
            s.run("CREATE TEMP TABLE checked(v INTEGER CHECK(v=1));INSERT INTO checked SELECT integrity_check='ok' FROM pragma_integrity_check;",false);
        }
        db.save(&[(dir(0), name(15), 5)]);
        drop(db);
        assert_eq!(Store::open(mode).folder(&dir(0))[&name(15)], 5);
        println!("ok");
        return;
    }
    db.save(&[a]);
    match op {
        "partial" => match &mut db {
            Store::Log(l) => l.append(&second, true),
            Store::Sql(s) => {
                s.run("BEGIN IMMEDIATE;UPDATE r SET v=v%5+1;", false);
                stop_here()
            }
            _ => unreachable!(),
        },
        "committed" => {
            db.save(&second);
            stop_here()
        }
        "maintenance" => maintenance(db, true),
        _ => panic!(),
    }
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let mode = &args[1];
    let n: usize = args[2].parse().unwrap();
    assert!(Path::new(".synthetic-flutto-bench").is_file());
    let density: usize = args[3].parse().unwrap();
    assert!(density > 0 && n % density == 0 && n >= 1000);
    if mode == "seed3" {
        seed(n, false, density);
        for bin in [false, true] {
            journal::write_snapshot((0..n).map(|i| row(i, density)), bin, false);
        }
        return;
    }
    if args.len() == 6 {
        return scenario(mode, n, density, &args[5]);
    }
    if mode == "seed" {
        seed(n, false, density);
        return seed(n, true, density);
    }
    let step: usize = args[4].parse().unwrap();
    let before = mem();
    let t = Instant::now();
    let mut db = Store::open(mode);
    let open = ms(t);
    let loaded = mem();
    let mut folder = Vec::new();
    let mut lookup = Vec::new();
    let mut sort = Vec::new();
    let names: Vec<_> = (0..10000).map(name).collect();
    for i in 0..20 {
        let d = dir((i * 7) % (n / density));
        let t = Instant::now();
        let map = db.folder(&d);
        folder.push(ms(t));
        assert_eq!(map.len(), density);
        let t = Instant::now();
        let sum: usize = names
            .iter()
            .map(|k| map.get(k).copied().unwrap_or(0) as usize)
            .sum();
        lookup.push(ms(t));
        assert!(sum >= density && sum <= 5 * density);
        let t = Instant::now();
        let mut ids: Vec<_> = (0..names.len()).collect();
        ids.sort_by_cached_key(|&i| map.get(&names[i]).copied().unwrap_or(0));
        black_box(ids);
        sort.push(ms(t));
    }
    drop(names);
    let viewed = mem();
    let mut page = vec![];
    for _ in 0..5 {
        let t = Instant::now();
        let result = db.find(256);
        page.push(ms(t));
        assert_eq!(result.len(), 256);
        black_box(result);
    }
    let paged = mem();
    let mut search = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let found = db.find(n);
        search.push(ms(t));
        assert_eq!(found.len(), n * 2 / 5);
        black_box(found);
    }
    let searched = mem();
    let changes: Vec<_> = (0..60)
        .map(|i| {
            let (d, k, v) = row(i * 13, density);
            if i % 3 == 0 {
                (d, k, 0)
            } else if i % 3 == 1 {
                (d, name(5000 + i), 5)
            } else {
                (d, k, v % 5 + 1)
            }
        })
        .collect();
    let mut times = vec![];
    let start_bytes = written();
    for batch in changes.chunks(step) {
        let t = Instant::now();
        db.save(batch);
        times.push(ms(t));
    }
    let io = written() - start_bytes;
    let wal = fs::metadata(if mode == "compact" {
        "compact.db-wal"
    } else {
        "ratings.db-wal"
    })
    .map_or(0, |m| m.len());
    std::thread::sleep(std::time::Duration::from_millis(250));
    let idle = mem();
    let t = Instant::now();
    drop(db);
    let close = ms(t);
    let db = Store::open(mode);
    for (d, k, v) in &changes {
        let check = db.folder(d);
        assert_eq!(check.get(k).copied().unwrap_or(0), *v);
    }
    println!(
        "{}",
        json!({"mode":mode,"density":density,"n":n,"step":step,"before":before,"loaded":loaded,"viewed":viewed,"page":page,"paged":paged,"searched":searched,"idle":idle,"open":open,"folder":folder,"lookup":lookup,"sort":sort,"search":search,"times":times,"write_bytes":io,"wal":wal,"close":close})
    );
}
