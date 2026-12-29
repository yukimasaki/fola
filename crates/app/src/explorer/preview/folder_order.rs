// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The side pane has its own ordering, independent of Quick Look and hover cascades.
use super::{PreviewBody, PreviewPane, PreviewProps};
use crate::{
    assets::Icon,
    components::{IconButton, IconButtonSize},
    settings::SettingsStore,
    theme::{self, UiFont as _},
};
use arke_core::{SortColumn, SortSpec};
use gpui::{
    AnyElement, App, Context, FocusHandle, Pixels, Point, Window, anchored, deferred, div, point,
    prelude::*, px,
};
use rust_i18n::t;
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Order {
    mode: u8,
    reverse: bool,
    placement: u8,
}

impl Order {
    pub(super) fn read(cx: &App) -> Self {
        let Some(store) = SettingsStore::try_global(cx) else {
            return Self::default();
        };
        let s = &store.read(cx).settings;
        Self {
            mode: if s.pane_order <= 5 { s.pane_order } else { 0 },
            reverse: s.pane_reverse,
            placement: s.pane_placement.min(3),
        }
    }
}

/// Use the same placement rules before truncating a listing and when reordering it in place.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Listing(pub(super) SortSpec, bool);

impl From<SortSpec> for Listing {
    fn from(spec: SortSpec) -> Self {
        Self(spec, false)
    }
}

impl Listing {
    pub(super) fn new(mut spec: SortSpec, placement: u8) -> Self {
        if matches!(placement, 1..=3) {
            spec.mixed = placement == 3;
            spec.always_first = !spec.mixed;
        }
        Self(spec, placement == 2)
    }

    pub(super) fn apply(&self, items: &mut [arke_core::Entry]) {
        self.0.sort(items);
        if self.1 {
            let split = items.partition_point(|e| e.is_dir_like());
            items.rotate_left(split);
        }
    }

    pub(super) fn tip(self) -> String {
        let by = crate::explorer::sortopts::column_label(self.0.column);
        let direction = if self.0.ascending { t!("settings.ascending") } else { t!("settings.descending") };
        let placement = if self.0.mixed {
            t!("settings.folders_mixed")
        } else if self.1 || !self.0.folders_lead() {
            t!("hover.last")
        } else {
            t!("settings.folders_always_first")
        };
        format!("{} · {by} · {direction} · {placement}", t!("view.sort"))
    }
}

impl PreviewProps {
    pub(super) fn folder_sort(&self, path: &Path, cx: &App) -> Listing {
        use SortColumn::{Modified, Name, Size, Type};
        let order = self.folder_order;
        if self.look_open {
            return self.sort.into();
        }
        let mut spec = if order.mode == 1 {
            self.sort
        } else {
            crate::explorer::folder_view::folder_preview_sort(path, self.folder_base, cx)
        };
        if order.mode >= 2 {
            let column = [Name, Modified, Type, Size][usize::from(order.mode - 2)];
            spec = SortSpec::by(column, !order.reverse, spec.mixed)
                .with_always_first(spec.always_first);
        }
        Listing::new(spec, order.placement)
    }
}

pub(super) struct Menu {
    grid: bool,
    at: Point<Pixels>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    cursor: usize,
    scroll: gpui::ScrollHandle,
    drag: crate::scrollbar::ScrollbarDrag,
}

impl PreviewPane {
    pub(super) fn resort_folder(&mut self, cx: &mut Context<Self>) {
        self.key_row = None;
        self.sweep = None;
        self.folder_selection = Default::default();
        let Some(p) = self.preview.as_mut().filter(|p| p.entry.is_dir_like()) else {
            return;
        };
        // Only a complete listing can be sorted locally. A truncated result needs a
        // fresh background read so the new first 500 may come from anywhere.
        if let PreviewBody::Folder { entries, total } = &mut p.body
            && *total == entries.len()
        {
            self.props
                .folder_sort(&p.path, cx)
                .apply(Arc::make_mut(entries).as_mut_slice());
            self.previewer.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
            return;
        }
        let (path, entry) = (p.path.clone(), p.entry.clone());
        self.start_preview(path, entry, self.pdf_target(), cx);
    }

