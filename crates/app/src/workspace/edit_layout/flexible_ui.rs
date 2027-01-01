// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Phase 2 of ADR-0004: the 3-tier layout (row -> zone -> item) preview and drag UI inside the
//! layout editor. The legacy editor in `super` still drives the real window; this module edits
//! `Settings::flexible_layout` through [`FlexibleLayout`] so Phase 3 can switch the drawing over
//! without changing the saved model.
//!
//! Drag accents follow ADR-0004: rows use the editor's accent with horizontal insertion lines,
//! zones use cyan with vertical insertion lines, and items use a solid purple outline plus the
//! zone's name (the "option 2" treatment from #34).

use std::borrow::Cow;
use std::collections::HashSet;

use gpui::{
    AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, Rgba, SharedString,
    Stateful, Window, div, prelude::*, svg,
};
use rust_i18n::t;

use super::{Workspace, item_icon};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::layout::Item;
use crate::layout::flexible::{
    FOOT_ZONE, FlexibleLayout, HIDDEN_ZONE, LayoutItem, LayoutRow, RowKind,
};
use crate::theme::{self, UiFont as _};

const fn rgb(v: u32) -> Rgba {
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.,
        g: ((v >> 8) & 0xff) as f32 / 255.,
        b: (v & 0xff) as f32 / 255.,
        a: 1.,
    }
}

/// Cyan accent for dragging a zone.
const CYAN: Rgba = rgb(0x0891b2);
const CYAN_TINT: Rgba = Rgba {
    a: 0.14,
    ..rgb(0x06b6d4)
};

/// Solid purple accent for dragging an item or a palette entry.
const PURPLE: Rgba = rgb(0x8e4ec6);
const PURPLE_TINT: Rgba = Rgba {
    a: 0.14,
    ..rgb(0x8e4ec6)
};

/// What the add palette creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteKind {
    Separator,
    Spacer,
    CustomCommand,
    Plugin,
    Favorites,
}

impl PaletteKind {
    const ALL: [Self; 5] = [
        Self::Separator,
        Self::Spacer,
        Self::CustomCommand,
        Self::Plugin,
        Self::Favorites,
    ];

    fn label(self) -> SharedString {
        match self {
            Self::Separator => t!("flexible.separator").into(),
            Self::Spacer => t!("flexible.spacer").into(),
            Self::CustomCommand => t!("flexible.command").into(),
            Self::Plugin => t!("flexible.plugin").into(),
            Self::Favorites => t!("layout.favorites_button").into(),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Separator => "separator",
            Self::Spacer => "spacer",
            Self::CustomCommand => "command",
            Self::Plugin => "plugin",
            Self::Favorites => "favorites",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Separator => "separator",
            Self::Spacer => "spacer",
            Self::CustomCommand => "custom_command",
            Self::Plugin => "plugin",
            Self::Favorites => Item::FavoritesButton.key(),
        }
    }
}

/// A row dragged by its left grip.
#[derive(Clone, Debug)]
pub(super) struct DragRow {
    pub(super) id: SharedString,
}

/// A zone dragged by its small left grip.
#[derive(Clone, Debug)]
pub(super) struct DragZone {
    pub(super) id: SharedString,
    pub(super) row: SharedString,
    pub(super) index: usize,
}

/// An item dragged out of a zone (or out of the hidden tray).
#[derive(Clone, Debug)]
pub(super) struct DragItem {
    pub(super) id: SharedString,
    pub(super) zone: SharedString,
}

/// A palette entry dragged into a zone.
#[derive(Clone, Copy, Debug)]
pub(super) struct DragPalette {
    pub(super) kind: PaletteKind,
}

/// The floating ghost that follows the pointer during a 3-tier drag.
struct Ghost {
    label: SharedString,
    zone: Option<SharedString>,
    accent: Rgba,
    tint: Rgba,
}

impl Ghost {
    fn row(label: SharedString) -> Self {
        Self {
            label,
            zone: None,
            accent: theme::signal(),
            tint: theme::signal_tint(),
        }
    }

    fn zone(label: SharedString) -> Self {
        Self {
            label,
            zone: None,
            accent: CYAN,
            tint: CYAN_TINT,
        }
    }

    fn item(label: SharedString, zone: SharedString) -> Self {
        Self {
            label,
            zone: Some(zone),
            accent: PURPLE,
            tint: PURPLE_TINT,
        }
    }

    fn palette(label: SharedString) -> Self {
        Self {
            label,
            zone: None,
            accent: PURPLE,
            tint: PURPLE_TINT,
        }
    }
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let label = self.label.clone();
        let zone = self.zone.clone();
        let accent = self.accent;
        div()
            .px(theme::s_8())
            .py(theme::s_4())
            .rounded(theme::r_4())
            .border_1()
            .border_color(accent)
            .bg(theme::blend(theme::surface(), self.tint, 0.5))
            .shadow(theme::elev_float())
            .ui_font()
            .text_size(theme::fs_12())
            .text_color(theme::text())
            .whitespace_nowrap()
            .child(label)
            .when_some(zone, |d, zone| {
                d.child(
                    div()
                        .text_size(theme::fs_11())
                        .text_color(accent)
                        .child(zone),
                )
            })
    }
}

