// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Release-only rating search. No media reader, script engine or tag provider.
use super::Services;
use arke_core::{Entry, SearchResults, index_query};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Job {
    ratings: crate::labs::Query,
    native: index_query::Query,
    services: Services,
    cancel: Arc<AtomicBool>,
}
pub(super) struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed)
    }
}
impl super::Explorer {
    pub(super) fn labs_job(&self) -> Option<(Job, Cancel)> {
        if !self.query.contains(':') {
            return None;
        }
        let ratings = crate::labs::query(&self.query)?;
        let rest = index_query::tokens(&self.query)
            .into_iter()
            .filter_map(|(_, w)| crate::labs::Predicate::parse(w).is_none().then_some(w))
            .collect::<Vec<_>>()
            .join(" ");
        let cancel = Cancel(Arc::default());
        Some((
            Job {
                ratings,
                native: index_query::Query::parse(&rest, crate::platform::sys::clock()),
                services: self.services.clone(),
                cancel: cancel.0.clone(),
            },
            cancel,
        ))
    }
}
impl Job {
    pub(super) fn reads_files(&self) -> bool {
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
    pub(super) fn filter(self, root: &Path, entries: &[Entry]) -> Vec<Entry> {
        let mut accepts = self.criteria();
        entries
            .iter()
            .take_while(|_| !self.cancel.load(Ordering::Relaxed))
            .filter(|e| self.ratings.accepts(&root.join(&*e.name)) && accepts(root, e))
            .cloned()
            .collect()
    }
    pub(super) fn search(
        self,
        root: PathBuf,
        hidden: bool,
        generation: arke_core::Gen,
    ) -> SearchResults {
        let mut accepts = self.criteria();
        self.ratings
            .search_where(root, hidden, generation, &self.cancel, |p, e| {
                p.parent().is_some_and(|dir| accepts(dir, e))
            })
    }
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
}
