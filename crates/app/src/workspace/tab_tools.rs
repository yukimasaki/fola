// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Window-local tab management. Indices are resolved from live IDs at action time.
use super::{Workspace, sidebar::SidebarAction as A};
use crate::settings::SettingsStore;
use gpui::{App, Context, SharedString, Window};
use rust_i18n::t;
use std::collections::HashSet;
#[derive(Default)]
pub(super) struct TabTools {
    pub(super) groups: super::groups::Groups,
    pub(super) selected: HashSet<u64>,
    anchor: Option<u64>,
    recent: Vec<u64>,
    pub(super) cycle: Vec<u64>,
    pub(super) force: bool,
    pub(super) top: bool,
    pub(super) window_color: Option<arke_core::tags::TagColor>,
    pub(super) close_target: Option<u64>,
    pub(super) hover: Option<(u64, gpui::Task<()>)>,
    pub(super) press: Option<gpui::Point<gpui::Pixels>>,
    pub(super) keys: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    ColorMenu,
    Color(Option<arke_core::tags::TagColor>, bool),
    Group,
    Ungroup,
    All,
    Pin(bool),
    Copy,
    Favorites,
    Refresh,
    Duplicate,
    Split,
    Save,
    Close,
    Left,
    MoveStart,
    MoveEnd,
    MoveWindow,
    MoveTo(gpui::WindowHandle<Workspace>),
    MoveMenu,
    CloseMenu,
    Recent,
    Undo(usize),
    Properties,
    Next,
    BlankWindow,
    Children,
}
pub(super) fn saved_color(tab: &crate::settings::SessionTab) -> Option<arke_core::tags::TagColor> {
    tab.other.get("isark_tab_color")?.as_str()?.parse().ok()
}

pub(super) fn saved_window_color(s: &crate::settings::Session) -> Option<arke_core::tags::TagColor> {
    s.other.get("flutto_window_color")?.as_str()?.parse().ok()
}

pub(super) fn palette() -> impl Iterator<Item = (String, Option<arke_core::tags::TagColor>)> {
    arke_core::tags::TagColor::SET.into_iter().map(|color| {
        (crate::explorer::tagging::color_name(color), Some(color))
    })
}