/// All item ids currently in `layout` (visible, sidebar foot and hidden).
fn all_item_ids(layout: &FlexibleLayout) -> HashSet<String> {
    let mut ids: HashSet<String> = HashSet::new();
    for row in &layout.rows {
        for zone in &row.zones {
            for item in &zone.items {
                ids.insert(item.id().to_owned());
            }
        }
    }
    for item in layout.sidebar_foot.iter().chain(&layout.hidden) {
        ids.insert(item.id().to_owned());
    }
    ids
}

/// An unused id with `prefix` as its start.
pub(super) fn unique_item_id(layout: &FlexibleLayout, prefix: &str) -> String {
    let ids = all_item_ids(layout);
    if !ids.contains(prefix) {
        return prefix.to_owned();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{prefix}_{n}");
        if !ids.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// The next free custom row id and its zone id.
pub(super) fn next_custom_row(layout: &FlexibleLayout) -> (String, String) {
    let mut n = 1;
    loop {
        let id = format!("custom_{n}");
        if !layout.rows.iter().any(|row| row.id == id) {
            return (id.clone(), format!("{id}_main"));
        }
        n += 1;
    }
}

/// Adds `kind` to `zone_id` at `index`. The Favorites button is a builtin item, so an existing
/// one is moved or restored rather than duplicated.
pub(super) fn add_palette_item(
    layout: &mut FlexibleLayout,
    kind: PaletteKind,
    zone_id: &str,
    index: usize,
) -> bool {
    if zone_id == HIDDEN_ZONE || layout.zone_items(zone_id).is_none() {
        return false;
    }
    let at = index.min(layout.zone_items(zone_id).unwrap().len());
    if kind == PaletteKind::Favorites {
        let key = Item::FavoritesButton.key();
        if place_item(layout, key, zone_id, at) {
            return true;
        }
        layout
            .zone_items_mut(zone_id)
            .unwrap()
            .insert(at, LayoutItem::builtin(key));
        return true;
    }
    let id = unique_item_id(layout, kind.prefix());
    let item = match kind {
        PaletteKind::Separator => LayoutItem::Separator { id },
        PaletteKind::Spacer => LayoutItem::Spacer { id },
        PaletteKind::CustomCommand => LayoutItem::CustomCommand { id },
        PaletteKind::Plugin => LayoutItem::Plugin { id },
        PaletteKind::Favorites => unreachable!(),
    };
    layout.zone_items_mut(zone_id).unwrap().insert(at, item);
    true
}

/// Adds a palette entry to `zone_id`, using a registered custom command's own id or an enabled
/// built-in plugin's id when available. Falls back to the generic placeholder slot otherwise.
pub(super) fn add_palette_slot(
    layout: &mut FlexibleLayout,
    kind: PaletteKind,
    settings: &crate::settings::Settings,
    zone_id: &str,
    index: usize,
) -> bool {
    let used = all_item_ids(layout);
    let named = match kind {
        PaletteKind::CustomCommand => settings
            .commands
            .iter()
            .find(|c| !used.contains(&c.id))
            .map(|c| LayoutItem::CustomCommand { id: c.id.clone() }),
        PaletteKind::Plugin => {
            let mut candidates: Vec<_> = crate::plugins::ALL
                .iter()
                .filter(|p| {
                    !used.contains(p.id)
                        && crate::workspace::flexible_bars::plugin_slot(p.id, settings).is_some()
                })
                .collect();
            // Prefer a plugin with a representative command over a plain enabled toggle.
            candidates.sort_by_key(|p| p.commands.is_empty());
            candidates
                .first()
                .map(|p| LayoutItem::Plugin { id: p.id.into() })
        }
        _ => None,
    };
    if let Some(item) = named
        && zone_id != HIDDEN_ZONE
        && let Some(items) = layout.zone_items_mut(zone_id)
    {
        items.insert(index.min(items.len()), item);
        return true;
    }
    add_palette_item(layout, kind, zone_id, index)
}

/// An insertion `slot` was counted before the dragged row was taken out, so moving a row down
/// within the list needs the slot shifted back by one.
pub(super) fn row_target_index(layout: &FlexibleLayout, row_id: &str, slot: usize) -> usize {
    let Some(from) = layout.rows.iter().position(|row| row.id == row_id) else {
        return slot;
    };
    let last = layout.rows.len() - 1;
    if from < slot {
        slot.saturating_sub(1).min(last)
    } else {
        slot.min(last)
    }
}

/// The same adjustment for a zone moving down among its row's zones.
pub(super) fn zone_target_index(
    layout: &FlexibleLayout,
    zone_id: &str,
    row_id: &str,
    slot: usize,
) -> usize {
    let Some(from_row) = layout
        .rows
        .iter()
        .position(|row| row.zones.iter().any(|zone| zone.id == zone_id))
    else {
        return slot;
    };
    let Some(to_row) = layout.rows.iter().position(|row| row.id == row_id) else {
        return slot;
    };
    if from_row != to_row {
        return slot.min(layout.rows[to_row].zones.len());
    }
    let from = layout.rows[from_row]
        .zones
        .iter()
        .position(|zone| zone.id == zone_id)
        .unwrap();
    let last = layout.rows[to_row].zones.len() - 1;
    if from < slot {
        slot.saturating_sub(1).min(last)
    } else {
        slot.min(last)
    }
}

/// Moves `row_id` to the UI insertion slot `slot`.
pub(super) fn move_row_to(layout: &mut FlexibleLayout, row_id: &str, slot: usize) -> bool {
    let to = row_target_index(layout, row_id, slot);
    layout.move_row(row_id, to)
}

/// Moves `zone_id` into `row_id` at the UI insertion slot `slot`.
pub(super) fn move_zone_to(
    layout: &mut FlexibleLayout,
    zone_id: &str,
    row_id: &str,
    slot: usize,
) -> bool {
    let to = zone_target_index(layout, zone_id, row_id, slot);
    layout.move_zone(zone_id, row_id, to)
}

/// Moves `item_id` to `zone_id` at the UI insertion slot `slot`, restoring it first when hidden.
pub(super) fn place_item(
    layout: &mut FlexibleLayout,
    item_id: &str,
    zone_id: &str,
    slot: usize,
) -> bool {
    if layout.hidden.iter().any(|item| item.id() == item_id) {
        return layout.restore_item(item_id, zone_id, slot);
    }
    let found = layout.rows.iter().find_map(|row| {
        row.zones
            .iter()
            .find(|zone| zone.items.iter().any(|item| item.id() == item_id))
            .map(|zone| zone.id.clone())
    });
    let from_zone = match found {
        Some(zone) => zone,
        None if layout.sidebar_foot.iter().any(|item| item.id() == item_id) => FOOT_ZONE.to_owned(),
        None => return false,
    };
    let to = if from_zone == zone_id {
        let from = layout
            .zone_items(zone_id)
            .unwrap()
            .iter()
            .position(|item| item.id() == item_id)
            .unwrap();
        let last = layout.zone_items(zone_id).unwrap().len() - 1;
        if from < slot {
            slot.saturating_sub(1).min(last)
        } else {
            slot.min(last)
        }
    } else {
        slot
    };
    layout.move_item(item_id, zone_id, to)
}

/// The visible name of a title-bar or second-row built-in key not in [`Item`].
fn extra_label(id: &str) -> Option<Cow<'static, str>> {
    Some(match id {
        "app_icon" => t!("flexible.item_app_icon"),
        "history_files" => t!("hist.files"),
        "history_folders" => t!("hist.folders"),
        "history_tabs" => t!("hist.tabs"),
        "workspaces" => t!("workspaces.title"),
        "tab_layout" => t!("flexible.item_tab_layout"),
        "title_search" => t!("filter.search_placeholder"),
        "title_notification" => t!("update.title"),
        "title_pin" => t!("cmd.toggle_top"),
        "home_heading" => t!("home.title"),
        "up" => t!("nav.up"),
        "tabs" => t!("sidebar.tabs"),
        "new_tab" => t!("cmd.new_tab"),
        _ => return None,
    })
}

fn extra_icon(id: &str) -> Option<Icon> {
    Some(match id {
        "app_icon" => Icon::KfHome,
        "history_files" => Icon::History,
        "history_folders" => Icon::History,
        "history_tabs" => Icon::History,
        "workspaces" => Icon::Folder,
        "tab_layout" => Icon::TabsSide,
        "title_search" => Icon::Search,
        "title_notification" => Icon::Clock,
        "title_pin" => Icon::Pin,
        "home_heading" => Icon::KfHome,
        "up" => Icon::ArrowUp,
        "tabs" => Icon::TabsSide,
        "new_tab" => Icon::Plus,
        _ => return None,
    })
}

/// The locale key of an item's visible name.
fn item_label_key(item: &LayoutItem) -> Cow<'static, str> {
    if let LayoutItem::Builtin { id } = item {
        if let Some(builtin) = Item::ALL.iter().find(|i| i.key() == id.as_str()) {
            return builtin.name();
        }
        if let Some(label) = extra_label(id) {
            return label;
        }
    }
    match item {
        LayoutItem::Separator { .. } => t!("flexible.separator"),
        LayoutItem::Spacer { .. } => t!("flexible.spacer"),
        LayoutItem::CustomCommand { .. } => t!("flexible.command"),
        LayoutItem::Plugin { .. } => t!("flexible.plugin"),
        LayoutItem::Builtin { .. } => Cow::Owned(item.id().to_owned()),
    }
}

