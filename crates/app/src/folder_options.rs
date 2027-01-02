// Copyright (C) 2027 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A single immutable snapshot per profile. Changes copy only the bucket containing
//! the edited path. Panes, visibility checks and the background writer share the rest.
use crate::folder_views::folder_key;
use crate::settings::{Density, Settings};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct FolderOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) extensions: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tree: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) density: Option<Density>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) thumbnails: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sizes: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) markers: Option<u8>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) descendants: bool,
}
/// File-row preferences belong to the directory that lists the item, even in a tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowOptions {
    pub(crate) extensions: bool,
    pub(crate) thumbnails: bool,
    pub(crate) sizes: bool,
}

impl FolderOptions {
    pub(crate) fn rows(self, settings: &crate::settings::Settings) -> RowOptions {
        RowOptions {
            extensions: self.extensions.unwrap_or(settings.show_extensions),
            thumbnails: self.thumbnails.unwrap_or(settings.show_thumbnails),
            sizes: self.sizes.unwrap_or(settings.folder_sizes),
        }
    }

    pub(crate) fn marker_mode(self, settings: &crate::settings::Settings) -> u8 {
        self.markers.unwrap_or(settings.scroll_markers).min(2)
    }

    pub(crate) fn specified(self) -> bool {
        Self {
            descendants: false,
            ..self
        } != Self::default()
    }
    pub(crate) fn merge(&mut self, other: Self) {
        self.extensions = self.extensions.or(other.extensions);
        self.tree = self.tree.or(other.tree);
        self.density = self.density.or(other.density);
        self.thumbnails = self.thumbnails.or(other.thumbnails);
        self.sizes = self.sizes.or(other.sizes);
        self.hidden = self.hidden.or(other.hidden);
        self.markers = self.markers.or(other.markers);
    }
}

pub(crate) mod compact;

type Bucket = BTreeMap<Arc<str>, FolderOptions>;
const BUCKETS: usize = 128;
#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct Index {
    buckets: Vec<Arc<Bucket>>,
    count: usize,
    hidden: usize,
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct Rules(Arc<Index>);

