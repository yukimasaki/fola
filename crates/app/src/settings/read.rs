// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reading [`Settings`] from its file, setting by setting.
//!
//! `#[derive(Deserialize)]` would do the same, but puts the reading of every setting into one
//! function: with this many settings that was 0.7 MB of the exe, and as much again in what cleans
//! up half-read settings. Here each type is read by one function that all settings of that type
//! share.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::{HANDLED_KEYS, Settings, SidebarSection, lenient_field};
use crate::custom_commands::CustomCommand;
use crate::session_state::OLD_KEYS;

/// A settings file being read: what it holds and hasn't been read yet.
struct File {
    keys: Map<String, Value>,
    /// The keys whose value isn't one the setting can have (a file edited by hand, or a later
    /// version's). Only those settings are at their defaults.
    unread: Vec<String>,
    /// See [`Settings::kept`].
    kept: BTreeMap<String, Vec<(usize, Value)>>,
}

impl File {
    fn put<T>(&mut self, key: &str, slot: &mut T, read: serde_json::Result<T>) {
        match read {
            Ok(value) => *slot = value,
            Err(err) => {
                log::warn!("settings: {key} can't be read, using the default ({err})");
                self.unread.push(key.to_owned());
            }
        }
    }
}

/// Puts `key`'s value into `slot`, which keeps its default when the file doesn't have the key or
/// its value can't be read.
#[inline(never)]
fn plain<T: DeserializeOwned>(file: &mut File, key: &str, slot: &mut T) {
    if let Some(value) = file.keys.remove(key) {
        file.put(key, slot, T::deserialize(value));
    }
}

/// Hands each entry of the list `key` to `take`, which says whether it can be read: one that can't
/// (a later version's, a slip in an edit by hand) doesn't lose the others, and is kept with its
/// place, to be written back ([`Settings::kept`]). Returns whether the file has the list.
#[inline(never)]
fn entries(file: &mut File, key: &str, take: &mut dyn FnMut(&Value) -> bool) -> bool {
    let list = match file.keys.remove(key) {
        None => return false,
        Some(Value::Array(list)) => list,
        Some(other) => {
            log::warn!("settings: {key} is {other}, not a list; using the default");
            file.unread.push(key.to_owned());
            return false;
        }
    };
    let mut kept = Vec::new();
    for (at, entry) in list.into_iter().enumerate() {
        if !take(&entry) {
            kept.push((at, entry));
        }
    }
    if !kept.is_empty() {
        log::warn!(
            "settings: {} of the entries of {key} can't be read; they stay in the file",
            kept.len()
        );
        file.kept.insert(key.to_owned(), kept);
    }
    true
}

/// [`plain`] for a list, entry by entry ([`entries`]).
#[inline(never)]
fn list<T: DeserializeOwned>(file: &mut File, key: &str, slot: &mut Vec<T>) {
    let mut read = Vec::new();
    if entries(file, key, &mut |entry| {
        T::deserialize(entry).map(|value| read.push(value)).is_ok()
    }) {
        *slot = read;
    }
}

/// [`list`] for one that can also be unset (`null`), which isn't the same as empty.
#[inline(never)]
fn unset_or_list<T: DeserializeOwned>(file: &mut File, key: &str, slot: &mut Option<Vec<T>>) {
    if file.keys.get(key).is_some_and(Value::is_null) {
        file.keys.remove(key);
        *slot = None;
        return;
    }
    let mut read = Vec::new();
    if entries(file, key, &mut |entry| {
        T::deserialize(entry).map(|value| read.push(value)).is_ok()
    }) {
        *slot = Some(read);
    }
}

/// The sidebar sections in the list `key`, each once.
fn sections(file: &mut File, key: &str, slot: &mut Vec<SidebarSection>) {
    let mut read = Vec::new();
    if entries(file, key, &mut |entry| {
        SidebarSection::deserialize(entry)
            .map(|section| {
                if !read.contains(&section) {
                    read.push(section);
                }
            })
            .is_ok()
    }) {
        *slot = read;
    }
}

