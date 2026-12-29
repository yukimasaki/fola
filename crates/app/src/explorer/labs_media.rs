// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Optional Labs columns and explicit media searches. All file access is on workers.
use super::{
    Services,
    reads::{self, Seen},
};
use arke_core::{
    Entry, EntryKind, SearchHit, SearchResults,
    filetype::{FileKind, can_read_media_length, can_read_photo_header, file_kind},
};
use rust_i18n::t;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

pub(crate) const DIM: &str = "media-resolution";
pub(crate) const TIME: &str = "media-duration";
pub(crate) const RATIO: &str = "media-ratio";
pub(crate) const CODEC: &str = "media-codec";
pub(crate) const FIELDS: [&str; 4] = [DIM, TIME, RATIO, CODEC];
pub(crate) fn title(id: &str) -> String {
    match id {
        DIM => t!("labs.resolution"),
        TIME => t!("labs.duration"),
        RATIO => t!("labs.ratio"),
        _ => t!("labs.codec"),
    }
    .into_owned()
}
pub(crate) fn on(id: &str) -> bool {
    crate::labs::view(|r| r.enabled(id))
}
pub(crate) fn extra(id: &str) -> bool {
    matches!(id, RATIO | CODEC)
}
fn ratio(w: u32, h: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let (mut a, mut b) = (w, h);
    while b > 0 {
        (a, b) = (b, a % b)
    }
    Some((w / a, h / a))
}
fn codec(value: u32) -> String {
    let bytes = value.to_le_bytes();
    let raw = std::str::from_utf8(&bytes)
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    match raw.as_str() {
        "H264" | "AVC1" | "AVC3" | "X264" => "H.264".into(),
        "HEVC" | "HEV1" | "HVC1" | "H265" | "X265" => "HEVC".into(),
        "VP90" | "VP09" => "VP9".into(),
        "VP80" | "VP08" => "VP8".into(),
        "AV01" => "AV1".into(),
        "MP4V" | "XVID" | "DIVX" => "MPEG-4".into(),
        "WMV3" => "WMV9".into(),
        "WVC1" => "VC-1".into(),
        _ => raw,
    }
}
fn normalized(s: &str) -> String {
    let key = s.trim().to_ascii_lowercase().replace(['.', '-'], "");
    match key.as_str() {
        "avc" | "avc1" | "x264" => "h264".into(),
        "h265" | "hvc1" | "hev1" | "x265" => "hevc".into(),
        "vp90" | "vp09" => "vp9".into(),
        "av01" => "av1".into(),
        _ => key,
    }
}
pub(super) fn text(id: &str, s: Seen) -> String {
    match id {
        RATIO => ratio(s.size.0, s.size.1)
            .map(|(w, h)| format!("{w}:{h}"))
            .unwrap_or_default(),
        CODEC => match s.codec.map(codec).as_deref() {
            Some("HEVC") => "H.265 (HEVC)".into(),
            Some(name) => name.into(),
            None => String::new(),
        },
        _ => String::new(),
    }
}
pub(super) fn preview_rows(rows: &mut Vec<(String, String)>, size: (u32, u32), codec: Option<u32>) {
    let seen = Seen {
        size,
        codec,
        ..Default::default()
    };
    for id in [RATIO, CODEC] {
        if on(id) {
            let value = text(id, seen);
            if !value.is_empty() {
                rows.push((title(id), value));
            }
        }
    }
}
pub(super) fn sort_key(id: &str, s: Seen) -> Option<u64> {
    if id == RATIO {
        let (w, h) = ratio(s.size.0, s.size.1)?;
        Some((u64::from(w) << 32) / u64::from(h))
    } else {
        let label = codec(s.codec?);
        let mut b = [0; 8];
        for (to, from) in b.iter_mut().zip(label.bytes()) {
            *to = from
        }
        Some(u64::from_be_bytes(b))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Number(&'static str, &'static str, u64),
    Resolution(u32, u32),
    Ratio(u32, u32),
    Codec(String),
}
impl Filter {
    pub(crate) fn parse(q: &str) -> Option<Self> {
        let (k, v) = q.trim().split_once(':')?;
        let key = k.to_ascii_lowercase();
        let raw = v.trim().to_ascii_lowercase();
        let v = raw.as_str();
        let pair = |a: &str, b: &str| {
            let a = a.trim().parse::<u32>().ok()?;
            let b = b.trim().parse::<u32>().ok()?;
            (a > 0 && b > 0).then_some((a, b))
        };
        match key.as_str() {
            "ratio" => {
                let (a, b) = v.split_once(':')?;
                let (x, y) = pair(a, b)?;
                let (w, h) = ratio(x, y)?;
                return Some(Self::Ratio(w, h));
            }
            "resolution" => {
                let (a, b) = v.split_once(['x', '×'])?;
                let (w, h) = pair(a, b)?;
                return Some(Self::Resolution(w, h));
            }
            "codec" if !v.is_empty() => return Some(Self::Codec(normalized(v))),
            _ => {}
        }
        let field = match key.as_str() {
            "width" => "width",
            "height" => "height",
            "duration" => "duration",
            _ => return None,
        };
        let op = [">=", "<=", ">", "<", "=", ""]
            .into_iter()
            .find(|o| v.starts_with(o))?;
        let raw = v[op.len()..].trim();
        let (num, factor) = if field == "duration" {
            if let Some(n) = raw.strip_suffix('h') {
                (n, 3600)
            } else if let Some(n) = raw.strip_suffix('m') {
                (n, 60)
            } else {
                (raw.trim_end_matches('s'), 1)
            }
        } else {
            (raw, 1)
        };
        Some(Self::Number(
            field,
            op,
            num.trim().parse::<u64>().ok()?.checked_mul(factor)?,
        ))
    }
    fn eligible(&self, e: &Entry) -> bool {
        let video = can_read_media_length(e) && file_kind(e) == FileKind::Video;
        video
            || (!matches!(self, Self::Codec(_) | Self::Number("duration", ..))
                && can_read_photo_header(e))
    }
    fn accepts(&self, s: Seen) -> bool {
        let (w, h) = s.size;
        match self {
            Self::Ratio(x, y) => ratio(w, h) == Some((*x, *y)),
            Self::Resolution(x, y) => (w, h) == (*x, *y),
            Self::Codec(want) => s.codec.is_some_and(|n| normalized(&codec(n)) == *want),
            Self::Number(key, op, n) => {
                let a = match *key {
                    "width" if w > 0 => u64::from(w),
                    "height" if h > 0 => u64::from(h),
                    "duration" if s.millis > 0 => s.millis / 1000,
                    _ => return false,
                };
                match *op {
                    ">=" => a >= *n,
                    "<=" => a <= *n,
                    ">" => a > *n,
                    "<" => a < *n,
                    _ => a == *n,
                }
            }
        }
    }
}

// A bounded per-process index. Revalidate both timestamps and sizes before reuse.
const LIMIT: usize = 8192;
type Store = BTreeMap<PathBuf, (Option<SystemTime>, u64, Seen)>;
pub(super) static CACHE: crate::plugins::cache::Cache<Store> = crate::plugins::cache::Cache::new("Flutto Labs media metadata");
pub(crate) fn count() -> usize {
    CACHE.lock().len()
}
pub(super) fn cached(p: &Path, e: &Entry) -> Option<Seen> {
    CACHE
        .lock()
        .get(p)
        .filter(|(time, size, _)| *time == e.modified && *size == e.size)
        .map(|(_, _, s)| *s)
}
pub(super) fn remember(epoch: u64, path: PathBuf, e: &Entry, s: Seen) {
    if s == Seen::default() || e.modified.is_none() {
        return;
    }
    let Some(mut c) = CACHE.publish(epoch) else { return; };
    if c.len() >= LIMIT && !c.contains_key(&path) {
        c.pop_first();
    }
    c.insert(path, (e.modified, e.size, s));
}

pub(super) struct Job {
    metadata: Option<crate::labs::Query>,
    scan: Scan,
}

pub(super) fn has_conditions(q: &str) -> bool {
    arke_core::index_query::tokens(q)
        .iter()
        .any(|(_, w)| super::filters::labs::active(w).is_some())
}

impl super::Explorer {
    pub(super) fn labs_job(&self) -> Option<(Job, Cancel)> {
        if !self.query.contains(':') {
            return None;
        }
        let mut filters = Vec::new();
        let mut ordinary = Vec::new();
        let mut stored = Vec::new();
        for (_, word) in arke_core::index_query::tokens(&self.query) {
            if let Some(filter) = Filter::parse(word) {
                filters.push(filter);
            } else if crate::labs::query(word).is_some() {
                stored.push(word);
            } else {
                ordinary.push(word);
            }
        }
        if filters.is_empty() && stored.is_empty() {
            return None;
        }
        let metadata = crate::labs::query(&stored.join(" "));
        let native = arke_core::index_query::Query::parse(
            &ordinary.join(" "),
            crate::platform::sys::clock(),
        );
        let cancel = Cancel(Arc::default());
        let job = Job {
            metadata,
            scan: Scan {
                filters,
                native,
                services: self.services.clone(),
                network: self.display.network_thumbnails,
                cancel: cancel.0.clone(),
            },
        };
        Some((job, cancel))
    }
}
impl Job {
    pub(super) fn reads_files(&self) -> bool {
        !self.scan.filters.is_empty() || self.scan.native.content_needle().is_some()
    }
    // Keep blocking filesystem and media host calls out of the UI and async executor.
    pub(super) async fn run<T: Send + 'static>(
        self,
        f: impl FnOnce(Self) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = flume::bounded(1);
        super::spawn_thread("labs-search", move || {
            let _ = tx.send(f(self));
        });
        rx.recv_async().await.ok()
    }
    pub(super) fn filter(self, root: &Path, entries: &[Entry]) -> Vec<Entry> {
        self.scan.here(root, entries, self.metadata.as_ref())
    }
    pub(super) fn search(
        self,
        root: PathBuf,
        hidden: bool,
        generation: arke_core::Gen,
    ) -> SearchResults {
        if let Some(meta) = self.metadata {
            let mut accepts = self.scan.criteria();
            let global = root.as_os_str().is_empty();
            return meta.search_where(
                root,
                hidden,
                generation,
                &self.scan.cancel,
                |path, entry| {
                    let Some(dir) = path.parent() else {
                        return false;
                    };
                    if !accepts(dir, entry) {
                        return false;
                    }
                    if self.scan.filters.is_empty() {
                        return true;
                    }
                    if !self.scan.allowed(dir) || entry.is_cloud_placeholder() {
                        return false;
                    }
                    if global {
                        return cached(path, entry).is_some_and(|s| self.scan.accepts(s));
                    }
                    self.scan.matches(dir, entry)
                },
            );
        }
        self.scan.search(
            SearchResults {
                root,
                generation,
                hits: Default::default(),
                matched: 0,
                scanned: 0,
                errors: 0,
                searching: false,
                truncated: false,
                contents: false,
                read: 0,
                similar: 0,
            },
            hidden,
        )
    }
}