    fn dismiss_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.order_menu.take() {
            if menu.focus.is_focused(window)
                && let Some(previous) = menu.previous
            {
                window.focus(&previous, cx);
            }
            cx.notify();
        }
    }

    fn pick_order(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.order_menu.as_ref().is_some_and(|m| m.grid);
        self.dismiss_order(window, cx);
        if grid {
            SettingsStore::global(cx)
                .update(cx, |s, cx| s.update(|s| s.pane_grid = index as u8, cx));
            self.props.grid = index as u8;
            self.previewer.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
            return;
        }
        let mut order = self.props.folder_order;
        if index >= 8 {
            order.placement = (index - 8) as u8;
        } else if index < 6 {
            order.mode = index as u8;
        } else {
            order.reverse = index == 7;
        }
        if order == self.props.folder_order {
            return;
        }
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    s.pane_order = order.mode;
                    s.pane_reverse = order.reverse;
                    s.pane_placement = order.placement;
                },
                cx,
            )
        });
        self.props.folder_order = order;
        self.resort_folder(cx);
    }

    pub(super) fn folder_order_button(&self, grid: bool, cx: &mut Context<Self>) -> AnyElement {
        let trigger = if grid {
            IconButton::new("pane-grid", Icon::ViewGrid, t!("view.layout").into_owned())
        } else {
            let tip = self.preview.as_ref()
                .map(|p| self.props.folder_sort(&p.path, cx).tip())
                .unwrap_or_else(|| t!("view.sort").into_owned());
            IconButton::new("pane-folder-sort", Icon::Sort, tip)
        }
        .size(IconButtonSize::Small)
        .quiet()
        .expanded(self.order_menu.as_ref().is_some_and(|m| m.grid == grid))
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
            cx.stop_propagation();
            let same = this.order_menu.as_ref().is_some_and(|m| m.grid == grid);
            this.dismiss_order(window, cx);
            if same {
                return;
            }
            let focus = cx.focus_handle();
            let previous = window.focused(cx);
            window.focus(&focus, cx);
            this.order_menu = Some(Menu {
                grid,
                at: window.mouse_position(),
                focus,
                previous,
                scroll: Default::default(),
                drag: Default::default(),
                cursor: usize::from(if grid {
                    this.props.grid
                } else {
                    this.props.folder_order.mode
                }),
            });
            cx.notify();
        }));
        let button = div().flex_none().child(trigger);
        let Some(state) = self.order_menu.as_ref().filter(|m| m.grid == grid) else {
            return button.into_any_element();
        };
        let order = self.props.folder_order;
        let count = if grid {
            4
        } else if order.mode < 2 {
            10
        } else {
            12
        };
        let option = move |i: usize| if !grid && order.mode < 2 && i >= 6 { i + 2 } else { i };
        let mut menu = div()
            .id("pane-folder-sort-menu")
            .occlude()
            .track_focus(&state.focus)
            .flex()
            .flex_col()
            .w(theme::scaled_px(280.).min(self.props.screen.0.width - theme::s_16()))
            .track_scroll(&state.scroll)
            .max_h(self.props.screen.0.height * 0.8)
            .overflow_y_scroll()
            .pr(theme::s_12())
            .p(theme::s_4())
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .ui_font()
            .text_color(theme::text())
            .text_size(theme::fs_14())
            .on_mouse_down_out(cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                if let Some(m) = &this.order_menu
                    && ((m.at.x - e.position.x).abs() > theme::h_ctl()
                        || (m.at.y - e.position.y).abs() > theme::h_ctl())
                {
                    this.dismiss_order(window, cx);
                }
            }))
            .on_key_down(
                cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                    let Some(m) = this.order_menu.as_mut() else {
                        return;
                    };
                    let i = m.cursor;
                    match e.keystroke.key.as_str() {
                        "up" => m.cursor = (i + count - 1) % count,
                        "down" => m.cursor = (i + 1) % count,
                        "enter" | "space" => this.pick_order(option(i), window, cx),
                        "escape" => this.dismiss_order(window, cx),
                        _ => return,
                    }
                    if matches!(e.keystroke.key.as_str(), "up" | "down")
                        && let Some(menu) = this.order_menu.as_ref()
                    {
                        // Decorations before each section are direct children, too.
                        let pos = menu.cursor;
                        let index = option(pos);
                        let extra = if grid { 0 } else {
                            usize::from(index >= 2) + usize::from(index >= 6 && order.mode >= 2)
                                + usize::from(index >= 8)
                        };
                        menu.scroll.scroll_to_item(pos + extra);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let labels = if grid {
            vec![
                t!("view.list"),
                t!("cmd.view_icons_small"),
                t!("cmd.view_icons_medium"),
                t!("cmd.view_icons"),
            ]
        } else {
            vec![
                t!("hover.follow"),
                t!("hover.follow_main"),
                t!("col.name"),
                t!("col.modified"),
                t!("col.type"),
                t!("col.size"),
                t!("settings.ascending"),
                t!("settings.descending"),
                t!("hover.follow_placement"),
                t!("settings.folders_always_first"),
                t!("hover.last"),
                t!("settings.folders_mixed"),
            ]
        };
        for pos in 0..count {
            let i = option(pos);
            let label = &labels[i];
            let checked = if grid {
                i == usize::from(self.props.grid)
            } else {
                i == usize::from(order.mode) || i == 6 + usize::from(order.reverse) || i == 8 + usize::from(order.placement)
            };
            if !grid && i == 8 {
                menu = menu.child(div().flex_none().px(theme::s_8()).text_color(theme::text_muted())
                    .child(t!("hover.placement").into_owned()));
            }
            if !grid && (i == 2 || i == 6) {
                menu = menu.child(
                    div()
                        .flex_none()
                        .h(px(1.))
                        .my(theme::s_4())
                        .bg(theme::text_muted().opacity(0.18)),
                );
            }
            menu = menu.child(
                div()
                    .id(("pane-order-item", i))
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(theme::h_ctl())
                    .px(theme::s_8())
                    .rounded(theme::r_4())
                    .cursor_pointer()
                    .when(pos == state.cursor, |r| r.bg(theme::wash()))
                    .hover(|r| r.bg(theme::wash_strong()))
                    .child(
                        div()
                            .w(theme::scaled_px(20.))
                            .child(if checked { "✓" } else { "" }),
                    )
                    .child(div().truncate().child(label.clone().into_owned()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.pick_order(i, window, cx);
                    })),
            );
        }
        button
            .child(
                deferred(
                    anchored()
                        .anchor(gpui::Anchor::TopRight)
                        .position(point(
                            state.at.x + theme::s_8(),
                            state.at.y + theme::scaled_px(18.),
                        ))
                        .snap_to_window_with_margin(theme::s_8())
                        .child(crate::scrollbar::nested(menu, &state.scroll, state.drag.clone())),
                )
                .with_priority(3),
            )
            .into_any_element()
    }
}
