// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::explorer::TakesDrops as _;
pub(super) struct Panel {
    pub(super) id: u64,
    at: Point<Pixels>,
    edit: Option<(Entity<TextInput>, gpui::Subscription)>,
    palette: bool,
    cursor: Option<usize>,
    scroll: gpui::ScrollHandle,
}
#[derive(Copy, Clone)]
enum Action {
    New,
    Duplicate,
    Move,
    Pin,
    Save,
    Others,
    Ungroup,
    Close,
}

impl Groups {
    pub(in crate::workspace) fn panel_open(&self) -> bool {
        self.panel.is_some()
    }
}
impl Workspace {
    pub(in crate::workspace) fn drag_membership(
        &mut self,
        from: usize,
        target: Option<u64>,
        cx: &App,
    ) {
        if self.groups_on(cx) && !self.tools.groups.items.is_empty() && from < self.tabs.len() {
            for i in self.selected_indices(from) {
                self.tabs[i].group = target;
            }
        }
    }
    pub(super) fn stop_group_hover(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.tools.groups;
        state.drag_group = None;
        state.timer = None;
        state.leave = None;
        state.inside_panel = false;
        if state.panel.as_ref().is_some_and(|p| p.edit.is_none()) {
            state.panel = None;
            self.cancel_tab_hover(cx);
            cx.notify();
        }
    }
    pub(in crate::workspace) fn key_group(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.groups_on(cx) {
            return;
        }
        let Some(id) = self.tabs[self.active]
            .group
            .or_else(|| self.tabs.iter().find_map(|t| t.group))
        else {
            return;
        };
        self.dismiss_history(cx);
        self.end_group_panel(w, cx);
        self.tools.groups.panel = Some(Panel {
            id,
            at: point(theme::s_16(), theme::h_bar()),
            edit: None,
            palette: false,
            cursor: Some(0),
            scroll: Default::default(),
        });
        cx.notify();
    }
    pub(in crate::workspace) fn group_step(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.tools.groups.panel.as_ref() else {
            return false;
        };
        if p.edit.is_some() || !matches!(key, "up" | "down" | "enter" | "home" | "end") {
            return false;
        }
        let rows = self.members(p.id);
        let n = rows.len();
        if n == 0 {
            return true;
        }
        let i = match key {
            "enter" => {
                if let Some(&ix) = p.cursor.and_then(|i| rows.get(i)) {
                    self.end_group_panel(w, cx);
                    self.activate(ix, w, cx);
                }
                return true;
            }
            "home" => 0,
            "end" => n - 1,
            "up" => p.cursor.unwrap_or(n).saturating_sub(1).min(n - 1),
            _ => p.cursor.map_or(0, |i| (i + 1).min(n - 1)),
        };
        self.tools.groups.leave = None;
        let p = self.tools.groups.panel.as_mut().unwrap();
        p.cursor = Some(i);
        p.scroll.scroll_to_item(i + 1);
        self.cancel_tab_hover(cx);
        cx.notify();
        true
    }
    fn schedule_leave(&mut self, cx: &mut Context<Self>) {
        self.tools.groups.leave = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(320))
                    .await;
                if !this
                    .update(cx, |ws, cx| {
                        if ws.tools.groups.inside_panel {
                            return false;
                        }
                        if ws.active_view().read(cx).tab_folder_open() {
                            return true;
                        }
                        ws.stop_group_hover(cx);
                        false
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }));
    }
    pub(super) fn drag_over_group(&mut self, id: u64, bounds: gpui::Bounds<Pixels>,
        pos: gpui::Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        if !bounds.contains(&pos) || crate::spring::popup_depth(pos, w, cx).is_some()
            || self.tools.groups.drag_group == Some(id)
            || self.tools.groups.panel.as_ref().is_some_and(|p| p.edit.is_some()) { return; }
        let Some(delay) = crate::workspace::sidebar::tab_delay(cx) else { return };
        self.stop_group_hover(cx);
        self.tools.groups.drag_group = Some(id);
        self.tools.groups.timer = Some(cx.spawn_in(w, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update_in(cx, |ws, w, cx| {
                if !cx.has_active_drag() || !bounds.contains(&w.mouse_position()) || ws.group(id).is_none() {
                    ws.tools.groups.drag_group = None;
                    return;
                }
                ws.tools.groups.panel = Some(Panel {
                    cursor: None, scroll: Default::default(), id,
                    at: point(bounds.left(), bounds.bottom()), edit: None, palette: false,
                });
                cx.notify();
            });
        }));
    }

    pub(in crate::workspace) fn finish_group_drag(&mut self, cx: &mut Context<Self>) {
        if self.tools.groups.drag_group.is_some() && !cx.has_active_drag() {
            self.stop_group_hover(cx);
        }
    }

    pub(super) fn group_hover(
        &mut self,
        id: u64,
        over: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .tools
            .groups
            .panel
            .as_ref()
            .is_some_and(|p| p.edit.is_some())
        {
            return;
        }
        self.tools.groups.timer = None;
        if !over {
            if !self.tools.groups.inside_panel {
                self.schedule_leave(cx);
            }
            return;
        }
        if self.tools.groups.panel.as_ref().is_some_and(|p| p.id == id) {
            self.tools.groups.leave = None;
            return;
        }
        self.stop_group_hover(cx);
        if self.members(id).is_empty() || cx.has_active_drag() {
            return;
        }
        let delay = SettingsStore::global(cx)
            .read(cx)
            .settings
            .tab_hover_delay_ms
            .clamp(100, 3000);
        self.tools.groups.timer = Some(cx.spawn_in(w, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay.into()))
                .await;
            let _ = this.update_in(cx, |ws, w, cx| {
                if !crate::explorer::hover_allowed(w, cx)
                    || cx.has_active_drag()
                    || ws.menu.is_some()
                    || ws.history_menu.is_some()
                    || ws.group(id).is_none()
                    || ws.tools.groups.panel.is_some()
                {
                    return;
                }
                ws.cancel_tab_hover(cx);
                let at = w.mouse_position() + point(-theme::s_16(), theme::s_12());
                ws.tools.groups.panel = Some(Panel {
                    cursor: None,
                    scroll: Default::default(),
                    id,
                    at,
                    edit: None,
                    palette: false,
                });
                cx.notify();
            });
        }));
    }
    pub(in crate::workspace) fn end_group_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tools.groups.timer = None;
        self.tools.groups.leave = None;
        self.tools.groups.inside_panel = false;
        self.tools.groups.preview = None;
        if let Some(p) = self.tools.groups.panel.take() {
            if let Some((input, _)) = p.edit {
                let name = input.read(cx).text().trim();
                if !name.is_empty()
                    && let Some(g) = self.tools.groups.items.iter_mut().find(|g| g.id == p.id)
                {
                    g.name = name.chars().take(100).collect();
                }
                self.focus_active(w, cx);
            }
            self.cancel_tab_hover(cx);
            cx.notify();
        }
    }
    pub(super) fn edit_group(
        &mut self,
        id: u64,
        at: Point<Pixels>,
        new: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_group_panel(w, cx);
        self.dismiss_history(cx);
        self.cancel_tab_hover(cx);
        let Some(g) = self.group(id) else { return };
        let field = cx.new(|cx| {
            let mut f = TextInput::new("", cx);
            f.set_text(g.name.clone(), cx);
            if new {
                f.select_all_text(cx);
            }
            f
        });
        let sub = cx.subscribe_in(&field, w, |ws, _, e, w, cx| {
            if matches!(e, InputEvent::Confirm | InputEvent::Cancel) {
                ws.end_group_panel(w, cx);
            }
        });
        if new {
            w.focus(&field.focus_handle(cx), cx);
        }
        self.tools.groups.panel = Some(Panel {
            cursor: None,
            scroll: Default::default(),
            id,
            at,
            edit: Some((field, sub)),
            palette: new,
        });
        cx.notify();
    }
    fn group_action(&mut self, id: u64, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        self.end_group_panel(w, cx);
        let Some(g) = self.group(id).cloned() else {
            return;
        };
        let indices = self.members(id);
        let ids = indices.iter().map(|&i| self.tabs[i].id).collect::<Vec<_>>();
        match action {
            Action::New => {
                let at = indices.last().map_or(self.tabs.len(), |i| i + 1);
                let ix = self.insert_tab(super::super::home(), at, true, w, cx);
                self.tabs[ix].group = Some(id);
                self.open_home_fresh(false, false, w, cx);
            }
            Action::Pin => {
                if let Some(it) = self.tools.groups.items.iter_mut().find(|g| g.id == id) {
                    it.pinned = !it.pinned;
                }
            }
            Action::Ungroup => {
                for i in indices {
                    self.tabs[i].group = None;
                }
                self.tools.groups.items.retain(|it| it.id != id);
            }
            Action::Duplicate => {
                let mut copy = g.clone();
                copy.id = Group::fresh();
                copy.pinned = false;
                copy.name = format!("{} (2)", g.name);
                let mut snapshot = self.selection_snapshot(&indices, cx);
                let fresh = copy.id;
                self.tools.groups.items.push(copy);
                for t in snapshot.tabs.drain(..) {
                    let n = self.tabs.len();
                    self.restore_entry(t, false, w, cx);
                    if self.tabs.len() > n {
                        self.tabs[self.active].group = Some(fresh);
                    }
                }
            }
            Action::Move => self.send_tabs(&indices, None, w, cx),
            Action::Save => self.save_subset(&indices, w, cx),
            Action::Close if !g.pinned => {
                self.close_tabs_by_id(&ids, None, w, cx);
            }
            Action::Others if !ids.is_empty() => {
                let other = self
                    .tabs
                    .iter()
                    .filter(|t| t.group != Some(id) && !self.protected_group(t.group))
                    .map(|t| t.id)
                    .collect::<Vec<_>>();
                self.close_tabs_by_id(&other, ids.first().copied(), w, cx);
            }
            _ => {}
        }
        cx.notify();
    }
    pub(in crate::workspace) fn group_panel(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.tools.groups;
        crate::spring::set_group_area(w, None, cx);
        let p = state.panel.as_ref()?;
        let id = p.id;
        let g = self.group(id)?;
        let indices = self.members(id);
        let size = w.viewport_size();
        let width = theme::scaled_px(302.).min(size.width * 0.94);
        let x = p.at.x.clamp(px(0.), (size.width - width).max(px(0.)));
        let height = (size.height - theme::s_16())
            .max(px(0.))
            .min(theme::scaled_px(465.));
        let expected = if p.edit.is_some() {
            height
        } else {
            height.min(theme::h_row_side() * (indices.len() + 1) as f32 + theme::s_16())
        };
        let y = p.at.y.clamp(px(0.), (size.height - expected).max(px(0.)));
        if state.drag_group.is_some() && cx.has_active_drag() {
            crate::spring::set_group_area(w, Some(gpui::Bounds::new(point(x,y), gpui::size(width,expected))), cx);
        }
        let mut panel = div()
            .id("tab-group-panel")
            .track_scroll(&p.scroll)
            .debug_selector(|| "tab-group-panel".to_owned())
            .absolute()
            .top(y)
            .left(x)
            .w(width)
            .max_h(height)
            .overflow_y_scroll()
            .occlude()
            .rounded(theme::r_12())
            .shadow(theme::elev_3())
            .bg(theme::overlay())
            .border_1()
            .border_color(theme::line())
            .p(theme::s_6())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        if let Some((field, _)) = &p.edit {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_4())
                    .child(
                        div()
                            .id("group-color")
                            .debug_selector(|| "group-color".into())
                            .cursor_pointer()
                            .p(theme::s_8())
                            .rounded(theme::r_4())
                            .hover(|s| s.bg(theme::wash()))
                            .tooltip(crate::workspace::tooltip(t!("tg.color").into_owned()))
                            .child(
                                svg()
                                    .path(Icon::Folder.path())
                                    .size(theme::icon())
                                    .text_color(g.tint()),
                            )
                            .on_click(cx.listener(|ws, _, _, cx| {
                                if let Some(p) = ws.tools.groups.panel.as_mut() {
                                    p.palette = !p.palette;
                                }
                                ws.tools.groups.preview = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(crate::net_dialog::field(field, w, cx)),
                    ),
            );
            if p.palette {
                let mut palette = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .p(theme::s_6());
                for (i, color) in COLORS.into_iter().enumerate() {
                    palette = palette.child(
                        div()
                            .id(("group-color", i))
                            .debug_selector(move || format!("group-color-{i}"))
                            .cursor_pointer()
                            .rounded(theme::r_12())
                            .size(theme::scaled_px(26.))
                            .bg(rgb(color))
                            .text_color(theme::on_signal())
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(i == g.color, |d| d.child("✓"))
                            .on_hover(cx.listener(move |ws, over: &bool, _, cx| {
                                if *over {
                                    ws.tools.groups.preview = Some((id, i));
                                } else if ws.tools.groups.preview == Some((id, i)) {
                                    ws.tools.groups.preview = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |ws, _, _, cx| {
                                if let Some(g) =
                                    ws.tools.groups.items.iter_mut().find(|g| g.id == id)
                                {
                                    g.color = i;
                                }
                                ws.tools.groups.preview = None;
                                if let Some(p) = ws.tools.groups.panel.as_mut() {
                                    p.palette = false;
                                }
                                cx.notify();
                            })),
                    );
                }
                panel = panel.child(palette);
            }
            let some = !indices.is_empty();
            for (i, (label, action, show)) in [
                (t!("tg.new"), Action::New, true),
                (t!("tg.duplicate"), Action::Duplicate, some),
                (
                    t!("tg.move"),
                    Action::Move,
                    some && indices.iter().all(|&i| self.tab_page(i, cx).is_none()),
                ),
                (
                    if g.pinned {
                        t!("tg.unpin")
                    } else {
                        t!("tg.pin")
                    },
                    Action::Pin,
                    true,
                ),
                (t!("tg.save"), Action::Save, some),
                (
                    t!("tg.others"),
                    Action::Others,
                    some && indices.len() < self.tabs.len(),
                ),
                (t!("tg.ungroup"), Action::Ungroup, true),
                (t!("tg.close"), Action::Close, !g.pinned),
            ]
            .into_iter()
            .enumerate()
            {
                if !show {
                    continue;
                }
                if matches!(i, 0 | 3 | 5) {
                    panel = panel.child(div().my(theme::s_4()).h(px(1.)).bg(theme::line()));
                }
                panel = panel.child(
                    div()
                        .id(("group-action", i))
                        .debug_selector(move || format!("group-action-{i}"))
                        .flex()
                        .items_center()
                        .px(theme::s_8())
                        .h(theme::h_row_side())
                        .rounded(theme::r_4())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .child(label.into_owned())
                        .on_click(
                            cx.listener(move |ws, _, w, cx| ws.group_action(id, action, w, cx)),
                        ),
                );
            }
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, _: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            ws.end_group_panel(w, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|ws, _: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            ws.end_group_panel(w, cx);
                        }),
                    )
                    .child(panel)
                    .into_any_element(),
            );
        }
        panel = panel
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .on_mouse_move(cx.listener(|ws, _: &gpui::MouseMoveEvent, _, _| {
                ws.tools.groups.leave = None;
            }))
            .on_hover(cx.listener(|ws, over: &bool, _, cx| {
                ws.tools.groups.inside_panel = *over;
                if *over {
                    ws.tools.groups.leave = None;
                } else {
                    ws.schedule_leave(cx);
                }
            }))
            .child(
                div()
                    .p(theme::s_6())
                    .flex()
                    .gap(theme::s_8())
                    .items_center()
                    .child(
                        svg()
                            .path(Icon::Folder.path())
                            .size(theme::icon())
                            .text_color(g.tint()),
                    )
                    .child(
                        div()
                            .truncate()
                            .child(format!("{}  {}", g.name, indices.len())),
                    ),
            );
        let key_tab = p.cursor.and_then(|i| indices.get(i).copied());
        for ix in indices {
            let tab = &self.tabs[ix];
            let tid = tab.id;
            let pane = tab.active_pane;
            let label = self.sidebar.read(cx).props.tabs.rows.get(ix)?.full_title();
            let anchor = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<Pixels>::default()));
            let b = anchor.clone();
            panel = panel.child(
                div()
                    .id(("group-tab", ix))
                    .when(cx.has_active_drag(), |el| {
                        el.drop_target(self.sidebar.read(cx).tab_drop_place(ix)
                            .key(format!("group-drop-{tid}")))
                    })
                    .when(key_tab == Some(ix), |d| {
                        d.bg(theme::wash_strong()).shadow(theme::focus_ring())
                    })
                    .flex_none()
                    .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                    .debug_selector(move || format!("group-tab-{ix}"))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .px(theme::s_8())
                    .h(theme::h_row_side())
                    .rounded(theme::r_4())
                    .cursor_pointer()
                    .when(ix == self.active, |s| s.bg(theme::signal_wash()))
                    .hover(|s| s.bg(theme::wash_strong()))
                    .child(
                        gpui::canvas(move |bounds, _, _| b.set(bounds), |_, (), _, _| {})
                            .absolute()
                            .inset_0()
                            .size_full(),
                    )
                    .child(
                        svg()
                            .path(Icon::Folder.path())
                            .size(theme::icon())
                            .text_color(
                                tab.color.map_or_else(|| g.tint(), |c| theme::tag(c).into()),
                            ),
                    )
                    .when(tab.updated, |d| d.child(update_dot()))
                    .child(div().truncate().child(label))
                    .on_hover(cx.listener(move |ws, over: &bool, w, cx| {
                        if *over {
                            ws.tools.groups.leave = None;
                            ws.begin_tab_hover((tid, pane), anchor.get(), false, w, cx);
                        } else if ws.tab_hover.as_ref().is_some_and(|h| h.key == (tid, pane)) {
                            ws.end_tab_hover(false, cx);
                        }
                    }))
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        ws.end_group_panel(w, cx);
                        if let Some(i) = ws.tabs.iter().position(|t| t.id == tid) {
                            ws.activate(i, w, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |ws, _: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            if let Some(i) = ws.tabs.iter().position(|t| t.id == tid && !t.pinned) {
                                ws.cancel_tab_hover(cx);
                                ws.close_tab_with_mouse(i, w, cx);
                            }
                        }),
                    ),
            );
        }
        Some(panel.into_any_element())
    }
}
