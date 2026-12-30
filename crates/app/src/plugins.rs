// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Built-in extensions. Stable IDs are persisted, not enum ordinals or translated titles.
//! A disabled extension keeps all of its preferences, including custom key bindings.
#[cfg(windows)]
pub(crate) mod autoplay;
pub(crate) mod background;
pub(crate) mod cache;
pub(crate) mod glass;
pub(crate) mod picker;
pub(crate) mod picker_filter;
pub(crate) mod profiles;
pub(crate) mod ratings;
pub(crate) mod tab_actions;
pub(crate) mod tab_style;
pub(crate) mod title;
use crate::settings::{Settings, SettingsStore};
use gpui::App;

#[derive(Clone, Copy)]
pub(crate) struct Plugin {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub rows: &'static [&'static str],
    pub commands: &'static [&'static str],
}

macro_rules! plugins {
    ($($name:ident: $id:literal, $key:literal, $rows:expr, $commands:expr;)+) => {
        $(pub(crate) const $name: Plugin = Plugin {
            id: $id, title: concat!("plugins.", $key), description: concat!("plugins.", $key, "_desc"),
            rows: $rows, commands: $commands,
        };)+
        pub(crate) const ALL: &[Plugin] = &[$($name),+];
    };
}

plugins! {
    RATINGS: "star-rating", "ratings", &[], &[];
    PROFILES: "profiles", "profiles", &[], &[];
    PICKER: "file-picker", "picker", &["picker-exclude"], &[];
    AUTOPLAY: "device-autoplay", "autoplay", &["autoplay-drives","autoplay-phones","autoplay-tabs"], &[];
    TAB_LAYOUT: "multi-row-tabs", "layout", &["tab-rows","tab-icons","multi-row-tabs","top-tab-width","tab-minimum","fit-tab-titles","tab-parents","tab-parent-width","tab-parent-scale","tab-parent-smart","tab-parent-grow"], &[];
    TAB_STYLE: "tab-style", "style", &["tab-design"], &[];
    TAB_ACTIONS: "tab-actions", "actions", &["tab-progress","tab-flow","tab-mru","tab-insert","tab-after","tab-force","tab-close-delay","tab-undo","middle-click-foreground"], &["pointer_tab_front","pointer_tab_back","force_tab_front","force_tab_back"];
    BACKGROUND: "background-plus", "background", &[], &[];
    TITLE: "active-title-bar", "title", &["show-top-pin","remember-top","title-highlight"], &["toggle_top"];
    SCROLLBAR: "scrollbar-style", "scrollbar", &["scrollbar-opacity"], &[];
    CHILD_SORT: "direct-child-sort", "child_sort", &[], &[];
    HIDDEN_SCOPE: "folder-hidden", "folder_hidden", &[], &[];
    HISTORY: "history-menus", "history", &["history-limit"], &[];
    PREVIEW_OPEN: "preview-open", "preview_open", &[], &[];
    HOVER: "hover-preview", "hover", &["hover-enabled","hover-name-only","hover-list","hover-icons","hover-photos","image-rtl","archive-rtl","hover-pin-button","hover-delay","hover-folders","hover-archive-pair","hover-tabs","tab-hover-delay","folder-close-delay","folder-menu-width","folder-menu-fit","folder-menu-max-width","hover-media-width","hover-inactive","hover-order","hover-reverse","hover-placement","hover-grid","hover-sidebar"], &[];
    ORGANIZER: "folder-organizer", "organizer", &["organizer-confirm"], &["folder_unwrap","folder_gather","folder_leaves"];
}

impl Plugin {
    pub(crate) fn enabled(self, s: &Settings) -> bool {
        if self.id == RATINGS.id {
            return s.rating_plugin.unwrap_or(false);
        }
        !s.disabled_plugins.iter().any(|id| id == self.id)
    }

    // Keep the persisted switch intact when a profile travels between installations.
    pub(crate) fn available_here(self) -> bool {
        self.id != PICKER.id || !crate::paths::is_portable()
    }

    pub(crate) fn active_here(self, s: &Settings) -> bool {
        self.available_here() && self.enabled(s)
    }

    pub(crate) fn active(self, cx: &App) -> bool {
        self.available_here() && SettingsStore::try_global(cx).is_none_or(|store| self.enabled(&store.read(cx).settings))
    }