type Rows = Vec<(SharedString, A)>;
impl Workspace {
    pub(super) fn remember_top(&self, cx: &App) -> bool {
        self.picker.is_none()
            && crate::plugins::TITLE.active(cx)
            && SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.remember_top)
    }
    pub(super) fn restore_window_style(&mut self, s: &crate::settings::Session, w: &mut Window, cx: &App) {
        self.tools.window_color = saved_window_color(s);
        if self.remember_top(cx) && s.other.get("isark_top").and_then(|v| v.as_bool()) == Some(true)
        {
            crate::plugins::title::set_top(w, true);
            self.tools.top = crate::plugins::title::top(w);
        }
    }
    pub(super) fn insertion_slot(&self, at: usize, cx: &App) -> usize {
        let Some(store) = SettingsStore::try_global(cx) else {
            return at;
        };
        let s = &store.read(cx).settings;
        if !crate::plugins::TAB_ACTIONS.enabled(s) {
            return at;
        }
        match s.tab_insert {
            1 => self.tabs.len(),
            2 => self.active + 1,
            3 => {
                self.tabs
                    .iter()
                    .rposition(|t| t.opener == Some(self.tabs[self.active].id))
                    .filter(|&ix| ix > self.active)
                    .unwrap_or(self.active)
                    + 1
            }
            _ => at,
        }
    }
    pub(super) fn close_target(&self, ix: usize, cx: &App) -> Option<u64> {
        let s = &SettingsStore::try_global(cx)?.read(cx).settings;
        if !crate::plugins::TAB_ACTIONS.enabled(s) {
            return None;
        }
        let current = self.tabs[ix].id;
        match s.tab_after {
            1 => ix.checked_sub(1).map(|i| self.tabs[i].id),
            2 => self.tabs.get(ix + 1).map(|t| t.id),
            3 => self
                .tools
                .recent
                .iter()
                .copied()
                .find(|&id| id != current && self.tabs.iter().any(|t| t.id == id)),
            4 => self.tabs[ix].opener,
            _ => None,
        }
    }
    pub(super) fn remember_active(&mut self) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let id = t.id;
        if self.tools.recent.first() == Some(&id) {
            return;
        }
        let recent = &mut self.tools.recent;
        recent.retain(|&i| i != id);
        if recent.len() > self.tabs.len() + 16 {
            let live = self.tabs.iter().map(|t| t.id).collect::<HashSet<_>>();
            recent.retain(|i| live.contains(i));
        }
        recent.insert(0, id);
    }
    pub(super) fn cycle_recent(
        &mut self,
        back: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !crate::plugins::TAB_ACTIONS.active(cx)
            || !SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.tab_mru)
        {
            return false;
        }
        self.remember_active();
        let id = self.tabs[self.active].id;
        if self.tools.cycle.is_empty() {
            let mut left = self.tabs[self.lane()].iter().map(|t| t.id).collect::<HashSet<_>>();
            self.tools.cycle.extend(
                self.tools
                    .recent
                    .iter()
                    .copied()
                    .filter(|id| left.remove(id)),
            );
            self.tools.cycle.extend(
                self.tabs
                    .iter()
                    .map(|t| t.id)
                    .filter(|id| left.contains(id)),
            );
        }
        let list = &self.tools.cycle;
        let pos = list.iter().position(|&v| v == id).unwrap_or(0);
        let target = list[(pos + if back { list.len() - 1 } else { 1 }) % list.len()];
        let Some(i) = self.tabs.iter().position(|t| t.id == target) else {
            self.tools.cycle.clear();
            return false;
        };
        self.activate(i, w, cx);
        if !w.modifiers().control {
            self.tools.cycle.clear();
        }
        true
    }
    pub(super) fn select_click(
        &mut self,
        ix: usize,
        m: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tools.cycle.clear();
        if !crate::plugins::TAB_ACTIONS.active(cx) || ix >= self.tabs.len() {
            return false;
        }
        let id = self.tabs[ix].id;
        let active = self.tabs[self.active].id;
        let add = m.control;
        let selected = &mut self.tools.selected;
        if !add {
            selected.clear()
        }
        self.tools.keys = add || m.shift;
        if m.shift {
            let start = self
                .tabs
                .iter()
                .position(|t| Some(t.id) == self.tools.anchor)
                .unwrap_or(self.active);
            selected.extend(
                self.tabs[start.min(ix)..=start.max(ix)]
                    .iter()
                    .map(|t| t.id),
            );
        } else {
            self.tools.anchor = Some(id);
            if add {
                if selected.is_empty() {
                    selected.insert(active);
                }
                if !selected.insert(id) {
                    selected.remove(&id);
                }
            }
        }
        cx.notify();
        self.tools.keys
    }
    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.tools.selected.clear();
        self.tools.anchor = None;
        self.tools.keys = false;
        cx.notify();
    }
    pub(super) fn prepare_menu(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.tools.hover = None;
        self.cancel_tab_hover(cx);
        if self
            .tabs
            .get(ix)
            .is_none_or(|t| !self.tools.selected.contains(&t.id))
        {
            self.clear_selection(cx)
        }
    }
    pub(super) fn selection_move(
        &mut self,
        from: usize,
        to: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tools.selected.len() < 2 || !self.tools.selected.contains(&self.tabs[from].id) {
            return false;
        }
        let active = self.tabs[self.active].id;
        let pinned = self.tabs[from].pinned;
        let dragged = self.tabs[from].id;
        let selected = &self.tools.selected;
        let first = self.pins_in(0..self.tabs.len());
        let (mut moving, mut rest): (Vec<_>, Vec<_>) = self
            .tabs
            .drain(..)
            .partition(|t| t.pinned == pinned && selected.contains(&t.id));
        let offset = moving.iter().position(|t| t.id == dragged).unwrap_or(0);
        let pos = to.saturating_sub(offset).clamp(
            if pinned { 0 } else { first },
            if pinned {
                first - moving.len()
            } else {
                rest.len()
            },
        );
        rest.splice(pos..pos, moving.drain(..));
        self.tabs = rest;
        self.active = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
        self.tab_drag.tab = Some(pos + offset);
        self.tab_drag.moved = true;
        cx.notify();
        true
    }
    pub(super) fn selected_indices(&self, ix: usize) -> Vec<usize> {
        if !self.tools.selected.contains(&self.tabs[ix].id) {
            return vec![ix];
        }
        self.tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| self.tools.selected.contains(&t.id).then_some(i))
            .collect()
    }
    pub(super) fn tool_menu(&self, ix: usize, cx: &App) -> Rows {
        let Some(tab) = self.tabs.get(ix) else {
            return Vec::new();
        };
        let indices = self.selected_indices(ix);
        let n = indices.len();
        let multi = n > 1;
        let folder = |i: usize| {
            self.page_title(self.tabs[i].view().entity_id()).is_none()
                && !self.tab_has_home(i)
                && self.tabs[i].view().read(cx).display_path().is_some()
        };
        let folders = indices.iter().copied().all(folder);
        let item = |label: std::borrow::Cow<'static, str>, op| {
            let text = if multi {
                format!("{label} ({n})")
            } else {
                label.into_owned()
            };
            (text.into(), A::Tool(tab.id, op))
        };
        let mut rows = Vec::new();
        if self.groups_on(cx) {
            rows.push(item(t!("tg.tab_color"), Op::ColorMenu));
            rows.push(item(t!("tg.create"), Op::Group));
            if indices.iter().any(|&i| self.tabs[i].group.is_some()) {
                rows.push(item(t!("tg.remove"), Op::Ungroup));
            }
        }
        if !multi {
            rows.push(item(t!("xt.adjacent"), Op::Next));
        }
        if multi {
            rows.push(item(t!("sidebar.duplicate_tab"), Op::Duplicate));
        } else {
            rows.push((
                t!("sidebar.duplicate_tab").into_owned().into(),
                A::DuplicateTab(ix),
            ));
        }
        if n == 2 && folders && indices.iter().all(|&i| !self.tabs[i].is_split()) {
            rows.push(item(t!("menu.open_in_split"), Op::Split));
        }
        if !multi { rows.extend(self.tab_side_rows(ix, cx)); }
        if (tab.is_split() || self.sides.is_some()) && !multi {
            rows.push((t!("sidebar.unsplit").into_owned().into(), A::Unsplit(ix)));
            rows.push((
                t!("sidebar.close_side").into_owned().into(),
                A::CloseSide(ix),
            ));
        }
        let pin = indices.iter().any(|&i| !self.tabs[i].pinned);
        let label = if pin {
            t!("sidebar.pin_tab")
        } else {
            t!("sidebar.unpin_tab")
        };
        if multi {
            rows.push(item(label, Op::Pin(pin)));
        } else {
            rows.push((label.into_owned().into(), A::TogglePinTab(ix)))
        }
        if folders {
            if !multi && !tab.is_split() {
                rows.push((t!("xt.rename").into_owned().into(), A::RenameTab(ix)));
            }
            rows.push(item(t!("menu.refresh"), Op::Refresh));
            if multi {
                rows.push(item(t!("sidebar.add_favorite"), Op::Favorites));
            } else if let Some(path) = tab.view().read(cx).display_path() {
                let places = &self.active_view().read(cx).places;
                let pinned = SettingsStore::try_global(cx)
                    .is_some_and(|s| s.read(cx).settings.is_pinned(path, places));
                rows.push((
                    (if pinned {
                        t!("sidebar.remove_favorite")
                    } else {
                        t!("sidebar.add_favorite")
                    })
                    .into_owned()
                    .into(),
                    A::TogglePin(path.to_owned()),
                ));
            }
            rows.push(item(t!("menu.copy_path"), Op::Copy));
            rows.push(item(t!("menu.properties"), Op::Properties));
        }
        rows.push(item(t!("xt.move"), Op::MoveMenu));
        if multi {
            rows.push(item(t!("workspaces.save_tabs"), Op::Save));
        } else {
            rows.extend(self.workspace_menu_rows(cx));
        }
        if !multi {
            rows.push((t!("sidebar.close_tab").into_owned().into(), A::CloseTab(ix)));
        } else {
            let count = indices
                .iter()
                .filter(|&&i| !self.tabs[i].pinned)
                .count();
            if count > 0 {
                rows.push((
                    format!("{} ({count})", t!("sidebar.close_tab")).into(),
                    A::Tool(tab.id, Op::Close),
                ));
            }
        }
        if self.tabs.len() > 1
            && !multi
            && self
                .tabs
                .iter()
                .any(|t| t.id != tab.id && !t.pinned)
        {
            rows.push(item(t!("xt.more_close"), Op::CloseMenu));
        }
        rows
    }
    pub(super) fn close_options(&self, ix: usize, include: bool, cx: &App) -> Rows {
        let Some(tab) = self.tabs.get(ix) else {
            return vec![];
        };
        let mut rows = Vec::new();
        if include {
            rows.push((t!("sidebar.close_tab").into_owned().into(), A::CloseTab(ix)));
        }
        let mut add = |label: std::borrow::Cow<'static, str>, n, op| {
            if n > 0 {
                rows.push((format!("{label} ({n})").into(), op))
            }
        };
        let safe = |i: usize| !self.tabs[i].pinned;
        let before = (0..ix).filter(|&i| safe(i)).count();
        let after = (ix + 1..self.tabs.len()).filter(|&i| safe(i)).count();
        add(
            t!("sidebar.close_other_tabs"),
            before + after,
            A::CloseOtherTabs(ix),
        );
        add(
            if Self::horizontal_tabs(cx) {
                t!("sidebar.close_tabs_right")
            } else {
                t!("sidebar.close_tabs_below")
            },
            after,
            A::CloseTabsAfter(ix),
        );
        add(
            if Self::horizontal_tabs(cx) {
                t!("xt.close_left")
            } else {
                t!("xt.close_above")
            },
            before,
            A::Tool(tab.id, Op::Left),
        );
        add(
            t!("sidebar.close_duplicate_tabs"),
            self.duplicate_tabs(cx).len(),
            A::CloseDuplicateTabs,
        );
        add(
            t!("xt.close_children"),
            (0..self.tabs.len())
                .filter(|&i| safe(i) && self.tabs[i].opener == Some(tab.id))
                .count(),
            A::Tool(tab.id, Op::Children),
        );
        rows
    }
    pub(super) fn extra_rows(&self, id: u64, op: &Op, w: &Window, cx: &mut Context<Self>) -> Rows {
        let mut rows = Vec::new();
        let Some(ix) = self.tabs.iter().position(|t| t.id == id) else {
            return rows;
        };
        match op {
            Op::CloseMenu => return self.close_options(ix, false, cx),
            Op::Recent => return self.undo_rows(id),
            Op::ColorMenu => {
                let indices = self.selected_indices(ix);
                let mut add = |label: String, color| {
                    let checked = indices.iter().all(|&i| self.tabs[i].color == color);
                    rows.push((label.into(), A::Tool(id, Op::Color(color, checked))));
                };
                add(t!("tg.no_color").into_owned(), None);
                for (label, color) in palette() {
                    add(label, color);
                }
            }
            Op::MoveMenu => {
                rows.push((
                    t!("xt.start").into_owned().into(),
                    A::Tool(id, Op::MoveStart),
                ));
                rows.push((t!("xt.end").into_owned().into(), A::Tool(id, Op::MoveEnd)));
                if self.picker.is_none()
                    && self
                        .selected_indices(ix)
                        .iter()
                        .all(|&i| self.tab_page(i, cx).is_none())
                {
                    rows.push((
                        t!("cmd.new_window").into_owned().into(),
                        A::Tool(id, Op::MoveWindow),
                    ));
                    for other in crate::app_windows::windows_here(cx) {
                        if other.window_id() == w.window_handle().window_id() {
                            continue;
                        }
                        if let Ok(ws) = other.read(cx) {
                            let title = ws.active_view().read(cx).tab_title().to_string();
                            rows.push((
                                format!("↗ {title}").into(),
                                A::Tool(id, Op::MoveTo(other)),
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
        rows
    }
    pub(super) fn run_tool(&mut self, id: u64, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let indices = self.selected_indices(ix);
        let ids = indices.iter().map(|&i| self.tabs[i].id).collect::<Vec<_>>();
        let paths = || {
            indices
                .iter()
                .filter_map(|&i| {
                    self.tabs[i]
                        .view()
                        .read(cx)
                        .display_path()
                        .map(|p| (p.to_path_buf(), true))
                })
                .collect::<Vec<_>>()
        };
        match op {
            Op::All => {
                self.tools.selected = self.tabs.iter().map(|t| t.id).collect();
                self.tools.keys = true;
                cx.notify();
                return;
            }
            Op::Color(color, _) if self.groups_on(cx) => {
                for i in indices {
                    self.tabs[i].color = color;
                }
                cx.notify();
            }
            Op::Group => self.new_group(&ids, w, cx),
            Op::Ungroup => self.assign_group(&ids, None, cx),
            Op::Save => self.save_subset(&indices, w, cx),
            Op::Next => {
                let path = self.tabs[ix]
                    .view()
                    .read(cx)
                    .display_path()
                    .map_or_else(super::home, ToOwned::to_owned);
                let i = self.insert_tab(path, ix + 1, true, w, cx);
                self.inherit_group(i, id, cx);
                self.tabs[i].opener = Some(id);
            }
            Op::BlankWindow => self.new_window(&super::NewWindow, w, cx),
            Op::Undo(i) => self.undo_set(i, w, cx),
            Op::Duplicate => {
                for i in indices.into_iter().rev() {
                    self.duplicate_tab(i, w, cx);
                }
            }
            Op::Pin(pin) => {
                for id in ids {
                    if let Some(i) = self.tabs.iter().position(|t| t.id == id && t.pinned != pin) {
                        self.toggle_pin(i, cx)
                    }
                }
            }
            Op::Split if indices.len() == 2 => self.merge_tabs(indices[1], indices[0], w, cx),
            Op::Close => self.close_tabs_by_id(&ids, None, w, cx),
            Op::Left | Op::Children => {
                let doomed = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(i, t)| {
                        if op == Op::Left {
                            *i < ix
                        } else {
                            t.opener == Some(id)
                        }
                    })
                    .map(|(_, t)| t.id)
                    .collect::<Vec<_>>();
                self.close_tabs_by_id(&doomed, Some(id), w, cx);
            }
            Op::MoveStart | Op::MoveEnd => {
                let end = op == Op::MoveEnd;
                if !end {
                    for id in ids.iter().rev() {
                        if let Some(i) = self.tabs.iter().position(|t| t.id == *id) {
                            self.move_tab(i, 0, cx);
                        }
                    }
                } else {
                    for id in ids {
                        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                            self.move_tab(i, self.tabs.len() - 1, cx);
                        }
                    }
                }
            }
            Op::MoveWindow => self.send_tabs(&indices, None, w, cx),
            Op::MoveTo(win) => self.send_tabs(&indices, Some(win), w, cx),
            Op::Copy => {
                self.active_view().read(cx).copy_paths(&paths(), cx);
            }
            Op::Properties => {
                let p = paths();
                self.active_view()
                    .update(cx, |e, cx| e.open_properties(p, cx));
            }
            Op::Favorites => {
                let p = paths();
                let places = self.active_view().read(cx).places.clone();
                SettingsStore::global(cx).update(cx, |s, cx| {
                    s.update(
                        move |s| {
                            for (path, _) in p {
                                if !s.is_pinned(&path, &places) {
                                    s.pin(&path, &places);
                                }
                            }
                        },
                        cx,
                    )
                });
            }
            Op::Refresh => {
                for i in indices {
                    for pane in &self.tabs[i].panes {
                        pane.view
                            .update(cx, |e, cx| e.refresh(&crate::explorer::Refresh, w, cx));
                    }
                }
            }
            _ => {}
        }
        self.clear_selection(cx);
    }
}
