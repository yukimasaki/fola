// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-profile named filters. A preset holds only recognized filter tokens.
//! Search text, content, scope, method and index configuration stay independent.

use arke_core::index_query as iq;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable, MouseButton, MouseDownEvent, Window,
    div, prelude::*,
};
use rust_i18n::t;

use super::Explorer;
use super::filters::{self, Measured, measure};
use super::scope::{PanelItem, PcTarget};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Dropdown, DropdownOption, IconButton, IconButtonSize};
use crate::settings::{SavedFilter, SearchFilters, SettingsStore};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::TooltipBelowExt as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ExtraMenu {
    Target,
    Presets,
}

#[derive(Default)]
pub(super) struct Presets {
    pub(super) editor: Option<Editor>,
    pub(super) selected: Option<String>,
    pub(super) previous: Option<Vec<String>>,
    pub(super) error: Option<String>,
}

pub(super) struct Editor {
    input: Entity<TextInput>,
    action: Action,
    _subscription: gpui::Subscription,
}

#[derive(Clone, PartialEq, Eq)]
enum Action {
    Target(PcTarget),
    Apply(String),
    Rename,
    MoveUp,
    MoveDown,
    Overwrite,
    SaveAs,
    Delete,
}

struct Choice {
    label: String,
    action: Action,
    selected: bool,
}

fn read<R>(cx: &App, f: impl FnOnce(&SearchFilters) -> R) -> R {
    if let Some(store) = SettingsStore::try_global(cx) {
        f(&store.read(cx).settings.search_filters)
    } else {
        f(&SearchFilters::default())
    }
}

fn update(cx: &mut Context<Explorer>, change: impl FnOnce(&mut SearchFilters)) {
    if let Some(store) = SettingsStore::try_global(cx) {
        store.update(cx, |s, cx| {
            s.update(|settings| change(&mut settings.search_filters), cx);
        });
    }
    cx.notify();
}

/// Re-parse data read from a profile. Disabled plugins or invalid imports
/// must never change a filter into a search word or a content-reading command.
fn usable(terms: &[String], cx: &App) -> bool {
    !terms.is_empty()
        && terms.iter().all(|term| {
            let (chips, rest) = filters::take_conditions(term, false);
            rest.is_empty()
                && chips.as_slice() == std::slice::from_ref(term)
                && (!iq::has_tag_term(term) || crate::tags::on(cx))
                && filters::labs::active(term)
                    .is_none_or(|f| filters::labs::enabled().any(|a| a == iq::Facet::Labs(f)))
        })
}

impl Explorer {
    fn current_filters(&self) -> Vec<String> {
        filters::take_conditions(self.query_syntax(), false).0
    }

    /// A tab restoration is not a user change to the last-used conditions.
    pub(super) fn note_restored_filters(&mut self) {
        self.panel.presets.previous = Some(self.current_filters());
    }

    pub(super) fn remember_filters(&mut self, cx: &mut Context<Self>) {
        let terms = self.current_filters();
        if self
            .panel
            .presets
            .previous
            .as_ref()
            .is_some_and(|old| *old == terms)
        {
            return;
        }
        let new_search = self.panel.presets.previous.is_none();
        self.panel.presets.previous = Some(terms.clone());
        self.panel.presets.error = None;
        if terms.is_empty() {
            self.panel.presets.selected = None;
            if new_search {
                return;
            }
        }
        if read(cx, |filters| filters.inherit && filters.last != terms) {
            update(cx, |filters| filters.last = terms);
        }
    }

    /// Once per explicit entry into an empty search box. Never filter a
    /// folder merely because it was opened, a setting changed or focus moved.
    pub(super) fn inherit_filters(&mut self, cx: &mut Context<Self>) {
        if self.panel.presets.previous.is_some()
            || !self.query.is_empty()
            || self.search.kept.is_some()
            || self.shows_shelf()
        {
            return;
        }
        let Some(terms) = self.previous_filters(cx) else {
            return;
        };
        self.filter_terms = terms;
        self.query = self.box_query(cx);
        self.panel.strip_open = true;
        self.on_query_changed(cx);
    }