    pub(crate) fn set(self, s: &mut Settings, on: bool) {
        if self.id == RATINGS.id {
            s.rating_plugin = Some(on);
            return;
        }
        s.disabled_plugins.retain(|id| id != self.id);
        if !on {
            s.disabled_plugins.push(self.id.into());
        }
    }
}

// Normalize only switches with an exact equivalent. Leave dormant rules and
// shortcuts disabled until the owner reactivates them on the relevant page.
pub(crate) fn migrate_display_switches(s: &mut Settings) {
    if !HOVER.enabled(s) {
        s.hover_enabled = false;
        HOVER.set(s, true);
    }
    if !TAB_STYLE.enabled(s) {
        s.tab_design = crate::settings::TabDesign::Classic;
        TAB_STYLE.set(s, true);
    }
    if !TITLE.enabled(s) {
        s.title_highlight.style = crate::settings::TitleStyle::Off;
        s.show_top_pin = false;
        s.remember_top = false;
        TITLE.set(s, true);
    }
    if !BACKGROUND.enabled(s) {
        s.background_anchor = Default::default();
        s.background_scale = 100;
        s.background_transparent = false;
        BACKGROUND.set(s, true);
    }
    if !SCROLLBAR.enabled(s) {
        s.scrollbar_opacity = 100;
        SCROLLBAR.set(s, true);
    }
}

pub(crate) fn row_visible(key: &str, s: &Settings) -> bool {
    ALL.iter().all(|p| !p.rows.contains(&key) || p.enabled(s))
}

pub(crate) fn command_enabled(id: &str, s: &Settings) -> bool {
    ALL.iter()
        .all(|p| !p.commands.contains(&id) || p.enabled(s))
}

pub(crate) fn placement(s: &Settings) -> (f32, f32, f32) {
    if BACKGROUND.enabled(s) {
        s.background_anchor.placement(s.background_scale)
    } else {
        (0.5, 0.5, 1.)
    }
}

pub(crate) fn scrollbar(s: &Settings) -> u8 {
    if SCROLLBAR.enabled(s) {
        s.scrollbar_opacity
    } else {
        100
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugins_hold_shortcuts_while_disabled() {
        let mut s = Settings::default();
        let id = "pointer_tab_back";
        let keys = vec![String::from("ctrl-alt-j")];
        s.shortcuts.insert(id.into(), keys.clone());
        TAB_ACTIONS.set(&mut s, false);
        assert!(tab_actions::effective_keys(&s)[id].is_empty());
        assert!(tab_actions::effective_keys(&s)["pointer_tab_front"].is_empty());
        TAB_ACTIONS.set(&mut s, true);
        assert_eq!(tab_actions::effective_keys(&s)[id], keys);
    }
    #[test]
    fn plugins_keep_unknown_ids_and_old_settings() {
        let mut s = Settings::default();
        s.disabled_plugins.push("future-plugin".into());
        s.background_scale = 140;
        s.middle_click_foreground = true;
        for p in ALL {
            assert_eq!(p.enabled(&s), p.id != RATINGS.id);
            p.set(&mut s, false);
            p.set(&mut s, false);
            assert!(p.rows.iter().all(|row| !row_visible(row, &s)));
        }
        assert_eq!(s.disabled_plugins.len(), ALL.len());
        let saved = serde_json::to_vec(&s).unwrap();
        let mut s: Settings = serde_json::from_slice(&saved).unwrap();
        let migrated = [HOVER, TAB_STYLE, TITLE, BACKGROUND, SCROLLBAR];
        for p in ALL {
            assert_eq!(p.enabled(&s), migrated.iter().any(|q| q.id == p.id), "{}", p.id);
        }
        assert!(!s.hover_enabled);
        assert!(!s.show_top_pin);
        assert!(!s.remember_top);
        assert_eq!(s.scrollbar_opacity, 100);
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(ALL.iter().all(|p| p.enabled(&old) == (p.id != RATINGS.id)));
        assert_eq!(placement(&s), (0.5, 0.5, 1.0));
        for p in ALL {
            p.set(&mut s, true);
        }
        assert_eq!(s.disabled_plugins, ["future-plugin"]);
        assert_eq!(placement(&s), (0.5, 0.5, 1.0));
        assert!(s.middle_click_foreground);
    }
}