pub(crate) struct Scan {
    filters: Vec<Filter>,
    native: arke_core::index_query::Query,
    pub(crate) services: Services,
    pub(crate) network: bool,
    pub(crate) cancel: Arc<AtomicBool>,
}
pub(crate) struct Cancel(pub(crate) Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed)
    }
}
impl Scan {
    fn criteria(&self) -> impl FnMut(&Path, &Entry) -> bool + '_ {
        let mut names = arke_core::filter::metadata_names(&self.native.text);
        let content = self
            .native
            .content_needle()
            .and_then(arke_core::content::ContentMatcher::new);
        move |dir, e| {
            arke_core::filter::entry_accepted(&self.native, e)
                && names(e)
                && content.as_ref().is_none_or(|matcher| {
                    !arke_core::site::off_disk(dir)
                        && !e.is_cloud_placeholder()
                        && arke_core::content::worth_reading(e)
                        && matcher
                            .find_in(self.services.fs.as_ref(), &dir.join(&*e.name), &self.cancel)
                            .is_some()
                })
        }
    }
    fn accepts(&self, s: Seen) -> bool {
        self.filters.iter().all(|f| f.accepts(s))
    }
    fn eligible(&self, e: &Entry) -> bool {
        self.filters.iter().all(|f| f.eligible(e))
    }

    fn allowed(&self, dir: &Path) -> bool {
        !arke_core::site::off_disk(dir)
            && (self.network || !crate::platform::sys::is_network_path(dir))
    }
    fn matches(&self, dir: &Path, e: &Entry) -> bool {
        self.eligible(e)
            && self.accepts(reads::read_one(
                self.services.fs.as_ref(),
                self.services.shell.as_ref(),
                &dir.join(&*e.name),
                e,
            ))
    }
    fn here(
        &self,
        root: &Path,
        items: &[Entry],
        metadata: Option<&crate::labs::Query>,
    ) -> Vec<Entry> {
        let mut accepts = self.criteria();
        if !self.filters.is_empty() && !self.allowed(root) {
            return Vec::new();
        }
        items
            .iter()
            .take_while(|_| !self.cancel.load(Ordering::Relaxed))
            .filter(|e| {
                metadata.is_none_or(|m| m.accepts(&root.join(&*e.name)))
                    && accepts(root, e)
                    && (self.filters.is_empty() || self.matches(root, e))
            })
            .cloned()
            .collect()
    }
    pub(crate) fn search(&self, mut r: SearchResults, hidden: bool) -> SearchResults {
        let mut hits = Vec::new();
        let mut accepts = self.criteria();
        let mut todo = vec![r.root.clone()];
        if r.root.as_os_str().is_empty() {
            // A PC query is cache-only; never walk every drive or hydrate online files.
            let paths: Vec<_> = CACHE
                .lock()
                .iter()
                .filter(|(_, (_, _, s))| self.accepts(*s))
                .map(|(path, _)| path.clone())
                .collect();
            for p in paths {
                if self.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some(dir) = p.parent() else { continue };
                if !self.allowed(dir) {
                    continue;
                }
                r.scanned += 1;
                let Ok(meta) = std::fs::symlink_metadata(&p) else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                #[cfg(windows)]
                let attrs = std::os::windows::fs::MetadataExt::file_attributes(&meta);
                #[cfg(not(windows))]
                let attrs = 0;
                let Some(name) = p.file_name() else { continue };
                let entry = Entry::new(
                    name.to_string_lossy().as_ref(),
                    EntryKind::File,
                    meta.len(),
                    meta.modified().ok(),
                    attrs,
                );
                if entry.concealed(hidden)
                    || !accepts(dir, &entry)
                    || !self.eligible(&entry)
                    || !cached(&p, &entry).is_some_and(|s| self.accepts(s))
                {
                    continue;
                }
                hits.push(Arc::new(SearchHit {
                    rel: p.to_string_lossy().as_ref().into(),
                    entry,
                    snippet: None,
                }));
                if hits.len() >= 5000 {
                    r.truncated = true;
                    break;
                }
            }
        } else if self.allowed(&r.root) {
            'walk: while let Some(dir) = todo.pop() {
                if self.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(list) = self.services.fs.read_dir(&dir) else {
                    r.errors += 1;
                    continue;
                };
                for row in list {
                    if self.cancel.load(Ordering::Relaxed) {
                        break 'walk;
                    }
                    let Ok(entry) = row else {
                        r.errors += 1;
                        continue;
                    };
                    if entry.concealed(hidden)
                        || entry.is_cloud_placeholder()
                        || entry.attributes & 0x400 != 0
                    {
                        continue;
                    }
                    let path = dir.join(&*entry.name);
                    if entry.kind == EntryKind::Dir {
                        todo.push(path);
                        continue;
                    }
                    r.scanned += 1;
                    if !accepts(&dir, &entry) || !self.matches(&dir, &entry) {
                        continue;
                    }
                    let Ok(rel) = path.strip_prefix(&r.root) else {
                        continue;
                    };
                    hits.push(Arc::new(SearchHit {
                        rel: rel.to_string_lossy().as_ref().into(),
                        entry,
                        snippet: None,
                    }));
                    if hits.len() >= 5000 {
                        r.truncated = true;
                        break 'walk;
                    }
                }
            }
        }
        r.matched = hits.len() as u32;
        r.hits = Arc::new(hits);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_expressions() {
        let s = Seen {
            size: (3840, 2160),
            millis: 1_801_000,
            bitrate:0,
            codec: Some(u32::from_le_bytes(*b"HEVC")),
        };
        for q in [
            "width:>=3840",
            "height:2160",
            "resolution:3840×2160",
            "ratio:16:9",
            "ratio:1920:1080",
            "duration:>30m",
            "duration:<1h",
            "codec:h.265",
            "codec:H265",
            "codec:hevc",
        ] {
            let f = Filter::parse(q).unwrap();
            assert!(f.accepts(s), "{q}");
            assert!(!f.accepts(Seen::default()), "{q}");
        }
        for q in [
            "ratio:9:16",
            "resolution:1920x1080",
            "duration:<=1800s",
            "width:>3840",
            "codec:AVC",
        ] {
            assert!(!Filter::parse(q).unwrap().accepts(s), "{q}");
        }
        for q in [
            "width:",
            "ratio:16:0",
            "duration:9999999999999999999h",
            "codec:",
            "rating:5",
            "resolution:0x123",
        ] {
            assert!(Filter::parse(q).is_none());
        }
        assert_eq!(text(RATIO, s), "16:9");
        assert_eq!(text(CODEC, s), "H.265 (HEVC)");
    }
    #[test]
    fn cached_hevc_match_expires_when_size_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        std::fs::write(&path, b"abc").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        let entry = Entry::new("clip.mp4", EntryKind::File, 3, meta.modified().ok(), 0);
        let seen = Seen {
            codec: Some(u32::from_le_bytes(*b"HEVC")),
            ..Default::default()
        };
        remember(CACHE.generation(), path.clone(), &entry, seen);
        let q = Filter::parse("codec:h265").unwrap();
        assert!(q.accepts(cached(&path, &entry).unwrap()));
        std::fs::write(&path, b"abcd").unwrap();
        let updated = Entry::new("clip.mp4", EntryKind::File, 4, entry.modified, 0);
        assert!(!cached(&path, &updated).is_some_and(|s| q.accepts(s)));
        CACHE.lock().remove(&path);
    }
    #[test]
    fn media_cache_rejects_stale_files() {
        let p = PathBuf::from(r"C:\labs-cache\test.mp4");
        let mut entry = Entry::new(
            "test.mp4",
            EntryKind::File,
            123,
            Some(SystemTime::UNIX_EPOCH),
            0,
        );
        let value = Seen {
            size: (1920, 1080),
            ..Default::default()
        };
        remember(CACHE.generation(), p.clone(), &entry, value);
        assert_eq!(cached(&p, &entry), Some(value));
        entry.size += 1;
        assert!(cached(&p, &entry).is_none());
        entry.size -= 1;
        entry.modified = Some(SystemTime::now());
        assert!(cached(&p, &entry).is_none());
        CACHE.lock().remove(&p);
    }
}