    /// Home hands over the first text as soon as the user starts typing.
    pub(super) fn previous_filters(&mut self, cx: &App) -> Option<Vec<String>> {
        let terms = read(cx, |s| {
            if s.inherit {
                s.last.clone()
            } else {
                Vec::new()
            }
        });
        self.panel.presets.previous = Some(Vec::new());
        if terms.is_empty() {
            return None;
        }
        if !usable(&terms, cx) {
            self.panel.presets.error = Some(t!("filter.unavailable").into_owned());
            self.panel.strip_open = true;
            return None;
        }
        self.panel.presets.selected = read(cx, |s| {
            s.saved
                .iter()
                .find(|p| p.terms == terms)
                .map(|p| p.name.clone())
        });
        Some(terms)
    }

    pub(super) fn toggle_inherit(&mut self, cx: &mut Context<Self>) {
        let terms = self.current_filters();
        update(cx, |s| {
            s.inherit = !s.inherit;
            s.last = if s.inherit { terms } else { Vec::new() };
        });
    }

    fn selected_filter(&self, filters: &SearchFilters) -> Option<usize> {
        let terms = self.current_filters();
        let selected = self
            .panel
            .presets
            .selected
            .as_ref()
            .and_then(|name| filters.saved.iter().position(|p| &p.name == name));
        selected.or_else(|| filters.saved.iter().position(|p| p.terms == terms))
    }

    fn apply_preset(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = read(cx, |s| s.saved.iter().find(|p| p.name == name).cloned()) else {
            return;
        };
        // A filter can depend on a plugin disabled on this PC. Still allow
        // renaming and deleting it without accidentally running its terms.
        self.panel.presets.selected = Some(saved.name);
        if !usable(&saved.terms, cx) {
            self.panel.presets.error = Some(t!("filter.unavailable").into_owned());
            cx.notify();
            return;
        }
        self.panel.presets.error = None;
        let words = filters::take_conditions(self.query_syntax(), false).1;
        self.write_query(
            iq::join_conditions(&saved.terms, &words),
            None,
            false,
            window,
            cx,
        );
        self.panel.strip_open = true;
    }

    fn choices_for(&self, menu: ExtraMenu, cx: &App) -> Vec<Choice> {
        if menu == ExtraMenu::Target {
            return [PcTarget::All, PcTarget::Local, PcTarget::Network]
                .into_iter()
                .map(|target| Choice {
                    label: target.label().into_owned(),
                    action: Action::Target(target),
                    selected: self.search.target == target,
                })
                .collect();
        }
        read(cx, |s| {
            let selected = self.selected_filter(s);
            let mut rows = s
                .saved
                .iter()
                .enumerate()
                .map(|(ix, p)| Choice {
                    label: p.name.clone(),
                    action: Action::Apply(p.name.clone()),
                    selected: Some(ix) == selected,
                })
                .collect::<Vec<_>>();
            let mut add = |label: String, action| {
                rows.push(Choice {
                    label,
                    action,
                    selected: false,
                });
            };
            if let Some(ix) = selected {
                add(t!("menu.rename").into_owned(), Action::Rename);
                if !self.current_filters().is_empty() {
                    if usable(&s.saved[ix].terms, cx) {
                        add(t!("filter.overwrite").into_owned(), Action::Overwrite);
                    }
                    add(t!("filter.save_as").into_owned(), Action::SaveAs);
                }
                if ix > 0 {
                    add(t!("layout.move_up").into_owned(), Action::MoveUp);
                }
                if ix + 1 < s.saved.len() {
                    add(t!("layout.move_down").into_owned(), Action::MoveDown);
                }
                add(t!("menu.delete").into_owned(), Action::Delete);
            } else if !self.current_filters().is_empty() {
                add(t!("filter.save_as").into_owned(), Action::SaveAs);
            }
            rows
        })
    }

    pub(super) fn extra_count(&self, menu: ExtraMenu, cx: &App) -> usize {
        self.choices_for(menu, cx).len()
    }