fn item_label(item: &LayoutItem) -> SharedString {
    item_label_key(item).into_owned().into()
}

fn item_icon_of(item: &LayoutItem) -> Option<Icon> {
    match item {
        LayoutItem::Builtin { id } => Item::ALL
            .iter()
            .find(|i| i.key() == id.as_str())
            .map(|i| item_icon(*i))
            .or_else(|| extra_icon(id)),
        LayoutItem::Separator { .. } => None,
        LayoutItem::Spacer { .. } => Some(Icon::DropMove),
        LayoutItem::CustomCommand { .. } => Some(Icon::Bolt),
        LayoutItem::Plugin { .. } => Some(Icon::Settings),
    }
}

/// The visible name of a row.
fn row_label(row: &LayoutRow) -> SharedString {
    match row.kind {
        RowKind::Title => t!("layout.place_title_bar").into(),
        RowKind::PaneTabs => t!("layout.place_pane_bar").into(),
        RowKind::Custom => format!("{} {}", t!("flexible.row_custom"), row.id).into(),
    }
}

/// The visible name of a zone.
fn zone_label(zone_id: &str) -> SharedString {
    match zone_id {
        FOOT_ZONE => t!("layout.region_foot").into(),
        HIDDEN_ZONE => t!("flexible.tray").into(),
        other => other.into(),
    }
}