/// The custom commands in the list `key`.
fn own_commands(file: &mut File, key: &str, slot: &mut Vec<CustomCommand>) {
    let mut read = Vec::new();
    if entries(file, key, &mut |entry| {
        crate::custom_commands::read(entry, &mut read)
    }) {
        *slot = read;
    }
}

/// [`plain`] for a setting a later version may add values to ([`lenient_field`]).
#[inline(never)]
fn lenient<T: DeserializeOwned + Default>(
    file: &mut File, key: &str, slot: &mut T, importing: bool,
) {
    if importing {
        plain(file, key, slot);
    } else if let Some(value) = file.keys.remove(key) {
        file.put(key, slot, lenient_field(value, key));
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(from_keys(Map::deserialize(deserializer)?, false).0)
    }
}

/// The settings in `json`, and the keys of the ones that can't be read.
pub(super) fn from_slice(json: &[u8]) -> serde_json::Result<(Settings, Vec<String>)> {
    serde_json::from_slice(json).map(|keys| from_keys(keys, false))
}

#[test]
fn hover_zone_migration() {
    assert_eq!(Settings::default().hover_icons, 1);
    let (old, _) = from_slice(br#"{"hover_enabled":false}"#).unwrap();
    assert_eq!(old.hover_icons, 0);
    assert!(!old.hover_enabled);
    let (saved, _) = from_slice(br#"{"hover_enabled":true,"hover_icons":2}"#).unwrap();
    assert_eq!(saved.hover_icons, 2);
}

/// Defines `from_keys`. Taking [`Settings`] apart names every field, so one left out of the lists
/// below doesn't compile.
// Merge all three legacy maps before dropping empty records. An ancestor might
// share only hidden items or the explicit zero marker mode.
fn legacy_options(file: &mut File) -> crate::folder_options::Rules {
    use crate::folder_options::{FolderOptions, Rules};
    let mut all = BTreeMap::<String, FolderOptions>::new();
    let mut hidden = BTreeMap::<String, bool>::new();
    let mut markers = BTreeMap::<String, u8>::new();
    plain(file, "folder_options", &mut all);
    plain(file, "folder_hidden", &mut hidden);
    plain(file, "marker_modes", &mut markers);
    for (key, v) in hidden {
        all.entry(key).or_default().hidden = Some(v);
    }
    for (key, v) in markers {
        all.entry(key).or_default().markers = Some(v);
    }
    let mut normalized = BTreeMap::<String, FolderOptions>::new();
    for (key, mut rule) in all {
        let path = crate::folder_views::folder_key(std::path::Path::new(&key));
        if !crate::folder_views::valid_folder_path(std::path::Path::new(&path)) {
            file.unread.push("folder_options".to_owned());
            continue;
        }
        let old = normalized.entry(path).or_default();
        rule.merge(*old);
        rule.descendants |= old.descendants;
        *old = rule;
    }
    let mut rules = Rules::default();
    for (k, v) in normalized {
        rules.set(k, v);
    }
    rules
}

macro_rules! settings {
    (
        plain: $($plain:ident)*;
        lenient: $($lenient:ident)*;
        lists: $($list:ident)*;
        unset_or_lists: $($unset_or_list:ident)*;
        sections: $($sections:ident)*;
        commands: $($commands:ident)*;
    ) => {
        /// The settings in `keys`: the defaults, with what the file holds on top. Also the keys
        /// whose value can't be read.
        pub(super) fn from_keys(keys: Map<String, Value>, importing: bool) -> (Settings, Vec<String>) {
            let mut file = File { keys, unread: Vec::new(), kept: BTreeMap::new() };
            let mut settings = Settings::default();
            // Pre-zone profiles used the entire icon tile. Fresh installs start on names.
            if file.keys.contains_key("hover_enabled") && !file.keys.contains_key("hover_icons") {
                settings.hover_icons = 0;
            }
            let Settings {
                version,
                other,
                show_rating, rating_auto, kept, folder_options,
                $($plain,)* $($lenient,)* $($list,)* $($unset_or_list,)* $($sections,)*
                $($commands,)*
            } = &mut settings;
            // New settings are of this version, and so is a file whose number can't be read; a file
            // without one is from before versions.
            if !file.keys.contains_key("version") {
                *version = 0;
            }
            plain(&mut file, "version", version);
            // An explicit import must not silently replace an unreadable value with a
            // default. Normal startup still tolerates enum values from newer versions.
            lenient(&mut file, "show_rating", show_rating, importing);
            lenient(&mut file, "rating_auto", rating_auto, importing);
            $(plain(&mut file, stringify!($plain), $plain);)*
            $(lenient(&mut file, stringify!($lenient), $lenient, importing);)*
            $(list(&mut file, stringify!($list), $list);)*
            $(unset_or_list(&mut file, stringify!($unset_or_list), $unset_or_list);)*
            $(sections(&mut file, stringify!($sections), $sections);)*
            $(own_commands(&mut file, stringify!($commands), $commands);)*
            *folder_options = legacy_options(&mut file);
            let File { mut keys, unread, kept: left } = file;
            *kept = left;
            // The legacy material stays "mica" for older versions. Use the original
            // map before removing compatibility keys, without parsing it a second time.
            let acrylic=keys.get(super::BACKDROP_KEY).and_then(Value::as_str)==Some(super::BACKDROP_ACRYLIC);
            // What is left has no setting here. `HANDLED_KEYS`: migrations read those from the
            // raw file, or this version writes them itself, so keeping them would write them
            // twice or bring an old switch back. `OLD_KEYS`: the session an older version kept
            // here, which lives in its own file now (`session_state.rs`). Dropped here, so every
            // way of reading settings (the file, a backup, a plain `serde_json` read) leaves them
            // out.
            keys.retain(|key, _| {
                !HANDLED_KEYS.contains(&key.as_str()) && !OLD_KEYS.contains(&key.as_str())
            });
            *other = keys;
            if acrylic {settings.material=super::Material::Acrylic;}
            crate::plugins::migrate_display_switches(&mut settings);
            (settings, unread)
        }
    };
}

settings! {
    plain:
        active_tab_strength
        recycle_pinned one_tab_per_folder
        double_click_closes_tab preview_pane
        external_preview external_preview_switch global_search search_skip_build_dirs
        search_filters search_history remember_folders remember_commands home_recent_files
        search_network_auto
        dav_redirects place_names favorite_names favorite_icons sidebar_collapsed
        sidebar_peek sidebar_follow
        layout_tip_seen font font_fallback font_weight text_size background_image background_opacity ui_scale sidebar_width
        sidebar_split show_hidden show_extensions show_thumbnails network_thumbnails status_marks
        tags_on tag_names masking
        history_files history_file_times menu_letters child_sorts history_tabs history_policy history_limit group_children group_duplicates desktop_sessions multi_row_tabs top_tab_width tab_design picker_exclude picker_places disabled_plugins rating_plugin confirm_organize hover_disabled_types hover_enabled hover_name_only hover_list hover_icons hover_photos image_rtl archive_rtl hover_pin_button hover_archive_pair hover_folders hover_tabs tab_hover_delay_ms hover_delay_ms folder_close_delay_ms hover_inactive scroll_markers scroll_ends hover_grid tile_size_px tile_frame tile_art tool_art tile_names tile_images tile_fixed hover_sidebar hover_order hover_reverse hover_placement pane_grid pane_order pane_reverse pane_placement tab_minimum file_style thumb_start thumb_images thumb_video thumb_zip thumb_pdf thumb_folders jump_explorer folder_menu_width folder_menu_fit folder_menu_max_width hover_media_width fit_tab_titles tab_parents tab_parent_width tab_parent_scale tab_parent_smart tab_parent_grow top_ui tab_rows tab_icons tab_progress tab_flow tab_mru tab_insert tab_after tab_force tab_close_delay tab_undo show_top_pin remember_top glass_style frosted_glass glass_opacity glass_strength glass_angle middle_click_foreground scrollbar_opacity background_scale background_transparent background_tolerance background_edges zip_cover
        sort_descending default_icon_size remember_folder_views keep_running open_folders_in_arke
        win_e_opens_arke autoplay_drives autoplay_phones autoplay_tabs single_window swipe_nav fast_recycle fast_copy transfer_toast drag_choices confirm_recycle
        warn_extension_change queue_same_drive verify_copies external_copy image_editor video_editor double_click_up
        folder_sizes hide_dotfiles show_protected single_click point_to_select archives_as_folders show_checkboxes
        status_chip group_rows group_folders_own details_tree full_dates show_modified show_created column_widths
        preview_width preview_room preview_split preview_info_hidden look_width look_height video_volume
        video_muted column_view_widths
        show_type show_size show_extension show_attributes show_link_target show_dimensions
        show_length show_bitrate decimal_sizes kb_sizes tray_icon
        menu_pin_owners menu_pin_verbs
        menu_pin_types menu_pin_seen pin_hint_seen expand_more_options more_options_rows mft_list
        shortcuts update_auto update_checked update_dismissed update_route
        redirection_guard_by_policy taskbar_pins_id whats_new_auto whats_new_seen whats_new_unread_from
        whats_new_previewed autostart start_menu start_menu_offered
        onboarding_done onboarding_offered start_folder start_workspace new_tab_folder;
    lenient:
        tab_layout tab_strip_place new_tab last_tab density search_default theme dark_shade file_icons accent
        background_anchor title_highlight
        tint material copy_path_style start_location sort_by folders default_view nav_scope
        language drag_default update_channel_choice group_by;
    lists:
        pinned favorite_groups favorite_files search_network search_network_excluded
        search_skipped_drives search_excluded search_defaults_added_back net_places_removed
        remote_places insecure_http hidden_places place_order tags column_order
        sidebar_order pane_bar_order pane_bar_hidden nav_hidden nav_sidebar_top nav_pane_bar
        home_hidden home_folded
        menu_hidden menu_order menu_layout menu_pinned recent_commands open_with_extra;
    unset_or_lists:
        favorites quick_access_seen sidebar_foot;
    sections:
        collapsed_sections hidden_sections;
    commands:
        commands;
}

#[test]
fn legacy_display_and_dormant_settings_round_trip() {
    let mut s = Settings::default();
    use crate::plugins::*;
    for plugin in [
        HOVER,
        TITLE,
        SCROLLBAR,
        TAB_STYLE,
        TAB_LAYOUT,
        TAB_ACTIONS,
        HISTORY,
        ORGANIZER,
        PROFILES,
        CHILD_SORT,
        HIDDEN_SCOPE,
        BACKGROUND,
    ] {
        plugin.set(&mut s, false);
    }
    s.hover_enabled = true;
    s.background_scale = 175;
    s.scrollbar_opacity = 30;
    s.top_tab_width = Some(175);
    s.font = "Test font".into();
    s.disabled_plugins.push("future-plugin".into());
    let (mut after, unknown) = from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert!(unknown.is_empty(), "{unknown:?}");
    assert!(!after.hover_enabled && HOVER.enabled(&after));
    assert_eq!(after.background_scale, 100);
    assert_eq!(after.scrollbar_opacity, 100);
    assert!(!after.show_top_pin);
    assert_eq!(after.top_tab_width, Some(175));
    for plugin in [
        TAB_LAYOUT,
        TAB_ACTIONS,
        HISTORY,
        ORGANIZER,
        PROFILES,
        CHILD_SORT,
        HIDDEN_SCOPE,
    ] {
        assert!(!plugin.enabled(&after));
    }
    assert!(
        after
            .disabled_plugins
            .contains(&"future-plugin".to_string())
    );
    assert_eq!(after.font, "Test font");
    assert!(after.font_fallback.is_empty());
    after.font_fallback = "Yu Gothic UI".into();
    let data = serde_json::to_vec(&after).unwrap();
    let (again, unknown) = from_slice(&data).unwrap();
    assert!(unknown.is_empty());
    assert_eq!(
        serde_json::to_value(again).unwrap(),
        serde_json::to_value(after).unwrap()
    );
}
