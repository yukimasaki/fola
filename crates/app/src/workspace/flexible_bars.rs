// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Phase 3 of ADR-0004: drawing the normal window from `Settings::flexible_layout`.
//!
//! While `flexible_layout` is `None`, every existing drawing path stays untouched. Once it is
//! `Some`, [`render_rows`] draws the window's bar rows in the model's row, zone and item order.
//! Window controls and the tab strip always remain reachable, and item kinds that Phase 4 will
//! connect (`CustomCommand`, `Plugin`) are skipped without panicking.
//!
//! The legacy title row and sidebar top navigation are suppressed while this model is active, so
//! the rows and zones here are the ones the window actually shows.

use gpui::{
    AnyElement, App, ClickEvent, Context, MouseButton, MouseDownEvent, Window, div, prelude::*, px,
};
use rust_i18n::t;

use super::Workspace;
use super::sidebar::{Shape, Sidebar};
use crate::assets::Icon;
use crate::explorer::{
    ExplorerEvent, GoBack, GoForward, GoUp, Refresh, ghost_button, ghost_button_signal,
};
use crate::layout::EditLayout;
use crate::layout::flexible::{FlexibleLayout, LayoutItem, LayoutRow, LayoutZone, RowKind};
use crate::settings::SettingsStore;
use crate::theme;

/// Whether the normal window is driven by the flexible model.
pub(super) fn active(cx: &App) -> bool {
    SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.flexible_layout.is_some())
}

fn flexible_layout(cx: &App) -> Option<FlexibleLayout> {
    SettingsStore::try_global(cx)?
        .read(cx)
        .settings
        .flexible_layout
        .clone()
}

/// The window's bar rows in [`FlexibleLayout::rows`] order, or `None` when the legacy path applies.
pub(super) fn render_rows(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Vec<AnyElement>> {
    let layout = flexible_layout(cx)?;
    let tabs_own_row = Workspace::strip_own_row(cx);
    Some(
        layout
            .rows
            .iter()
            .filter(|row| {
                // Without a strip of its own, an empty built-in pane row would add a blank bar.
                row.kind != RowKind::PaneTabs
                    || tabs_own_row
                    || row.zones.iter().any(|zone| !zone.items.is_empty())
            })
            .map(|row| render_row(ws, row, window, cx))
            .collect(),
    )
}

fn render_row(
    ws: &mut Workspace,
    row: &LayoutRow,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut zones: Vec<AnyElement> = row
        .zones
        .iter()
        .map(|zone| render_zone(ws, zone, window, cx))
        .collect();
    match row.kind {
        RowKind::Title => {
            // Every title-bar control (app icon, pen, sidebar toggle, history, workspaces,
            // tab layout, search, notification clock, pin, tabs) comes from `zones`. Only the
            // window's caption buttons stay fixed at the right end, so they remain reachable.
            zones.push(
                super::drag_area("flexible-title-drag", cx)
                    .flex_1()
                    .min_w(theme::s_8())
                    .h_full()
                    .into_any_element(),
            );
            zones.push(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(crate::explorer::caption_buttons(window))
                    .into_any_element(),
            );
        }
        RowKind::PaneTabs | RowKind::Custom => {
            zones.push(div().flex_1().min_w_0().into_any_element());
        }
    }
    let selector = format!("flexible-row-{}", row.id);
    let id = selector.clone();
    div()
        .id(gpui::SharedString::from(id))
        .debug_selector(move || selector.clone())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_2())
        .h(theme::h_bar())
        .children(zones)
        .into_any_element()
}

fn render_zone(
    ws: &mut Workspace,
    zone: &LayoutZone,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let items: Vec<AnyElement> = zone
        .items
        .iter()
        .filter_map(|item| render_item(ws, item, window, cx))
        .collect();
    let selector = format!("flexible-zone-{}", zone.id);
    let id = selector.clone();
    div()
        .id(gpui::SharedString::from(id))
        .debug_selector(move || selector.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_2())
        .children(items)
        .into_any_element()
}

fn separator() -> AnyElement {
    div()
        .flex_none()
        .w(px(1.))
        .h(theme::icon())
        .bg(theme::line())
        .into_any_element()
}

fn spacer() -> AnyElement {
    div().flex_1().into_any_element()
}

/// The notification/clock indicator of the title row, with the update dot when news arrived.
fn notification_clock(cx: &App) -> AnyElement {
    use crate::a11y::A11yExt as _;
    let label = t!("update.title").into_owned();
    div()
        .id("title-notification")
        .debug_selector(|| "title-notification".to_owned())
        .a11y_button(label.clone())
        .flex_none()
        .size(theme::h_ctl())
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_4())
        .text_color(theme::text_muted())
        .hover(|s| s.bg(theme::wash_strong()))
        .child(
            gpui::svg()
                .path(Icon::Clock.path())
                .size(theme::icon())
                .text_color(theme::text_muted()),
        )
        .when(crate::update::UpdateState::has_news(cx), |d| {
            d.child(
                div()
                    .absolute()
                    .top(theme::s_2())
                    .right(theme::s_2())
                    .size(theme::s_6())
                    .rounded(theme::R_FULL)
                    .bg(theme::signal()),
            )
        })
        .tooltip(crate::workspace::tooltip(label))
        .into_any_element()
}

fn render_item(
    ws: &mut Workspace,
    item: &LayoutItem,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    match item {
        LayoutItem::Builtin { id } => render_builtin(ws, id, window, cx),
        LayoutItem::Separator { .. } => Some(separator()),
        LayoutItem::Spacer { .. } => Some(spacer()),
        // Phase 4 connects custom commands and external plugin slots.
        LayoutItem::CustomCommand { .. } | LayoutItem::Plugin { .. } => None,
    }
}

