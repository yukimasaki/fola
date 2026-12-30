// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use arke_core::{Entry, EntryKind, SearchHit, SearchResults};
use std::cell::RefCell;

#[derive(Default)]
pub(crate) struct Order {
    pub(crate) rating: rating::Visibility,
    pub(crate) descending: Option<bool>,
    pub(crate) field: Option<&'static str>,
    #[cfg(feature="labs")]
    sorted: RefCell<Option<(Arc<Vec<Entry>>, u64, Arc<Vec<Entry>>)>>,
    cache: RefCell<Option<(Arc<Vec<Entry>>, u64, bool, Arc<Vec<Entry>>)>>,
}
impl Order {
    #[cfg(feature="labs")]
    pub(crate) fn media_sort(&self) -> Option<&'static str> {
        let id = self.field?;
        (self.descending.is_some() && crate::explorer::labs_media::on(id)).then_some(id)
    }
    pub(crate) fn cycle(&mut self, field: Option<&'static str>) {
        let descending = match self.descending.filter(|_| self.field == field) {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
        *self = Self {
            field,
            descending,
            ..Default::default()
        };
    }
    #[cfg(feature="labs")]
    pub(crate) fn order_media(
        &self,
        items: Arc<Vec<Entry>>,
        version: u64,
        key: impl Fn(&Entry) -> Option<u64>,
    ) -> Arc<Vec<Entry>> {
        let mut cache = self.sorted.borrow_mut();
        if let Some((base, v, sorted)) = &*cache
            && *v == version
            && Arc::ptr_eq(base, &items)
        {
            return sorted.clone();
        }
        let start = perf::start();
        let desc = self.descending == Some(true);
        let mut rows = items.as_ref().clone();
        rows.sort_by_cached_key(|e| match key(e) {
            Some(n) => (false, if desc { u64::MAX - n } else { n }),
            None => (true, 0),
        });
        let rows = Arc::new(rows);
        *cache = Some((items, version, rows.clone()));
        perf::end("media/sort", start);
        rows
    }
    pub(crate) fn apply(&self, dir: &Path, items: Arc<Vec<Entry>>) -> Arc<Vec<Entry>> {
        if self.field.is_some() {
            return items;
        }
        let Some(desc) = self.descending else {
            if self.cache.borrow().is_some() {
                self.cache.take();
            }
            return items;
        };
        HOST.with_borrow(|h| {
            if !h.active.has("star-rating") {
                return items;
            }
            let mut old = self.cache.borrow_mut();
            if let Some((source, revision, d, result)) = &*old
                && *revision == h.revision
                && desc == *d
                && Arc::ptr_eq(source, &items)
            {
                return result.clone();
            }
            let start = perf::start();
            let ratings = h
                .active
                .data
                .db
                .as_ref()
                .and_then(|db| db.cached(dir))
                .unwrap_or_default();
            let answer = if ratings.is_empty() {
                items.clone()
            } else {
                let mut sorted = items.as_ref().clone();
                sorted.sort_by_cached_key(|e| {
                    let n = ratings.get(&*e.name).copied().unwrap_or(0);
                    if desc { 255 - n } else { n }
                });
                Arc::new(sorted)
            };
            *old = Some((items, h.revision, desc, answer.clone()));
            perf::end("star-rating/sort", start);
            answer
        })
    }
}
impl Runtime {
    pub(super) fn has(&self, id: &str) -> bool {
        self.columns.iter().any(|c| c.id == id)
    }
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Predicate {
    Rating(u8, u8),
    Tag(String),
}
impl Predicate {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (prefix, arg) = text.trim().split_once(':')?;
        let arg = arg.trim();
        if cfg!(feature="labs") && prefix.eq_ignore_ascii_case("labtag") && !arg.is_empty() {
            if arg.matches('"').count() % 2 != 0 || arg == "\"\"" {
                return None;
            }
            return Some(Self::Tag(
                arg.strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(arg)
                    .replace("\"\"", "\"")
                    .to_lowercase(),
            ));
        }
        if !prefix.eq_ignore_ascii_case("rating") {
            return None;
        }
        let n = arg.chars().last()?.to_digit(10)? as u8;
        if !(1..=5).contains(&n) {
            return None;
        }
        let (a, b) = match arg[..arg.len() - 1].trim() {
            "" | "=" => (n, n),
            ">=" => (n, 5),
            "<=" => (1, n),
            ">" => (n + 1, 5),
            "<" => (1, n - 1),
            _ => return None,
        };
        Some(Self::Rating(a, b))
    }
    fn key(&self) -> &str {
        match self {
            Self::Rating(..) => "star-rating",
            Self::Tag(_) => "tags",
        }
    }
    fn accepts(&self, d: &Data, path: &Path, n: u8) -> bool {
        match self {
            Self::Rating(a, b) => *a <= n && n <= *b,
            Self::Tag(name) => d
                .tags
                .get(path)
                .is_some_and(|tags| tags.iter().any(|s| s.to_lowercase() == *name)),
        }
    }
}
pub(crate) struct Query(
    Vec<Predicate>,
    Arc<Data>,
    std::sync::OnceLock<(PathBuf, super::storage::Names)>,
);
pub(crate) fn query(text: &str) -> Option<Query> {
    let predicates: Vec<_> = arke_core::index_query::tokens(text)
        .into_iter()
        .filter_map(|(_, word)| Predicate::parse(word))
        .collect();
    if predicates.is_empty() {
        return None;
    }
    view(|r| {
        predicates
            .iter()
            .all(|p| r.has(p.key()))
            .then(|| Query(predicates, r.data.clone(), Default::default()))
    })
}
impl Query {
    pub(crate) fn accepts(&self, path: &Path) -> bool {
        let n = if let Some(db) = &self.1.db
            && self.0.iter().any(|p| matches!(p, Predicate::Rating(..)))
        {
            let dir = path.parent().unwrap_or(path);
            let (root, names) = self
                .2
                .get_or_init(|| (dir.into(), db.load(dir).unwrap_or_default()));
            if root == dir {
                names
                    .get(
                        path.file_name()
                            .and_then(|v| v.to_str())
                            .unwrap_or_default(),
                    )
                    .copied()
                    .unwrap_or(0)
            } else {
                db.read(path).unwrap_or(0)
            }
        } else {
            0
        };
        self.matches_rating(path, n)
    }
    fn matches_rating(&self, path: &Path, n: u8) -> bool {
        self.0.iter().all(|p| p.accepts(&self.1, path, n))
    }
    #[cfg(all(test,feature="labs"))]
    pub(crate) fn filter(&self, root: &Path, items: &[Entry]) -> Vec<Entry> {
        items
            .iter()
            .filter(|e| self.accepts(&root.join(&*e.name)))
            .cloned()
            .collect()
    }
    #[cfg(all(test,feature="labs"))]
    pub(crate) fn search(
        self,
        root: PathBuf,
        hidden: bool,
        generation: arke_core::Gen,
    ) -> SearchResults {
        self.search_where(
            root,
            hidden,
            generation,
            &std::sync::atomic::AtomicBool::new(false),
            |_| true,
            |_, _| true,
        )
    }
    pub(crate) fn search_where(
        &self,
        root: PathBuf,
        hidden: bool,
        generation: arke_core::Gen,
        cancel: &std::sync::atomic::AtomicBool,
        allow_path: impl Fn(&Path) -> bool,
        mut matches: impl FnMut(&Path, &Entry) -> bool,
    ) -> SearchResults {
        let mut results = SearchResults {
            generation,
            root,
            hits: Default::default(),
            matched: 0,
            scanned: 0,
            errors: 0,
            searching: false,
            truncated: false,
            contents: false,
            read: 0,
            similar: 0,
        };
        let mut rows = Vec::new();
        if let Some(Predicate::Rating(a, b)) =
            self.0.iter().find(|p| matches!(p, Predicate::Rating(..)))
        {
            if let Some(db) = &self.1.db
                && db
                    .scan(*a, *b, |path, n| {
                        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            return false;
                        }
                        if path.starts_with(&results.root) && self.matches_rating(&path, n) {
                            rows.push(path);
                        }
                        true
                    })
                    .is_err()
            {
                results.errors += 1;
            }
        } else {
            rows.extend(
                self.1
                    .tags
                    .keys()
                    .filter(|p| self.matches_rating(p, 0))
                    .cloned(),
            );
        }
        let mut hits = Vec::new();
        for p in &rows {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            if !p.is_absolute()
                || !p.starts_with(&results.root)
                || p == &results.root
                || !allow_path(p)
            {
                continue;
            }
            results.scanned += 1;
            let Ok(meta) = std::fs::symlink_metadata(p) else {
                results.errors += 1;
                continue;
            };
            let Some(name) = p.file_name() else { continue };
            #[cfg(windows)]
            let attrs = std::os::windows::fs::MetadataExt::file_attributes(&meta);
            #[cfg(not(windows))]
            let attrs = 0;
            let entry = Entry::new(
                name.to_string_lossy().as_ref(),
                if meta.is_dir() {
                    EntryKind::Dir
                } else {
                    EntryKind::File
                },
                meta.len(),
                meta.modified().ok(),
                attrs,
            );
            if entry.concealed(hidden) || !matches(p, &entry) {
                continue;
            }
            let rel = p.strip_prefix(&results.root).unwrap_or(p);
            hits.push(Arc::new(SearchHit {
                rel: rel.to_string_lossy().as_ref().into(),
                entry,
                snippet: None,
            }));
            if hits.len() == 5000 {
                results.truncated = true;
                break;
            }
        }
        results.matched = hits.len() as u32;
        results.hits = Arc::new(hits);
        results
    }
}
