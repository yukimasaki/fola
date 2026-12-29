// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Only the label is decorated. Navigation, tab identity and the hover path stay untouched.
use super::{Place, PlaceKind, TabRow, TabsSnapshot};
use crate::{settings::SettingsStore, theme};
use gpui::{App, Font, Pixels, SharedString, Window};
use std::{
    collections::BTreeMap,
    path::{Component, Path, Prefix},
    rc::Rc,
    sync::Arc,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, PartialEq)]
pub(super) struct Style {
    places: Arc<[Place]>,
    font: Font,
    size: Pixels,
    limit: Pixels,
    available: Pixels,
    smart: bool,
    grow: bool,
}

#[derive(Clone, PartialEq)]
pub(in crate::workspace) struct Hint {
    pub(in crate::workspace) text: SharedString,
    pub(in crate::workspace) size: Pixels,
    extra: Pixels,
}

impl TabRow {
    pub(in crate::workspace) fn visible_title(&self) -> SharedString {
        if self.hints.is_none() {
            return self.full_title();
        }
        let mut text = String::new();
        for (pane, title) in self.titles.iter().enumerate() {
            if pane != 0 {
                text.push_str(" | ");
            }
            if let Some(hint) = self.parent_hint(pane) {
                text.push_str(&hint.text);
            }
            text.push_str(title);
        }
        text.into()
    }

    pub(in crate::workspace) fn parent_hint(&self, pane: usize) -> Option<&Hint> {
        self.hints.as_ref()?.get(pane)?.as_ref()
    }
    pub(in crate::workspace) fn hint_width(&self, pane: usize) -> Pixels {
        self.parent_hint(pane).map_or(Pixels::ZERO, |h| h.extra)
    }
}

fn style(places: &Arc<[Place]>, cx: &App) -> Option<Style> {
    let s = &SettingsStore::try_global(cx)?.read(cx).settings;
    if !s.tab_parents || !crate::plugins::TAB_LAYOUT.enabled(s) {
        return None;
    }
    let horizontal = super::Workspace::horizontal_tabs(cx);
    let available = if horizontal {
        super::super::tabstrip::custom_width(cx).unwrap_or_else(|| theme::scaled_px(160.))
    } else {
        theme::sidebar_full_width()
    };
    Some(Style {
        places: Arc::clone(places),
        font: theme::ui_font_at(gpui::FontWeight::NORMAL),
        size: theme::fs_14() * 85.0 / 100.,
        limit: theme::scaled_px(f32::from(s.tab_parent_width.clamp(40, 200))),
        available,
        smart: true,
        grow: horizontal && s.fit_tab_titles && s.tab_parent_grow,
    })
}

