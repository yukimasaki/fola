// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Explicit imports only. Reuse one isolated, read-only property handler per scan.
use super::*;
use crate::explorer::AppEvent;
#[cfg(feature="labs")]
use ::windows::Win32::{
    Storage::EnhancedStorage::PKEY_Keywords,
    System::Com::{
        CoTaskMemFree,
        StructuredStorage::{PropVariantGetElementCount, PropVariantGetStringElem},
    },
};
use parking_lot::Mutex;
use std::{
    io::{BufRead, BufReader},
    os::windows::fs::MetadataExt,
    process::{Child, ChildStdin},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    time::{Duration, Instant},
};

static RUNNING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static PROCESSED: AtomicUsize = AtomicUsize::new(0);
static REPORT: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn active() -> bool {
    RUNNING.load(Relaxed)
}
pub(crate) fn stop() {
    STOP.store(true, Relaxed);
}
pub(crate) fn status() -> Option<String> {
    if active() {
        Some(t!("ratings.import_progress", count = PROCESSED.load(Relaxed)).into_owned())
    } else {
        REPORT.lock().clone()
    }
}
pub(crate) fn enabled() -> bool {
    view(|r| {
        r.columns
            .iter()
            .any(|c| matches!(c.id.as_str(), "tags" | "star-rating"))
    })
}

// Do not traverse junctions or recall offline/cloud files just to inspect properties.
fn available(m: &fs::Metadata) -> bool {
    m.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) == 0
}

#[derive(Default, Serialize, Deserialize)]
struct Metadata {
    stars: u8,
    tags: Vec<String>,
}

fn read_properties(p: &Path) -> Option<Metadata> {
    let m = fs::symlink_metadata(p).ok()?;
    if !p.is_absolute() || !m.is_file() || !available(&m) {
        return None;
    }
    let path = arke_core::wide(p.as_os_str());
    // SAFETY: a live COM apartment and a terminated path cover this call.
    let store: IPropertyStore =
        unsafe { SHGetPropertyStoreFromParsingName(PCWSTR(path.as_ptr()), None, GPS_DEFAULT) }
            .ok()?;
    // SAFETY: the property store is live and the rating key is static.
    let rating = unsafe { store.GetValue(&PKEY_Rating) };
    #[cfg(feature = "labs")]
    // SAFETY: use the same store and the keyword property key.
    let keywords = unsafe { store.GetValue(&PKEY_Keywords) };
    #[cfg(feature = "labs")]
    if rating.is_err() && keywords.is_err() {
        return None;
    }
    let stars = rating
        .ok()
        .and_then(|v| u32::try_from(&v).ok())
        .map_or(0, stars);
    #[cfg(not(feature = "labs"))]
    let tags = Vec::new();
    #[cfg(feature = "labs")]
    let mut tags = Vec::new();
    #[cfg(feature = "labs")]
    if let Ok(v) = keywords {
        // SAFETY: a property store result is an initialized variant.
        let count = unsafe { PropVariantGetElementCount(&raw const v) }.min(256);
        for i in 0..count {
            // SAFETY: i is in bounds and v remains alive.
            if let Ok(ptr) = unsafe { PropVariantGetStringElem(&raw const v, i) }
                && !ptr.is_null()
            {
                // SAFETY: this is the terminated string returned by the variant reader.
                let text = unsafe { ptr.to_string() };
                // SAFETY: release the COM allocation even on a conversion failure.
                unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
                if let Ok(s) = text {
                    tags.push(s);
                }
            }
        }
    }
    Some(Metadata { stars, tags })
}

pub(crate) fn helper() -> ExitCode {
    // SAFETY: single-purpose process, exactly one COM lifetime on this thread.
    if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
        return ExitCode::FAILURE;
    }
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let result = serde_json::from_str::<PathBuf>(&line)
            .ok()
            .and_then(|p| read_properties(&p));
        if serde_json::to_writer(&mut out, &result).is_err()
            || out.write_all(b"\n").and_then(|_| out.flush()).is_err()
        {
            break;
        }
    }
    // SAFETY: balances this helper's successful CoInitializeEx after all reads.
    unsafe { CoUninitialize() };
    ExitCode::SUCCESS
}

