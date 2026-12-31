// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Phase 1 of ADR-0004: the pure 3-tier flexible layout model (row -> zone -> item).
//!
//! Drawing and the layout editor still use [`super`] and `workspace/edit_layout.rs`; this module
//! only stores, converts and edits the model that later phases will draw. The JSON lives in
//! `Settings::flexible_layout`, separate from the legacy keys so upstream settings keep their
//! shape. Conversion from legacy settings is one-way ([`FlexibleLayout::from_legacy`]).
//!
//! The sidebar's list sections (Home, Favorites, This PC, Network, Tabs) stay in the legacy
//! settings until Phase 3; [`FlexibleLayout::sidebar_foot`] and [`FlexibleLayout::hidden`] carry
//! the sidebar's bottom row and the hidden items that Phase 1 can already represent.

use std::collections::HashSet;

use serde::{Deserialize, Deserializer, Serialize};

use super::{Item, NavPlace, Region};
use crate::settings::{FavoritesButtonPlace, Settings};

/// Schema version stored in [`FlexibleLayout::version`].
pub(crate) const VERSION: u32 = 1;

/// Virtual zone id for [`FlexibleLayout::sidebar_foot`], so item operations can address it like
/// any other zone.
pub(crate) const FOOT_ZONE: &str = "sidebar_foot";

/// Virtual zone id for [`FlexibleLayout::hidden`].
pub(crate) const HIDDEN_ZONE: &str = "hidden";

const TITLE_ROW: &str = "title";
const PANE_TABS_ROW: &str = "pane_tabs";
const TITLE_ZONES: [&str; 4] = [
    "title_left",
    "title_middle_left",
    "search_bar",
    "title_right",
];
const PANE_TABS_ZONES: [&str; 4] = ["nav", "pane_bar", "pane_tools", "tabs"];

/// Built-in keys beyond [`Item::ALL`] for the window's title row and second row (Phase 4a).
/// All of them are freely placeable, movable and hideable in the 3-tier editor.
pub(crate) const FLEXIBLE_KEYS: &[&str] = &[
    "app_icon",
    "history_files",
    "history_folders",
    "history_tabs",
    "workspaces",
    "tab_layout",
    "title_search",
    "title_notification",
    "title_pin",
    "home_heading",
    "up",
    "tabs",
    "new_tab",
];

/// Whether `id` is a known built-in key in the 3-tier model.
pub(crate) fn is_known_builtin(id: &str) -> bool {
    Item::ALL.iter().any(|item| item.key() == id) || FLEXIBLE_KEYS.contains(&id)
}

/// The whole arrangement: built-in rows, custom rows, the sidebar's bottom row and hidden items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FlexibleLayout {
    pub(crate) version: u32,
    pub(crate) rows: Vec<LayoutRow>,
    pub(crate) sidebar_foot: Vec<LayoutItem>,
    pub(crate) hidden: Vec<LayoutItem>,
}

impl Default for FlexibleLayout {
    fn default() -> Self {
        Self::default_layout()
    }
}

impl<'de> Deserialize<'de> for FlexibleLayout {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(default)]
        struct Raw {
            version: u32,
            rows: Vec<LayoutRow>,
            #[serde(deserialize_with = "deserialize_items")]
            sidebar_foot: Vec<LayoutItem>,
            #[serde(deserialize_with = "deserialize_items")]
            hidden: Vec<LayoutItem>,
        }

        impl Default for Raw {
            fn default() -> Self {
                let layout = FlexibleLayout::default_layout();
                Self {
                    version: layout.version,
                    rows: layout.rows,
                    sidebar_foot: layout.sidebar_foot,
                    hidden: layout.hidden,
                }
            }
        }

        let raw = Raw::deserialize(deserializer)?;
        let mut layout = Self {
            version: raw.version,
            rows: raw.rows,
            sidebar_foot: raw.sidebar_foot,
            hidden: raw.hidden,
        };
        layout.normalize();
        Ok(layout)
    }
}

/// One horizontal row of zones.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LayoutRow {
    pub(crate) id: String,
    pub(crate) kind: RowKind,
    pub(crate) zones: Vec<LayoutZone>,
}

/// Whether the row is a fixed built-in row or one the user added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RowKind {
    #[default]
    Title,
    PaneTabs,
    Custom,
}