fn render_builtin(
    ws: &mut Workspace,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let view = ws.active_view().clone();
    let title = ws.title_layout.clone();
    let (can_back, can_forward, can_refresh) = view.read(cx).nav_state();
    let el = match id {
        // First row: the window's own controls, all movable and hideable in the model.
        "app_icon" => crate::plugins::profiles::title_marks(cx.entity().downgrade(), cx)
            .0
            .unwrap_or_else(|| crate::brand::sidebar_mark().into_any_element()),
        "history_files" | "history_folders" | "history_tabs" => {
            let at = match id {
                "history_files" => 0,
                "history_folders" => 1,
                _ => 2,
            };
            Workspace::history_buttons(cx).into_iter().nth(at)?
        }
        "workspaces" => Workspace::workspaces_button(cx.entity().downgrade()).into_any_element(),
        "tab_layout" => super::sidebar::tab_layout_button(true).into_any_element(),
        "title_search" => view.update(cx, |e, cx| e.flexible_title_search(&title, window, cx)),
        "title_notification" => notification_clock(cx),
        "title_pin" => crate::plugins::title::pin(window, cx)?,
        // Second row: Home's heading and the tab strip / new tab button.
        "home_heading" => ws
            .sidebar
            .read(cx)
            .render_home_button(false, cx)?
            .into_any_element(),
        "tabs" => {
            if !Workspace::horizontal_tabs(cx) {
                return None;
            }
            let in_title = Workspace::tabs_in_title(cx);
            let (left, right) = ws.strip_parts();
            let mut parts = vec![ws.render_tab_strip(&left, in_title, window, cx)];
            if let Some(right) = right {
                parts.push(ws.render_tab_strip(&right, in_title, window, cx));
            }
            div()
                .flex()
                .items_center()
                .children(parts)
                .into_any_element()
        }
        "new_tab" => Workspace::plus_button(None, cx),
        "back" | "forward" => {
            let back = id == "back";
            let can = if back { can_back } else { can_forward };
            let tips = (ws.nav_tip(true, cx), ws.nav_tip(false, cx));
            let tip = if back { tips.0 } else { tips.1 };
            let icon = if back {
                Icon::ArrowLeft
            } else {
                Icon::ArrowRight
            };
            let id = if back { "back" } else { "forward" };
            let history_view = view.clone();
            div()
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let _ = history_view.update(cx, |_, cx| {
                            cx.emit(ExplorerEvent::HistoryMenu {
                                back,
                                position: e.position,
                            });
                        });
                    }),
                )
                .child(ghost_button(id, icon, can, tip, move |_, window, cx| {
                    let _ = view.update(cx, |e, cx| {
                        if back {
                            e.go_back(&GoBack, window, cx);
                        } else {
                            e.go_forward(&GoForward, window, cx);
                        }
                    });
                }))
                .into_any_element()
        }
        "refresh" => {
            let tinted = view.read(cx).refresh_tinted();
            let tip = crate::commands::with_key(t!("nav.refresh"), "refresh", cx);
            ghost_button_signal(
                "refresh",
                Icon::Refresh,
                tinted,
                can_refresh,
                tip,
                move |_, window, cx| {
                    let _ = view.update(cx, |e, cx| e.refresh(&Refresh, window, cx));
                },
            )
            .into_any_element()
        }
        "up" => {
            let tip = crate::commands::with_key(t!("nav.up"), "go_up", cx);
            ghost_button("up", Icon::ArrowUp, true, tip, move |_, window, cx| {
                let _ = view.update(cx, |e, cx| e.go_up(&GoUp, window, cx));
            })
            .into_any_element()
        }
        "edit_layout" => ghost_button(
            "edit-layout",
            Icon::Rename,
            true,
            t!("layout.edit"),
            |_: &ClickEvent, window, cx| window.dispatch_action(Box::new(EditLayout), cx),
        )
        .into_any_element(),
        "sidebar_toggle" => {
            Workspace::sidebar_toggle(cx.entity().downgrade(), cx).into_any_element()
        }
        "favorites_button" => ghost_button(
            "favorites-button",
            Icon::Pin,
            true,
            t!("layout.favorites_button"),
            move |_, window, cx| {
                let position = window.mouse_position();
                let _ = view.update(cx, |_, cx| {
                    cx.emit(ExplorerEvent::FavoritesButton { position });
                });
            },
        )
        .into_any_element(),
        // Pane bar actions and view tools: reuse the pane's own buttons in their flexible zone.
        "paste" | "new_folder" | "peer" | "open" | "cut" | "copy" | "rename" | "delete"
        | "sort" | "view" | "sync" | "compare" | "preview" | "split" => {
            view.update(cx, |e, cx| e.flexible_builtin_button(id, window, cx))?
        }
        // The sidebar's list sections stay with their existing controls.
        _ => return None,
    };
    Some(el)
}

/// The buttons of the sidebar's bottom row in [`FlexibleLayout::sidebar_foot`] order.
/// Settings and the saved workspaces stay in place around them.
pub(super) fn foot_items(layout: &FlexibleLayout, sidebar: &Sidebar, cx: &App) -> Vec<AnyElement> {
    layout
        .sidebar_foot
        .iter()
        .filter_map(|item| match item {
            LayoutItem::Builtin { id } if id == "shelf" => Some(sidebar.foot_shelf(Shape::Row, cx)),
            LayoutItem::Builtin { id } if id == "recycle_bin" => {
                Some(sidebar.foot_recycle(Shape::Row, cx))
            }
            LayoutItem::Separator { .. } => Some(separator()),
            LayoutItem::Spacer { .. } => Some(spacer()),
            _ => None,
        })
        .collect()
}
