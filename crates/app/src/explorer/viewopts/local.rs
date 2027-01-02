// Copyright (C) 2027 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::folder_views::folder_key;
use crate::plugins::HIDDEN_SCOPE;
use std::borrow::Cow;

type Label = Cow<'static, str>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer) enum Field {
    Extensions,
    Tree,
    Density,
    Thumbnails,
    Sizes,
    Hidden,
    Markers,
}
use Field::{Extensions, Hidden, Markers, Sizes, Thumbnails, Tree};
const FIELDS: [Field; 7] = [
    Extensions,
    Tree,
    Field::Density,
    Thumbnails,
    Sizes,
    Hidden,
    Markers,
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer) enum Action {
    Open,
    Back,
    Edit(Field),
    Pick(Field, u8),
    Share,
    Reset,
    Manage,
    Page(usize),
    Inspect(usize),
    Remove,
}

// A page is a stable snapshot. Never rebuild it on hover, probe the filesystem,
// or use a shifted index to remove the next rule after a concurrent edit.
const PAGE: usize = 10;
pub(super) struct Manager {
    keys: Vec<std::sync::Arc<str>>,
    start: usize,
    selection: Option<(usize, crate::folder_options::FolderOptions)>,
}
impl Manager {
    fn choices(&self, items: &mut Vec<Choice>) {
        let mut add = |a| items.push(Choice::Folder(a));
        if self.selection.is_some() {
            add(Action::Remove);
            return;
        }
        if self.start > 0 {
            add(Action::Page(self.start.saturating_sub(PAGE)))
        }
        for i in self.start..(self.start + PAGE).min(self.keys.len()) {
            add(Action::Inspect(i))
        }
        if self.start + PAGE < self.keys.len() {
            add(Action::Page(self.start + PAGE))
        }
    }
}
fn editable(s: &Settings, mut rule: crate::folder_options::FolderOptions) -> bool {
    if !HIDDEN_SCOPE.enabled(s) {
        rule.hidden = None;
    }
    rule.specified()
}