struct Reader {
    child: Child,
    input: ChildStdin,
    replies: flume::Receiver<Option<Metadata>>,
}
impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Reader {
    fn start() -> io::Result<Self> {
        #[cfg(not(test))]
        let exe = std::env::current_exe()?;
        #[cfg(test)]
        let exe = std::env::var_os("FLUTTO_IMPORT_TEST_EXE")
            .ok_or_else(|| io::Error::other("test worker not configured"))?;
        let mut child = Command::new(exe)
            .arg("--ratings-import-host")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().unwrap();
        let stream = child.stdout.take().unwrap();
        let (tx, replies) = flume::bounded(1);
        let reader = Self {
            child,
            input,
            replies,
        };
        std::thread::Builder::new()
            .name("property-replies".into())
            .spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let Ok(value) = serde_json::from_str(&line) else {
                        break;
                    };
                    if tx.send(value).is_err() {
                        break;
                    }
                }
            })?;
        Ok(reader)
    }
    fn read(&mut self, p: &Path) -> io::Result<Option<Metadata>> {
        serde_json::to_writer(&mut self.input, p)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        let start = Instant::now();
        loop {
            match self.replies.recv_timeout(Duration::from_millis(150)) {
                Ok(m) => return Ok(m),
                Err(flume::RecvTimeoutError::Timeout)
                    if !STOP.load(Relaxed) && start.elapsed() < Duration::from_secs(12) =>
                {
                    continue;
                }
                _ => return Err(io::Error::other("metadata worker timeout or exit")),
            }
        }
    }
}

#[derive(Default)]
struct Counts {
    updated: usize,
    failed: usize,
    omitted: usize,
}

fn merge(data: &mut Data, path: &Path, m: Metadata, ratings: bool, tags: bool, count: &mut Counts) {
    let mut changed = false;
    if ratings && (1..=5).contains(&m.stars) && !data.db.as_ref().is_some_and(|db| db.read(path).unwrap_or(1) > 0) {
        let map = data.values.entry("star-rating".into()).or_default();
        if !map.contains_key(path) {
            map.insert(path.to_owned(), m.stars);
            changed = true;
        }
    }
    if tags {
        for raw in m.tags {
            let name = raw.trim();
            if name.is_empty() {
                continue;
            }
            if name.chars().any(char::is_control) || name.chars().count() > 32 {
                count.omitted += 1;
                continue;
            }
            let folded = name.to_lowercase();
            let label =
                if let Some(existing) = data.labels.iter().find(|s| s.to_lowercase() == folded) {
                    existing.clone()
                } else if data.labels.len() < 32 {
                    data.labels.insert(name.to_owned());
                    name.to_owned()
                } else {
                    count.omitted += 1;
                    continue;
                };
            changed |= data.tags.entry(path.to_owned()).or_default().insert(label);
        }
    }
    if changed {
        count.updated += 1;
    }
}

fn supports_tags(path: &Path) -> bool {
    const EXTENSIONS: &[&str] = &[
        "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "odt", "ods", "odp", "jpg", "jpeg",
        "jpe", "tif", "tiff", "png", "webp", "bmp", "gif", "heic", "avif", "mp3", "wav", "flac",
        "wma", "m4a", "mp4", "m4v", "mov", "avi", "wmv", "mkv", "webm",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| EXTENSIONS.iter().any(|x| ext.eq_ignore_ascii_case(x)))
}

pub(crate) fn can_import(targets: &[(PathBuf, bool)]) -> bool {
    view(|r| {
        r.columns.iter().any(|col| match col.id.as_str() {
            "star-rating" => targets
                .iter()
                .any(|(p, dir)| *dir || (col.supports(p, false) && col.script_supports_file(p))),
            "tags" => targets.iter().any(|(p, dir)| *dir || supports_tags(p)),
            _ => false,
        })
    })
}

fn scan(
    data: &mut Data,
    targets: Vec<(PathBuf, bool)>,
    recursive: bool,
    rating: Option<Column>,
    tags: bool,
) -> io::Result<Counts> {
    let mut count = Counts::default();
    let mut reader = None;
    let mut pending = Vec::new();
    let mut dirs = BTreeSet::new();
    let mut visit = |path: PathBuf, count: &mut Counts| -> io::Result<()> {
        let ratings = rating
            .as_ref()
            .is_some_and(|col| col.supports(&path, false) && col.script_supports_file(&path));
        if !(ratings || tags && supports_tags(&path)) {
            return Ok(());
        }
        if reader.is_none() {
            reader = Some(Reader::start()?);
        }
        match reader.as_mut().unwrap().read(&path) {
            Ok(Some(m)) => merge(data, &path, m, ratings, tags, count),
            Ok(None) => count.failed += 1,
            Err(_) => {
                reader = None;
                count.failed += 1;
            }
        }
        PROCESSED.fetch_add(1, Relaxed);
        Ok(())
    };
    for (p, folder) in targets {
        if STOP.load(Relaxed) {
            break;
        }
        if !p.is_absolute()
            || arke_core::site::off_disk(&p)
            || arke_core::archive_path::in_archive(&p)
        {
            continue;
        }
        if folder {
            pending.push(p);
        } else {
            visit(p, &mut count)?;
        }
    }
    while let Some(dir) = pending.pop() {
        if STOP.load(Relaxed) {
            break;
        }
        if !dirs.insert(dir.clone()) {
            continue;
        }
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir() && available(&m)) {
            count.failed += 1;
            continue;
        }
        let Ok(rows) = fs::read_dir(dir) else {
            count.failed += 1;
            continue;
        };
        for row in rows {
            if STOP.load(Relaxed) {
                break;
            }
            let Ok(row) = row else {
                count.failed += 1;
                continue;
            };
            let Ok(m) = row.metadata() else {
                count.failed += 1;
                continue;
            };
            if !available(&m) {
                continue;
            }
            if m.is_dir() {
                if recursive {
                    pending.push(row.path());
                }
            } else if m.is_file() {
                visit(row.path(), &mut count)?;
            }
        }
    }
    Ok(count)
}

