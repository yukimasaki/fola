// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use crate::settings::{Session, SessionWindow, SettingsStore};
use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rule {
    pub path: PathBuf,
    pub recursive: bool,
    pub include: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Policy {
    pub rules: Vec<Rule>,
    pub purge_old: bool,
    pub recursive: bool,
    pub files: bool,
    pub tabs: bool,
    pub windows: u16,
    pub generations: u16,
    pub minutes: u16,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            rules: vec![],
            recursive: true,
            purge_old: true,
            files: true,
            tabs: true,
            windows: 20,
            generations: 10,
            minutes: 10,
        }
    }
}
fn key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    let s = s.trim_end_matches('\\');
    if let Some(unc) = s.strip_prefix(r"\\?\unc\") {
        format!(r"\\{unc}")
    } else {
        s.trim_start_matches(r"\\?\").into()
    }
}
impl Policy {
    pub(crate) fn add(&mut self, r: Rule) {
        let k = key(&r.path);
        self.rules.retain(|old| key(&old.path) != k);
        self.rules.push(r)
    }
    pub(crate) fn allows(&self, p: &Path, file: bool) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        let k = key(if file { p.parent().unwrap_or(p) } else { p });
        self.rules
            .iter()
            .filter_map(|r| {
                let prefix = key(&r.path);
                (k == prefix
                    || r.recursive && k.strip_prefix(&prefix).is_some_and(|s| s.starts_with('\\')))
                .then_some((prefix.len(), r.include))
            })
            .max_by_key(|x| x.0)
            .is_none_or(|x| x.1)
    }
    pub(crate) fn clean(&self, s: &mut Session) {
        if self.rules.is_empty() {
            return;
        }
        let mut map = vec![None; s.tabs.len()];
        let mut count = 0;
        for (ix, t) in s.tabs.iter_mut().enumerate() {
            let keep: Vec<_> = t.panes.iter().map(|p| self.allows(p, false)).collect();
            let mut allowed = keep.iter();
            t.expanded
                .retain(|_| allowed.next().copied().unwrap_or(false));
            let mut allowed = keep.iter();
            t.searches
                .retain(|_| allowed.next().copied().unwrap_or(false));
            for search in &mut t.searches {
                if search
                    .as_ref()
                    .and_then(|s| s.within.as_deref())
                    .is_some_and(|dir| !self.allows(dir, false))
                {
                    *search = None;
                }
            }
            if t.searches.iter().all(Option::is_none) {
                t.searches.clear();
            }
            if keep.contains(&false) {
                t.name = None;
                t.synced = false;
                t.active_pane = if keep.get(t.active_pane) == Some(&true) {
                    keep[..t.active_pane].iter().filter(|&&v| v).count()
                } else {
                    0
                };
                let mut allowed = keep.into_iter();
                t.panes.retain(|_| allowed.next().unwrap_or(false));
            }
            if !t.panes.is_empty() {
                map[ix] = Some(count);
                count += 1;
            }
        }
        s.tabs.retain(|t| !t.panes.is_empty());
        s.active = map.get(s.active).copied().flatten().unwrap_or(0);
        if let Some(split) = &mut s.split {
            let boundary = split.right_from.min(map.len());
            let right = map[..boundary].iter().flatten().count();
            if right == 0 || right == count {
                s.split = None;
            } else {
                split.right_from = right;
                for (side, shown) in split.shown.iter_mut().enumerate() {
                    *shown = map
                        .get(*shown)
                        .copied()
                        .flatten()
                        .filter(|&ix| (ix >= right) == (side == 1))
                        .unwrap_or(if side == 0 { 0 } else { right });
                }
            }
        }
        if let Some(ws) = &mut s.workspace {
            ws.tabs = ws
                .tabs
                .iter()
                .filter_map(|&i| map.get(i).copied().flatten())
                .collect();
            if ws.tabs.is_empty() {
                s.workspace = None;
            }
        }
    }
    pub(crate) fn filter(&self, w: &mut Vec<SessionWindow>) {
        if !self.rules.is_empty() {
            w.retain_mut(|v| {
                self.clean(&mut v.session);
                !v.session.tabs.is_empty()
            })
        }
    }
    pub(crate) fn purge(&self, s: &mut crate::settings::Settings) {
        s.history_files.retain(|p| self.allows(p, true));
        s.history_file_times.retain(|p, _| self.allows(p, true));
        s.history_tabs.retain_mut(|t| t.sanitize(self));

    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct Record {
    pub at: SystemTime,
    pub name: String,
    pub windows: Vec<SessionWindow>,
}
impl Record {
    pub(crate) fn new(name: String, windows: Vec<SessionWindow>) -> Self {
        Self {
            at: SystemTime::now(),
            name,
            windows,
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Book {
    pub manual: Vec<Record>,
    pub auto: Vec<Record>,
    pub closed: Vec<Record>,
}
impl Book {
    pub(crate) fn trim(&mut self, p: &Policy, purge: bool) {
        if purge {
            for list in [&mut self.auto, &mut self.closed] {
                list.retain_mut(|r| {
                    p.filter(&mut r.windows);
                    !r.windows.is_empty()
                });
            }
        }
        self.auto.truncate(p.generations.min(50) as usize);
        self.closed.truncate(p.windows.min(100) as usize);
    }
    fn capture(
        &mut self,
        p: &Policy,
        mut all: Vec<SessionWindow>,
        mut single: Vec<SessionWindow>,
    ) -> bool {
        p.filter(&mut all);
        p.filter(&mut single);
        let mut changed = false;
        if p.generations > 0
            && !all.is_empty()
            && self.auto.first().is_none_or(|r| r.windows != all)
        {
            self.auto.insert(0, Record::new(String::new(), all));
            changed = true;
        }
        if p.windows > 0 && !single.is_empty() {
            self.closed.insert(0, Record::new(String::new(), single));
            changed = true;
        }
        self.trim(p, false);
        changed
    }
}
type Job = Box<dyn FnOnce(&mut Book) -> bool + Send>;
type Reply = flume::Sender<Option<Book>>;
struct Writer(flume::Sender<(Job, Option<Reply>)>);
impl Global for Writer {}
fn worker(path: PathBuf, rx: flume::Receiver<(Job, Option<Reply>)>) {
    // No permanent in-memory copy: imported profiles may replace this file between jobs.
    while let Ok((job, reply)) = rx.recv() {
        let mut data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Book>(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Book::default()),
            _ => None,
        };
        let ok = data.as_mut().is_some_and(|b| {
            if !job(b) {
                return true;
            }
            if serde_json::to_vec(b).ok().is_some_and(|bytes| {
                arke_core::fs::replace_file(&path, &path.with_extension("tmp"), bytes).is_ok()
            }) {
                true
            } else {
                false
            }
        });
        if !ok {
            log::warn!("Tab history unavailable");
        }
        if let Some(reply) = reply {
            let _ = reply.send(if ok { data } else { None });
        }
    }
}
pub(crate) fn run(
    cx: &mut App,
    job: impl FnOnce(&mut Book) -> bool + Send + 'static,
    reply: Option<Reply>,
) {
    if crate::platform::paths::profile_id() == "guest" {
        return;
    }
    if !cx.has_global::<Writer>() {
        let Some(path) = SettingsStore::try_global(cx).and_then(|s| s.read(cx).path.clone()) else {
            return;
        };
        let (tx, rx) = flume::unbounded();
        crate::explorer::spawn_thread("tab-history", move || {
            worker(path.with_file_name("tab-history.json"), rx)
        });
        cx.set_global(Writer(tx));
        cx.on_app_quit(|cx| {
            let (tx, rx) = flume::bounded(1);
            let _ = cx.global::<Writer>().0.send((
                Box::new(move |_| {
                    let _ = tx.send(());
                    false
                }),
                None,
            ));
            async move {
                let _ = rx.recv_async().await;
            }
        })
        .detach();
    }
    let _ = cx.global::<Writer>().0.send((Box::new(job), reply));
}
pub(crate) fn capture(cx: &mut App, all: Vec<SessionWindow>, single: Option<SessionWindow>) {
    let Some(store) = SettingsStore::try_global(cx) else {
        return;
    };
    let s = &store.read(cx).settings;
    let p = s.history_policy.clone();
    if !crate::plugins::HISTORY.enabled(s)
        || (p.generations == 0 && (single.is_none() || p.windows == 0))
        || all.is_empty()
    {
        return;
    }
    run(
        cx,
        move |b| b.capture(&p, all, single.into_iter().collect()),
        None,
    );
}
pub(crate) fn timer(cx: &mut App) {
    if cfg!(test) || crate::platform::paths::profile_id() == "guest" {
        return;
    }
    cx.spawn(async move |cx| {
        let mut elapsed = 0;
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(60))
                .await;
            cx.update(|cx| {
                let Some(store) = SettingsStore::try_global(cx) else {
                    return;
                };
                let s = &store.read(cx).settings;
                elapsed += 1;
                if elapsed >= s.history_policy.minutes.clamp(1, 60) {
                    elapsed = 0;
                    if s.history_policy.generations > 0 && crate::plugins::HISTORY.enabled(s) {
                        capture(cx, crate::session::snapshot(cx), None);
                    }
                }
            });
        }
    })
    .detach();
}

pub(crate) fn add_rules(cx: &mut App, rules: impl IntoIterator<Item = Rule>, purge: bool) {
    SettingsStore::global(cx).update(cx, |s, cx| {
        s.update(
            |s| {
                s.history_policy.purge_old = purge;
                for r in rules {
                    s.history_policy.add(r);
                }
            },
            cx,
        )
    });
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    fn policy() -> Policy {
        let mut p = Policy::default();
        for (path, recursive, include) in [
            (r"\\NAS\Work", true, false),
            (r"\\nas\work\shared", true, true),
            (r"C:\A", false, false),
        ] {
            p.add(Rule {
                path: path.into(),
                recursive,
                include,
            });
        }
        p
    }
    #[test]
    fn paths_and_overrides() {
        let mut p = policy();
        assert!(!p.allows(Path::new(r"\\?\UNC\NAS\Work\private\a.doc"), true));
        assert!(p.allows(Path::new("//nas/WORK/shared/a"), false));
        assert!(p.allows(Path::new(r"\\nas\worker"), false));
        assert!(!p.allows(Path::new(r"c:\a\x.txt"), true));
        assert!(p.allows(Path::new(r"c:\a\b\x.txt"), true));
        p.add(Rule {
            path: "C:/a/".into(),
            recursive: true,
            include: true,
        });
        assert_eq!(p.rules.len(), 3);
        assert!(p.allows(Path::new(r"C:\A"), false));
    }
    #[test]
    fn excluded_panes_take_their_search_and_scope_with_them() {
        for left in [true, false] {
            let mut w = sample();
            let t = &mut w.session.tabs[1];
            t.searches = serde_json::from_value(serde_json::json!([
                {"text":"private"}, {"text":"public"}
            ]))
            .unwrap();
            if !left {
                t.panes.reverse();
                t.searches.reverse();
            }
            let mut windows = vec![w];
            policy().filter(&mut windows);
            let mut w: SessionWindow =
                serde_json::from_slice(&serde_json::to_vec(&windows[0]).unwrap()).unwrap();
            assert_eq!(w.session.tabs.len(), 1);
            let t = &mut w.session.tabs[0];
            assert_eq!(t.searches.len(), 1);
            let search = t.searches[0].as_mut().unwrap();
            assert_eq!(search.text, "public");
            search.within = Some(r"C:\A".into());
            policy().clean(&mut w.session);
            assert!(w.session.tabs[0].searches.is_empty());
        }
    }

    fn sample() -> SessionWindow {
        serde_json::from_value(serde_json::json!({"tabs":[{"panes":["C:\\A"]},{"panes":["C:\\A","D:\\safe"],"active_pane":1,"pinned":true,"expanded":[["secret"],["public"]]}],"active":1,"workspace":{"name":"work","tabs":[0,1]}})).unwrap()
    }
    #[test]
    fn split_keeps_visible_side() {
        let mut w = sample();
        policy().clean(&mut w.session);
        assert_eq!(w.session.active, 0);
        assert_eq!(w.session.tabs.len(), 1);
        let t = &w.session.tabs[0];
        assert!(t.pinned);
        assert_eq!(t.active_pane, 0);
        assert_eq!(t.panes, [PathBuf::from(r"D:\safe")]);
        assert_eq!(t.expanded[0][0], "public");
        assert_eq!(w.session.workspace.unwrap().tabs, [0]);
    }
    #[test]
    fn manual_is_separate_and_auto_deduplicates() {
        let mut b = Book::default();
        let mut p = policy();
        p.windows = 1;
        b.manual.push(Record::new("manual".into(), vec![sample()]));
        for _ in 0..3 {
            b.capture(&p, vec![sample()], vec![sample()]);
        }
        assert_eq!(b.auto.len(), 1);
        assert_eq!(b.closed.len(), 1);
        p.add(Rule {
            path: r"D:\".into(),
            recursive: true,
            include: false,
        });
        b.trim(&p, true);
        assert!(b.auto.is_empty() && b.closed.is_empty());
        assert_eq!(b.manual[0].windows[0], sample());
    }
    #[test]
    fn worker_roundtrip_and_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tab-history.json");
        let go = || {
            let (tx, rx) = flume::unbounded::<(Job, Option<Reply>)>();
            let (reply, out) = flume::bounded(1);
            tx.send((
                Box::new(|b| {
                    b.manual.push(Record::new("保存".into(), vec![sample()]));
                    true
                }),
                Some(reply),
            ))
            .unwrap();
            drop(tx);
            worker(path.clone(), rx);
            out.recv().unwrap()
        };
        assert_eq!(go().unwrap().manual.len(), 1);
        assert_eq!(go().unwrap().manual.len(), 2);
        std::fs::write(&path, b"broken").unwrap();
        assert!(go().is_none());
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }
}