impl Field {
    fn name(self) -> Label {
        match self {
            Extensions => t!("settings.show_extensions"),
            Tree => t!("settings.details_tree"),
            Self::Density => t!("view.density"),
            Thumbnails => t!("settings.show_thumbnails"),
            Sizes => t!("settings.folder_sizes"),
            Hidden => t!("settings.show_hidden"),
            Markers => t!("jump.scroll_markers"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Extensions => "extensions",
            Tree => "tree",
            Self::Density => "density",
            Thumbnails => "thumbnails",
            Sizes => "sizes",
            Hidden => "hidden",
            Markers => "markers",
        }
    }

    fn label(self, i: u8) -> Label {
        match (self, i) {
            (_, 0) => t!("xt2.auto"),
            (Self::Density, 1) => t!("density.compact"),
            (Self::Density, 2) => t!("density.standard"),
            (Self::Density, 3) => t!("density.comfortable"),
            (Markers, 1) => t!("onboarding.off"),
            (Markers, 2) => t!("jump.split"),
            (Markers, 3) => t!("jump.all"),
            (_, 1) => t!("onboarding.on"),
            _ => t!("onboarding.off"),
        }
    }

    fn fallback(self, s: &Settings, key: &str) -> (u8, String) {
        if let Some((parent, value)) = s.folder_options.parent(key, |o| {
            let v = self.index(o);
            (v != 0).then_some(v)
        }) {
            return (value, parent);
        }
        let global = match self {
            Self::Density => density_index(s.density),
            Markers => s.scroll_markers.min(2) + 1,
            other => {
                if match other {
                    Extensions => s.show_extensions,
                    Tree => s.details_tree,
                    Hidden => s.show_hidden,
                    Thumbnails => s.show_thumbnails,
                    Sizes => s.folder_sizes,
                    _ => unreachable!(),
                } {
                    1
                } else {
                    2
                }
            }
        };
        (global, t!("view.hidden_all").into_owned())
    }

    fn automatic(self, s: &Settings, key: &str) -> (String, String) {
        let (value, source) = self.fallback(s, key);
        (format!("{} ({})", self.label(0), self.label(value)), source)
    }

    fn target(self, s: &Settings, path: Option<&std::path::Path>) -> u8 {
        if self == Hidden && !HIDDEN_SCOPE.enabled(s) {
            return 0;
        }
        self.index(s.options_at(path))
    }

    pub(super) fn scope(self, s: &Settings, path: Option<&std::path::Path>) -> String {
        if self.target(s, path) == 0 {
            t!("view.hidden_all")
        } else {
            t!("view.hidden_here")
        }
        .into_owned()
    }

    pub(in crate::explorer) fn flip_local(self, s: &mut Settings, dir: &std::path::Path) -> bool {
        let index = self.target(s, Some(dir));
        if index == 0 {
            return false;
        }
        self.set(s, dir, if index == 1 { 2 } else { 1 });
        true
    }

    fn selected(self, s: &Settings, key: &str) -> u8 {
        self.index(s.local_options(key))
    }

    fn index(self, o: crate::folder_options::FolderOptions) -> u8 {
        let on = match self {
            Extensions => o.extensions,
            Tree => o.tree,
            Thumbnails => o.thumbnails,
            Sizes => o.sizes,
            Hidden => o.hidden,
            Markers => return o.markers.map_or(0, |v| v.min(2) + 1),
            Self::Density => return o.density.map_or(0, density_index),
        };
        on.map_or(0, |v| if v { 1 } else { 2 })
    }

    fn set(self, s: &mut Settings, path: &std::path::Path, i: u8) {
        let key = folder_key(path);
        let mut o = s.local_options(&key);
        let value = (i != 0).then_some(i == 1);
        match self {
            Extensions => o.extensions = value,
            Tree => o.tree = value,
            Thumbnails => o.thumbnails = value,
            Sizes => o.sizes = value,
            Self::Density => {
                o.density = i
                    .checked_sub(1)
                    .and_then(|v| DENSITIES.get(usize::from(v)).copied())
            }
            Hidden => {
                if !HIDDEN_SCOPE.enabled(s) {
                    return;
                }
                o.hidden = value;
            }
            Markers => o.markers = i.checked_sub(1),
        }
        s.set_folder_options(key, o);
    }
}
fn density_index(d: Density) -> u8 {
    match d {
        Density::Compact => 1,
        Density::Standard => 2,
        Density::Comfortable => 3,
    }
}

fn clear_local(s: &mut Settings, key: &str) {
    let mut rule = crate::folder_options::FolderOptions::default();
    if !HIDDEN_SCOPE.enabled(s) {
        let old = s.local_options(key);
        rule.hidden = old.hidden;
        rule.descendants = old.descendants;
    }
    s.set_folder_options(key.to_owned(), rule);
}

impl Explorer {
    pub(in crate::explorer) fn pick_density(&self, value: Density, cx: &mut Context<Self>) {
        let path = self.options_path();
        set(cx, |s| {
            if let Some(dir) = path.filter(|_| Field::Density.target(s, path) != 0) {
                Field::Density.set(s, dir, density_index(value));
            } else {
                s.density = value;
            }
        });
    }

    pub(in crate::explorer) fn local_choices(&self, cx: &App) -> Vec<Choice> {
        let mut choices = vec![Choice::Folder(Action::Back)];
        if let Some(manager) = &self.view_options.managed {
            manager.choices(&mut choices);
        } else if let Some(field) = self.view_options.field {
            let last = if matches!(field, Field::Density | Markers) {
                3
            } else {
                2
            };
            choices.extend((0..=last).map(|n| Choice::Folder(Action::Pick(field, n))));
        } else {
            choices.extend(
                FIELDS
                    .into_iter()
                    .filter(|&f| f != Hidden || HIDDEN_SCOPE.active(cx))
                    .map(|f| Choice::Folder(Action::Edit(f))),
            );
            choices.extend([
                Choice::Folder(Action::Share),
                Choice::Folder(Action::Reset),
                Choice::Folder(Action::Manage),
            ]);
        }
        choices
    }