/// Called after the existing snapshot has collected paths. A tab switch, hover,
/// repaint or selection change costs only a comparison and shared references.
pub(super) fn update(
    rows: &mut [TabRow],
    old: &TabsSnapshot,
    places: &Arc<[Place]>,
    window: &Window,
    cx: &App,
) -> Option<Style> {
    if rows.len() < 2 && !rows.first().is_some_and(TabRow::is_split) {
        return None;
    }
    let style = style(places, cx)?;
    if old.hint_style.as_ref() == Some(&style)
        && old.rows.len() == rows.len()
        && rows.iter().zip(&old.rows).all(|(a, b)| {
            a.id == b.id
                && a.titles == b.titles
                && a.folders == b.folders
                && a.named == b.named
                && a.pinned == b.pinned
        })
    {
        for (row, prev) in rows.iter_mut().zip(&old.rows) {
            row.hints = prev.hints.clone();
        }
        return Some(style);
    }
    let mut groups = BTreeMap::<String, Vec<(usize, usize)>>::new();
    for (ix, row) in rows.iter().enumerate().filter(|(_, r)| !r.named) {
        for (pane, (title, folder)) in row.titles.iter().zip(&row.folders).enumerate() {
            if folder.is_some() && !title.is_empty() {
                groups
                    .entry(title.to_lowercase())
                    .or_default()
                    .push((ix, pane));
            }
        }
    }
    let known = std::cell::OnceCell::new();
    for group in groups.values().filter(|v| v.len() > 1) {
        let paths: Vec<_> = group
            .iter()
            .filter_map(|&(i, p)| rows[i].folders[p].as_deref())
            .collect();
        let labels = parents(&paths, known.get_or_init(|| known_labels(places)));
        let mut unique: Vec<_> = labels.iter().filter(|s| !s.is_empty()).collect();
        unique.sort_unstable();
        unique.dedup();
        if unique.is_empty() {
            continue;
        }
        let mut common_lengths = BTreeMap::new();
        for (index, name) in unique.iter().enumerate() {
            let neighbours = [
                index.checked_sub(1).and_then(|i| unique.get(i)),
                unique.get(index + 1),
            ];
            let common = neighbours
                .into_iter()
                .flatten()
                .map(|other| {
                    name.graphemes(true)
                        .zip(other.graphemes(true))
                        .take_while(|(a, b)| a == b)
                        .count()
                })
                .max()
                .unwrap_or(0);
            common_lengths.insert(name.as_str(), common);
        }
        for (&(i, pane), name) in group.iter().zip(&labels) {
            if name.is_empty() {
                continue;
            }
            let row = &mut rows[i];
            let size = if row.pinned {
                style.size * (13. / 14.)
            } else {
                style.size
            };
            let measure = |s: &str, size: Pixels| {
                let run = gpui::TextRun {
                    len: s.len(),
                    font: style.font.clone(),
                    color: gpui::Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_line(s.to_owned().into(), size, &[run], None)
                    .width
            };
            let sep = measure(" › ", size);
            let grow = style.grow;
            let limit = if grow {
                style.limit
            } else {
                let mut room = style.available
                    - theme::icon()
                    - theme::s_8() * 3.
                    - super::super::tabstrip::close_room()
                    - theme::s_6();
                if row.is_split() {
                    room = (room - theme::icon() - theme::s_8()) * 0.5;
                }
                let title = measure(
                    &row.titles[pane],
                    if row.pinned {
                        theme::fs_13()
                    } else {
                        theme::fs_14()
                    },
                );
                style.limit.min((room - title).max(room * 0.54) - sep)
            };
            let common = common_lengths[name.as_str()];
            let short = if crate::masking::masked(name,cx).is_some(){name.to_string()}else{shorten(name, style.smart, common, |s| measure(s, size) <= limit)};
            if short.is_empty() {
                continue;
            }
            let text = format!("{short} › ");
            let extra = if grow {
                measure(&text, size).ceil()
            } else {
                Pixels::ZERO
            };
            let count = row.titles.len();
            let hints = row.hints.get_or_insert_with(|| vec![None; count].into());
            Rc::make_mut(hints)[pane] = Some(Hint {
                text: text.into(),
                size,
                extra,
            });
        }
    }
    Some(style)
}

// Leaf first. UNC shares and their server are distinct levels, just like drive letters.
fn components(path: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name.to_string_lossy().into_owned()),
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    names.push(format!("{}:", char::from(d)))
                }
                Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => {
                    names.push(host.to_string_lossy().into_owned());
                    names.push(share.to_string_lossy().into_owned());
                }
                _ => {}
            },
            _ => {}
        }
    }
    names.pop();
    names.reverse();
    names
}

// As for folder_title, compare full Windows paths, never just the leaf name.
// Build this index only on a cache miss and only when titles actually collide.
fn known_labels(places: &[Place]) -> BTreeMap<String, &str> {
    let mut labels = BTreeMap::new();
    for place in places {
        if matches!(place.kind, PlaceKind::Folder(_)) && !place.label.is_empty() {
            labels
                .entry(arke_core::path::key(&place.path))
                .or_insert(place.label.as_str());
        }
    }
    labels
}

/// Partition only the still ambiguous subset. Common intermediate levels
/// disappear, and repeated views of the same folder do not get invented labels.
fn parents(paths: &[&Path], known: &BTreeMap<String, &str>) -> Vec<String> {
    let levels: Vec<_> = paths.iter().map(|p| components(p)).collect();
    let mut pieces = vec![Vec::new(); paths.len()];
    let mut groups = vec![(0usize, (0..paths.len()).collect::<Vec<_>>())];
    while let Some((depth, group)) = groups.pop() {
        let mut buckets = BTreeMap::<Option<String>, Vec<usize>>::new();
        for i in group {
            buckets
                .entry(levels[i].get(depth).map(|s| s.to_lowercase()))
                .or_default()
                .push(i);
        }
        // Translate only the levels needed to distinguish tabs. Preserve raw
        // names if a translation would merge two otherwise distinct buckets.
        let differs = buckets.len() > 1;
        let mut translated = BTreeMap::new();
        let mut seen = BTreeMap::new();
        if differs && !known.is_empty() {
            for (key, indices) in &buckets {
                let Some(key) = key else { continue };
                for &i in indices {
                    let name = paths[i]
                        .ancestors()
                        .nth(depth + 1)
                        .and_then(|p| known.get(&arke_core::path::key(p)))
                        .copied()
                        .unwrap_or(&levels[i][depth]);
                    if seen
                        .insert(name.to_lowercase(), key)
                        .is_some_and(|old| old != key)
                    {
                        translated.clear();
                        break;
                    }
                    translated.insert(i, name);
                }
                if translated.is_empty() {
                    break;
                }
            }
        }
        for (key, indices) in buckets {
            if key.is_none() {
                continue;
            }
            if differs {
                for &i in &indices {
                    pieces[i].push(translated.get(&i).copied().unwrap_or(&levels[i][depth]));
                }
            }
            if indices.len() > 1 {
                groups.push((depth + 1, indices));
            }
        }
    }
    pieces
        .into_iter()
        .map(|mut p| {
            p.reverse();
            p.join(" › ")
        })
        .collect()
}

