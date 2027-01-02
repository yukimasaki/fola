// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

/// Cache only the last filtered listing. A directory refresh or sort replaces
/// the source Arc and invalidates the cache without changing the file model.
#[derive(Default)]
pub(crate) struct TypeFilter {
    folders: bool,
    suffixes: Vec<String>,
    cache: std::cell::RefCell<
        Option<(
            std::sync::Weak<Vec<arke_core::Entry>>,
            std::sync::Arc<Vec<arke_core::Entry>>,
        )>,
    >,
}
impl TypeFilter {
    pub(crate) fn folders() -> Self {
        Self {
            folders: true,
            ..Default::default()
        }
    }
    pub(crate) fn new(label: &str) -> Self {
        let mut suffixes = vec![];
        if let Some((_, tail)) = label.rsplit_once('(')
            && let Some(pattern) = tail.strip_suffix(')')
        {
            for token in pattern.split([';', ',', ' ']).filter(|s| !s.is_empty()) {
                let Some(ext) = token.strip_prefix("*.") else {
                    return Self::default();
                };
                if ext.contains(['*', '?']) || ext.is_empty() {
                    return Self::default();
                }
                suffixes.push(format!(".{}", ext.to_lowercase()));
            }
        }
        Self {
            suffixes,
            ..Default::default()
        }
    }
    pub(crate) fn accepts(&self, entry: &arke_core::Entry) -> bool {
        entry.is_dir_like()
            || (!self.folders
                && (self.suffixes.is_empty() || {
                    let name = entry.name.to_lowercase();
                    self.suffixes.iter().any(|s| name.ends_with(s))
                }))
    }
    pub(crate) fn apply(
        &self,
        source: std::sync::Arc<Vec<arke_core::Entry>>,
    ) -> std::sync::Arc<Vec<arke_core::Entry>> {
        use std::sync::Arc;
        if !self.folders && self.suffixes.is_empty() {
            return source;
        }
        if let Some((old, shown)) = self.cache.borrow().as_ref()
            && old.as_ptr() == Arc::as_ptr(&source)
        {
            return shown.clone();
        }
        let shown: Arc<Vec<_>> = Arc::new(
            source
                .iter()
                .filter(|e| self.accepts(e))
                .cloned()
                .collect(),
        );
        *self.cache.borrow_mut() = Some((Arc::downgrade(&source), shown.clone()));
        shown
    }
}
#[test]
fn extensions() {
    assert_eq!(
        TypeFilter::new("Images (*.PNG;*.jpg)").suffixes,
        [".png", ".jpg"]
    );
    assert!(TypeFilter::new("All (*.*)").suffixes.is_empty());
    assert!(TypeFilter::new("Custom (foo*)").suffixes.is_empty());
}