/// The add palette in the dock: click to add to the selected zone, or drag into any zone.
pub(super) fn palette(cx: &Context<Workspace>) -> Stateful<Div> {
    div()
        .id("flexible-palette")
        .debug_selector(|| "flexible-palette".to_owned())
        .flex()
        .flex_wrap()
        .gap(theme::s_4())
        .children(PaletteKind::ALL.map(|kind| {
            let label = kind.label();
            let selector = format!("flexible-palette-{}", kind.key());
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .a11y_button(label.clone())
                .cursor_pointer()
                .h(theme::h_ctl_sm())
                .px(theme::s_8())
                .flex()
                .items_center()
                .gap(theme::s_4())
                .rounded(theme::R_FULL)
                .border_1()
                .border_color(PURPLE)
                .bg(theme::surface())
                .text_size(theme::fs_11())
                .text_color(theme::text())
                .hover(|s| s.bg(PURPLE_TINT))
                .child(
                    div()
                        .size(theme::scaled_px(6.))
                        .rounded(theme::R_FULL)
                        .bg(PURPLE),
                )
                .child(label.clone())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.flexible_add_palette(kind, None, cx);
                }))
                .on_drag(DragPalette { kind }, move |_, _, _, cx| {
                    cx.new(|_| Ghost::palette(label.clone()))
                })
        }))
}

/// A thin vertical insertion line that lights up while a zone, item or palette entry is dragged
/// over this slot. Dropping here inserts at `index`.
fn insert_before(
    kind: &str,
    index: usize,
    zone_id: &str,
    row_id: Option<SharedString>,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let id = format!("flexible-{kind}-insert-{zone_id}-{index}");
    let zone = zone_id.to_owned();
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .flex_none()
        .w(theme::scaled_px(4.))
        .h(theme::s_24())
        .rounded(theme::R_FULL)
        .bg(theme::clear())
        .drag_over::<DragZone>(|style, _, _, _| style.bg(CYAN))
        .drag_over::<DragItem>(|style, _, _, _| style.bg(PURPLE))
        .drag_over::<DragPalette>(|style, _, _, _| style.bg(PURPLE))
        .on_drop(cx.listener(move |this, dragged: &DragZone, _, cx| {
            if let Some(row) = row_id.as_ref() {
                this.flexible_move_zone(&dragged.id, row, index, cx);
            }
        }))
        .on_drop(cx.listener({
            let zone = zone.clone();
            move |this, dragged: &DragItem, _, cx| {
                this.flexible_place_item(&dragged.id, &zone, index, cx);
            }
        }))
        .on_drop(cx.listener({
            let zone = zone.clone();
            move |this, dragged: &DragPalette, _, cx| {
                this.flexible_add_palette(dragged.kind, Some((zone.clone(), index)), cx);
            }
        }))
}

/// A thin horizontal insertion line between rows.
fn insert_row_before(index: usize, cx: &Context<Workspace>) -> Stateful<Div> {
    let id = format!("flexible-row-insert-{index}");
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .h(theme::scaled_px(4.))
        .rounded(theme::R_FULL)
        .bg(theme::clear())
        .drag_over::<DragRow>(|style, _, _, _| style.bg(theme::signal()))
        .on_drop(cx.listener(move |this, dragged: &DragRow, _, cx| {
            this.flexible_move_row(&dragged.id, index, cx);
        }))
}

