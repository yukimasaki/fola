// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Wire schema and exhaustive sharing policy. Keep v5 frozen. Classify each new
//! Settings member in local_only or append a reviewed scalar to extensions.

use super::{Error, Result, Scope, Settings};
use Domain::*;
use serde_json::{Value, json};

#[derive(Debug)]
pub(super) enum Domain {
    Bool,
    Names(&'static [&'static str]),
    DoubleClick,
    Rating,
    // Number of literal bits, smallest and largest accepted value.
    Num(u8, u32, u32),
}

pub(super) struct Field {
    pub name: &'static str,
    pub scope: Scope,
    pub block: usize,
    pub pos: usize,
    pub domain: Domain,
    pub base: fn() -> Value,
    pub get: fn(&Settings) -> Result<Value>,
    pub set: fn(&mut Settings, Value) -> Result<()>,
}

impl Field {
    pub(super) fn valid(&self, value: &Value) -> bool {
        match self.domain {
            Num(_, lo, hi) => {
                if self.name == "top_tab_width" && value.is_null() {
                    return true;
                }
                let Some(n) = value.as_u64() else {
                    return false;
                };
                (u64::from(lo)..=u64::from(hi)).contains(&n)
                    && !(self.name == "tab_minimum" && (1..80).contains(&n))
                    && !(self.name == "tile_size_px" && (1..16).contains(&n))
            }
            _ => true, // The typed setter and the enum dictionary check all other values.
        }
    }
}

macro_rules! field {
    ($scope:ident, $block:literal, $pos:literal, $key:ident $(.$part:ident)?, $base:tt, $kind:expr) => {
        Field {
            name: concat!(stringify!($key), $( ".", stringify!($part) )?),
            scope: Scope::$scope, block:$block, pos:$pos, domain:$kind,
            base: || json!($base),
            get: |s| serde_json::to_value(s.$key $(.$part)?).map_err(|_|Error),
            set: |s,v| {
                s.$key $(.$part)?=serde_json::from_value(v).map_err(|_|Error)?;
                Ok(())
            }
        }
    };
}

// One declaration drives the codec and a compile-only completeness check.
// An unused initializer gives named diagnostics for missing/duplicate fields.
// The nested group stays at its original position in the v5 wire order.
macro_rules! share_policy {
    (
        display [$(field!(Display, $db:literal, $dp:literal, $display:ident, $($d:tt)*),)*]
        title [$(field!(Display, $tb:literal, $tp:literal, title_highlight.$part:ident, $($t:tt)*),)*]
        rest [$(field!($cat:ident, $b:literal, $p:literal, $key:ident, $($r:tt)*),)*]
        extensions [$(($id:literal, $group:ident, $extra:ident, $($e:tt)*),)*]
        local_only [$($local:ident,)*]
    ) => {
        const _: fn(Settings) -> Settings = |s| Settings {
            $($display: s.$display,)*
            title_highlight: crate::settings::TitleHighlight { $($part: s.title_highlight.$part,)* },
            $($key: s.$key,)*
            $($extra: s.$extra,)*
            $($local: s.$local,)*
        };
        pub(super) static FIELDS: &[Field] = &[
            $(field!(Display, $db, $dp, $display, $($d)*),)*
            $(field!(Display, $tb, $tp, title_highlight.$part, $($t)*),)*
            $(field!($cat, $b, $p, $key, $($r)*),)*
        ];
        pub(super) static EXTENSIONS: &[Field] = &[
            $(field!($group, 0, $id, $extra, $($e)*),)*
        ];
        const _: () = {
            let mut i = 0;
            while i < EXTENSIONS.len() {
                assert!(EXTENSIONS[i].pos == i + 1, "append IDs in order, starting at 1");
                assert!(!matches!(EXTENSIONS[i].scope, Scope::All));
                i += 1;
            }
        };
    };
}

