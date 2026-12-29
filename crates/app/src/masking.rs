// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-application display policy. Never store substituted names in the model.
use gpui::{App, DisplayLabelFilter, TextRun};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rule {
    pub find: String,
    pub replace: String,
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Config {
    pub enabled: bool,
    pub startup_checked: bool,
    pub username: bool,
    pub computer: bool,
    pub network: bool,
    pub user_label: String,
    pub pc_label: String,
    pub network_label: String,
    pub rules: Vec<Rule>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            startup_checked: true,
            username: true,
            computer: true,
            network: true,
            user_label: "User".into(),
            pc_label: "PC".into(),
            network_label: "NAS".into(),
            rules: vec![],
        }
    }
}

type Numbers = std::rc::Rc<std::collections::HashMap<usize, usize>>;
type Snapshot = (std::sync::Weak<Vec<arke_core::Entry>>, bool, Numbers);
struct Policy {
    // Weak snapshots cannot retain a directory or its names. Replacing the
    // policy or changing the extension preference invalidates the numbers.
    numbers: std::cell::RefCell<Vec<Snapshot>>,
    literals: Option<Regex>,
    hide_all: bool,
    replacements: Vec<String>,
    network: Option<Regex>,
    network_label: String,
}
impl gpui::Global for Policy {}
const DOTS: &str = "••••••";
fn label(s: &str) -> String {
    if s.trim().is_empty() || s.contains(['\r', '\n']) {
        DOTS.into()
    } else {
        s.into()
    }
}
impl Policy {
    fn compile(c: &Config) -> Self {
        let mut pairs: Vec<_> = c
            .rules
            .iter()
            .filter(|r| r.enabled && !r.find.trim().is_empty())
            .map(|r| (r.find.clone(), label(&r.replace)))
            .collect();
        if c.username {
            if let Ok(s) = std::env::var("USERNAME") {
                pairs.push((s, label(&c.user_label)));
            }
            if let Ok(s) = std::env::var("USERPROFILE")
                && let Some(n) = std::path::Path::new(&s).file_name()
            {
                pairs.push((n.to_string_lossy().into_owned(), label(&c.user_label)));
            }
        }
        if c.computer
            && let Ok(s) = std::env::var("COMPUTERNAME")
        {
            pairs.push((s, label(&c.pc_label)));
        }
        pairs.retain(|(s, _)| !s.is_empty());
        pairs.sort_by_key(|(s, _)| std::cmp::Reverse(s.chars().count()));
        // Display-only path captions in Japanese use a full-width yen sign
        // (U+FFE5). Also accept the narrow yen sign (U+00A5).
        // Keep matches in the original byte coordinates for styled labels.
        let pattern = pairs
            .iter()
            .map(|(s, _)| {
                let literal = regex::escape(s).replace(r"\\", r"[\\\x{FFE5}\x{A5}]");
                format!("({literal})")
            })
            .collect::<Vec<_>>()
            .join("|");
        let literals = (!pairs.is_empty())
            .then(|| RegexBuilder::new(&pattern).case_insensitive(true).build())
            .transpose();
        let network = c.network.then(|| {
            Regex::new(concat!(
                r"(?i)(?:[\\\x{FFE5}\x{A5}]{2}(?:\?[\\\x{FFE5}\x{A5}]UNC[\\\x{FFE5}\x{A5}])?|(?:smb|sftp|ftp|https?)://)",
                r"((?:[^\\\x{FFE5}\x{A5}/\s()@]*@)?(?:\[[^\\\x{FFE5}\x{A5}/\s()\]]+\]|[^\\\x{FFE5}\x{A5}/\s:()]+))",
                r"|(?:^|[\s(])((?:\d{1,3}\.){3}\d{1,3})",
            ))
        }).transpose();
        Self {
            // A rule list exceeding the regex size limit must never leak the input.
            hide_all: literals.is_err() || network.is_err(),
            literals: literals.unwrap_or_default(),
            replacements: pairs.into_iter().map(|(_, v)| v).collect(),
            network: network.unwrap_or_default(),
            network_label: label(&c.network_label),
            numbers: std::cell::RefCell::default(),
        }
    }
    fn rewrite(&self, s: &str, runs: Option<&mut Vec<TextRun>>) -> Option<String> {
        // Collect ranges in original byte coordinates. Never feed replacements back in.
        if self.hide_all {
            return hidden_label(s, runs);
        }
        let mut changes = Vec::new();
        if let Some(re) = &self.literals {
            // Start one character after the *start* of the match. A second
            // private name may start inside a path and end after it.
            let mut at = 0;
            let mut locations = re.capture_locations();
            while let Some(m) = re.captures_read_at(&mut locations, s, at) {
                // Each escaped, nonempty alternative has exactly one capture.
                let Some(i) = (1..locations.len()).find(|&i| locations.get(i).is_some()) else {
                    return hidden_label(s, runs);
                };
                changes.push((m.range(), self.replacements[i - 1].as_str()));
                if m.end() == s.len() {
                    break;
                }
                at = s.ceil_char_boundary(m.start() + 1);
            }
        }
        if let Some(re) = &self.network
            && s.contains(['\\', '/', '.', '￥', '¥'])
        {
            for cap in re.captures_iter(s) {
                let Some(m) = cap.get(1).or_else(|| cap.get(2)) else {
                    continue;
                };
                if matches!(m.as_str(), "?" | ".") {
                    continue;
                }
                // Do not consume the delimiter here. The next address may
                // need that same space as its leading boundary.
                if cap.get(2).is_some()
                    && (m.as_str().parse::<std::net::Ipv4Addr>().is_err()
                        || s[m.end()..].chars().next().is_some_and(|ch| {
                            !ch.is_whitespace()
                                && !matches!(ch, ')' | ':' | '/' | '\\' | '￥' | '¥')
                        }))
                {
                    continue;
                }
                changes.push((m.range(), self.network_label.as_str()));
            }
        }
        if changes.is_empty() {
            return None;
        }
        changes.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.len())));
        let mut out = String::with_capacity(s.len());
        let mut start = 0;
        let mut offsets: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
        for (r, v) in changes {
            if r.start < start {
                // A literal may cover only the beginning of a network
                // address. Hide the union without inserting a second label.
                start = start.max(r.end);
                if let Some((covered, _)) = offsets.last_mut() {
                    covered.end = start;
                }
                continue;
            }
            out.push_str(&s[start..r.start]);
            out.push_str(v);
            start = r.end;
            if runs.is_some() {
                offsets.push((r, out.len()));
            }
        }
        if let Some(styles) = runs {
            let (mut src, mut dst, mut i) = (0, 0, 0);
            for style in styles.iter_mut() {
                src += style.len;
                while i < offsets.len() && src > offsets[i].0.end {
                    i += 1;
                }
                let next = if i < offsets.len() && src > offsets[i].0.start {
                    offsets[i].1
                } else if i > 0 {
                    offsets[i - 1].1 + (src - offsets[i - 1].0.end)
                } else {
                    src
                };
                style.len = next - dst;
                dst = next;
            }
            styles.retain(|r| r.len > 0);
        }
        out.push_str(&s[start..]);
        Some(out)
    }
}
fn hidden_label(s: &str, runs: Option<&mut Vec<TextRun>>) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    if let Some(runs) = runs {
        runs.truncate(1);
        if let Some(run) = runs.first_mut() {
            run.len = DOTS.len();
        }
    }
    Some(DOTS.into())
}
// On slow storage, a first window may precede profile loading. Never paint its
// labels with real names while the display policy is still unknown.
pub(crate) fn pending(cx: &mut App) {
    cx.set_global(DisplayLabelFilter(|_, s, runs| {
        hidden_label(s, Some(runs)).map(Into::into)
    }));
}
pub(crate) fn observe(cx: &mut App) {
    cx.observe_global::<Policy>(|cx| cx.refresh_windows())
        .detach();
}
pub(crate) fn install(c: &Config, cx: &mut App) {
    if c.enabled {
        cx.set_global(Policy::compile(c));
        cx.set_global(DisplayLabelFilter(|cx, s, runs| {
            cx.try_global::<Policy>()?
                .rewrite(s, Some(runs))
                .map(Into::into)
        }));
    } else if cx.try_global::<DisplayLabelFilter>().is_some() {
        if cx.try_global::<Policy>().is_some() {
            cx.remove_global::<Policy>();
        }
        cx.remove_global::<DisplayLabelFilter>();
    }
}
pub(crate) fn numbers(
    snapshot: Option<&std::sync::Arc<Vec<arke_core::Entry>>>,
    entries: &[arke_core::Entry],
    extensions: bool,
    shown: impl Fn(&arke_core::Entry) -> gpui::SharedString,
    cx: &App,
) -> Numbers {
    let Some(policy) = cx.try_global::<Policy>() else {
        return Numbers::default();
    };
    if let Some(owner) = snapshot {
        for (weak, ext, map) in policy.numbers.borrow().iter() {
            if extensions == *ext && weak.as_ptr() == std::sync::Arc::as_ptr(owner) {
                return Numbers::clone(map);
            }
        }
    }
    // Sort only colliding names, using the original spelling as a stable
    // tie-breaker independent of scrolling, folder sort and menu sort.
    let mut groups = std::collections::HashMap::new();
    for (i, entry) in entries.iter().enumerate() {
        let raw = shown(entry);
        let alias = policy.rewrite(&raw, None);
        let key = alias.as_deref().unwrap_or(&raw).to_lowercase();
        let (first, changed, others) = groups.entry(key).or_insert((i, false, Vec::new()));
        *changed |= alias.is_some();
        if *first != i {
            if others.is_empty() {
                others.push(*first);
            }
            others.push(i);
        }
    }
    let mut result = std::collections::HashMap::new();
    for (_, changed, mut indices) in groups.into_values() {
        if changed && !indices.is_empty() {
            indices.sort_unstable_by(|&a, &b| entries[a].name.cmp(&entries[b].name));
            result.extend(indices.into_iter().enumerate().map(|(n, i)| (i, n + 1)));
        }
    }
    let numbers = Numbers::new(result);
    if let Some(owner) = snapshot {
        let mut cache = policy.numbers.borrow_mut();
        cache.retain(|(weak, _, _)| weak.strong_count() != 0);
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push((
            std::sync::Arc::downgrade(owner),
            extensions,
            Numbers::clone(&numbers),
        ));
    }
    numbers
}