pub(crate) fn start(
    targets: Vec<(PathBuf, bool)>,
    recursive: bool,
    tx: Option<flume::Sender<AppEvent>>,
    cx: &mut App,
) {
    if busy() || !enabled() || directory().as_os_str().is_empty() || targets.is_empty() {
        if let Some(tx) = tx {
            let _ = tx.send(AppEvent::Notice(Err(t!("ratings.retry").into_owned())));
        }
        return;
    }
    let (rating, tags) = view(|r| {
        (
            r.columns.iter().find(|c| c.id == "star-rating").cloned(),
            r.columns.iter().any(|c| c.id == "tags"),
        )
    });
    STOP.store(false, Relaxed);
    PROCESSED.store(0, Relaxed);
    RUNNING.store(true, Relaxed);
    *REPORT.lock() = None;
    cx.set_global(crate::labs::SettingsChanged);
    let notices = tx.clone();
    cx.spawn(async move |cx| {
        while active() {
            if let Some(tx) = &notices
                && let Some(msg) = status()
            {
                let _ = tx.send(AppEvent::Notice(Ok(msg)));
            }
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            cx.update(|cx| cx.set_global(crate::labs::SettingsChanged));
        }
    })
    .detach();
    run(cx, "windows/import".into(), move |dir, mut data| {
        let original = data.clone();
        let result = (|| -> io::Result<_> {
            let stats = scan(Arc::make_mut(&mut data), targets, recursive, rating, tags)?;
            if STOP.load(Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            if let Some(db) = data.db.clone()
                && let Some(rows) = Arc::make_mut(&mut data).values.remove("star-rating") {
                db.write(&rows.into_iter().collect::<Vec<_>>(), true)?;
            }
            let runtime = Runtime::load(dir, data)?;
            if stats.updated > 0 {
                save(dir, &runtime.data)?;
            }
            Ok((runtime, stats))
        })();
        let message = match &result {
            #[cfg(feature="labs")]
            Ok((_,c)) if tags => Ok(t!("labs.import_done", count=PROCESSED.load(Relaxed),changed=c.updated,failed=c.failed,omitted=c.omitted).into_owned()),
            Ok((_, c)) => Ok(t!(
                "ratings.import_done",
                count = PROCESSED.load(Relaxed),
                changed = c.updated,
                failed = c.failed
            )
            .into_owned()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                Ok(t!("ratings.import_cancelled").into_owned())
            }
            Err(e) => Err(format!("{} ({e})", t!("ratings.retry"))),
        };
        *REPORT.lock() = Some(match &message {
            Ok(s) | Err(s) => s.clone(),
        });
        RUNNING.store(false, Relaxed);
        if let Some(tx) = tx {
            let _ = tx.send(AppEvent::Notice(message));
        }
        match result {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Runtime::load(dir, original),
            other => other.map(|(runtime, _)| runtime),
        }
    });
}

#[cfg(all(test, feature = "labs"))]
mod tests {
    use super::*;
    use ::windows::Win32::System::Com::StructuredStorage::InitPropVariantFromStringVector;
    fn jpeg(p: &Path) {
        image::RgbImage::new(32, 24).save(p).unwrap();
        assert_eq!(property(p, Some(4)), Some(4));
        let path = arke_core::wide(p.as_os_str());
        let a = arke_core::wide(std::ffi::OsStr::new("旅行"));
        let b = arke_core::wide(std::ffi::OsStr::new("Project A"));
        // SAFETY: initialize COM on this test thread before opening the fixture.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .unwrap();
        {
            // SAFETY: path is terminated and the store drops before COM uninitializes.
            let store: IPropertyStore = unsafe {
                SHGetPropertyStoreFromParsingName(PCWSTR(path.as_ptr()), None, GPS_READWRITE)
            }
            .unwrap();
            // SAFETY: both terminated strings live until the vector is copied.
            let list = unsafe {
                InitPropVariantFromStringVector(Some(&[PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr())]))
            }
            .unwrap();
            // SAFETY: the initialized variant and property key outlive the call.
            unsafe { store.SetValue(&PKEY_Keywords, &raw const list) }.unwrap();
            // SAFETY: the store is still open on its creating apartment.
            unsafe { store.Commit() }.unwrap();
        }
        // SAFETY: balance the successful initialization above after releasing the store.
        unsafe { CoUninitialize() };
    }

    #[cfg(feature = "labs")]
    #[test]
    fn windows_import_is_read_only_and_repeatable() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("写真 01.jpg");
        jpeg(&p);
        let old = fs::read(&p).unwrap();
        // SAFETY: this test thread reads the fixture before leaving its COM apartment.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .unwrap();
        let m = read_properties(&p).unwrap();
        // SAFETY: read_properties returned and its property store has dropped.
        unsafe { CoUninitialize() };
        assert_eq!(m.stars, 4);
        assert!(m.tags.iter().any(|s| s == "旅行"));
        assert!(m.tags.iter().any(|s| s == "Project A"));
        assert_eq!(old, fs::read(&p).unwrap());
        let mut data = Data::default();
        assign(&mut data, "star-rating".into(), 5, vec![(p.clone(), false)]);
        data.labels.insert("project a".into());
        data.tags
            .entry(p.clone())
            .or_default()
            .insert("project a".into());
        let mut count = Counts::default();
        for _ in 0..2 {
            merge(
                &mut data,
                &p,
                Metadata {
                    stars: m.stars,
                    tags: m.tags.clone(),
                },
                true,
                true,
                &mut count,
            );
        }
        assert_eq!(data.values["star-rating"][&p], 5);
        assert_eq!(count.updated, 1);
        assert_eq!(data.tags[&p].len(), 2);
        assert_eq!(data.labels.len(), 2);
        let empty = tmp.path().join("empty.jpg");
        merge(
            &mut data,
            &empty,
            Metadata::default(),
            true,
            true,
            &mut count,
        );
        assert!(!data.tags.contains_key(&empty));
        assert!(!data.values["star-rating"].contains_key(&empty));
        data.labels.extend((0..30).map(|i| format!("label{i}")));
        merge(
            &mut data,
            &empty,
            Metadata {
                stars: 0,
                tags: vec!["旅行".into(), "over limit".into(), "x".repeat(33)],
            },
            true,
            true,
            &mut count,
        );
        assert_eq!(data.labels.len(), 32);
        assert_eq!(data.tags[&empty].len(), 1);
        assert_eq!(count.omitted, 2);
    }

    #[cfg(feature="labs")]
    #[test]
    #[ignore = "requires FLUTTO_IMPORT_TEST_EXE pointing at the built Labs executable"]
    fn windows_import_worker_and_subfolders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let sub = root.join("下位");
        fs::create_dir(&sub).unwrap();
        let p = root.join("直下.jpg");
        let q = sub.join("photo.jpg");
        jpeg(&p);
        fs::copy(&p, &q).unwrap();
        let original = fs::read(&p).unwrap();
        let col = compile(
            "star-rating",
            include_str!("../../../../../labs/star-rating/main.rhai"),
        )
        .unwrap();
        let mut data = Data::default();
        let run = |d: &mut Data, deep| {
            scan(d, vec![(root.clone(), true)], deep, Some(col.clone()), true).unwrap()
        };
        STOP.store(true, Relaxed);
        assert_eq!(run(&mut data, true).updated, 0);
        STOP.store(false, Relaxed);
        let first = run(&mut data, false);
        assert_eq!((first.updated, first.failed), (1, 0));
        assert_eq!(data.values["star-rating"][&p], 4);
        assert!(!data.tags.contains_key(&q));
        let second = run(&mut data, true);
        assert_eq!((second.updated, second.failed), (1, 0));
        assert!(data.tags[&q].contains("旅行"));
        assert_eq!(run(&mut data, true).updated, 0);
        assert_eq!(original, fs::read(&p).unwrap());
        assert_eq!(original, fs::read(&q).unwrap());
        save(&root, &data).unwrap();
        fs::create_dir_all(root.join("plugins")).unwrap();
        let loaded = Runtime::initial(&root).unwrap();
        assert_eq!(loaded.data.values["star-rating"][&q], 4);
        assert!(loaded.data.tags[&q].contains("Project A"));
    }
}