    pub(in crate::explorer) fn back_folder_options(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.view_options.open || !self.view_options.local {
            return false;
        }
        self.choose_local(Action::Back, cx);
        true
    }

    pub(in crate::explorer) fn choose_local(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(dir) = self.options_path().map(std::path::Path::to_owned) else {
            self.close_view_options(cx);
            return;
        };
        let key = folder_key(&dir);
        let store = crate::settings::SettingsStore::global(cx);
        let s = &store.read(cx).settings;
        if matches!(action, Action::Reset | Action::Share) && !editable(s, s.local_options(&key)) {
            return;
        }
        let target = match action {
            Action::Manage => {
                let keys = s.folder_options.keys();
                if keys.is_empty() {
                    return;
                }
                self.view_options.managed = Some(Manager {
                    keys,
                    start: 0,
                    selection: None,
                });
                Some(Action::Back)
            }
            Action::Page(start) => {
                let Some(m) = &mut self.view_options.managed else {
                    return;
                };
                if start >= m.keys.len() {
                    return;
                }
                m.start = start;
                Some(Action::Inspect(start))
            }
            Action::Inspect(i) => {
                let Some(m) = &mut self.view_options.managed else {
                    return;
                };
                let Some(path) = m.keys.get(i) else { return };
                let o = s.local_options(path);
                if !editable(s, o) {
                    return;
                }
                m.selection = Some((i, o));
                Some(Action::Back)
            }
            Action::Remove => {
                let Some(m) = &mut self.view_options.managed else {
                    return;
                };
                let Some((i, rule)) = m.selection.take() else {
                    return;
                };
                let Some(path) = m.keys.get(i) else { return };
                set(cx, |s| {
                    if s.local_options(path) == rule && editable(s, rule) {
                        clear_local(s, path)
                    }
                });
                if !store.read(cx).settings.local_options(path).specified() {
                    m.keys.remove(i);
                }
                if m.keys.is_empty() {
                    self.view_options.managed = None;
                    Some(Action::Manage)
                } else {
                    if m.start >= m.keys.len() {
                        m.start = m.start.saturating_sub(PAGE);
                    }
                    Some(Action::Back)
                }
            }
            Action::Open => {
                self.view_options.local = true;
                Some(Action::Edit(Extensions))
            }
            Action::Back => {
                if let Some(m) = &mut self.view_options.managed {
                    if let Some((i, _)) = m.selection.take() {
                        Some(Action::Inspect(i))
                    } else {
                        self.view_options.managed = None;
                        Some(Action::Manage)
                    }
                } else if let Some(f) = self.view_options.field.take() {
                    Some(Action::Edit(f))
                } else {
                    self.view_options.local = false;
                    Some(Action::Open)
                }
            }
            Action::Edit(field) => {
                self.view_options.field = Some(field);
                let s = &crate::settings::SettingsStore::global(cx).read(cx).settings;
                Some(Action::Pick(field, field.selected(s, &key)))
            }
            Action::Pick(field, n) => {
                set(cx, |s| field.set(s, &dir, n));
                self.view_options.field = None;
                Some(Action::Edit(field))
            }
            Action::Share => {
                set(cx, |s| {
                    let mut o = s.local_options(&key);
                    o.descendants = !o.descendants;
                    s.set_folder_options(key, o);
                });
                None
            }
            Action::Reset => {
                set(cx, |s| {
                    clear_local(s, &key);
                });
                None
            }
        };
        if let Some(target) = target {
            self.view_options.local_scroll = gpui::ScrollHandle::new();
            self.flyout.at = self
                .view_choices(cx)
                .iter()
                .position(|c| *c == Choice::Folder(target))
                .unwrap_or(0);
            if self.view_options.local {
                self.view_options
                    .local_scroll
                    .scroll_to_item(self.flyout.at);
            }
        }
        cx.notify();
    }