fn bucket(key: &str) -> usize {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    h.finish() as usize % BUCKETS
}
impl Rules {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.count == 0
    }
    pub(crate) fn has_hidden(&self) -> bool {
        self.0.hidden != 0
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, FolderOptions)> {
        self.0
            .buckets
            .iter()
            .flat_map(|b| b.iter().map(|(k, v)| (&**k, *v)))
    }
    pub(crate) fn keys(&self) -> Vec<Arc<str>> {
        let mut keys = Vec::with_capacity(self.0.count);
        for bucket in &self.0.buckets {
            keys.extend(bucket.keys().cloned());
        }
        keys.sort_unstable();
        keys
    }
    pub(crate) fn get(&self, key: &str) -> FolderOptions {
        if self.is_empty() {
            return FolderOptions::default();
        }
        self.0.buckets[bucket(key)]
            .get(key)
            .copied()
            .unwrap_or_default()
    }
    pub(crate) fn set(&mut self, key: String, mut val: FolderOptions) {
        if !val.specified() {
            val = FolderOptions::default();
        }
        if val.specified() && !crate::folder_views::valid_folder_path(Path::new(&key)) {
            return;
        }
        let old = self.get(&key);
        if old == val {
            return;
        }
        let idx = Arc::make_mut(&mut self.0);
        if idx.buckets.is_empty() {
            idx.buckets = vec![Arc::default(); BUCKETS];
        }
        let b = Arc::make_mut(&mut idx.buckets[bucket(&key)]);
        idx.hidden =
            idx.hidden - usize::from(old.hidden.is_some()) + usize::from(val.hidden.is_some());
        if val.specified() {
            if b.insert(key.into(), val).is_none() {
                idx.count += 1;
            }
        } else {
            b.remove(key.as_str());
            idx.count -= 1;
            if idx.count == 0 {
                *self = Self::default();
            }
        }
    }
    /// Return immediately on an unrelated shell rename. With many source paths
    /// it is cheaper to walk our own keys once than to probe each prefix.
    pub(crate) fn follow(
        &mut self,
        pairs: &[(std::path::PathBuf, std::path::PathBuf)],
        renames: &crate::workspace::Renames,
    ) {
        if self.is_empty() || pairs.is_empty() {
            return;
        }
        let mut edits = std::collections::BTreeMap::new();
        let mut consider = |key: &str, v: FolderOptions| {
            if let Some(new) = renames.rebased(Path::new(key)) {
                let dest = folder_key(&new);
                if dest != key {
                    edits.insert(key.to_owned(), (dest, v));
                }
            }
        };
        if pairs.len() <= 4 {
            for (from, _) in pairs {
                let prefix = folder_key(from);
                if prefix.is_empty() {
                    continue;
                }
                for b in &self.0.buckets {
                    for (key, v) in b.range::<str, _>((
                        std::ops::Bound::Included(prefix.as_str()),
                        std::ops::Bound::Unbounded,
                    )) {
                        if !key.starts_with(&prefix) {
                            break;
                        }
                        if arke_core::path::key_within(key, &prefix) {
                            consider(key, *v)
                        }
                    }
                }
            }
        } else {
            for (key, v) in self.iter() {
                consider(key, v)
            }
        }
        // Removing all sources first also handles exchanges. A destination's
        // existing rule always wins, including its choice to share with children.
        for key in edits.keys() {
            self.set(key.clone(), FolderOptions::default());
        }
        for (dest, v) in edits.into_values() {
            if !self.get(&dest).specified() {
                self.set(dest, v)
            }
        }
    }

    pub(crate) fn same_visibility(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.0, &other.0) {
            return true;
        }
        if self.0.hidden != other.0.hidden {
            return false;
        }
        if !self.has_hidden() {
            return true;
        }
        fn shown(b: &Bucket) -> impl Iterator<Item = (&str, bool, bool)> {
            b.iter()
                .filter_map(|(k, v)| Some((&**k, v.hidden?, v.descendants)))
        }
        self.0
            .buckets
            .iter()
            .zip(&other.0.buckets)
            .all(|(a, b)| Arc::ptr_eq(a, b) || shown(a).eq(shown(b)))
    }
    pub(crate) fn parent<T>(
        &self,
        key: &str,
        mut pick: impl FnMut(FolderOptions) -> Option<T>,
    ) -> Option<(String, T)> {
        if self.is_empty() {
            return None;
        }
        Path::new(key)
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
            .find_map(|p| {
                let k = folder_key(p);
                if k == key {
                    return None;
                }
                let rule = self.get(&k);
                if !rule.descendants {
                    return None;
                }
                Some((k, pick(rule)?))
            })
    }
    pub(crate) fn resolve(&self, key: &str) -> FolderOptions {
        let mut o = self.get(key);
        self.parent(key, |v| {
            o.merge(v);
            (o.extensions.is_some()
                && o.tree.is_some()
                && o.density.is_some()
                && o.thumbnails.is_some()
                && o.sizes.is_some()
                && o.hidden.is_some()
                && o.markers.is_some())
            .then_some(())
        });
        o
    }
    pub(crate) fn hidden(&self, path: &Path) -> Option<bool> {
        if !self.has_hidden() {
            return None;
        }
        let key = folder_key(path);
        self.get(&key)
            .hidden
            .or_else(|| self.parent(&key, |o| o.hidden).map(|(_, v)| v))
    }
}