pub(crate) fn active(cx: &App) -> bool {
    cx.try_global::<Policy>().is_some()
}
pub(crate) fn masked(s: &str, cx: &App) -> Option<String> {
    cx.try_global::<Policy>()?.rewrite(s, None)
}
pub(crate) fn title(s: String, cx: &App) -> String {
    if !active(cx) && cx.try_global::<DisplayLabelFilter>().is_some() {
        return "Flutto".into();
    }
    masked(&s, cx).unwrap_or(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy() -> Policy {
        let mut c = Config {
            enabled: true,
            username: false,
            computer: false,
            ..Default::default()
        };
        for (find, replace) in [
            ("foo", "bar"),
            ("Foo1", "日本"),
            ("bar", "Z"),
            ("株式会社A", ""),
            ("a[]", "2"),
        ] {
            c.rules.push(Rule {
                find: find.into(),
                replace: replace.into(),
                enabled: true,
            });
        }
        Policy::compile(&c)
    }
    #[test]
    fn leftmost_longest_literal_single_pass() {
        let p = policy();
        assert_eq!(
            p.rewrite("FOO1 foo bar 株式会社A a[]", None).unwrap(),
            "日本 bar Z •••••• 2"
        );
        assert!(p.rewrite("clip.1.2.3.4.mp4", None).is_none());
        assert_eq!(
            p.rewrite(r"Drive (\\192.168.1.2) \\server\Foo", None)
                .unwrap(),
            r"Drive (\\NAS) \\NAS\bar"
        );
        assert_eq!(
            p.rewrite("smb://hostname/bar", None).unwrap(),
            "smb://NAS/Z"
        );
    }
    #[test]
    fn network_masks_display_separators_and_adjacent_addresses() {
        let p = policy();
        for (input, expected) in [
            ("￥￥studio-nas￥Public", "￥￥NAS￥Public"),
            ("￥￥?￥UNC￥studio-nas￥Public", "￥￥?￥UNC￥NAS￥Public"),
            ("192.0.2.13 198.51.100.7", "NAS NAS"),
            ("192.0.2.13:80 198.51.100.7￥Public", "NAS:80 NAS￥Public"),
            (
                "sftp://studio@[2001:db8::10]:22/Public",
                "sftp://NAS:22/Public",
            ),
            (
                "https://name:test@studio.invalid:443/notes",
                "https://NAS:443/notes",
            ),
        ] {
            assert_eq!(p.rewrite(input, None).as_deref(), Some(expected));
        }
        assert!(
            p.rewrite("clip.1.2.3.4.mp4 192.0.2.13.png 999.1.1.1", None)
                .is_none()
        );
    }
    #[test]
    fn path_rules_cover_japanese_captions_without_changing_real_paths() {
        let mut c = Config {
            username: false,
            computer: false,
            ..Default::default()
        };
        c.rules.push(Rule {
            find: r"C:\Projects\Client".into(),
            replace: "Demo".into(),
            enabled: true,
        });
        let p = Policy::compile(&c);
        assert_eq!(
            p.rewrite("C:￥Projects￥Client￥Notes", None).as_deref(),
            Some("Demo￥Notes")
        );
        assert_eq!(
            p.rewrite(r"C:\Projects\Client\Notes", None).as_deref(),
            Some(r"Demo\Notes")
        );
    }
    #[test]
    fn overlapping_literals_cover_the_entire_private_name() {
        let mut c = Config {
            username: false,
            computer: false,
            network: false,
            ..Default::default()
        };
        for (find, replace) in [
            (r"C:\Users\Studio", "Demo"),
            ("Studio-秘密", "Client"),
            ("秘密写真", "Photo"),
            ("aa", "Pair"),
        ] {
            c.rules.push(Rule {
                find: find.into(),
                replace: replace.into(),
                enabled: true,
            });
        }
        let p = Policy::compile(&c);
        let src = "C:￥Users￥Studio-秘密写真￥Notes";
        assert_eq!(
            p.rewrite("C:￥Users￥Studio-秘密￥Notes", None).as_deref(),
            Some("Demo￥Notes")
        );
        let mut runs = src
            .chars()
            .map(|c| gpui::TextStyle::default().to_run(c.len_utf8()))
            .collect();
        let rewritten = p.rewrite(src, Some(&mut runs)).expect("masked");
        assert_eq!(rewritten, "Demo￥Notes");
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), rewritten.len());
        assert_eq!(p.rewrite("aaa", None).as_deref(), Some("Pair"));
        assert_eq!(p.rewrite("aa aa", None).as_deref(), Some("Pair Pair"));
    }
    #[test]
    fn unavailable_rules_never_echo_the_input() {
        let mut p = policy();
        p.hide_all = true;
        let mut runs = vec![gpui::TextStyle::default().to_run(6); 2];
        assert_eq!(p.rewrite("", None), None);
        assert_eq!(p.rewrite("Private label", None).as_deref(), Some(DOTS));
        assert_eq!(
            p.rewrite("秘密情報", Some(&mut runs)).as_deref(),
            Some(DOTS)
        );
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].len, DOTS.len());
    }
    #[test]
    fn network_and_custom_rules_cover_overlapping_ranges_in_styled_text() {
        let mut c = Config {
            username: false,
            computer: false,
            ..Default::default()
        };
        c.rules.push(Rule {
            find: r"\\Studio".into(),
            replace: "Alias".into(),
            enabled: true,
        });
        let p = Policy::compile(&c);
        let src = "￥￥Studio-秘密￥資料";
        let mut runs = src
            .chars()
            .map(|c| gpui::TextStyle::default().to_run(c.len_utf8()))
            .collect();
        let rewritten = p.rewrite(src, Some(&mut runs)).expect("masked");
        assert_eq!(rewritten, "Alias￥資料");
        let mut end = 0;
        for run in runs {
            end += run.len;
            assert!(rewritten.is_char_boundary(end));
        }
        assert_eq!(end, rewritten.len());
    }
    #[test]
    fn style_ranges_keep_utf8_boundaries() {
        let p = policy();
        let src = "ABCfoo1foo株式会社Afoo";
        let mut runs = src
            .chars()
            .map(|c| gpui::TextStyle::default().to_run(c.len_utf8()))
            .collect();
        let text = p.rewrite(src, Some(&mut runs)).unwrap();
        assert_eq!(text, "ABC日本bar••••••bar");
        let mut i = 0;
        for run in runs {
            i += run.len;
            assert!(text.is_char_boundary(i));
        }
        assert_eq!(i, text.len());
    }
}
