// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tab groups own presentation and membership only. Panes retain their normal lifetime.
use super::{DraggedTab, Workspace, sidebar::Sidebar};
use crate::{
    assets::Icon,
    settings::{SessionTab, SettingsStore},
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable, MouseButton, MouseDownEvent, Pixels,
    Point, Window, div, point, prelude::*, px, rgb, svg,
};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

mod panel;
use panel::Panel;
pub(super) fn update_dot() -> gpui::Div {
    div().flex_none().size(theme::s_8()).rounded(theme::R_FULL).bg(theme::signal())
}

const COLORS: [u32; 8] = [
    0x367ad8, 0x168268, 0x12a9ba, 0x7955c7, 0xc4497b, 0xc74936, 0xe29122, 0x687789,
];
const KEY: &str = "isark_group";
const PINS: &str = "isark_group_pins";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Group {
    pub(super) id: u64,
    name: String,
    color: usize,
    #[serde(skip)]
    pub(super) updated: bool,
    pub(super) folded: bool,
    pinned: bool,
}
impl Group {
    fn fresh() -> u64 {
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;
        LAST.fetch_max(n, std::sync::atomic::Ordering::Relaxed);
        LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
    pub(super) fn matches_value(&self, v: &serde_json::Value) -> bool {
        v["id"].as_u64() == Some(self.id)
            && v["name"].as_str() == Some(self.name.as_str())
            && v["color"].as_u64() == Some(self.color as u64)
            && v["folded"].as_bool() == Some(self.folded)
            && v["pinned"].as_bool() == Some(self.pinned)
    }
    pub(super) fn from_tab(t: &SessionTab) -> Option<Self> {
        serde_json::from_value(t.other.get(KEY)?.clone()).ok()
    }
    pub(super) fn tint(&self) -> gpui::Hsla {
        rgb(COLORS[self.color % 8]).into()
    }
}
#[derive(Default)]
pub(super) struct Groups {
    pub(super) items: Vec<Group>,
    panel: Option<Panel>,
    timer: Option<gpui::Task<()>>,
    leave: Option<gpui::Task<()>>,
    inside_panel: bool,
    drag_group: Option<u64>,
    preview: Option<(u64, usize)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Tab(usize),
    Header(Group, usize, Option<usize>),
}
#[derive(Clone)]
pub(super) struct DragGroup(pub(super) u64, String);
impl Render for DragGroup {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(theme::overlay())
            .rounded(theme::r_8())
            .p(theme::s_8())
            .child(self.1.clone())
    }
}
impl Workspace {
    pub(super) fn groups_on(&self, cx: &App) -> bool {
        self.picker.is_none() && crate::plugins::TAB_ACTIONS.active(cx)
    }
    pub(super) fn group(&self, id: u64) -> Option<&Group> {
        self.tools.groups.items.iter().find(|g| g.id == id)
    }
    pub(super) fn group_at(&self, ix: usize) -> Option<&Group> {
        self.group(self.tabs.get(ix)?.group?)
    }
    fn members(&self, id: u64) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (t.group == Some(id)).then_some(i))
            .collect()
    }
    pub(super) fn group_slots(&self, cx: &App) -> Vec<Slot> {
        if self.tools.groups.items.is_empty() || !self.groups_on(cx) {
            return vec![];
        }
        let mut members = HashMap::<u64, Vec<usize>>::new();
        for (i, t) in self.tabs.iter().enumerate() {
            if let Some(id) = t.group {
                members.entry(id).or_default().push(i);
            }
        }
        let mut out = Vec::new();
        let mut add = |g: &Group, slots: &mut Vec<Slot>| {
            let indices = members.remove(&g.id).unwrap_or_default();
            let mut group = g.clone();
            group.updated = g.folded && indices.iter().any(|&i| self.tabs[i].updated);
            if let Some((id, c)) = self.tools.groups.preview
                && g.id == id
            {
                group.color = c;
            }
            slots.push(Slot::Header(
                group,
                indices.len(),
                indices.contains(&self.active).then_some(self.active),
            ));
            if !g.folded {
                slots.extend(indices.into_iter().map(Slot::Tab));
            }
        };
        for g in self.tools.groups.items.iter().filter(|g| g.pinned) {
            add(g, &mut out);
        }
        let mut seen = HashSet::new();
        for (i, t) in self.tabs.iter().enumerate() {
            if let Some(id) = t.group
                && let Some(g) = self.group(id)
            {
                if !g.pinned && seen.insert(id) {
                    add(g, &mut out);
                }
            } else {
                out.push(Slot::Tab(i));
            }
        }
        out
    }
    pub(super) fn clean_groups(&mut self, cx: &mut Context<Self>) {
        if self.tools.groups.items.is_empty() {
            return;
        }
        let used: HashSet<_> = self.tabs.iter().filter_map(|t| t.group).collect();
        self.tools
            .groups
            .items
            .retain(|g| g.pinned || used.contains(&g.id));
        if self
            .tools
            .groups
            .panel
            .as_ref()
            .is_some_and(|p| self.group(p.id).is_none() || !self.groups_on(cx))
        {
            self.tools.groups.panel = None;
            self.tools.groups.preview = None;
        }
    }
    pub(super) fn restore_group(&mut self, ix: usize, group: Option<Group>) {
        if let Some(g) = group
            && let Some(tab) = self.tabs.get_mut(ix)
        {
            tab.group = Some(g.id);
            if self.group(g.id).is_none() {
                self.tools.groups.items.push(g);
            }
        }
    }
    pub(super) fn apply_workspace_groups(&mut self, tabs: &[SessionTab]) {
        let mut seen = HashSet::new();
        for saved in tabs.iter().filter_map(Group::from_tab) {
            if seen.insert(saved.id)
                && let Some(group) = self.tools.groups.items.iter_mut().find(|g| g.id == saved.id)
            {
                // A live pin protects the group even if the snapshot predates the pin.
                let pinned = group.pinned;
                *group = saved;
                group.pinned |= pinned;
            }
        }
    }
    pub(super) fn save_groups(&self, s: &mut crate::settings::Session) {
        let pins: Vec<_> = self
            .tools
            .groups
            .items
            .iter()
            .filter(|g| g.pinned)
            .collect();
        if !pins.is_empty() {
            s.other.insert(PINS.into(), serde_json::json!(pins));
        }
    }
    pub(super) fn load_groups(&mut self, s: &crate::settings::Session) {
        if let Some(v) = s.other.get(PINS)
            && let Ok(pins) = serde_json::from_value::<Vec<Group>>(v.clone())
        {
            for g in pins {
                if g.pinned && self.group(g.id).is_none() {
                    self.tools.groups.items.push(g);
                }
            }
        }
    }
    pub(super) fn groups_match(&self, s: &crate::settings::Session) -> bool {
        let pins = s
            .other
            .get(PINS)
            .and_then(|v| v.as_array())
            .map_or(&[][..], Vec::as_slice);
        let mut saved = pins.iter();
        for g in self.tools.groups.items.iter().filter(|g| g.pinned) {
            if !saved.next().is_some_and(|v| g.matches_value(v)) {
                return false;
            }
        }
        saved.next().is_none()
    }
    pub(super) fn inherit_group(&mut self, child: usize, parent: u64, cx: &App) {
        if self.groups_on(cx)
            && SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.group_children)
        {
            let group = self
                .tabs
                .iter()
                .find(|t| t.id == parent)
                .and_then(|t| t.group);
            self.tabs[child].group = group;
        }
    }
    pub(super) fn protected_group(&self, id: Option<u64>) -> bool {
        id.and_then(|id| self.group(id)).is_some_and(|g| g.pinned)
    }
    pub(super) fn assign_group(
        &mut self,
        ids: &[u64],
        target: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if target.is_some_and(|id| self.group(id).is_none()) {
            return;
        }
        let active = self.tabs[self.active].id;
        let picked: HashSet<_> = ids.iter().copied().collect();
        let mut moving = Vec::new();
        let mut rest = Vec::new();
        let mut first = None;
        for mut t in self.tabs.drain(..) {
            if picked.contains(&t.id) {
                first.get_or_insert(rest.len());
                t.group = target;
                moving.push(t);
            } else {
                rest.push(t);
            }
        }
        let at = target
            .and_then(|g| rest.iter().rposition(|t| t.group == Some(g)).map(|i| i + 1))
            .unwrap_or(first.unwrap_or(rest.len()));
        rest.splice(at..at, moving);
        rest.sort_by_key(|t| !t.pinned);
        self.tabs = rest;
        self.active = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
        self.clear_selection(cx);
        cx.notify();
    }
    pub(super) fn new_group(&mut self, ids: &[u64], w: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() || !self.groups_on(cx) {
            return;
        }
        let id = Group::fresh();
        let n = self.tools.groups.items.len();
        self.tools.groups.items.push(Group {
            id,
            name: format!("{} {}", t!("tg.group"), n + 1),
            color: n % 8,
            updated: false,
            folded: false,
            pinned: false,
        });
        self.assign_group(ids, Some(id), cx);
        self.edit_group(id, w.mouse_position(), true, w, cx);
    }
    pub(super) fn move_group(&mut self, id: u64, to: usize, cx: &mut Context<Self>) {
        if !self.groups_on(cx)
            || self.group(id).is_none()
            || self.tabs.get(to).is_some_and(|t| t.group == Some(id))
        {
            return;
        }
        let target = self.tabs.get(to).and_then(|t| t.group);
        let right = self
            .tabs
            .iter()
            .position(|t| t.group == Some(id))
            .is_some_and(|i| i < to);
        let anchor = if right {
            target
                .and_then(|v| self.tabs.iter().rposition(|t| t.group == Some(v)))
                .unwrap_or(to)
                .saturating_add(1)
        } else {
            target
                .and_then(|v| self.tabs.iter().position(|t| t.group == Some(v)))
                .unwrap_or(to)
        };
        let active = self.tabs[self.active].id;
        let at = self
            .tabs
            .iter()
            .take(anchor)
            .filter(|t| t.group != Some(id))
            .count();
        let (moving, mut rest): (Vec<_>, Vec<_>) =
            self.tabs.drain(..).partition(|t| t.group == Some(id));
        rest.splice(at..at, moving);
        rest.sort_by_key(|t| !t.pinned);
        self.tabs = rest;
        self.active = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
        if let Some(i) = self
            .tools
            .groups
            .items
            .iter()
            .position(|g| g.id == id && g.pinned)
        {
            let g = self.tools.groups.items.remove(i);
            let j = self
                .tools
                .groups
                .items
                .iter()
                .position(|g| Some(g.id) == target)
                .unwrap_or(self.tools.groups.items.len());
            self.tools.groups.items.insert(
                (j + usize::from(i <= j)).min(self.tools.groups.items.len()),
                g,
            );
        }
        cx.notify();
    }
    fn drop_in_group(&mut self, id: u64, w: &Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tab_drag.tab.take()
            && ix < self.tabs.len()
        {
            let ids = self
                .selected_indices(ix)
                .into_iter()
                .map(|i| self.tabs[i].id)
                .collect::<Vec<_>>();
            self.tab_drag
                .tabs
                .settle(self.tabs[ix].id, w.mouse_position(), 1.);
            self.assign_group(&ids, Some(id), cx);
        }
    }
}
impl super::sidebar::TabsSnapshot {
    pub(in crate::workspace) fn slots(&self) -> impl Iterator<Item = Slot> + use<> {
        let plan = self.plan.clone();
        let plain = if plan.is_empty() { self.rows.len() } else { 0 };
        plan.into_iter().chain((0..plain).map(Slot::Tab))
    }
    pub(in crate::workspace) fn active_slot(&self) -> usize {
        self.plan
            .iter()
            .position(|s| match s {
                Slot::Tab(i) => *i == self.active,
                Slot::Header(g, _, i) => g.folded && i.is_some(),
            })
            .unwrap_or(self.active)
    }
}
impl Sidebar {
    fn group_label(&self, g: &Group, count: usize, active: Option<usize>) -> String {
        if g.folded
            && let Some(i) = active
            && let Some(tab) = self.props.tabs.rows.get(i)
        {
            format!(
                "{} › {}",
                g.name,
                tab.titles.get(tab.active_pane).cloned().unwrap_or_default()
            )
        } else {
            format!("{}  {}", g.name, count)
        }
    }

