// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Compact scroll targets. Never keep a directory listing alive for its markers.
use super::Explorer;
use arke_core::{Entry, SortColumn, SortSpec};
use std::{
    cell::RefCell,
    path::Path,
    sync::{Arc, Weak},
};

impl crate::settings::Settings {
    pub(crate) fn jumps_for(&self, path: Option<&Path>) -> u8 {
        self.options_at(path).marker_mode(self)
    }
}

#[derive(Default)]
pub(super) struct Targets(RefCell<Option<Snapshot>>);
struct Snapshot {
    entries: Weak<Vec<Entry>>,
    mode: u8,
    column: SortColumn,
    mixed: bool,
    points: Vec<Section>,
}

pub(super) fn boundaries(
    items: &[Entry],
    order: SortSpec,
    mode: u8,
    days: arke_core::DayBuckets,
) -> Vec<(usize, bool)> {
    let mut points = Vec::new();
    if mode == 0 || items.len() < 2 {
        return points;
    }
    let first = items[0].is_dir_like();
    if !order.mixed && first != items[items.len() - 1].is_dir_like() {
        let i = items.partition_point(|e| e.is_dir_like() == first);
        if i > 0 && i < items.len() {
            points.push((i, true));
        }
    }
    if mode != 2 {
        return points;
    }
    use SortColumn::{Created, Extension, Modified, Name, Type};
    if !matches!(order.column, Name | Modified | Created | Type | Extension) {
        return points;
    }
    for (i, pair) in items.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        let changed = match order.column {
            Name => arke_core::name_bucket(&a.name) != arke_core::name_bucket(&b.name),
            Modified => days.section(a.modified) != days.section(b.modified),
            Created => days.section(a.created) != days.section(b.created),
            Extension => !a.extension().eq_ignore_ascii_case(b.extension()),
            Type => {
                (a.kind != b.kind || !a.extension().eq_ignore_ascii_case(b.extension()))
                    && arke_core::format::type_label(a) != arke_core::format::type_label(b)
            }
            _ => false,
        };
        if changed && (order.mixed || a.is_dir_like() == b.is_dir_like()) {
            points.push((i + 1, false));
            if points.len() >= 64 {
                break;
            }
        }
    }
    points
}

pub(super) type Section = (usize, bool, gpui::SharedString);

pub(super) fn sections(
    items: &[Entry],
    order: SortSpec,
    mode: u8,
    days: arke_core::DayBuckets,
) -> Vec<Section> {
    use rust_i18n::t;
    let points = boundaries(items, order, mode, days);
    let split = points.first().filter(|p| p.1).map(|p| p.0);
    points
        .iter()
        .enumerate()
        .map(|(n, &(i, main))| {
            let e = &items[i];
            let label = if main {
                if e.is_dir_like() {
                    t!("jump.dirs_start")
                } else {
                    t!("jump.files_start")
                }
                .into_owned()
            } else {
                super::groups::group_of(e, order.column, false, days)
            };
            let end = if main {
                items.len()
            } else {
                let next = points.get(n + 1).map_or(items.len(), |next| next.0);
                split.filter(|&at| i < at).map_or(next, |at| at.min(next))
            };
            let tip = if !main && n == 63 && end == items.len() {
                label
            } else {
                format!("{label}  ({})", end - i)
            };
            (i, main, tip.into())
        })
        .collect()
}

/// The primary marker comes first, even if earlier groups exist. Remap
/// the bounded set of markers in a single scan without copying any entries.
fn project_roots(points: &mut [Section], rows: &[arke_core::tree::TreeRow]) {
    if points.is_empty() { return; }
    let mut targets: Vec<_> = points.iter_mut().collect();
    targets.sort_unstable_by_key(|p| p.0);
    let mut roots = rows.iter().enumerate().filter(|(_, row)| row.depth == 0);
    let mut next = 0;
    for target in targets {
        let Some((row, _)) = roots.nth(target.0 - next) else { break };
        next = target.0 + 1;
        target.0 = row;
    }
}

