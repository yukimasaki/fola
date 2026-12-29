// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

#[cfg(feature = "labs")]
use super::super::labs_media as media;
use super::{Facet, MenuChoice};
use arke_core::index_query::LabFacet::{self, *};
use rust_i18n::t;

#[cfg(not(feature = "labs"))]
const ALL: [LabFacet; 1] = [Rating];
#[cfg(feature = "labs")]
const ALL: [LabFacet; 6] = [Rating, Tags, Resolution, Duration, Ratio, Codec];

pub(in crate::explorer) fn enabled() -> impl Iterator<Item = Facet> {
    ALL.into_iter()
        .filter(|&f| {
            crate::labs::view(|r| match f {
                Rating => r.columns.iter().any(|c| c.id == id(f)),
                #[cfg(feature = "labs")]
                Tags => r.columns.iter().any(|c| c.id == id(f)),
                #[cfg(feature = "labs")]
                _ => r.enabled(id(f)),
            })
        })
        .map(Facet::Labs)
}

pub(super) const fn id(f: LabFacet) -> &'static str {
    match f {
        Rating => "star-rating",
        #[cfg(feature = "labs")]
        Tags => "tags",
        #[cfg(feature = "labs")]
        Resolution => media::DIM,
        #[cfg(feature = "labs")]
        Duration => media::TIME,
        #[cfg(feature = "labs")]
        Ratio => media::RATIO,
        #[cfg(feature = "labs")]
        Codec => media::CODEC,
    }
}

pub(super) const fn clear_id(f: LabFacet) -> &'static str {
    match f {
        Rating => "rating-clear",
        #[cfg(feature = "labs")]
        Tags => "tags-clear",
        #[cfg(feature = "labs")]
        Resolution => "resolution-clear",
        #[cfg(feature = "labs")]
        Duration => "duration-clear",
        #[cfg(feature = "labs")]
        Ratio => "ratio-clear",
        #[cfg(feature = "labs")]
        Codec => "codec-clear",
    }
}

pub(super) fn name(f: LabFacet) -> String {
    match f {
        Rating => t!("plugins.ratings").into_owned(),
        #[cfg(feature = "labs")]
        Tags => t!("labs.tags").into_owned(),
        #[cfg(feature = "labs")]
        _ => media::title(id(f)),
    }
}

pub(in crate::explorer) fn active(q: &str) -> Option<LabFacet> {
    let (k, _) = q.trim().split_once(':')?;
    match k.to_ascii_lowercase().as_str() {
        "rating" => crate::labs::query(q).map(|_| Rating),
        #[cfg(not(feature = "labs"))]
        _ => None,
        #[cfg(feature = "labs")]
        "labtag" => crate::labs::query(q).map(|_| Tags),
        #[cfg(feature = "labs")]
        _ => match media::Filter::parse(q)? {
            media::Filter::Resolution(..) | media::Filter::Number("width" | "height", ..) => {
                Some(Resolution)
            }
            media::Filter::Number(..) => Some(Duration),
            media::Filter::Ratio(..) => Some(Ratio),
            media::Filter::Codec(..) => Some(Codec),
        },
    }
}