/// One item tile in a zone.
fn item_tile(item: &LayoutItem, zone_id: &str) -> Stateful<Div> {
    let id = item.id().to_owned();
    let selector = format!("flexible-item-{id}");
    let label = item_label(item);
    let zone = zone_label(zone_id);
    let icon = item_icon_of(item);
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .a11y_button(label.clone())
        .cursor_pointer()
        .flex_none()
        .h(theme::h_ctl_sm())
        .px(theme::s_6())
        .flex()
        .items_center()
        .gap(theme::s_4())
        .rounded(theme::r_4())
        .border_1()
        .border_color(theme::line())
        .bg(theme::surface())
        .text_size(theme::fs_11())
        .text_color(theme::text())
        .when_some(icon, |d, icon| {
            d.child(
                svg()
                    .path(icon.path())
                    .size(theme::icon_sm())
                    .text_color(theme::text_muted()),
            )
        })
        .when(icon.is_none(), |d| {
            d.child(
                div()
                    .flex_none()
                    .w(theme::scaled_px(1.))
                    .h(theme::s_16())
                    .bg(theme::line_strong()),
            )
        })
        .child(label.clone())
        .hover(|s| s.border_color(PURPLE).bg(PURPLE_TINT))
        .on_drag(
            DragItem {
                id: SharedString::from(id.clone()),
                zone: SharedString::from(zone_id),
            },
            move |_, _, _, cx| cx.new(|_| Ghost::item(label.clone(), zone.clone())),
        )
}