    pub(super) fn toggle_extra(
        &mut self,
        menu: ExtraMenu,
        keys: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel.menu = None;
        self.panel.presets.editor = None;
        self.panel.presets.error = None;
        self.panel.cursor = if menu == ExtraMenu::Target {
            PanelItem::Target
        } else {
            PanelItem::Presets
        };
        self.panel.strip_open = true;
        self.panel.dismissed = false;
        if self.panel.extra == Some(menu) {
            self.panel.extra = None;
        } else {
            let rows = self.choices_for(menu, cx);
            self.panel.extra = (!rows.is_empty()).then_some(menu);
            self.panel.geometry.borrow_mut().scroll = gpui::ScrollHandle::new();
            self.panel.menu_cursor = rows.iter().position(|r| r.selected).unwrap_or(0);
            self.panel.menu_keys = keys;
        }
        window.focus(&self.panel.focus, cx);
        cx.notify();
    }

    pub(super) fn pick_extra(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.panel.extra.take() else {
            return;
        };
        let Some(choice) = self.choices_for(menu, cx).into_iter().nth(ix) else {
            cx.notify();
            return;
        };
        match choice.action {
            Action::Apply(name) => self.apply_preset(&name, window, cx),
            Action::Target(target) => self.set_pc_target(target, cx),
            action @ (Action::SaveAs | Action::Rename | Action::Delete) => {
                self.edit_preset(action, window, cx);
            }
            Action::Overwrite => self.save_filters(window, cx),
            action @ (Action::MoveUp | Action::MoveDown) => {
                let Some(ix) = read(cx, |s| self.selected_filter(s)) else {
                    return;
                };
                let next = if action == Action::MoveUp {
                    ix.saturating_sub(1)
                } else {
                    ix + 1
                };
                update(cx, |s| {
                    if next < s.saved.len() {
                        s.saved.swap(ix, next);
                    }
                });
                self.toggle_extra(ExtraMenu::Presets, true, window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn save_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let terms = self.current_filters();
        if terms.is_empty() {
            return;
        }
        self.panel.extra = None;
        self.panel.menu = None;
        if let Some(ix) = read(cx, |s| {
            self.selected_filter(s)
                .filter(|i| usable(&s.saved[*i].terms, cx))
        }) {
            update(cx, |s| s.saved[ix].terms = terms);
            self.panel.presets.error = None;
        } else {
            self.edit_preset(Action::SaveAs, window, cx);
        }
    }

    fn edit_preset(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let selected = read(cx, |s| {
            self.selected_filter(s).map(|ix| s.saved[ix].name.clone())
        });
        if selected.is_none() && action != Action::SaveAs {
            return;
        }
        self.panel.presets.selected.clone_from(&selected);
        let start = if action == Action::Rename {
            selected.unwrap_or_default()
        } else {
            String::new()
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t!("filter.preset_name"), cx).key_stop();
            input.set_text(start, cx);
            input.select_all_text(cx);
            input
        });
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Confirm => this.finish_preset(true, window, cx),
                InputEvent::Cancel => this.finish_preset(false, window, cx),
                InputEvent::Changed => {
                    this.panel.presets.error = None;
                    cx.notify();
                }
            });
        self.panel.strip_open = true;
        self.panel.dismissed = false;
        self.panel.presets.error = None;
        if action == Action::Delete {
            window.focus(&self.panel.focus, cx);
        } else {
            window.focus(&input.read(cx).focus_handle(cx), cx);
        }
        self.panel.presets.editor = Some(Editor {
            input,
            action,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn finish_preset(
        &mut self,
        confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.panel.presets.editor else {
            return;
        };
        if confirm {
            let name = editor.input.read(cx).text().trim().to_owned();
            let selected = self.panel.presets.selected.clone();
            let ix = read(cx, |s| {
                s.saved
                    .iter()
                    .position(|p| Some(&p.name) == selected.as_ref())
            });
            let action = editor.action.clone();
            if action != Action::Delete {
                if name.is_empty() || name.chars().any(char::is_control) {
                    self.panel.presets.error = Some(t!("filter.preset_name").into_owned());
                    cx.notify();
                    return;
                }
                if read(cx, |s| {
                    s.saved.iter().enumerate().any(|(i, p)| {
                        !(action == Action::Rename && Some(i) == ix)
                            && p.name.to_lowercase() == name.to_lowercase()
                    })
                }) {
                    self.panel.presets.error = Some(t!("filter.name_taken").into_owned());
                    cx.notify();
                    return;
                }
            }
            let terms = self.current_filters();
            match (action, ix) {
                (Action::Delete, Some(i)) => {
                    update(cx, |s| {
                        s.saved.remove(i);
                    });
                    self.panel.presets.selected = None;
                }
                (Action::Rename, Some(i)) => {
                    update(cx, |s| s.saved[i].name.clone_from(&name));
                    self.panel.presets.selected = Some(name);
                }
                (Action::SaveAs, _) if !terms.is_empty() => {
                    update(cx, |s| {
                        s.saved.push(SavedFilter {
                            name: name.clone(),
                            terms,
                        });
                    });
                    self.panel.presets.selected = Some(name);
                }
                _ => {}
            }
        }
        self.panel.presets.editor = None;
        self.panel.presets.error = None;
        self.panel.cursor = PanelItem::Presets;
        window.focus(&self.panel.focus, cx);
        cx.notify();
    }

    /// The newly created editor may already have focus before GPUI knows
    /// its parent. Keep the panel in the tree during that first frame.
    pub(super) fn panel_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.panel.focus.contains_focused(window, cx)
            || self.panel.presets.editor.as_ref().is_some_and(|editor| {
                editor
                    .input
                    .read(cx)
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            })
    }

    pub(super) fn editing_name(&self) -> bool {
        self.panel
            .presets
            .editor
            .as_ref()
            .is_some_and(|e| e.action != Action::Delete)
    }

    fn preset_row() -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(theme::s_6())
            .min_h(theme::h_ctl_md())
    }

