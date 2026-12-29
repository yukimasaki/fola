// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::registry::PageId;
use PageId::*;
pub(super) fn tabs(page: PageId) -> &'static [&'static str] {
    match page {
        Appearance => &[
            "pref5.materials",
            "settings.background",
            "view.icons",
            "pref5.type",
            "settings.layout",
        ],
        Browsing => &["pref5.list", "pref5.thumbs", "plugins.ratings"],
        TabsWindows => &[
            "pref5.appearance",
            "pref5.actions",
            "settings.group_windows",
        ],
        Preview => &[
            "profile.basic",
            "pref5.hover",
            "pref5.folders",
            "preview.by_type",
            "settings.filter_images",
        ],
        FileOps => &[
            "pref5.navigation",
            "pref5.copy",
            "pref5.organize",
            "settings.group_delete",
        ],
        Search => &["pref5.range", "settings.search_index", "sidebar.network"],
        History => &["pref5.record", "pref5.autosave", "pref5.include"],
        Profiles => &[
            "profile.manage",
            "profile.basic",
            "profile.security",
            "profile.masking",
            "profile.backup",
        ],
        About => &["settings.about", "pref5.help"],
        _ => &[],
    }
}

/// Presentation is independent of serialization and of the source registry order.
pub(super) fn destination(key: &str) -> Option<(PageId, usize, bool)> {
    Some(match key {
        "portable-general" | "language" | "autostart" | "tray-icon" | "keep-running" | "backup"
        | "share-code" | "reset-all" => (General, 0, false),
        "appearance-preset" | "theme" | "dark-style" | "accent" | "material" | "glass-style"
        | "glass-theme" | "glass-strength" | "glass-opacity" | "tint" => (Appearance, 0, false),
        "show-top-pin" | "remember-top" | "title-highlight" | "start" | "start-folder"
        | "single-window" => (TabsWindows, 2, false),
        "glass-angle" | "scrollbar-opacity" => (Appearance, 0, true),
        "background" => (Appearance, 1, false),
        "file-icons" | "tile-art" | "tool-art" | "file-style" => (Appearance, 2, false),
        "font" | "font-weight" | "text-size" | "ui-scale" | "font-fallback" => {
            (Appearance, 3, false)
        }
        "density" | "show-hidden" | "hide-dotfiles" | "show-protected" | "show-extensions"
        | "status-marks" | "tags" | "folder-sizes" | "show-checkboxes" | "status-chip"
        | "default-view" | "scroll-markers" | "scroll-ends" | "sort-by" | "sort-direction"
        | "folders" | "folder-views" | "columns" | "dates" | "size-units" | "group-rows"
        | "details-tree" => (Browsing, 0, false),
        "layout" => (Appearance, 4, false),
        "thumb-start" | "thumb-images" | "thumb-video" | "thumb-zip" | "thumb-pdf"
        | "thumb-folders" | "show-thumbnails" | "network-thumbnails" | "zip-cover" => {
            (Browsing, 1, false)
        }
        "single-click"
        | "point-to-select"
        | "archives-as-folders"
        | "double-click-up"
        | "swipe-nav" => (FileOps, 0, false),
        "nav-scope"
        | "double-click-closes-tab"
        | "middle-click-foreground"
        | "tab-middle-click"
        | "one-tab-per-folder"
        | "group-duplicates"
        | "group-children"
        | "new-tab"
        | "new-tab-folder"
        | "last-tab"
        | "tab-progress"
        | "tab-flow"
        | "tab-mru"
        | "tab-insert"
        | "tab-after"
        | "tab-undo" => (TabsWindows, 1, false),
        "preview" | "external-preview" => (Preview, 0, false),
        "hover-enabled" | "hover-name-only" | "hover-list" | "hover-icons" | "hover-photos"
        | "hover-pin-button" | "hover-inactive" => (Preview, 1, false),
        "image-rtl" | "archive-rtl" => (Preview, 4, false),
        "hover-delay" => (Preview, 1, true),
        "hover-tabs"
        | "hover-folders"
        | "folder-menu-width"
        | "folder-menu-fit"
        | "folder-menu-max-width"
        | "hover-order"
        | "hover-reverse"
        | "hover-placement"
        | "hover-sidebar"
        | "hover-grid" => (Preview, 2, false),
        "tab-hover-delay" | "folder-close-delay" => (Preview, 2, true),
        "hover-media-width" | "hover-archive-pair" | "image-editor" | "video-editor" => {
            (Preview, 3, false)
        }
        "tabs" | "tab-design" | "multi-row-tabs" | "tab-minimum" | "top-tab-width"
        | "fit-tab-titles" | "tab-parents" | "tab-parent-width" | "tab-rows" | "tab-icons" => {
            (TabsWindows, 0, false)
        }
        "tab-force" | "shortcuts" => (Shortcuts, 0, false),
        "tab-close-delay" => (TabsWindows, 1, true),
        "sidebar-peek" | "sidebar-follow" | "tile-frame" | "tile-size-px" | "tile-names"
        | "tile-images" | "tile-fixed" | "recycle-pinned" | "home-shown" | "home-favorites"
        | "home-drives" | "home-network" | "home-recent-files" => (SidebarHome, 0, false),
        "drag-default" | "drag-choices" | "fast-copy" | "transfer-toast" | "external-copy" => (FileOps, 1, false),
        "queue-same-drive" | "verify-copies" => (FileOps, 1, true),
        "organizer-confirm" => (FileOps, 2, false),
        "fast-recycle" | "confirm-recycle" | "warn-extension" => (FileOps, 3, false),
        "global-search" | "search-default" | "search-history" => (Search, 0, false),
        "index-status" | "search-skip-build" | "search-drives" => (Search, 1, false),
        "search-service" => (Search, 1, true),
        "search-net-auto" | "search-net-places" => (Search, 2, false),
        "remember-commands" => (History, 0, false),
        "expand-more-options"
        | "copy-path-style"
        | "menu-order"
        | "own-commands"
        | "context-menu" => (ContextMenu, 0, false),
        "portable-integration"
        | "takeover"
        | "win-e"
        | "autoplay-drives"
        | "autoplay-phones"
        | "autoplay-tabs"
        | "picker-exclude"
        | "jump-explorer"
        | "start-menu"
        | "plugin-PICKER" => (Integration, 0, false),
        "external-preview-switch" => (Preview, 0, true),
        "about-header" | "update" | "whats-new" | "uninstall" => (About, 0, false),
        "setup-guide" | "report" | "settings-file" | "log-location" | "diagnostics" => {
            (About, 1, false)
        }
        "update-route" => (About, 0, true),
        _ => return None,
    })
}