    pub(super) fn local_row(
        &self,
        a: Action,
        s: &Settings,
        key: &str,
        mark: Mark,
        cx: &Context<Self>,
    ) -> AnyElement {
        let o = s.local_options(key);
        let auto = match a {
            Action::Edit(f) if f.selected(s, key) == 0 => Some(f.automatic(s, key)),
            Action::Pick(f, 0) => Some(f.automatic(s, key)),
            _ => None,
        };
        let manager = self.view_options.managed.as_ref();
        let managed_key = |i: usize| {
            manager
                .and_then(|m| m.keys.get(i))
                .map_or("", AsRef::as_ref)
        };
        let enabled = match a {
            Action::Share | Action::Reset => editable(s, o),
            Action::Manage => !s.folder_options.is_empty(),
            Action::Inspect(i) => editable(s, s.local_options(managed_key(i))),
            Action::Remove => manager
                .and_then(|m| m.selection)
                .is_some_and(|(i, v)| v == s.local_options(managed_key(i)) && editable(s, v)),
            _ => true,
        };
        let title = match a {
            Action::Manage => t!("folder.manage_rules"),
            Action::Back if manager.is_some() => t!("folder.manage_rules"),
            Action::Page(n) => {
                if n < manager.map_or(0, |m| m.start) {
                    t!("folder.prev_page")
                } else {
                    t!("folder.next_page")
                }
            }
            Action::Inspect(i) => {
                Label::Owned(crate::masking::title(managed_key(i).to_owned(), cx))
            }
            Action::Remove => {
                let (i, rule) = manager.and_then(|m| m.selection).unwrap_or_default();
                let mut lines = vec![crate::masking::title(managed_key(i).to_owned(), cx)];
                for f in FIELDS {
                    let v = f.index(rule);
                    if v != 0 && (f != Hidden || HIDDEN_SCOPE.enabled(s)) {
                        lines.push(format!("{} · {}", f.name(), f.label(v)));
                    }
                }
                if rule.descendants {
                    lines.push(t!("sort.subfolders").into_owned())
                }
                Label::Owned(lines.join("\n"))
            }
            Action::Open => t!("folder.options"),
            Action::Back => self
                .view_options
                .field
                .map_or_else(|| t!("folder.options"), Field::name),
            Action::Edit(f) => f.name(),
            Action::Pick(f, n) => auto
                .as_ref()
                .map_or_else(|| f.label(n), |(text, _)| Label::Owned(text.clone())),
            Action::Share => t!("sort.subfolders"),
            Action::Reset => t!("folder.clear_options"),
        };
        let (id, side, checked) = match a {
            Action::Manage => ("vo-local-manage".into(), "›".into(), None),
            Action::Page(n) => (format!("vo-local-page-{n}"), String::new(), None),
            Action::Inspect(i) => (format!("vo-local-inspect-{i}"), "›".into(), None),
            Action::Remove => ("vo-local-remove".into(), String::new(), None),
            Action::Back if manager.is_some() => {
                let m = manager.unwrap();
                (
                    "vo-folder-back".into(),
                    format!("{}/{}", m.start / PAGE + 1, m.keys.len().div_ceil(PAGE)),
                    None,
                )
            }
            Action::Open => {
                let path = self.options_path();
                let pinned = o != Default::default()
                    || s.options_at(path) != Default::default()
                    || s.hidden_override(path).is_some();
                (
                    "vo-folder".to_string(),
                    if pinned { "●  ›" } else { "›" }.to_string(),
                    None,
                )
            }
            Action::Back => ("vo-folder-back".to_string(), String::new(), None),
            Action::Edit(f) => (
                format!("vo-local-{}", f.key()),
                format!(
                    "{}  ▾",
                    auto.as_ref().map_or_else(
                        || f.label(f.selected(s, key)).into_owned(),
                        |(text, _)| text.clone()
                    )
                ),
                None,
            ),
            Action::Pick(f, n) => (
                format!("vo-local-{}-{n}", f.key()),
                String::new(),
                Some(n == f.selected(s, key)),
            ),
            Action::Share => (
                "vo-local-share".to_string(),
                String::new(),
                Some(o.descendants),
            ),
            Action::Reset => ("vo-local-reset".to_string(), String::new(), None),
        };
        let summary = (a == Action::Remove).then(|| title.to_string());
        let label = if a == Action::Remove {
            t!("folder.clear_options").into_owned()
        } else if a == Action::Back {
            format!("‹  {title}")
        } else {
            title.to_string()
        };
        let spoken = if a == Action::Back {
            format!("{}  {title}", t!("nav.back"))
        } else {
            format!("{title} {side}")
        };
        let this = cx.entity().downgrade();
        let role = match a {
            Action::Pick(..) => gpui::Role::RadioButton,
            Action::Share => gpui::Role::CheckBox,
            _ => gpui::Role::Button,
        };
        let source = auto
            .map(|(_, src)| crate::masking::title(src, cx))
            .or_else(|| matches!(a, Action::Inspect(_)).then(|| label.clone()));
        let spoken = source
            .as_ref()
            .map_or_else(|| spoken.clone(), |src| format!("{spoken} · {src}"));
        let button = div()
            .id(gpui::SharedString::from(id.clone()))
            .when_some(source, |d, src| d.tooltip(crate::workspace::tooltip(src)))
            .debug_selector(move || id)
            .a11y(role, spoken)
            .a11y_disabled(!enabled)
            .when_some(checked, |d, on| d.aria_toggled(crate::a11y::toggled(on)))
            .when(
                mark.0,
                gpui::StatefulInteractiveElement::aria_active_descendant,
            )
            .flex()
            .items_center()
            .flex_none()
            .min_h(theme::h_ctl())
            .py(theme::s_4())
            .px(theme::s_8())
            .gap(theme::s_6())
            .rounded(theme::r_4())
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|d| d.bg(theme::text_muted().opacity(0.12)))
            })
            .when(!enabled, |d| d.opacity(0.48))
            .when(mark.1, |d| d.shadow(theme::focus_ring()))
            .when_some(checked, |d, on| {
                d.child(
                    div()
                        .w(theme::s_20())
                        .flex_none()
                        .text_color(theme::signal())
                        .child(if on {
                            "✓"
                        } else if a == Action::Share {
                            "□"
                        } else {
                            ""
                        }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(matches!(a, Action::Inspect(_)), |d| d.truncate())
                    .child(label),
            )
            .when(!side.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_subtle())
                        .max_w(panel_w() * 0.46)
                        .child(side),
                )
            })
            .when(enabled, |d| {
                d.on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| this.choose_local(a, cx));
                })
            })
            .into_any_element();
        if let Some(text) = summary {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .min_w_0()
                .child(div().p(theme::s_8()).text_size(theme::fs_12()).child(text))
                .child(button)
                .into_any_element()
        } else {
            button
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn scope_and_automatic_values_are_per_field() {
        let mut s = Settings::default();
        let root = Path::new(r"C:\Work");
        let child = root.join("raw");
        let leaf = child.join("export");
        let key = folder_key(&leaf);
        Extensions.set(&mut s, root, 2);
        Field::Density.set(&mut s, &child, 1);
        for path in [root, child.as_path()] {
            let k = folder_key(path);
            let mut o = s.local_options(&k);
            o.descendants = true;
            s.set_folder_options(k, o);
        }
        assert_eq!(Extensions.fallback(&s, &key), (2, folder_key(root)));
        assert_eq!(Field::Density.fallback(&s, &key), (1, folder_key(&child)));
        assert_eq!(Hidden.target(&s, Some(&leaf)), 0);
        assert_eq!(Extensions.target(&s, Some(&leaf)), 2);
        assert!(!editable(&s, s.local_options(&key)));
        let global = s.show_extensions;
        ViewSwitch::ShowExtensions.flip_for(&mut s, Some(&leaf));
        assert_eq!(s.show_extensions, global);
        assert_eq!(Extensions.selected(&s, &key), 1);
        assert_eq!(Extensions.fallback(&s, &key).0, 2);
        clear_local(&mut s, &key);
        assert_eq!(Extensions.target(&s, Some(&leaf)), 2);
        assert_eq!(s.folder_options.iter().count(), 2);
    }
}