/// One zone: a small left grip, a name chip (lit purple while an item is dragged over it) and
/// the items. Zone drags highlight cyan; item drags highlight a solid purple border.
fn zone_box(
    zone_id: &str,
    items: &[LayoutItem],
    row_id: Option<SharedString>,
    zone_index: usize,
    active_zone: &str,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let group = SharedString::from(format!("flexible-zone-{zone_id}"));
    let label = zone_label(zone_id);
    let selector = format!("flexible-zone-{zone_id}");
    let zone = zone_id.to_owned();
    let grip_id = format!("flexible-zone-grip-{zone_id}");
    let active = active_zone == zone_id;
    let count = items.len();
    let mut row = vec![insert_before(
        "zone",
        zone_index,
        zone_id,
        row_id.clone(),
        cx,
    )];
    for (at, item) in items.iter().enumerate() {
        row.push(insert_before("item", at, zone_id, row_id.clone(), cx));
        row.push(item_tile(item, zone_id));
    }
    row.push(insert_before(
        "item",
        items.len(),
        zone_id,
        row_id.clone(),
        cx,
    ));

    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .group(group.clone())
        .flex()
        .flex_none()
        .flex_col()
        .gap(theme::s_2())
        .p(theme::s_4())
        .rounded(theme::r_8())
        .border_1()
        .border_color(if active { PURPLE } else { theme::line() })
        .bg(theme::surface())
        .drag_over::<DragZone>(|style, _, _, _| {
            style
                .border_1()
                .border_color(CYAN)
                .bg(theme::blend(theme::surface(), CYAN_TINT, 0.6))
        })
        .drag_over::<DragItem>(|style, _, _, _| {
            style.border_1().border_color(PURPLE).bg(theme::blend(
                theme::surface(),
                PURPLE_TINT,
                0.6,
            ))
        })
        .drag_over::<DragPalette>(|style, _, _, _| style.border_1().border_color(PURPLE))
        .on_drop(cx.listener({
            let row_id = row_id.clone();
            move |this, dragged: &DragZone, _, cx| {
                if let Some(row) = row_id.as_ref() {
                    this.flexible_move_zone(&dragged.id, row, zone_index + 1, cx);
                }
            }
        }))
        .on_drop(cx.listener({
            let zone = zone.clone();
            move |this, dragged: &DragItem, _, cx| {
                this.flexible_place_item(&dragged.id, &zone, count, cx);
            }
        }))
        .on_drop(cx.listener({
            let zone = zone.clone();
            move |this, dragged: &DragPalette, _, cx| {
                this.flexible_add_palette(dragged.kind, Some((zone.clone(), count)), cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener({
                let zone = zone_id.to_owned();
                move |this, _: &MouseDownEvent, _, cx| {
                    this.flexible_select_zone(zone.clone(), cx);
                }
            }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s_4())
                .child(
                    div()
                        .id(SharedString::from(grip_id.clone()))
                        .debug_selector(move || format!("{grip_id}-grip"))
                        .cursor_pointer()
                        .flex_none()
                        .size(theme::s_16())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::r_4())
                        .hover(|s| s.bg(CYAN_TINT))
                        .child(
                            svg()
                                .path(Icon::Grip.path())
                                .size(theme::scaled_px(10.))
                                .text_color(theme::text_subtle()),
                        )
                        .on_drag(
                            DragZone {
                                id: SharedString::from(zone_id),
                                row: row_id.clone().unwrap_or_default(),
                                index: zone_index,
                            },
                            {
                                let label = label.clone();
                                move |_, _, _, cx| cx.new(|_| Ghost::zone(label.clone()))
                            },
                        ),
                )
                .child(
                    div()
                        .px(theme::s_4())
                        .rounded(theme::R_FULL)
                        .bg(theme::wash())
                        .text_size(theme::fs_11())
                        .text_color(theme::text_muted())
                        .whitespace_nowrap()
                        .child(label.clone())
                        .drag_over::<DragZone>(|style, _, _, _| {
                            style.bg(CYAN).text_color(theme::on_signal())
                        })
                        .drag_over::<DragItem>(|style, _, _, _| {
                            style.bg(PURPLE).text_color(theme::on_signal())
                        }),
                )
                .when(active, |d| {
                    d.child(
                        div()
                            .text_size(theme::fs_11())
                            .text_color(PURPLE)
                            .child("●"),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s_2())
                .children(row),
        )
}

/// One row in the preview, with its left grip and custom-row delete button.
fn row_box(row: &LayoutRow, index: usize, active_zone: &str, cx: &Context<Workspace>) -> Div {
    let id = row.id.clone();
    let selector = format!("flexible-row-{id}");
    let label = row_label(row);
    let grip_id = format!("flexible-row-grip-{id}");
    let remove_id = format!("flexible-remove-row-{id}");
    let custom = row.kind == RowKind::Custom;
    let mut zones: Vec<AnyElement> = Vec::new();
    for (zone_index, zone) in row.zones.iter().enumerate() {
        zones.push(
            zone_box(
                &zone.id,
                &zone.items,
                Some(SharedString::from(id.clone())),
                zone_index,
                active_zone,
                cx,
            )
            .into_any_element(),
        );
    }
    div().child(insert_row_before(index, cx)).child(
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .p(theme::s_6())
            .rounded(theme::r_8())
            .border_1()
            .border_color(theme::line())
            .bg(theme::card())
            .drag_over::<DragRow>(|style, _, _, _| {
                style.border_color(theme::signal()).bg(theme::signal_tint())
            })
            .on_drop(cx.listener(move |this, dragged: &DragRow, _, cx| {
                this.flexible_move_row(&dragged.id, index + 1, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_6())
                    .child(
                        div()
                            .id(SharedString::from(grip_id.clone()))
                            .debug_selector(move || format!("{grip_id}-grip"))
                            .cursor_pointer()
                            .flex_none()
                            .size(theme::s_16())
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::r_4())
                            .hover(|s| s.bg(theme::signal_tint()))
                            .child(
                                svg()
                                    .path(Icon::Grip.path())
                                    .size(theme::icon_sm())
                                    .text_color(theme::text_subtle()),
                            )
                            .on_drag(
                                DragRow {
                                    id: SharedString::from(id.clone()),
                                },
                                {
                                    let label = label.clone();
                                    move |_, _, _, cx| cx.new(|_| Ghost::row(label.clone()))
                                },
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::fs_12())
                            .font_weight(theme::FW_STRONG)
                            .text_color(theme::text())
                            .child(label),
                    )
                    .when(custom, |d| {
                        d.child(
                            crate::components::Button::new(
                                SharedString::from(remove_id.clone()),
                                t!("flexible.remove_row"),
                            )
                            .size(crate::components::ButtonSize::Small)
                            .variant(crate::components::ButtonVariant::Subtle)
                            .icon(Icon::Trash)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _: &ClickEvent, _, cx| {
                                    this.flexible_remove_row(id.clone(), cx);
                                }
                            }))
                            .into_div(),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme::s_6())
                    .children(zones),
            ),
    )
}

/// The hidden items tray at the bottom of the preview: drop an item here to hide it, click a
/// hidden one to restore it into the selected zone.
fn hidden_tray(layout: &FlexibleLayout, cx: &Context<Workspace>) -> Stateful<Div> {
    let label: SharedString = t!("flexible.tray").into();
    div()
        .id("flexible-hidden-tray")
        .debug_selector(|| "flexible-hidden-tray".to_owned())
        .a11y(gpui::Role::Group, label.clone())
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s_6())
        .p(theme::s_6())
        .rounded(theme::r_8())
        .border_1()
        .border_dashed()
        .border_color(theme::line_strong())
        .drag_over::<DragItem>(|style, _, _, _| {
            style
                .border_color(PURPLE)
                .bg(theme::blend(theme::surface(), PURPLE_TINT, 0.6))
        })
        .on_drop(cx.listener(|this, dragged: &DragItem, _, cx| {
            this.flexible_hide_item(&dragged.id, cx);
        }))
        .child(
            div()
                .text_size(theme::fs_11())
                .text_color(theme::text_muted())
                .child(label),
        )
        .children(layout.hidden.iter().map(|item| {
            let id = item.id().to_owned();
            let selector = format!("flexible-hidden-{id}");
            let item_label = item_label(item);
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .a11y_button(item_label.clone())
                .cursor_pointer()
                .px(theme::s_6())
                .py(theme::s_2())
                .rounded(theme::r_4())
                .border_1()
                .border_dashed()
                .border_color(PURPLE)
                .text_size(theme::fs_11())
                .text_color(theme::text_muted())
                .child(item_label.clone())
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, _, cx| {
                        this.flexible_restore_item(&id, cx);
                    }
                }))
                .on_drag(
                    DragItem {
                        id: SharedString::from(id.clone()),
                        zone: SharedString::from(HIDDEN_ZONE),
                    },
                    move |_, _, _, cx| {
                        cx.new(|_| Ghost::item(item_label.clone(), t!("flexible.tray").into()))
                    },
                )
        }))
}

/// The 3-tier editor surface: shown by default while the layout editor is open, filling the
/// window above the dock so rows, zones and items are the main thing the user drags. The close
/// button switches back to the legacy overlay.
pub(super) fn panel(
    layout: &FlexibleLayout,
    active_zone: &str,
    cx: &Context<Workspace>,
) -> AnyElement {
    let close = crate::components::IconButton::new(
        "flexible-panel-close",
        Icon::Close,
        t!("palette.hint_close"),
    )
    .size(crate::components::IconButtonSize::Small)
    .quiet()
    .into_div()
    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
        this.toggle_flexible_panel(false, cx);
    }));

    let mut rows: Vec<AnyElement> = layout
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| row_box(row, index, active_zone, cx).into_any_element())
        .collect();
    rows.push(insert_row_before(layout.rows.len(), cx).into_any_element());
    rows.push(
        zone_box(FOOT_ZONE, &layout.sidebar_foot, None, 0, active_zone, cx).into_any_element(),
    );
    rows.push(hidden_tray(layout, cx).into_any_element());

    div()
        .id("flexible-panel")
        .debug_selector(|| "flexible-panel".to_owned())
        .absolute()
        .inset(theme::s_16())
        // The dock is drawn deferred over the bottom of the panel; leave room to scroll clear of it.
        .pb(theme::scaled_px(260.))
        .occlude()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(theme::s_8())
        .p(theme::s_12())
        .rounded(theme::r_8())
        .bg(theme::surface())
        .border_1()
        .border_color(theme::line_strong())
        .shadow(theme::elev_float())
        .ui_font()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme::fs_13())
                        .font_weight(theme::FW_STRONG)
                        .text_color(theme::text())
                        .child(t!("flexible.title")),
                )
                .child(close),
        )
        .children(rows)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_adds_each_kind_with_unique_ids() {
        let mut layout = FlexibleLayout::default_layout();
        let zone = "nav";
        let len = layout.zone_items(zone).unwrap().len();
        for kind in PaletteKind::ALL {
            assert!(add_palette_item(&mut layout, kind, zone, len));
        }
        let items = layout.zone_items(zone).unwrap();
        assert_eq!(items.len(), len + 5);
        assert_eq!(items[len].id(), "separator");
        assert_eq!(items[len + 1].id(), "spacer");
        assert_eq!(items[len + 2].id(), "custom_command");
        assert_eq!(items[len + 3].id(), "plugin");
        assert_eq!(items[len + 4].id(), Item::FavoritesButton.key());
        assert!(matches!(items[len], LayoutItem::Separator { .. }));
        assert!(matches!(items[len + 1], LayoutItem::Spacer { .. }));
        assert!(matches!(items[len + 2], LayoutItem::CustomCommand { .. }));
        assert!(matches!(items[len + 3], LayoutItem::Plugin { .. }));
        // A second pass gets fresh ids for the non-builtin kinds.
        for kind in PaletteKind::ALL {
            assert!(add_palette_item(&mut layout, kind, zone, len));
        }
        let items = layout.zone_items(zone).unwrap();
        assert_eq!(items[len + 5].id(), "separator_2");
        assert_eq!(items[len + 9].id(), Item::FavoritesButton.key());
        assert!(!add_palette_item(
            &mut layout,
            PaletteKind::Spacer,
            HIDDEN_ZONE,
            0
        ));
        assert!(!add_palette_item(
            &mut layout,
            PaletteKind::Spacer,
            "missing",
            0
        ));
    }

    #[test]
    fn palette_prefers_registered_commands_and_builtin_plugins() {
        use crate::custom_commands::CustomCommand;
        use crate::settings::Settings;

        let mut settings = Settings::default();
        settings.commands.push(CustomCommand {
            id: "abc".into(),
            name: "Do it".into(),
            run: "x {sources}".into(),
            ..CustomCommand::default()
        });
        let mut layout = FlexibleLayout::default_layout();
        assert!(add_palette_slot(
            &mut layout,
            PaletteKind::CustomCommand,
            &settings,
            "nav",
            0
        ));
        let first = &layout.zone_items("nav").unwrap()[0];
        assert_eq!(first.id(), "abc");
        assert!(matches!(first, LayoutItem::CustomCommand { .. }));
        assert!(add_palette_slot(
            &mut layout,
            PaletteKind::Plugin,
            &settings,
            "nav",
            0
        ));
        let slot = &layout.zone_items("nav").unwrap()[0];
        assert!(matches!(slot, LayoutItem::Plugin { .. }));
        assert!(crate::workspace::flexible_bars::plugin_slot(slot.id(), &settings).is_some());
        // When no command is registered, the generic placeholder still works.
        let empty = Settings::default();
        assert!(add_palette_slot(
            &mut layout,
            PaletteKind::CustomCommand,
            &empty,
            "nav",
            0
        ));
        assert_eq!(layout.zone_items("nav").unwrap()[0].id(), "custom_command");
    }

    #[test]
    fn hidden_favorites_are_restored_not_duplicated() {
        let mut layout = FlexibleLayout::default_layout();
        let key = Item::FavoritesButton.key();
        assert_eq!(
            layout.hidden.iter().map(LayoutItem::id).collect::<Vec<_>>(),
            [key]
        );
        assert!(add_palette_item(
            &mut layout,
            PaletteKind::Favorites,
            "title_left",
            0
        ));
        assert_eq!(layout.zone_items("title_left").unwrap()[0].id(), key);
        assert!(layout.hidden.is_empty());
        assert!(add_palette_item(
            &mut layout,
            PaletteKind::Favorites,
            FOOT_ZONE,
            0
        ));
        assert_eq!(layout.sidebar_foot[0].id(), key);
        assert_eq!(
            all_item_ids(&layout).len(),
            layout.sidebar_foot.len()
                + layout.hidden.len()
                + layout
                    .rows
                    .iter()
                    .flat_map(|r| &r.zones)
                    .flat_map(|z| &z.items)
                    .count()
        );
    }

    #[test]
    fn custom_row_ids_avoid_collisions() {
        let mut layout = FlexibleLayout::default_layout();
        let (id, zone) = next_custom_row(&layout);
        assert_eq!((id.as_str(), zone.as_str()), ("custom_1", "custom_1_main"));
        assert!(layout.add_custom_row(id, zone));
        let (id, zone) = next_custom_row(&layout);
        assert_eq!((id.as_str(), zone.as_str()), ("custom_2", "custom_2_main"));
    }

    #[test]
    fn place_item_moves_or_restores_from_hidden() {
        let mut layout = FlexibleLayout::default_layout();
        assert!(place_item(&mut layout, "refresh", "title_left", 0));
        assert_eq!(layout.zone_items("title_left").unwrap()[0].id(), "refresh");
        assert!(layout.hide_item("refresh"));
        assert!(place_item(&mut layout, "refresh", "pane_bar", 1));
        assert_eq!(layout.zone_items("pane_bar").unwrap()[1].id(), "refresh");
        assert!(!layout.hidden.iter().any(|i| i.id() == "refresh"));
        assert!(!place_item(&mut layout, "missing", "pane_bar", 0));
    }

    #[test]
    fn drop_slots_land_between_the_right_neighbors() {
        let mut layout = FlexibleLayout::default_layout();
        assert!(layout.add_custom_row("custom_1".into(), String::new()));
        // Moving the first row down to the slot before the last row lands between them.
        assert!(move_row_to(&mut layout, "title", 2));
        assert_eq!(
            layout
                .rows
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["pane_tabs", "title", "custom_1"]
        );
        // Moving a zone down within its row to the slot after the next zone.
        assert!(move_zone_to(&mut layout, "title_left", "title", 2));
        assert_eq!(
            layout.rows[1]
                .zones
                .iter()
                .map(|z| z.id.as_str())
                .collect::<Vec<_>>(),
            [
                "title_middle_left",
                "title_left",
                "search_bar",
                "title_right"
            ]
        );
        // Moving a zone into the custom row, then an item down within that zone.
        assert!(move_zone_to(&mut layout, "search_bar", "custom_1", 0));
        assert_eq!(layout.rows[2].zones[0].id, "search_bar");
        assert!(place_item(&mut layout, "back", "nav", 2));
        assert_eq!(layout.zone_items("nav").unwrap()[1].id(), "back");
    }
}