/// Binary search in grapheme clusters so a combining mark, emoji or kana stays intact.
fn shorten(name: &str, smart: bool, common: usize, fits: impl Fn(&str) -> bool) -> String {
    if fits(name) {
        return name.to_owned();
    }
    let chars: Vec<_> = name.graphemes(true).collect();
    let n = chars.len();
    let candidate = |count: usize, focus: bool| {
        if !focus {
            let left = count.div_ceil(2);
            return format!(
                "{}…{}",
                chars[..left].concat(),
                chars[n - (count - left)..].concat()
            );
        }
        let start = (n - count).min(common);
        let end = start + count;
        format!(
            "{}{}{}",
            if start > 0 { "…" } else { "" },
            chars[start..end].concat(),
            if end < n { "…" } else { "" }
        )
    };
    let best = |focus| {
        let mut low = 0;
        let mut high = n;
        while high - low > 1 {
            let mid = (low + high) / 2;
            if fits(&candidate(mid, focus)) {
                low = mid
            } else {
                high = mid
            }
        }
        (low > 0).then(|| candidate(low, focus)).unwrap_or_default()
    };
    if smart && common > 0 {
        let focus = best(true);
        if !focus.is_empty() {
            return focus;
        }
    }
    let middle = best(false);
    if middle.is_empty() && smart && n > 0 {
        let one = chars[common.min(n - 1)];
        if fits(one) {
            return one.to_owned();
        }
    }
    middle
}
#[cfg(test)]
mod tests {
    use super::*;

    fn labels(input: &[&str]) -> Vec<String> {
        parents(
            &input.iter().map(Path::new).collect::<Vec<_>>(),
            &BTreeMap::new(),
        )
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "Windows paths")]
    fn registered_parent_labels_follow_windows_paths() {
        use crate::shell::KnownFolder;
        let places = [
            Place {
                path: r"C:\Users\me\Desktop".into(),
                label: "デスクトップ".into(),
                kind: PlaceKind::Folder(KnownFolder::Desktop),
            },
            Place {
                path: r"D:\Redirected".into(),
                label: "ダウンロード".into(),
                kind: PlaceKind::Folder(KnownFolder::Downloads),
            },
        ];
        let index = known_labels(&places);
        let show = |a: &str, b: &str| parents(&[Path::new(a), Path::new(b)], &index);
        assert_eq!(
            show(r"c:\users\ME\Desktop\フルット", r"D:\本\フルット"),
            ["デスクトップ", "本"]
        );
        assert_eq!(
            show(r"C:\Users\me\Desktop\本\資料", r"D:\Redirected\本\資料"),
            ["デスクトップ", "ダウンロード"]
        );
        assert_eq!(
            show(r"C:\Other\Desktop\資料", r"D:\本\資料"),
            ["Desktop", "本"]
        );
        assert_eq!(
            show(r"C:\Users\me\Desktop\資料", r"D:\デスクトップ\資料"),
            ["Desktop", "デスクトップ"]
        );
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "Windows paths")]
    fn skipped_levels_and_subgroups() {
        assert_eq!(
            labels(&[
                r"D:\顧客A\2026年\資料",
                r"D:\顧客B\2026年\資料",
                r"D:\個人\資料"
            ]),
            ["顧客A › 2026年", "顧客B › 2026年", "個人"]
        );
        assert_eq!(
            labels(&[r"D:\顧客A\2026年\資料", r"D:\顧客B\2026年\資料"]),
            ["顧客A", "顧客B"]
        );
        assert_eq!(labels(&[r"D:\One\資料", r"d:\one\資料"]), ["", ""]);
        assert_eq!(
            labels(&[r"C:\backup\写真", r"D:\backup\写真"]),
            ["C:", "D:"]
        );
        assert_eq!(
            labels(&[r"\\NAS01\share\写真", r"\\NAS02\share\写真"]),
            ["NAS01", "NAS02"]
        );
    }

    #[test]
    fn shorten_around_differences() {
        let a = "株式会社サンプル東京営業所";
        let b = "株式会社サンプル大阪営業所";
        let common = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
        let fits = |s: &str| s.graphemes(true).count() <= 6;
        assert_eq!(shorten(a, true, common, fits), "…東京営業所");
        assert_eq!(shorten(b, true, common, fits), "…大阪営業所");
        assert_eq!(shorten("a👩‍💻bcdefg", false, 0, fits), "a👩‍💻b…fg");
        assert_eq!(shorten("顧客A", true, 2, fits), "顧客A");
        assert_eq!(shorten("ABCDE", true, 1, |_| false), "");
    }
}