    pub(super) fn group_width(&self, g: &Group, count: usize, active: Option<usize>,
        base: gpui::Pixels, window: &Window) -> gpui::Pixels {
        let label = self.group_label(g, count, active);
        let run = gpui::TextRun {
            len: label.len(), font: theme::ui_font_at(gpui::FontWeight::NORMAL),
            color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None,
        };
        let text = window.text_system().shape_line(label.into(), theme::fs_14(), &[run], None).width;
        let mut needed = text + theme::h_ctl() + theme::s_8() + theme::s_4() + theme::fs_14() + px(2.);
        if g.pinned { needed += theme::fs_12() + theme::s_4(); }
        if g.updated { needed += theme::s_8() + theme::s_4(); }
        needed.ceil().min(theme::scaled_px(320.)).max(base)
    }

    pub(super) fn group_header(
        &self,
        g: &Group,
        count: usize,
        active: Option<usize>,
        horizontal: bool,
        cx: &gpui::App,
    ) -> AnyElement {
        let id = g.id;
        let color = g.tint();
        let name = self.group_label(g, count, active);
        let drag = DragGroup(id, g.name.clone());
        let ws = self.workspace.clone();
        let icon = div()
            .id(("group-icon", id as usize))
            .debug_selector(move || format!("group-icon-{id}"))
            .flex_none()
            .size(theme::h_ctl())
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::r_4())
            .cursor_pointer()
            .hover(|s| s.bg(theme::wash_strong()))
            .tooltip(crate::workspace::tooltip(t!("tg.manage").into_owned()))
            .child(
                svg()
                    .path(Icon::Folder.path())
                    .size(theme::icon())
                    .text_color(color),
            )
            .on_hover(self.on_window(move |ws, over: &bool, _, cx| {
                if *over {
                    ws.stop_group_hover(cx);
                }
            }))
            .on_click(self.on_window(move |ws, e: &ClickEvent, w, cx| {
                cx.stop_propagation();
                ws.edit_group(id, e.position(), false, w, cx);
            }));
        let name_button = div()
            .id(("group-name", id as usize))
            .debug_selector(move || format!("group-name-{id}"))
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(theme::s_4())
            .cursor_pointer()
            .when(g.pinned, |d| {
                d.child(
                    svg()
                        .path(Icon::Pin.path())
                        .size(theme::fs_12())
                        .text_color(color),
                )
            })
            .when(g.updated, |d| d.child(update_dot().debug_selector(move || format!("group-updated-{id}"))))
            .child(div().flex_1().truncate().child(name))
            .child(if g.folded { "▸" } else { "▾" })
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .on_hover(
                self.on_window(move |ws, over: &bool, w, cx| ws.group_hover(id, *over, w, cx)),
            )
            .on_click(self.on_window(move |ws, _: &ClickEvent, w, cx| {
                ws.end_group_panel(w, cx);
                if let Some(g) = ws.tools.groups.items.iter_mut().find(|g| g.id == id) {
                    g.folded = !g.folded;
                }
                cx.notify();
            }))
            .on_drag(drag, move |d, _, _, cx| {
                let _ = ws.update(cx, |ws, cx| {
                    ws.stop_group_hover(cx);
                    ws.cancel_tab_hover(cx);
                });
                cx.new(|_| d.clone())
            });
        div()
            .id(("group-head", id as usize))
            .on_drag_move(self.on_window(move |ws, e: &gpui::DragMoveEvent<crate::explorer::DraggedFiles>, w, cx| {
                ws.drag_over_group(id, e.bounds, e.event.position, w, cx);
            }))
            .on_drag_move(self.on_window(move |ws, e: &gpui::DragMoveEvent<gpui::ExternalPaths>, w, cx| {
                ws.drag_over_group(id, e.bounds, e.event.position, w, cx);
            }))
            .debug_selector(move || format!("group-head-{id}"))
            .flex()
            .flex_none()
            .items_center()
            .rounded(theme::r_8())
            .pr(theme::s_8())
            .w_full()
            .map(|d| {
                #[cfg(feature = "labs")]
                if let Some(style) = crate::labs::tabs::active(cx) {
                    return style.corners(d);
                }
                d
            })
            .h(if horizontal {
                crate::plugins::tab_style::strip(cx).height
            } else {
                theme::h_row_side()
            })
            .bg(theme::blend(
                theme::overlay(),
                color.into(),
                if active.is_some() { 0.15 } else { 0.07 },
            ))
            .when(active.is_some() && g.folded, |d| {
                d.border_1().border_color(color)
            })
            .on_mouse_down(
                MouseButton::Right,
                self.on_window(move |ws, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    ws.edit_group(id, e.position, false, w, cx);
                }),
            )
            .drag_over::<DraggedTab>(|s, _, _, _| s.bg(theme::signal_wash()))
            .on_drop(self.on_window(move |ws, _: &DraggedTab, w, cx| {
                cx.stop_propagation();
                ws.drop_in_group(id, w, cx);
            }))
            .on_drop(self.on_window(move |ws, d: &DragGroup, _, cx| {
                cx.stop_propagation();
                if d.0 != id {
                    let ix = ws.members(id).first().copied().unwrap_or(ws.tabs.len());
                    ws.move_group(d.0, ix, cx);
                }
            }))
            .relative()
            .children(g.folded.then(|| crate::tab_transfer::group(&self.props.tabs.rows, id)).flatten())
            .child(icon)
            .child(name_button)
            .into_any_element()
    }
}