#[rustfmt::skip]
share_policy! {
display [
    field!(Display, 0, 5, glass_style, true, Bool),
    field!(Display, 3, 0, scroll_ends, true, Bool),
    field!(Display, 2, 6, tile_names, true, Bool),
    field!(Display, 4, 0, show_thumbnails, true, Bool),
    field!(Display, 8, 0, status_marks, true, Bool),
    field!(Display, 8, 1, tags_on, true, Bool),
    field!(Display, 3, 3, status_chip, true, Bool),
    field!(Display, 7, 0, show_modified, true, Bool),
    field!(Display, 7, 1, show_type, true, Bool),
    field!(Display, 7, 2, show_size, true, Bool),
    field!(Display, 8, 3, show_rating, true, Bool),
    field!(Display, 4, 2, thumb_images, true, Bool),
    field!(Display, 4, 3, thumb_video, true, Bool),
    field!(Display, 4, 4, thumb_zip, true, Bool),
    field!(Display, 4, 5, thumb_pdf, true, Bool),
    field!(Display, 4, 6, thumb_folders, true, Bool),
    field!(Display, 0, 6, frosted_glass, false, Bool),
    field!(Display, 2, 7, tile_images, false, Bool),
    field!(Display, 2, 8, tile_fixed, false, Bool),
    field!(Display, 3, 4, sidebar_peek, false, Bool),
    field!(Display, 3, 5, sidebar_follow, false, Bool),
    field!(Display, 8, 2, tag_names, false, Bool),
    field!(Display, 5, 1, sort_descending, false, Bool),
    field!(Display, 5, 6, show_checkboxes, false, Bool),
    field!(Display, 6, 0, group_rows, false, Bool),
    field!(Display, 6, 1, group_folders_own, false, Bool),
    field!(Display, 6, 2, details_tree, false, Bool),
    field!(Display, 6, 3, full_dates, false, Bool),
    field!(Display, 7, 3, show_created, false, Bool),
    field!(Display, 7, 4, show_extension, false, Bool),
    field!(Display, 7, 5, show_attributes, false, Bool),
    field!(Display, 7, 6, show_link_target, false, Bool),
    field!(Display, 7, 7, show_dimensions, false, Bool),
    field!(Display, 7, 8, show_length, false, Bool),
    field!(Display, 7, 9, show_bitrate, false, Bool),
    field!(Display, 6, 4, decimal_sizes, false, Bool),
    field!(Display, 6, 5, kb_sizes, false, Bool),
    field!(Display, 0, 0, theme, "system", Names(&["system", "light", "dark"])),
    field!(Display, 0, 1, dark_shade, "black", Names(&["black", "gray", "pure"])),
    field!(Display, 2, 0, file_icons, "arke", Names(&["arke", "isark", "system"])),
    field!(Display, 0, 2, accent, "arke", Names(&["arke", "windows"])),
    field!(Display, 0, 3, tint, "none", Names(&["none", "accent", "paper", "white"])),
    field!(Display, 0, 4, material, "mica", Names(&["mica", "mica_alt", "acrylic", "solid"])),
    field!(Display, 0, 7, glass_opacity, 95, Num(7, 70, 100)),
    field!(Display, 0, 8, glass_strength, 60, Num(7, 0, 100)),
    field!(Display, 0, 9, glass_angle, 165, Num(9, 0, 360)),
    field!(Display, 3, 2, scrollbar_opacity, 50, Num(7, 0, 100)),
    field!(Display, 3, 1, scroll_markers, 1, Num(3, 0, 2)),
    field!(Display, 2, 4, tile_size_px, 0, Num(8, 0, 64)),
    field!(Display, 2, 5, tile_frame, 0, Num(3, 0, 3)),
    field!(Display, 2, 2, tile_art, 0, Num(3, 0, 3)),
    field!(Display, 2, 3, tool_art, 0, Num(3, 0, 3)),
    field!(Display, 2, 1, file_style, 0, Num(3, 0, 3)),
    field!(Display, 4, 1, thumb_start, 3, Num(4, 0, 6)),
    field!(Display, 5, 5, density, "standard", Names(&["standard", "compact", "comfortable", "roomy"])),
    field!(Display, 5, 0, sort_by, "name", Names(&["name", "modified", "type", "size", "created", "extension", "attributes", "dimensions", "length", "bitrate"])),
    field!(Display, 5, 2, folders, "first", Names(&["first", "always_first", "mixed"])),
    field!(Display, 5, 3, default_view, "details", Names(&["details", "icons", "columns", "photos", "list"])),
    field!(Display, 5, 4, default_icon_size, "large", Names(&["large", "small", "medium", "extra_large"])),
    field!(Display, 4, 7, zip_cover, "prefer", Names(&["prefer", "first", "only"])),
]
title [
    field!(Display, 1, 0, title_highlight.style, "both", Names(&["both", "off", "fill", "line"])),
    field!(Display, 1, 1, title_highlight.custom, false, Bool),
    field!(Display, 1, 2, title_highlight.color, 30932, Num(24, 0, 16777215)),
    field!(Display, 1, 3, title_highlight.opacity, 12, Num(7, 0, 100)),
    field!(Display, 1, 4, title_highlight.thickness, 2, Num(5, 1, 5)),
]
rest [
    field!(Tabs, 9, 8, fit_tab_titles, true, Bool),
    field!(Tabs, 10, 0, tab_parents, true, Bool),
    field!(Tabs, 10, 1, tab_parent_smart, true, Bool),
    field!(Tabs, 10, 2, tab_parent_grow, true, Bool),
    field!(Tabs, 11, 0, tab_progress, true, Bool),
    field!(Tabs, 11, 1, tab_flow, true, Bool),
    field!(Tabs, 11, 2, show_top_pin, true, Bool),
    field!(Tabs, 13, 0, group_children, true, Bool),
    field!(Tabs, 13, 2, one_tab_per_folder, true, Bool),
    field!(Tabs, 13, 3, single_window, true, Bool),
    field!(Tabs, 13, 4, swipe_nav, true, Bool),
    field!(Tabs, 9, 2, multi_row_tabs, false, Bool),
    field!(Tabs, 12, 0, tab_mru, false, Bool),
    field!(Tabs, 12, 1, tab_force, false, Bool),
    field!(Tabs, 11, 3, remember_top, false, Bool),
    field!(Tabs, 12, 6, middle_click_foreground, false, Bool),
    field!(Tabs, 13, 1, group_duplicates, false, Bool),
    field!(Tabs, 9, 0, tab_layout, "vertical", Names(&["vertical", "horizontal"])),
    field!(Tabs, 9, 5, tab_design, "outline", Names(&["outline", "classic", "card"])),
    field!(Tabs, 9, 1, tab_strip_place, "own_row", Names(&["own_row", "title_bar"])),
    field!(Tabs, 9, 6, top_tab_width, null, Num(11, 80, 320)),
    field!(Tabs, 9, 7, tab_minimum, 0, Num(10, 0, 320)),
    field!(Tabs, 10, 3, tab_parent_width, 80, Num(10, 40, 200)),
    field!(Tabs, 10, 4, tab_parent_scale, 90, Num(8, 70, 100)),
    field!(Tabs, 9, 3, tab_rows, 0, Num(4, 0, 10)),
    field!(Tabs, 9, 4, tab_icons, 0, Num(2, 0, 2)),
    field!(Tabs, 12, 2, tab_insert, 0, Num(3, 0, 3)),
    field!(Tabs, 12, 3, tab_after, 0, Num(3, 0, 4)),
    field!(Tabs, 12, 4, tab_close_delay, 600, Num(16, 0, 10000)),
    field!(Tabs, 12, 5, tab_undo, 50, Num(9, 1, 200)),
    field!(Tabs, 13, 5, new_tab, "go_to_folder", Names(&["go_to_folder", "home", "current_folder", "folder"])),
    field!(Tabs, 13, 6, last_tab, "close_window", Names(&["close_window", "home"])),
    field!(Tabs, 13, 7, nav_scope, "across_tabs", Names(&["across_tabs", "within_tab", "current_tab"])),
    field!(Tabs, 12, 7, double_click_closes_tab, false, DoubleClick),
    field!(Preview, 14, 0, hover_enabled, true, Bool),
    field!(Preview, 14, 1, hover_name_only, true, Bool),
    field!(Preview, 15, 3, archive_rtl, true, Bool),
    field!(Preview, 15, 0, hover_pin_button, true, Bool),
    field!(Preview, 15, 1, hover_archive_pair, true, Bool),
    field!(Preview, 16, 0, hover_folders, true, Bool),
    field!(Preview, 16, 1, hover_tabs, true, Bool),
    field!(Preview, 14, 7, hover_inactive, true, Bool),
    field!(Preview, 16, 2, hover_sidebar, true, Bool),
    field!(Preview, 16, 6, folder_menu_fit, true, Bool),
    field!(Preview, 15, 2, image_rtl, false, Bool),
    field!(Preview, 18, 3, pane_reverse, false, Bool),
    field!(Preview, 17, 2, hover_reverse, false, Bool),
    field!(Preview, 18, 0, preview_pane, false, Bool),
    field!(Preview, 18, 5, preview_info_hidden, false, Bool),
    field!(Preview, 14, 5, hover_disabled_types, 0, Num(16, 0, 255)),
    field!(Preview, 14, 2, hover_list, 0, Num(2, 0, 1)),
    field!(Preview, 14, 3, hover_icons, 1, Num(2, 0, 2)),
    field!(Preview, 14, 4, hover_photos, 0, Num(2, 0, 1)),
    field!(Preview, 16, 3, tab_hover_delay_ms, 750, Num(16, 0, 10000)),
    field!(Preview, 14, 6, hover_delay_ms, 500, Num(16, 0, 10000)),
    field!(Preview, 16, 4, folder_close_delay_ms, 0, Num(16, 0, 10000)),
    field!(Preview, 17, 0, hover_grid, 0, Num(2, 0, 3)),
    field!(Preview, 17, 1, hover_order, 0, Num(4, 0, 4)),
    field!(Preview, 18, 1, pane_grid, 0, Num(2, 0, 3)),
    field!(Preview, 18, 2, pane_order, 0, Num(4, 0, 5)),
    field!(Preview, 18, 4, pane_placement, 0, Num(2, 0, 3)),
    field!(Preview, 17, 3, hover_placement, 0, Num(2, 0, 3)),
    field!(Preview, 16, 5, folder_menu_width, 272, Num(10, 160, 600)),
    field!(Preview, 16, 7, folder_menu_max_width, 480, Num(11, 300, 1200)),
    field!(Preview, 15, 4, hover_media_width, 480, Num(11, 300, 1200)),
    field!(Operations, 19, 0, drag_choices, true, Bool),
    field!(Operations, 19, 3, point_to_select, true, Bool),
    field!(Operations, 19, 1, transfer_toast, false, Bool),
    field!(Operations, 19, 4, double_click_up, false, Bool),
    field!(Operations, 19, 5, single_click, false, Bool),
    field!(Operations, 19, 6, archives_as_folders, false, Bool),
    field!(Operations, 19, 7, expand_more_options, false, Bool),
    field!(Operations, 19, 2, copy_path_style, "quoted", Names(&["quoted", "plain", "slash"])),
    field!(Operations, 19, 8, rating_plugin, null, Rating),
]
extensions [
    // Append new IDs only.
    // Freeze its default, domain and category in the schema compatibility test.
    (1, Tabs, active_tab_strength, 75, Num(7, 0, 100)),
]
local_only [
    version, pinned, favorite_groups, favorite_files, favorites, quick_access_seen,
    recycle_pinned, history_files, history_file_times, history_tabs, history_policy, masking,
    history_limit, picker_places, picker_exclude, disabled_plugins, confirm_organize,
    jump_explorer, top_ui, new_tab_folder, external_preview, external_preview_switch,
    search_default, search_filters, global_search, search_skip_build_dirs, search_history, remember_folders,
    remember_commands, home_recent_files, home_hidden, home_folded, search_network,
    search_network_auto, search_network_excluded, search_skipped_drives, search_excluded,
    search_defaults_added_back, net_places_removed, remote_places, insecure_http, dav_redirects,
    place_names, favorite_names, favorite_icons, sidebar_collapsed, collapsed_sections,
    hidden_sections, hidden_places, place_order, sidebar_order, sidebar_foot, pane_bar_order,
    pane_bar_hidden, nav_hidden, nav_sidebar_top, nav_pane_bar, layout_tip_seen, font,
    font_fallback, font_weight, text_size, background_image, background_opacity,
    background_transparent, background_tolerance, background_edges,
    background_anchor, background_scale, ui_scale, sidebar_width, sidebar_split, show_hidden,
    marker_modes, folder_hidden, child_sorts, start_location, start_folder, start_workspace,
    show_extensions, network_thumbnails, tags, remember_folder_views, keep_running,
    open_folders_in_arke, win_e_opens_arke, autoplay_drives, autoplay_phones, autoplay_tabs,
    fast_recycle, fast_copy, language, drag_default, confirm_recycle, warn_extension_change,
    queue_same_drive, verify_copies, external_copy, image_editor, video_editor, folder_sizes,
    hide_dotfiles, show_protected, group_by, column_widths, preview_width, preview_room,
    preview_split, look_width, look_height, video_volume, video_muted, column_view_widths,
    rating_auto, column_order, tray_icon, menu_hidden, menu_letters, menu_order, menu_layout,
    menu_pinned, commands, menu_pin_owners, menu_pin_verbs, menu_pin_types, menu_pin_seen,
    pin_hint_seen, more_options_rows, mft_list, shortcuts, recent_commands,
    update_channel_choice, update_auto, update_checked, update_dismissed, update_route,
    redirection_guard_by_policy, taskbar_pins_id, whats_new_auto, whats_new_unread_from,
    whats_new_seen, whats_new_previewed, open_with_extra, autostart, start_menu,
    start_menu_offered, onboarding_done, onboarding_offered, desktop_sessions, other, kept,
]
}