impl Serialize for Rules {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.iter())
    }
}
impl<'de> Deserialize<'de> for Rules {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> serde::de::Visitor<'de> for Reader {
            type Value = Rules;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("folder rules")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut m: M) -> Result<Rules, M::Error> {
                let mut rules = Rules::default();
                while let Some((path, value)) = m.next_entry::<String, FolderOptions>()? {
                    let key = folder_key(Path::new(&path));
                    if !crate::folder_views::valid_folder_path(Path::new(&key)) {
                        return Err(serde::de::Error::custom("invalid folder path"));
                    }
                    let mut val = value;
                    let old = rules.get(&key);
                    val.merge(old);
                    val.descendants |= old.descendants;
                    rules.set(key, val);
                }
                Ok(rules)
            }
        }
        d.deserialize_map(Reader)
    }
}
impl Settings {
    pub(crate) fn local_options(&self, key: &str) -> FolderOptions {
        self.folder_options.get(key)
    }
    pub(crate) fn set_folder_options(&mut self, key: String, o: FolderOptions) {
        self.folder_options.set(key, o)
    }
    pub(crate) fn options_at(&self, path: Option<&Path>) -> FolderOptions {
        path.filter(|_| !self.folder_options.is_empty())
            .map_or_default(|p| self.folder_options.resolve(&folder_key(p)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inheritance_is_sparse_and_component_scoped() {
        let mut s = Settings::default();
        let root = Path::new(r"C:\photos");
        let child = root.join("raw");
        let leaf = child.join("2027");
        s.set_folder_options(
            folder_key(root),
            FolderOptions {
                extensions: Some(false),
                tree: Some(true),
                density: Some(Density::Compact),
                thumbnails: Some(false),
                sizes: Some(false),
                descendants: true,
                hidden: Some(true),
                markers: Some(2),
            },
        );
        s.set_folder_options(
            folder_key(&child),
            FolderOptions {
                extensions: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(s.options_at(Some(&child)).extensions, Some(true));
        let inherited = s.options_at(Some(&leaf));
        assert_eq!(inherited.extensions, Some(false));
        assert_eq!(inherited.thumbnails, Some(false));
        assert_eq!(inherited.sizes, Some(false));
        assert_eq!(inherited.density, Some(Density::Compact));
        assert_eq!(inherited.tree, Some(true));
        assert_eq!(s.jumps_for(Some(&leaf)), 2);
        assert!(s.hidden_for(Some(&leaf)));
        assert!(crate::folder_hidden::Visibility::of(&s).shows(&leaf));
        s.flip_hidden_for(Some(&child));
        assert!(!s.hidden_for(Some(&child)));
        assert!(s.hidden_for(Some(&leaf)));
        let mut rule = s.local_options(&folder_key(&child));
        rule.descendants = true;
        s.set_folder_options(folder_key(&child), rule);
        assert!(!s.hidden_for(Some(&leaf)));
        assert!(!crate::folder_hidden::Visibility::of(&s).shows(&leaf));
        assert_eq!(s.options_at(Some(&leaf)).extensions, Some(true));
        assert_eq!(s.options_at(Some(&leaf)).tree, Some(true));
        assert_eq!(
            s.options_at(Some(Path::new(r"C:\photos-old"))),
            FolderOptions::default()
        );
        assert_eq!(s.options_at(None), FolderOptions::default());
        let restored: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s.folder_options, restored.folder_options);
        assert!(
            !String::from_utf8(crate::settings::export_json(&s).unwrap())
                .unwrap()
                .contains("folder_options")
        );
    }
    #[test]
    #[cfg(windows)]
    fn move_retains_subtrees_and_destination_rules_and_uses_only_receipts() {
        use std::path::PathBuf;
        let mut r = Rules::default();
        for (key, n) in [
            (r"c:\a", 0),
            (r"c:\a\b", 1),
            (r"c:\ab", 2),
            (r"c:\a\c", 0),
            (r"d:\m\c", 2),
            (r"c:\incomplete", 1),
        ] {
            r.set(
                key.into(),
                FolderOptions {
                    markers: Some(n),
                    ..Default::default()
                },
            );
        }
        let changes = |r: &mut Rules, pairs: &[(PathBuf, PathBuf)]| {
            r.follow(
                pairs,
                &crate::workspace::Renames::new(
                    pairs.iter().map(|(a, b)| (a.as_path(), b.as_path())),
                ),
            )
        };
        let before = r.clone();
        changes(&mut r, &[]);
        assert_eq!(r, before);
        let completed = [(PathBuf::from(r"C:\A"), PathBuf::from(r"D:\M"))];
        changes(&mut r, &completed);
        assert!(!r.get(r"c:\a").specified());
        assert_eq!(r.get(r"d:\m").markers, Some(0));
        assert_eq!(r.get(r"d:\m\b").markers, Some(1));
        assert_eq!(r.get(r"d:\m\c").markers, Some(2));
        assert_eq!(r.get(r"c:\ab").markers, Some(2));
        assert_eq!(r.get(r"c:\incomplete").markers, Some(1));
        let done = r.clone();
        changes(&mut r, &completed);
        assert_eq!(r, done);
        changes(
            &mut r,
            &[
                (r"d:\m".into(), r"c:\ab".into()),
                (r"c:\ab".into(), r"d:\m".into()),
            ],
        );
        assert_eq!(r.get(r"c:\ab").markers, Some(0));
        assert_eq!(r.get(r"d:\m").markers, Some(2));
    }
}