impl Explorer {
    pub(super) fn jump_positions(
        &self,
        cx: &gpui::App,
        at: impl Fn(usize) -> f32,
    ) -> Vec<(f32, bool, gpui::SharedString)> {
        if self.search.mode || self.photos_active() {
            return vec![];
        }
        let Some(items) = self.view() else {
            return vec![];
        };
        let mode = crate::settings::SettingsStore::try_global(cx)
            .map_or(0, |s| s.read(cx).settings.jumps_for(self.display_path()));
        if mode == 0 {
            return vec![];
        }
        let mut cache = self.jump_targets.0.borrow_mut();
        let key = Arc::downgrade(&items);
        if !cache.as_ref().is_some_and(|c| {
            c.entries.ptr_eq(&key)
                && c.mode == mode
                && c.column == self.sort.column
                && c.mixed == self.sort.mixed
        }) {
            let days = super::groups::day_buckets(self.services.shell.as_ref());
            let points = if let Some((flat, rows)) = self.tree_flat()
                && Arc::ptr_eq(&flat, &items)
                && let Some(model) = &self.model
            {
                // The order belongs to the parent. An expanded subtree can contain
                // any combination of files and directories; it is not another group.
                let mut root = Arc::clone(&model.entries);
                if let Some(filter) = &self.picker_filter {
                    root = filter.apply(root);
                }
                let mut points = sections(&root, self.sort, mode, days);
                project_roots(&mut points, &rows);
                points
            } else {
                sections(&items, self.sort, mode, days)
            };
            *cache = Some(Snapshot {
                entries: key,
                mode,
                column: self.sort.column,
                mixed: self.sort.mixed,
                points,
            });
        }
        cache
            .iter()
            .flat_map(|s| s.points.iter())
            .map(|(i, primary, tip)| (at(*i), *primary, tip.clone()))
            .collect()
    }
}

#[test]
fn tree_jump_uses_root_counts_and_flat_positions() {
    use arke_core::{EntryKind::{Dir, File}, tree::{flatten, Expansion}};
    let entry = |name: &str, kind| Entry::new(name, kind, 0, None, 0);
    let child = [entry("nested", Dir), entry("first.txt", File), entry("last.txt", File)];
    let days = arke_core::DayBuckets { day: 0, offset: 0 };
    for count in [15, 28] {
        let mut root = vec![entry("a", Dir), entry("b", Dir)];
        root.extend((0..count).map(|i| entry(&format!("file{i}"), File)));
        let flat = flatten(&root, |n| if n == "a" { Expansion::Open(&child) } else { Expansion::Collapsed });
        for mode in [1, 2] {
            let mut points = sections(&root, SortSpec::by(SortColumn::Name, true, false), mode, days);
            project_roots(&mut points, &flat.rows);
            let (ix, _, tip) = points.iter().find(|p| p.1).unwrap();
            assert_eq!(flat.entries[*ix].name.as_ref(), "file0");
            assert!(tip.ends_with(&format!("({count})")));
            assert!(points.iter().all(|p| flat.rows[p.0].depth == 0));
        }
    }
}

#[test]
fn boundaries_follow_sort_and_ignore_interleaved_items() {
    use arke_core::EntryKind::{Dir, File};
    let items = [
        Entry::new("a", Dir, 0, None, 0),
        Entry::new("b", File, 0, None, 0),
        Entry::new("c", File, 0, Some(std::time::UNIX_EPOCH), 0),
    ];
    let days = arke_core::DayBuckets { day: 0, offset: 0 };
    let spec = SortSpec::by(SortColumn::Name, true, false);
    assert!(boundaries(&items, spec, 0, days).is_empty());
    assert_eq!(boundaries(&items, spec, 1, days), vec![(1, true)]);
    assert_eq!(
        boundaries(&items, spec, 2, days),
        vec![(1, true), (2, false)]
    );
    assert_eq!(
        boundaries(
            &items,
            SortSpec::by(SortColumn::Modified, true, false),
            2,
            days
        ),
        vec![(1, true), (2, false)]
    );
    assert!(boundaries(&items, SortSpec::by(SortColumn::Name, true, true), 1, days).is_empty());
}

#[test]
fn per_folder_overrides_are_exact_and_optional() {
    let mut settings = crate::settings::Settings::default();
    let path = Path::new(r"C:\images");
    settings.scroll_markers = 2;
    settings.set_folder_options(
        crate::folder_views::folder_key(path),
        crate::folder_options::FolderOptions {
            markers: Some(0),
            ..Default::default()
        },
    );
    assert_eq!(settings.jumps_for(Some(path)), 0);
    assert_eq!(settings.jumps_for(Some(&path.join("child"))), 2);
}
