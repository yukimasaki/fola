// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Shared rating, tag and media searches. Only Labs builds can inspect media.
//! Use the same name matcher as ordinary folder filters in both builds.
use super::{Explorer, Services, scope::PcTarget};
use arke_core::{
    Entry, SearchResults,
    filter::NameHits,
    index_query::{self as iq, NameMatch},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Job {
    metadata: Option<crate::labs::Query>,
    native: iq::Query,
    tagged: Option<HashSet<String>>,
    target: PcTarget,
    expanded: bool,
    pub(super) services: Services,
    pub(super) cancel: Arc<AtomicBool>,
    #[cfg(feature = "labs")]
    pub(super) filters: Vec<super::labs_media::Filter>,
    #[cfg(feature = "labs")]
    pub(super) network: bool,
}

pub(super) struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed)
    }
}

impl Explorer {
    pub(super) fn has_metadata(&self) -> bool {
        self.query_syntax().contains(':')
            && iq::tokens(self.query_syntax())
                .iter()
                .any(|(_, word)| super::filters::labs::active(word).is_some())
    }

    pub(super) fn labs_job(&self, cx: &gpui::App) -> Option<(Job, Cancel)> {
        let text = self.query_syntax();
        if self.invalid_expression() || !text.contains(':') {
            return None;
        }
        let mut ordinary = Vec::new();
        let mut stored = Vec::new();
        #[cfg(feature = "labs")]
        let mut filters = Vec::new();
        for (_, word) in iq::tokens(text) {
            #[cfg(feature = "labs")]
            if let Some(filter) = super::labs_media::Filter::parse(word) {
                filters.push(filter);
                continue;
            }
            if crate::labs::query(word).is_some() {
                stored.push(word);
            } else {
                ordinary.push(word);
            }
        }
        let metadata = crate::labs::query(&stored.join(" "));
        #[cfg(feature = "labs")]
        let media = !filters.is_empty();
        #[cfg(not(feature = "labs"))]
        let media = false;
        if !media && metadata.is_none() {
            return None;
        }
        let mut native = self.method_query(&ordinary.join(" "));
        let tagged = Self::take_tagged_keys(&mut native, cx);
        let cancel = Cancel(Arc::default());
        let job = Job {
            metadata,
            native,
            tagged,
            target: if self.search.global {
                self.search.target
            } else {
                PcTarget::All
            },
            expanded: self.similar_opened(),
            services: self.services.clone(),
            cancel: Arc::clone(&cancel.0),
            #[cfg(feature = "labs")]
            filters,
            #[cfg(feature = "labs")]
            network: self.display.network_thumbnails,
        };
        Some((job, cancel))
    }
}

impl Job {
    pub(super) fn reads_files(&self) -> bool {
        #[cfg(feature = "labs")]
        if !self.filters.is_empty() {
            return true;
        }
        self.native.content_needle().is_some()
    }

    pub(super) async fn run<T: Send + 'static>(
        self,
        f: impl FnOnce(Self) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = flume::bounded(1);
        super::spawn_thread("ratings-search", move || {
            let _ = tx.send(f(self));
        });
        rx.recv_async().await.ok()
    }

    pub(super) fn allow_path(&self, path: &Path) -> bool {
        self.target.includes(path)
            && self
                .tagged
                .as_ref()
                .is_none_or(|set| set.contains(&arke_core::path::key(path)))
    }

    pub(super) fn filter(self, root: &Path, entries: &[Entry]) -> (iq::Query, NameHits) {
        let mut hits = NameHits::default();
        let mut similar = Vec::new();
        {
            let mut classify = self.criteria(false);
            for e in entries {
                if self.cancel.load(Ordering::Relaxed) {
                    break;
                }
                let path = root.join(&*e.name);
                if !self.allow_path(&path)
                    || self.metadata.as_ref().is_some_and(|m| !m.accepts(&path))
                {
                    continue;
                }
                match classify(root, e) {
                    Some(NameMatch::Similar) => similar.push(e.clone()),
                    Some(_) => hits.entries.push(e.clone()),
                    None => {}
                }
            }
        }
        if self.expanded || hits.entries.is_empty() {
            hits.similar = similar.len();
            hits.entries.extend(similar);
        }
        (self.native, hits)
    }

    pub(super) fn search(
        self,
        root: PathBuf,
        hidden: bool,
        generation: arke_core::Gen,
    ) -> SearchResults {
        let global = root.as_os_str().is_empty();
        let mut classify = self.criteria(global);
        let mut similar = HashSet::new();
        let mut accepts = |dir: &Path, e: &Entry| match classify(dir, e) {
            Some(NameMatch::Similar) => {
                similar.insert(Arc::clone(&e.name));
                true
            }
            Some(_) => true,
            None => false,
        };
        let mut results = if let Some(meta) = &self.metadata {
            meta.search_where(
                root,
                hidden,
                generation,
                &self.cancel,
                |p| self.allow_path(p),
                |p, e| p.parent().is_some_and(|dir| accepts(dir, e)),
            )
        } else {
            #[cfg(feature = "labs")]
            {
                self.search_media(root, hidden, generation, &mut accepts)
            }
            #[cfg(not(feature = "labs"))]
            unreachable!("a release job always has stored metadata")
        };
        if !similar.is_empty() {
            let hits = Arc::make_mut(&mut results.hits);
            hits.sort_by_key(|h| similar.contains(&h.entry.name));
            let exact = hits.partition_point(|h| !similar.contains(&h.entry.name));
            if self.expanded || exact == 0 {
                results.similar = hits.len() - exact;
            } else {
                hits.truncate(exact);
                results.matched = u32::try_from(exact).unwrap_or(u32::MAX);
            }
        }
        results
    }

    fn criteria(&self, global: bool) -> impl FnMut(&Path, &Entry) -> Option<NameMatch> + '_ {
        #[cfg(not(feature = "labs"))]
        let _ = global;
        let mut names = arke_core::filter::metadata_names(&self.native);
        let content = self
            .native
            .content_needle()
            .and_then(arke_core::content::ContentMatcher::new);
        move |dir, e| {
            if !arke_core::filter::entry_accepted(&self.native, e) {
                return None;
            }
            let tier = names(e, true)?;
            #[cfg(feature = "labs")]
            if !self.filters.is_empty() && !self.media_matches(dir, e, global) {
                return None;
            }
            content
                .as_ref()
                .is_none_or(|matcher| {
                    !arke_core::site::off_disk(dir)
                        && !e.is_cloud_placeholder()
                        && arke_core::content::worth_reading(e)
                        && matcher
                            .find_in(self.services.fs.as_ref(), &dir.join(&*e.name), &self.cancel)
                            .is_some()
                })
                .then_some(tier)
        }
    }
}