fn presets(f: LabFacet) -> Vec<(String, String)> {
    match f {
        Rating => (1..=5)
            .rev()
            .map(|n| ("★".repeat(n), format!("rating:{n}")))
            .chain(
                (2..=4)
                    .rev()
                    .map(|n| (format!("≥ {}", "★".repeat(n)), format!("rating:>={n}"))),
            )
            .collect(),
        #[cfg(feature = "labs")]
        Tags => crate::labs::labels()
            .into_iter()
            .map(|tag| {
                let term = format!("labtag:\"{}\"", tag.replace('"', "\"\""));
                (tag, term)
            })
            .collect(),
        #[cfg(feature = "labs")]
        Resolution => [
            "1280x720",
            "1920x1080",
            "2560x1440",
            "3840x2160",
            "7680x4320",
            "720x1280",
            "1080x1920",
            "2160x3840",
        ]
        .into_iter()
        .map(|s| (s.replace('x', " × "), format!("resolution:{s}")))
        .collect(),
        #[cfg(feature = "labs")]
        Duration => [
            ("< 00:01:00", "<60"),
            ("< 00:05:00", "<5m"),
            ("≥ 00:05:00", ">=5m"),
            ("≥ 00:10:00", ">=10m"),
            ("≥ 00:30:00", ">=30m"),
            ("≥ 01:00:00", ">=1h"),
            ("≥ 02:00:00", ">=2h"),
        ]
        .into_iter()
        .map(|(label, v)| (label.into(), format!("duration:{v}")))
        .collect(),
        #[cfg(feature = "labs")]
        Ratio => ["16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "1:1", "21:9"]
            .into_iter()
            .map(|s| (s.into(), format!("ratio:{s}")))
            .collect(),
        #[cfg(feature = "labs")]
        Codec => [
            "H.264", "H.265", "AV1", "VP9", "VP8", "MPEG-4", "WMV9", "VC-1",
        ]
        .into_iter()
        .map(|s| {
            (
                if s == "H.265" { "H.265 (HEVC)" } else { s }.into(),
                format!("codec:{s}"),
            )
        })
        .collect(),
    }
}

fn same(f: LabFacet, q: &str, term: &str) -> bool {
    match f {
        #[cfg(feature = "labs")]
        Tags => crate::labs::Predicate::parse(q) == crate::labs::Predicate::parse(term),
        Rating => crate::labs::Predicate::parse(q) == crate::labs::Predicate::parse(term),
        #[cfg(feature = "labs")]
        _ => media::Filter::parse(q) == media::Filter::parse(term),
    }
}

pub(super) fn rewrite(q: &str, facet: Option<LabFacet>, term: Option<&str>) -> String {
    #[cfg(feature = "labs")]
    if facet == Some(Tags)
        && let Some(tag) = term
    {
        let mut words: Vec<_> = arke_core::index_query::tokens(q)
            .into_iter()
            .map(|(_, w)| w)
            .collect();
        let before = words.len();
        words.retain(|w| active(w) != Some(Tags) || !same(Tags, w, tag));
        if words.len() == before {
            words.push(tag);
        }
        return words.join(" ");
    }
    let mut parts = Vec::new();
    let mut pending = term;
    for (_, word) in arke_core::index_query::tokens(q) {
        if let Some(found) = active(word)
            && facet.is_none_or(|f| f == found)
        {
            if let Some(t) = pending.take() {
                parts.push(t);
            }
        } else {
            parts.push(word);
        }
    }
    parts.extend(pending);
    parts.join(" ")
}

fn current(f: LabFacet, q: &str) -> Option<&str> {
    arke_core::index_query::tokens(q)
        .into_iter()
        .map(|(_, word)| word)
        .find(|w| active(w) == Some(f))
}

pub(super) fn value(f: LabFacet, q: &str) -> Option<String> {
    #[cfg(feature = "labs")]
    if f == Tags {
        let names: Vec<_> = arke_core::index_query::tokens(q)
            .into_iter()
            .filter_map(|(_, w)| {
                if active(w) != Some(Tags) {
                    return None;
                }
                Some(w.split_once(':')?.1.trim_matches('"').replace("\"\"", "\""))
            })
            .collect();
        return (!names.is_empty()).then(|| names.join(", "));
    }
    let q = current(f, q)?;
    Some(
        presets(f)
            .into_iter()
            .find(|(_, term)| same(f, q, term))
            .map_or_else(|| q.trim().to_owned(), |(label, _)| label),
    )
}

pub(super) fn choices(f: LabFacet, q: &str) -> Vec<MenuChoice> {
    #[cfg(feature = "labs")]
    let all = q;
    let matches_current = |f: LabFacet, current: &str, term: &str| {
        #[cfg(feature = "labs")]
        if f == Tags {
            return arke_core::index_query::tokens(all)
                .into_iter()
                .any(|(_, w)| same(f, w, term));
        }
        same(f, current, term)
    };
    let current = current(f, q);
    let set = current.is_some();
    let q = current.unwrap_or_default();
    let mut out = vec![MenuChoice {
        label: t!("filter.remove").into_owned(),
        term: None,
        selected: !set,
    }];
    out.extend(presets(f).into_iter().map(|(label, term)| MenuChoice {
        selected: set && matches_current(f, q, &term),
        label,
        term: Some(term),
    }));
    if !out.iter().any(|c| c.selected) {
        out.insert(
            1,
            MenuChoice {
                label: q.trim().into(),
                term: Some(q.into()),
                selected: true,
            },
        );
    }
    #[cfg(feature = "labs")]
    if out.len() == 1 && f == Tags {
        out[0].label = t!("labs.no_filter_tags").into_owned();
    }
    out
}