/// A named group of items inside a row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LayoutZone {
    pub(crate) id: String,
    #[serde(deserialize_with = "deserialize_items")]
    pub(crate) items: Vec<LayoutItem>,
}

/// Something that can sit in a zone, the sidebar's bottom row or `hidden`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum LayoutItem {
    Builtin { id: String },
    Separator { id: String },
    Spacer { id: String },
    CustomCommand { id: String },
    Plugin { id: String },
}

/// Reads a list of items, skipping entries with an unknown `type` or a broken shape.
fn deserialize_items<'de, D>(deserializer: D) -> Result<Vec<LayoutItem>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

impl LayoutItem {
    pub(crate) fn builtin(id: impl Into<String>) -> Self {
        Self::Builtin { id: id.into() }
    }

    /// The stable identifier, unique across the whole layout.
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Builtin { id }
            | Self::Separator { id }
            | Self::Spacer { id }
            | Self::CustomCommand { id }
            | Self::Plugin { id } => id,
        }
    }
}

/// The built-in rows in canonical order, with their canonical zones.
fn builtin_rows() -> [(&'static str, RowKind, &'static [&'static str]); 2] {
    [
        (TITLE_ROW, RowKind::Title, &TITLE_ZONES),
        (PANE_TABS_ROW, RowKind::PaneTabs, &PANE_TABS_ZONES),
    ]
}

fn ensure_builtin_zones(row: &mut LayoutRow, required: &[&str]) {
    for (at, id) in required.iter().enumerate() {
        if row.zones.iter().any(|zone| zone.id == *id) {
            continue;
        }
        let pos = row
            .zones
            .iter()
            .position(|zone| {
                required
                    .iter()
                    .position(|r| *r == zone.id)
                    .is_some_and(|p| p > at)
            })
            .unwrap_or(row.zones.len());
        row.zones.insert(
            pos,
            LayoutZone {
                id: (*id).to_owned(),
                items: Vec::new(),
            },
        );
    }
}

impl FlexibleLayout {
    /// The built-in arrangement: a title row and a pane/tab row (8 zones) carrying the window's
    /// controls, the sidebar's bottom row, and the Favorites button hidden as in the default legacy
    /// settings. Every title-bar and second-row control is a movable, hideable item here.
    pub(crate) fn default_layout() -> Self {
        let builtin = |id: &str| LayoutItem::builtin(id);
        let mut layout = Self {
            version: VERSION,
            rows: vec![
                LayoutRow {
                    id: TITLE_ROW.to_owned(),
                    kind: RowKind::Title,
                    zones: TITLE_ZONES
                        .iter()
                        .map(|id| LayoutZone {
                            id: (*id).to_owned(),
                            items: Vec::new(),
                        })
                        .collect(),
                },
                LayoutRow {
                    id: PANE_TABS_ROW.to_owned(),
                    kind: RowKind::PaneTabs,
                    zones: PANE_TABS_ZONES
                        .iter()
                        .map(|id| LayoutZone {
                            id: (*id).to_owned(),
                            items: Vec::new(),
                        })
                        .collect(),
                },
            ],
            sidebar_foot: [Item::Shelf, Item::RecycleBin]
                .iter()
                .map(|item| builtin(item.key()))
                .collect(),
            hidden: vec![builtin(Item::FavoritesButton.key())],
        };
        layout.set_zone_items(
            "title_left",
            [
                "app_icon",
                Item::EditLayout.key(),
                Item::SidebarToggle.key(),
                "history_files",
                "history_folders",
                "history_tabs",
                "workspaces",
                "tab_layout",
            ]
            .iter()
            .map(|key| builtin(key))
            .collect(),
        );
        layout.set_zone_items("search_bar", vec![builtin("title_search")]);
        layout.set_zone_items(
            "title_right",
            ["title_notification", "title_pin"]
                .iter()
                .map(|key| builtin(key))
                .collect(),
        );
        layout.set_zone_items(
            "nav",
            [
                "home_heading",
                Item::Back.key(),
                Item::Forward.key(),
                "up",
                Item::Refresh.key(),
            ]
            .iter()
            .map(|key| builtin(key))
            .collect(),
        );
        layout.set_zone_items(
            "pane_bar",
            Region::PaneActions
                .items()
                .iter()
                .map(|item| builtin(item.key()))
                .collect(),
        );
        layout.set_zone_items(
            "pane_tools",
            Region::PaneTools
                .items()
                .iter()
                .map(|item| builtin(item.key()))
                .collect(),
        );
        layout.set_zone_items("tabs", vec![builtin("tabs"), builtin("new_tab")]);
        layout
    }

    /// Converts the legacy settings into the new model once, leaving the legacy keys untouched.
    /// Unknown keys in stored orders are skipped and items left out keep their built-in place,
    /// following [`super::resolve`].
    pub(crate) fn from_legacy(s: &Settings) -> Self {
        let builtin = |item: Item| LayoutItem::builtin(item.key());
        // The pen and the sidebar's button belong to the title row in the flexible model; the
        // other navigation buttons follow the legacy order in "nav", between Home and Up.
        let nav = std::iter::once(LayoutItem::builtin("home_heading"))
            .chain(
                super::nav_order(NavPlace::PaneBar, s)
                    .into_iter()
                    .chain(super::nav_order(NavPlace::SidebarTop, s))
                    .filter(|item| {
                        !matches!(
                            item,
                            Item::FavoritesButton | Item::EditLayout | Item::SidebarToggle
                        ) && !super::is_hidden(*item, s)
                    })
                    .map(builtin),
            )
            .chain(std::iter::once(LayoutItem::builtin("up")))
            .collect();
        let pane_bar = super::order(Region::PaneActions, s)
            .into_iter()
            .filter(|item| *item != Item::FavoritesButton && !super::is_hidden(*item, s))
            .map(builtin)
            .collect();
        let pane_tools = super::order(Region::PaneTools, s)
            .into_iter()
            .filter(|item| *item != Item::FavoritesButton && !super::is_hidden(*item, s))
            .map(builtin)
            .collect();
        let foot = super::foot(s)
            .into_iter()
            .filter(|item| !super::is_hidden(*item, s))
            .map(builtin)
            .collect();
        let hidden = Item::ALL
            .into_iter()
            .filter(|item| super::is_hidden(*item, s))
            .map(builtin)
            .collect();

        let mut layout = Self::default_layout();
        layout.set_zone_items("nav", nav);
        layout.set_zone_items("pane_bar", pane_bar);
        layout.set_zone_items("pane_tools", pane_tools);
        layout.sidebar_foot = foot;
        layout.hidden = hidden;
        layout
            .zone_items_mut("title_left")
            .unwrap()
            .retain(|item| !super::is_hidden(Item::EditLayout, s) || item.id() != "edit_layout");
        layout.zone_items_mut("title_left").unwrap().retain(|item| {
            !super::is_hidden(Item::SidebarToggle, s) || item.id() != "sidebar_toggle"
        });
        if s.favorites_button != FavoritesButtonPlace::Hidden {
            let zone = match s.favorites_button {
                FavoritesButtonPlace::Hidden => None,
                FavoritesButtonPlace::SidebarTop => Some("nav"),
                FavoritesButtonPlace::PaneBar | FavoritesButtonPlace::PaneActions => {
                    Some("pane_bar")
                }
                FavoritesButtonPlace::PaneTools => Some("pane_tools"),
                FavoritesButtonPlace::Sidebar => Some(FOOT_ZONE),
            };
            if let Some(zone) = zone
                && let Some(items) = layout.zone_items_mut(zone)
            {
                items.push(LayoutItem::builtin(Item::FavoritesButton.key()));
            }
        }
        layout.normalize();
        layout
    }

    /// Repairs a read layout: restores missing built-in rows and zones, drops unknown built-in
    /// keys, and removes duplicate row, zone and item ids (keeping the first occurrence).
    pub(crate) fn normalize(&mut self) {
        if self.version == 0 {
            self.version = VERSION;
        }
        let mut rows = Vec::with_capacity(self.rows.len() + builtin_rows().len());
        for (id, kind, required) in builtin_rows() {
            let mut row = if let Some(at) = self.rows.iter().position(|r| r.id == id) {
                self.rows.remove(at)
            } else {
                LayoutRow {
                    id: id.to_owned(),
                    kind,
                    zones: Vec::new(),
                }
            };
            row.kind = kind;
            ensure_builtin_zones(&mut row, required);
            rows.push(row);
        }
        let mut seen_rows: HashSet<String> = rows.iter().map(|row| row.id.clone()).collect();
        for row in self.rows.drain(..) {
            if seen_rows.insert(row.id.clone()) {
                rows.push(row);
            }
        }
        self.rows = rows;

        let mut seen_zones: HashSet<String> = [FOOT_ZONE.to_owned(), HIDDEN_ZONE.to_owned()].into();
        for row in &mut self.rows {
            row.zones.retain(|zone| seen_zones.insert(zone.id.clone()));
        }

        let mut seen_items = HashSet::new();
        let mut clean = |items: &mut Vec<LayoutItem>| {
            items.retain(|item| {
                if let LayoutItem::Builtin { id } = item
                    && !is_known_builtin(id)
                {
                    return false;
                }
                seen_items.insert(item.id().to_owned())
            });
        };
        for row in &mut self.rows {
            for zone in &mut row.zones {
                clean(&mut zone.items);
            }
        }
        clean(&mut self.sidebar_foot);
        clean(&mut self.hidden);
    }

    /// The items of a real zone or one of the virtual zones ([`FOOT_ZONE`], [`HIDDEN_ZONE`]).
    pub(crate) fn zone_items_mut(&mut self, zone_id: &str) -> Option<&mut Vec<LayoutItem>> {
        match zone_id {
            FOOT_ZONE => Some(&mut self.sidebar_foot),
            HIDDEN_ZONE => Some(&mut self.hidden),
            _ => self
                .rows
                .iter_mut()
                .flat_map(|row| &mut row.zones)
                .find(|zone| zone.id == zone_id)
                .map(|zone| &mut zone.items),
        }
    }

    pub(crate) fn zone_items(&self, zone_id: &str) -> Option<&[LayoutItem]> {
        match zone_id {
            FOOT_ZONE => Some(&self.sidebar_foot),
            HIDDEN_ZONE => Some(&self.hidden),
            _ => self
                .rows
                .iter()
                .flat_map(|row| &row.zones)
                .find(|zone| zone.id == zone_id)
                .map(|zone| zone.items.as_slice()),
        }
    }

    fn set_zone_items(&mut self, zone_id: &str, items: Vec<LayoutItem>) -> bool {
        match self.zone_items_mut(zone_id) {
            Some(slot) => {
                *slot = items;
                true
            }
            None => false,
        }
    }

    /// Moves `row_id` to `to_index`, clamped to the current number of rows. Returns whether the
    /// order changed.
    pub(crate) fn move_row(&mut self, row_id: &str, to_index: usize) -> bool {
        let Some(from) = self.rows.iter().position(|row| row.id == row_id) else {
            return false;
        };
        let to = to_index.min(self.rows.len() - 1);
        if from == to {
            return false;
        }
        let row = self.rows.remove(from);
        self.rows.insert(to, row);
        true
    }

    /// Appends a custom row with one zone named `label_or_zone_id` (or `<id>_main` when empty).
    /// Returns `false` if `id` is empty or already used by a row.
    pub(crate) fn add_custom_row(&mut self, id: String, label_or_zone_id: String) -> bool {
        if id.is_empty() || self.rows.iter().any(|row| row.id == id) {
            return false;
        }
        let zone_id = if label_or_zone_id.is_empty() {
            format!("{id}_main")
        } else {
            label_or_zone_id
        };
        let zone_id = self.unique_zone_id(zone_id);
        self.rows.push(LayoutRow {
            id,
            kind: RowKind::Custom,
            zones: vec![LayoutZone {
                id: zone_id,
                items: Vec::new(),
            }],
        });
        true
    }

    fn unique_zone_id(&self, candidate: String) -> String {
        if candidate == FOOT_ZONE
            || candidate == HIDDEN_ZONE
            || self
                .rows
                .iter()
                .flat_map(|row| &row.zones)
                .any(|zone| zone.id == candidate)
        {
            let mut n = 2;
            loop {
                let next = format!("{candidate}_{n}");
                if self
                    .rows
                    .iter()
                    .flat_map(|row| &row.zones)
                    .all(|zone| zone.id != next)
                    && next != FOOT_ZONE
                    && next != HIDDEN_ZONE
                {
                    return next;
                }
                n += 1;
            }
        }
        candidate
    }

    /// Removes a custom row, moving its items to `hidden`. Built-in rows cannot be removed.
    pub(crate) fn remove_custom_row(&mut self, row_id: &str) -> bool {
        let Some(at) = self
            .rows
            .iter()
            .position(|row| row.id == row_id && row.kind == RowKind::Custom)
        else {
            return false;
        };
        let row = self.rows.remove(at);
        let existing: HashSet<String> = self
            .rows
            .iter()
            .flat_map(|row| &row.zones)
            .flat_map(|zone| &zone.items)
            .chain(self.sidebar_foot.iter())
            .chain(self.hidden.iter())
            .map(|item| item.id().to_owned())
            .collect();
        for item in row.zones.into_iter().flat_map(|zone| zone.items) {
            if !existing.contains(item.id()) {
                self.hidden.push(item);
            }
        }
        true
    }

    /// Moves `zone_id` within its row or into `to_row_id` at `to_index`.
    pub(crate) fn move_zone(&mut self, zone_id: &str, to_row_id: &str, to_index: usize) -> bool {
        let Some(from_row) = self
            .rows
            .iter()
            .position(|row| row.zones.iter().any(|zone| zone.id == zone_id))
        else {
            return false;
        };
        let Some(to_row) = self.rows.iter().position(|row| row.id == to_row_id) else {
            return false;
        };
        let from = self.rows[from_row]
            .zones
            .iter()
            .position(|zone| zone.id == zone_id)
            .unwrap();
        let to = if from_row == to_row {
            to_index.min(self.rows[to_row].zones.len() - 1)
        } else {
            to_index.min(self.rows[to_row].zones.len())
        };
        if from_row == to_row && from == to {
            return false;
        }
        let zone = self.rows[from_row].zones.remove(from);
        self.rows[to_row].zones.insert(to, zone);
        true
    }

    /// Moves an item from any zone (including `sidebar_foot`) to `to_zone_id` at `to_index`.
    pub(crate) fn move_item(&mut self, item_id: &str, to_zone_id: &str, to_index: usize) -> bool {
        let Some(from_zone) = self.zone_of_item(item_id) else {
            return false;
        };
        let from_same = from_zone == to_zone_id;
        if from_same {
            let len = self.zone_items(to_zone_id).map_or(0, |items| items.len());
            let from = self
                .zone_items(to_zone_id)
                .and_then(|items| items.iter().position(|item| item.id() == item_id))
                .unwrap();
            let to = to_index.min(len - 1);
            if from == to {
                return false;
            }
            let item = self.zone_items_mut(to_zone_id).unwrap().remove(from);
            self.zone_items_mut(to_zone_id).unwrap().insert(to, item);
            return true;
        }
        let Some(items) = self.zone_items_mut(&from_zone) else {
            return false;
        };
        let Some(from) = items.iter().position(|item| item.id() == item_id) else {
            return false;
        };
        let item = items.remove(from);
        let Some(target) = self.zone_items_mut(to_zone_id) else {
            // Restore on a missing target zone.
            self.zone_items_mut(&from_zone).unwrap().insert(from, item);
            return false;
        };
        target.insert(to_index.min(target.len()), item);
        true
    }

    /// Takes an item out of its zone into `hidden`. Returns whether it was found.
    pub(crate) fn hide_item(&mut self, item_id: &str) -> bool {
        let Some(from_zone) = self.zone_of_item(item_id) else {
            return false;
        };
        let Some(items) = self.zone_items_mut(&from_zone) else {
            return false;
        };
        let Some(from) = items.iter().position(|item| item.id() == item_id) else {
            return false;
        };
        let item = items.remove(from);
        if !self.hidden.iter().any(|h| h.id() == item_id) {
            self.hidden.push(item);
        }
        true
    }

    /// Restores a hidden item into `to_zone_id` at `to_index`.
    pub(crate) fn restore_item(
        &mut self,
        item_id: &str,
        to_zone_id: &str,
        to_index: usize,
    ) -> bool {
        let Some(from) = self.hidden.iter().position(|item| item.id() == item_id) else {
            return false;
        };
        let Some(target_len) = self.zone_items(to_zone_id).map(|items| items.len()) else {
            return false;
        };
        if self
            .zone_items(to_zone_id)
            .is_some_and(|items| items.iter().any(|item| item.id() == item_id))
        {
            return false;
        }
        let item = self.hidden.remove(from);
        self.zone_items_mut(to_zone_id)
            .unwrap()
            .insert(to_index.min(target_len), item);
        true
    }

    /// Finds the real or virtual zone holding `item_id`, excluding `hidden`.
    fn zone_of_item(&self, item_id: &str) -> Option<String> {
        for row in &self.rows {
            for zone in &row.zones {
                if zone.items.iter().any(|item| item.id() == item_id) {
                    return Some(zone.id.clone());
                }
            }
        }
        if self.sidebar_foot.iter().any(|item| item.id() == item_id) {
            return Some(FOOT_ZONE.to_owned());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone<'a>(layout: &'a FlexibleLayout, id: &str) -> &'a [LayoutItem] {
        layout.zone_items(id).unwrap()
    }

    fn ids(items: &[LayoutItem]) -> Vec<&str> {
        items.iter().map(LayoutItem::id).collect()
    }

    #[test]
    fn default_layout_has_eight_zones_and_round_trips_json() {
        let layout = FlexibleLayout::default_layout();
        assert_eq!(layout.version, VERSION);
        assert_eq!(layout.rows.len(), 2);
        assert_eq!(layout.rows[0].kind, RowKind::Title);
        assert_eq!(layout.rows[1].kind, RowKind::PaneTabs);
        assert_eq!(layout.rows[0].zones.len(), 4);
        assert_eq!(layout.rows[1].zones.len(), 4);
        assert_eq!(
            layout
                .rows
                .iter()
                .flat_map(|row| &row.zones)
                .map(|zone| zone.id.as_str())
                .collect::<Vec<_>>(),
            [
                "title_left",
                "title_middle_left",
                "search_bar",
                "title_right",
                "nav",
                "pane_bar",
                "pane_tools",
                "tabs"
            ]
        );
        assert_eq!(ids(zone(&layout, "title_left"))[0], "app_icon");
        assert_eq!(
            ids(zone(&layout, "nav")),
            ["home_heading", "back", "forward", "up", "refresh"]
        );
        assert_eq!(ids(zone(&layout, "tabs")), ["tabs", "new_tab"]);
        assert_eq!(ids(&layout.sidebar_foot), ["shelf", "recycle_bin"]);
        assert_eq!(ids(&layout.hidden), ["favorites_button"]);

        let json = serde_json::to_string(&layout).unwrap();
        let back: FlexibleLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, layout);
    }

    #[test]
    fn unknown_keys_and_item_types_do_not_break_reading() {
        let json = r#"{
            "version": 1,
            "future_field": true,
            "rows": [
                {
                    "id": "pane_tabs",
                    "kind": "pane_tabs",
                    "unknown": 1,
                    "zones": [
                        { "id": "nav", "items": [
                            { "type": "builtin", "id": "back" },
                            { "type": "builtin", "id": "back" },
                            { "type": "builtin", "id": "from_the_future" },
                            { "type": "future_item", "id": "x" },
                            { "type": "separator", "id": "sep" }
                        ]}
                    ]
                },
                { "id": "title", "kind": "title", "zones": [] },
                { "id": "custom_a", "kind": "custom", "zones": [] },
                { "id": "custom_a", "kind": "custom", "zones": [] }
            ],
            "sidebar_foot": [{ "type": "spacer", "id": "sp" }],
            "hidden": []
        }"#;
        let layout: FlexibleLayout = serde_json::from_str(json).unwrap();
        assert_eq!(layout.rows.len(), 3);
        assert_eq!(ids(zone(&layout, "nav")), ["back", "sep"]);
        assert_eq!(ids(&layout.sidebar_foot), ["sp"]);
        assert_eq!(zone(&layout, "search_bar"), []);
        // All built-in zones were restored even though the JSON omitted them.
        assert_eq!(layout.rows[0].zones.len(), 4);
        assert_eq!(layout.rows[1].zones.len(), 4);
    }

    #[test]
    fn from_legacy_respects_orders_hiding_and_foot() {
        let mut s = Settings::default();
        s.nav_pane_bar = ["refresh".into()].to_vec();
        s.nav_hidden = ["forward".into()].to_vec();
        s.pane_bar_order = ["delete".into(), "split".into(), "paste".into()].to_vec();
        s.pane_bar_hidden = ["cut".into()].to_vec();
        s.sidebar_foot = Some(["recycle_bin".into()].to_vec());
        s.favorites_button = FavoritesButtonPlace::PaneTools;
        let layout = FlexibleLayout::from_legacy(&s);
        assert_eq!(
            ids(zone(&layout, "nav")),
            ["home_heading", "refresh", "back", "up"]
        );
        assert_eq!(ids(zone(&layout, "title_left"))[0], "app_icon");
        assert!(!ids(zone(&layout, "nav")).contains(&"forward"));
        assert_eq!(ids(zone(&layout, "pane_bar"))[0], "delete");
        assert!(!ids(zone(&layout, "pane_bar")).contains(&"cut"));
        assert_eq!(
            ids(zone(&layout, "pane_tools")).last(),
            Some(&"favorites_button")
        );
        assert_eq!(ids(&layout.sidebar_foot), ["recycle_bin"]);
        assert!(ids(&layout.hidden).contains(&"forward"));
        assert!(ids(&layout.hidden).contains(&"cut"));
        assert!(!ids(&layout.hidden).contains(&"favorites_button"));
    }

    #[test]
    fn rows_can_be_moved_added_and_removed() {
        let mut layout = FlexibleLayout::default_layout();
        assert!(!layout.remove_custom_row("title"));
        assert!(!layout.remove_custom_row("pane_tabs"));
        assert!(layout.add_custom_row("custom_1".into(), "custom_1_main".into()));
        assert!(!layout.add_custom_row("custom_1".into(), "other".into()));
        assert_eq!(layout.rows.len(), 3);
        assert!(layout.move_row("custom_1", 0));
        assert_eq!(layout.rows[0].id, "custom_1");
        assert!(!layout.move_row("custom_1", 0));
        assert!(!layout.move_row("missing", 1));
        assert!(layout.move_item("back", "custom_1_main", 0));
        assert!(layout.hide_item("back"));
        assert!(layout.restore_item("back", "custom_1_main", 0));
        assert!(layout.remove_custom_row("custom_1"));
        assert_eq!(layout.rows.len(), 2);
        assert!(ids(&layout.hidden).contains(&"back"));
    }

    #[test]
    fn zones_move_within_and_across_rows() {
        let mut layout = FlexibleLayout::default_layout();
        assert!(layout.add_custom_row("custom_1".into(), String::new()));
        assert_eq!(layout.rows[2].zones[0].id, "custom_1_main");
        assert!(layout.move_zone("pane_tools", "title", 2));
        assert_eq!(layout.rows[0].zones[2].id, "pane_tools");
        assert!(layout.move_zone("pane_tools", "title", 0));
        assert_eq!(layout.rows[0].zones[0].id, "pane_tools");
        assert!(layout.move_zone("pane_tools", "custom_1", 0));
        assert_eq!(
            ids(zone(&layout, "pane_tools")),
            ["sort", "view", "sync", "compare", "preview", "split"]
        );
        assert!(!layout.move_zone("missing", "title", 0));
        assert!(!layout.move_zone("pane_tools", "missing", 0));
    }

    #[test]
    fn items_move_within_between_zones_and_to_sidebar_foot() {
        let mut layout = FlexibleLayout::default_layout();
        assert!(layout.move_item("split", "pane_tools", 0));
        assert_eq!(ids(zone(&layout, "pane_tools"))[0], "split");
        assert!(layout.move_item("split", "pane_bar", 1));
        assert_eq!(ids(zone(&layout, "pane_bar"))[1], "split");
        assert!(layout.move_item("shelf", "title_left", 0));
        assert_eq!(ids(zone(&layout, "title_left")), ["shelf"]);
        assert!(layout.move_item("shelf", FOOT_ZONE, 0));
        assert_eq!(ids(&layout.sidebar_foot), ["shelf", "recycle_bin"]);
        assert!(!layout.move_item("missing", "pane_bar", 0));
        assert!(!layout.move_item("split", "missing_zone", 0));
    }

    #[test]
    fn hidden_items_can_be_restored() {
        let mut layout = FlexibleLayout::default_layout();
        assert!(layout.hide_item("refresh"));
        assert_eq!(ids(&layout.hidden), ["favorites_button", "refresh"]);
        assert!(!layout.hide_item("refresh"));
        assert!(layout.restore_item("refresh", "nav", 0));
        assert_eq!(ids(zone(&layout, "nav"))[0], "refresh");
        assert!(!layout.hidden.iter().any(|item| item.id() == "refresh"));
        assert!(layout.restore_item("favorites_button", FOOT_ZONE, 1));
        assert_eq!(
            ids(&layout.sidebar_foot),
            ["shelf", "favorites_button", "recycle_bin"]
        );
        assert!(!layout.restore_item("refresh", "nav", 0));
        assert!(!layout.restore_item("missing", "nav", 0));
    }
}