    fn preset_editor(&self, editor: &Editor, cx: &mut Context<Self>) -> gpui::Div {
        let row = Self::preset_row();
        let deleting = editor.action == Action::Delete;
        row.child(if deleting {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .when_some(self.panel.presets.selected.clone(), |d, name| {
                    d.child(div().truncate().child(name))
                })
                .child(t!("filter.delete_confirm").into_owned())
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .h(theme::h_ctl_md())
                .px(theme::s_8())
                .flex()
                .items_center()
                .rounded(theme::r_8())
                .bg(theme::wash())
                .border_1()
                .border_color(theme::signal())
                .child(editor.input.clone())
                .into_any_element()
        })
        .child(
            IconButton::new(
                "preset-ok",
                if deleting { Icon::Trash } else { Icon::Check },
                if deleting {
                    t!("menu.delete")
                } else {
                    t!("filter.save")
                },
            )
            .danger(deleting)
            .into_div()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.finish_preset(true, window, cx);
            })),
        )
        .child(
            IconButton::new("preset-cancel", Icon::Close, t!("confirm.cancel"))
                .into_div()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.finish_preset(false, window, cx);
                })),
        )
    }

    fn preset_selector(&self, cursor: Option<PanelItem>, cx: &mut Context<Self>) -> gpui::Div {
        let (selected, changed, empty, can_overwrite) = read(cx, |s| {
            let saved = self.selected_filter(s).map(|ix| &s.saved[ix]);
            (
                saved.map(|p| p.name.clone()),
                saved.is_some_and(|p| p.terms != self.current_filters()),
                s.saved.is_empty(),
                saved.is_some_and(|p| usable(&p.terms, cx)),
            )
        });
        let menu_label = t!("filter.presets").into_owned();
        let mut label = selected.unwrap_or_else(|| menu_label.clone());
        if changed {
            label.push_str(" *");
        }
        let can_save = !self.current_filters().is_empty();
        let open = self.panel.extra == Some(ExtraMenu::Presets);
        let row = Self::preset_row();
        row.child(
            div()
                .id("filter-presets")
                .debug_selector(|| "filter-presets".into())
                .a11y_combo_named(menu_label, label.clone(), open)
                .a11y_disabled(empty && !can_save)
                .relative()
                .flex_1()
                .min_w_0()
                .h(theme::h_ctl_md())
                .flex()
                .items_center()
                .gap(theme::s_6())
                .px(theme::scaled_px(10.))
                .rounded(theme::r_8())
                .border_1()
                .border_color(theme::line_strong())
                .bg(theme::wash())
                .text_size(theme::fs_12())
                .text_color(if empty {
                    theme::text_muted()
                } else {
                    theme::text()
                })
                .when(cursor == Some(PanelItem::Presets), |d| {
                    d.aria_active_descendant().shadow(theme::focus_ring())
                })
                .when(!empty || can_save, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                            this.toggle_extra(ExtraMenu::Presets, e.is_keyboard(), window, cx);
                        }))
                })
                .child(measure(&self.panel.geometry, Measured::Presets))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(filters::chevron()),
        )
        .child(
            IconButton::new("filter-save", Icon::SaveFilter, t!("filter.save"))
                .size(IconButtonSize::Medium)
                .disabled(!can_save)
                .selector("filter-save")
                .into_div()
                .tooltip_below(if changed && can_overwrite {
                    t!("filter.overwrite")
                } else {
                    t!("filter.save")
                })
                .when(cursor == Some(PanelItem::Save), |d| {
                    d.aria_active_descendant().shadow(theme::focus_ring())
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.save_filters(window, cx);
                })),
        )
    }

    pub(super) fn render_presets(
        &self,
        cursor: Option<PanelItem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inherit = read(cx, |s| s.inherit);
        let row = match &self.panel.presets.editor {
            Some(editor) => self.preset_editor(editor, cx),
            None => self.preset_selector(cursor, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(theme::s_6())
            .text_size(theme::fs_13())
            .text_color(theme::text())
            .child(row)
            .when_some(self.panel.presets.error.clone(), |d, e| {
                d.child(div().text_color(theme::danger()).child(e))
            })
            .child(
                div()
                    .id("filter-inherit")
                    .debug_selector(|| "filter-inherit".into())
                    .a11y(gpui::Role::Switch, t!("filter.inherit"))
                    .aria_toggled(crate::a11y::toggled(inherit))
                    .when(cursor == Some(PanelItem::Inherit), |d| {
                        d.aria_active_descendant().shadow(theme::focus_ring())
                    })
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .min_h(theme::h_ctl_md())
                    .mx(-theme::s_8())
                    .px(theme::s_8())
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::wash()))
                    .tooltip_below(t!("filter.inherit_tip"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(t!("filter.inherit").into_owned()),
                    )
                    .child(crate::components::Switch::look(inherit, true))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.panel.cursor = PanelItem::Inherit;
                        this.toggle_inherit(cx);
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_extra(
        &self,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.panel.extra?;
        let choices = self.choices_for(menu, cx);
        let count = choices.len();
        if count == 0 {
            return None;
        }
        let g = self.panel.geometry.borrow();
        let panel = g.panel?;
        let (button, label, id) = match menu {
            ExtraMenu::Target => (g.target?, t!("scope.target"), "pc-target-menu"),
            ExtraMenu::Presets => (g.presets?, t!("filter.presets"), "preset-menu"),
        };
        let (anchor, height) = filters::place_menu(
            panel,
            button,
            self.measured.screen.0.height,
            count,
            button.size.width.max(theme::filter_menu_w()),
        );
        let mut rows = Vec::new();
        let mut actions = false;
        for (i, choice) in choices.into_iter().enumerate() {
            if i > 0 && !actions && !matches!(choice.action, Action::Apply(_) | Action::Target(_)) {
                rows.push(crate::components::dropdown_divider().into_any_element());
                actions = true;
            }
            if self.panel.menu_keys && i == self.panel.menu_cursor {
                g.scroll.scroll_to_item(rows.len());
            }
            rows.push(
                DropdownOption::new((id, i), choice.label)
                    .selected(choice.selected)
                    .highlighted(self.panel.menu_keys && self.panel.menu_cursor == i)
                    .focused(keyboard && self.panel.menu_cursor == i)
                    .position(i, count)
                    .selector(format!("{id}-{i}"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.pick_extra(i, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        // The popup can extend beyond the panel on a short window. Keep it a
        // sibling of the scrolling area so neither clipping nor a press leaks through.
        Some(
            anchor
                .child(
                    Dropdown::new(id, count)
                        .label(label.into_owned())
                        .scrolls(true)
                        .children(rows)
                        .into_div()
                        .relative()
                        .w_full()
                        .max_h(height)
                        .track_scroll(&g.scroll)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            if !button.contains(&e.position) && this.panel.extra == Some(menu) {
                                this.panel.extra = None;
                                cx.notify();
                            }
                        })),
                )
                .child(measure(&self.panel.geometry, Measured::Dropdown))
                .child(crate::scrollbar::scrollbar(
                    g.scroll.clone(),
                    std::rc::Rc::clone(&g.drag),
                ))
                .into_any_element(),
        )
    }
}