// Simulate multiple releases without promoting any local setting in the app.
#[cfg(test)]
pub(super) static EXAMPLE: &[Field] = &[
    field!(Display, 0, 1, show_extensions, true, Bool),
    field!(Preview, 0, 2, video_volume, 75, Num(7, 0, 100)),
    field!(Preview, 0, 3, video_muted, false, Bool),
];

#[test]
fn profile_fields_cover_shared_options() {
    // These behavior switches have no corresponding profile backup section.
    // Adding a shared setting requires a choice here or in the archive helper.
    let behavior = [
        "one_tab_per_folder",
        "single_window",
        "swipe_nav",
        "new_tab",
        "last_tab",
        "nav_scope",
        "double_click_closes_tab",
        "point_to_select",
        "double_click_up",
        "single_click",
        "archives_as_folders",
        "expand_more_options",
        "copy_path_style",
    ];
    let fields = include_str!("../../plugins/profiles/Archive.cs")
        .split_once("static string[] fields =")
        .unwrap()
        .1
        .split_once("};")
        .unwrap()
        .0
        .split('"')
        .skip(1)
        .step_by(2)
        .flat_map(str::split_whitespace)
        .collect::<std::collections::HashSet<_>>();
    for field in FIELDS.iter().chain(EXTENSIONS) {
        let key = field.name.split('.').next().unwrap();
        assert!(
            fields.contains(key) || behavior.contains(&key),
            "classify {key} for profile backups"
        );
    }
    assert!(fields.contains("picker_places"));
}
