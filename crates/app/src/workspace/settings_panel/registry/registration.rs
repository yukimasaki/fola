// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Register extension controls at stable positions in the host settings groups.
use super::super::plugins::folder_width::{Width, control as width_control};
use super::super::plugins::{scrollbar_style, tab_actions, tab_layout, tab_style, title_highlight};
use super::*;
/// Built-in switches use the same search, reset and keyboard navigation as native settings.
macro_rules! plugin {
    ($order:literal, $name:ident, $icon:ident, $target:ident) => {
        Row::new(
            (P::Plugins, G::Plugins, $order),
            concat!("plugin-", stringify!($name)),
            crate::plugins::$name.title,
            |p, _cx| {
                let plugin = crate::plugins::$name;
                let available = plugin.available_here();
                let controls = super::super::rows::guarded_switch(
                    available,
                    concat!("plugin-", stringify!($name)),
                    plugin.enabled(p.s),
                    move |s| plugin.set(s, !plugin.enabled(s)),
                );
                let card = super::super::rows::card(
                    Icon::$icon,
                    t!(plugin.title),
                    Some(if available { t!(plugin.description) } else { t!("settings.portable") }),
                    controls,
                );
                super::super::rows::needs(available, card)
            },
        )
        .holds(Holds::Value(Value {
            differs: |s, d| crate::plugins::$name.enabled(s) != crate::plugins::$name.enabled(d),
            copy: |to, from| crate::plugins::$name.set(to, crate::plugins::$name.enabled(from)),
            words: |s| on_off(crate::plugins::$name.enabled(s)),
        }))
    };
}

pub(super) const RATINGS_SWITCH: Row = plugin!(170, RATINGS, Settings, Browsing);
pub(super) const PROFILES_SWITCH: Row = plugin!(160, PROFILES, Folder, Profiles).windows();
pub(super) const PICKER_SWITCH: Row = plugin!(150, PICKER, Folder, Integration).windows();
pub(super) const TITLE: Row = Row::new(
    (P::Appearance, G::Colors, 35),
    "title-highlight",
    "settings.title_highlight",
    title_highlight::card,
)
.words(&[
    "active",
    "title bar",
    "accent",
    "line",
    "settings.title_style",
    "settings.title_highlight",
    "settings.title_line",
    "settings.title_fill",
    "settings.title_color",
])
.holds(plain!(title_highlight, |s| label_of(
    &title_highlight::modes(),
    &s.title_highlight.style
)));

pub(super) const SCROLLBAR: Row = Row::new(
    (P::Appearance, G::Type, 25),
    "scrollbar-opacity",
    "settings.scrollbar_opacity",
    scrollbar_style::scrollbar_opacity,
)
.sub()
.holds(plain!(scrollbar_opacity, |s| Cow::Owned(format!(
    "{}%",
    s.scrollbar_opacity
))));

pub(super) const STYLE: Row = Row::new(
    (P::TabsWindows, G::Tabs, 12),
    "tab-design",
    "settings.tab_design",
    tab_style::tab_design,
)
.words(&[
    "border",
    "outline",
    "card",
    "settings.plugin_style_keywords",
    "settings.tab_outline",
    "settings.tab_design",
    "settings.tab_card",
    "settings.tab_classic",
])
.holds(plain!(tab_design, |s| label_of(
    &tab_style::tab_design_options(),
    &s.tab_design
)));

pub(super) const WRAP: Row = Row::new(
    (P::TabsWindows, G::Tabs, 15),
    "multi-row-tabs",
    "settings.multi_row_tabs",
    tab_layout::multi_row_tabs,
)
.words(&["wrap", "multi-row", "settings.multi_row_tabs"])
.holds(on_off!(multi_row_tabs));

pub(super) const WIDTH: Row = Row::new(
    (P::TabsWindows, G::Tabs, 17),
    "top-tab-width",
    "settings.top_tab_width",
    tab_layout::top_tab_width,
)
.words(&["width", "size", "settings.top_tab_width"])
.holds(plain!(top_tab_width, |s| Cow::Owned(format!(
    "{} px",
    tab_layout::width_value(s)
))));

pub(super) const FIT: Row = Row::new(
    (P::TabsWindows, G::Tabs, 18),
    "fit-tab-titles",
    "settings.fit_tab_titles",
    tab_layout::fit_tab_titles,
)
.words(&[
    "width",
    "auto",
    "fit",
    "settings.top_tab_width",
    "settings.plugin_fit_keywords",
    "settings.fit_tab_titles",
])
.holds(on_off!(fit_tab_titles));

pub(super) const TAB_PARENTS: Row = Row::new(
    (P::TabsWindows, G::Tabs, 19),
    "tab-parents",
    "settings.tab_parents",
    tab_layout::tab_parents,
)
.words(&["parent", "duplicate", "settings.tab_parents"])
.holds(on_off!(tab_parents));

pub(super) const TAB_PARENT_WIDTH: Row = Row::new(
    (P::TabsWindows, G::Tabs, 20),
    "tab-parent-width",
    "settings.tab_parent_width",
    tab_layout::tab_parent_width,
)
.words(&["parent", "duplicate", "settings.tab_parents"])
.holds(plain!(tab_parent_width, |s| Cow::Owned(format!(
    "{} px",
    s.tab_parent_width
))));

pub(super) const TAB_PARENT_SCALE: Row = Row::new(
    (P::TabsWindows, G::Tabs, 21),
    "tab-parent-scale",
    "settings.tab_parent_scale",
    tab_layout::tab_parent_scale,
)
.words(&["parent", "duplicate", "settings.tab_parents"])
.holds(plain!(tab_parent_scale, |s| Cow::Owned(format!(
    "{}%",
    s.tab_parent_scale
))));

pub(super) const TAB_PARENT_SMART: Row = Row::new(
    (P::TabsWindows, G::Tabs, 22),
    "tab-parent-smart",
    "settings.tab_parent_smart",
    tab_layout::tab_parent_smart,
)
.words(&["parent", "duplicate", "settings.tab_parents"])
.holds(on_off!(tab_parent_smart));

pub(super) const TAB_PARENT_GROW: Row = Row::new(
    (P::TabsWindows, G::Tabs, 23),
    "tab-parent-grow",
    "settings.tab_parent_grow",
    tab_layout::tab_parent_grow,
)
.words(&["parent", "duplicate", "settings.tab_parents"])
.holds(on_off!(tab_parent_grow));

pub(super) const MIDDLE: Row = Row::new(
    (P::TabsWindows, G::Tabs, 24),
    "middle-click-foreground",
    "settings.middle_click_foreground",
    tab_actions::middle_click_foreground,
)
.words(&[
    "middle",
    "ctrl",
    "wheel",
    "settings.middle_click_foreground",
    "settings.middle_click_ctrl",
    "settings.plugin_actions_keywords",
])
.holds(on_off!(middle_click_foreground));

pub(super) const LAYOUT_SWITCH: Row = plugin!(10, TAB_LAYOUT, TabsTop, TabsWindows);

pub(super) const STYLE_SWITCH: Row = plugin!(20, TAB_STYLE, TabsSide, TabsWindows);

pub(super) const ACTIONS_SWITCH: Row = plugin!(30, TAB_ACTIONS, TabOpen, TabsWindows);

pub(super) const BACKGROUND_SWITCH: Row = plugin!(40, BACKGROUND, Theme, Appearance);

pub(super) const TITLE_SWITCH: Row = plugin!(50, TITLE, WindowStart, Appearance);

pub(super) const SCROLLBAR_SWITCH: Row = plugin!(60, SCROLLBAR, Density, Appearance);

pub(super) const ORGANIZER_SWITCH: Row = plugin!(70, ORGANIZER, Folder, FileOps);
pub(super) const ORGANIZER_CONFIRM: Row = Row::new(
    (P::FileOps, G::Copy, 50),
    "organizer-confirm",
    "organizer.ask",
    |p, _| {
        super::super::rows::card(
            Icon::Folder,
            t!("organizer.ask"),
            Some(t!("organizer.ask_desc")),
            super::super::rows::switch("organizer-confirm", p.s.confirm_organize, |s| {
                s.confirm_organize = !s.confirm_organize
            }),
        )
    },
)
.holds(on_off!(confirm_organize));

pub(super) const HOVER_SWITCH: Row = plugin!(80, HOVER, Preview, Browsing);
pub(super) const HOVER_ENABLED: Row = Row::new(
    (P::Browsing, G::HoverPreview, 81),
    "hover-enabled",
    "hover.enabled",
    |p, _| {
        super::super::rows::card(
            Icon::Preview,
            t!("hover.enabled"),
            Some(t!("hover.desc")),
            super::super::rows::switch("hover-enabled", p.s.hover_enabled, |s| {
                s.hover_enabled = !s.hover_enabled
            }),
        )
    },
)
.holds(on_off!(hover_enabled));
pub(super) const HOVER_NAME_ONLY: Row = Row::new(
    (P::Browsing, G::HoverPreview, 82),
    "hover-name-only",
    "hover.name_only",
    |p, _| {
        super::super::rows::card(
            Icon::Folder,
            t!("hover.name_only"),
            Some(t!("hover.name_only_desc")),
            super::super::rows::switch("hover-name-only", p.s.hover_name_only, |s| {
                s.hover_name_only = !s.hover_name_only
            }),
        )
    },
)
.holds(on_off!(hover_name_only));
pub(super) const HOVER_LIST: Row = Row::new(
    (P::Browsing, G::HoverPreview, 83),
    "hover-list",
    "hover.zone_list",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Preview,
            t!("hover.zone_list"),
            None,
            choice(
                "hover-list",
                &[(0, t!("hover.whole")), (1, t!("hover.label"))],
                p.s.hover_list,
                |s, v| s.hover_list = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(hover_list, |s| label_of(
    &[(0, t!("hover.whole")), (1, t!("hover.label"))],
    &s.hover_list
)));
pub(super) const HOVER_ICONS: Row = Row::new(
    (P::Browsing, G::HoverPreview, 84),
    "hover-icons",
    "hover.zone_icons",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Preview,
            t!("hover.zone_icons"),
            None,
            choice(
                "hover-icons",
                &[(0, t!("hover.whole")), (1, t!("hover.label")), (2, t!("hover.visual"))],
                p.s.hover_icons,
                |s, v| s.hover_icons = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(hover_icons, |s| label_of(
    &[(0, t!("hover.whole")), (1, t!("hover.label")), (2, t!("hover.visual"))],
    &s.hover_icons
)));
pub(super) const HOVER_PHOTOS: Row = Row::new(
    (P::Browsing, G::HoverPreview, 85),
    "hover-photos",
    "hover.zone_photos",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Preview,
            t!("hover.zone_photos"),
            None,
            choice(
                "hover-photos",
                &[(0, t!("hover.visual")), (1, t!("onboarding.off"))],
                p.s.hover_photos,
                |s, v| s.hover_photos = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(hover_photos, |s| label_of(
    &[(0, t!("hover.visual")), (1, t!("onboarding.off"))],
    &s.hover_photos
)));
pub(super) const IMAGE_RTL: Row = Row::new(
    (P::Browsing, G::HoverPreview, 97),
    "image-rtl",
    "hover.image_rtl",
    |p, _| {
        use super::super::rows::{card, choice};
        card(Icon::Preview, t!("hover.image_rtl"), None, choice(
            "image-rtl",
            &[(false, t!("hover.ltr")), (true, t!("hover.rtl"))],
            p.s.image_rtl, |s, v| s.image_rtl = v, p.ui,
        ))
    },
)
.holds(plain!(image_rtl, |s| label_of(
    &[(false, t!("hover.ltr")), (true, t!("hover.rtl"))],
    &s.image_rtl
)));
pub(super) const ARCHIVE_RTL: Row = Row::new(
    (P::Browsing, G::HoverPreview, 98),
    "archive-rtl",
    "hover.archive_rtl",
    |p, _| {
        use super::super::rows::{card, choice};
        card(Icon::Preview, t!("hover.archive_rtl"), None, choice(
            "archive-rtl",
            &[(false, t!("hover.ltr")), (true, t!("hover.rtl"))],
            p.s.archive_rtl, |s, v| s.archive_rtl = v, p.ui,
        ))
    },
)
.holds(plain!(archive_rtl, |s| label_of(
    &[(false, t!("hover.ltr")), (true, t!("hover.rtl"))],
    &s.archive_rtl
)));
pub(super) const HOVER_PIN_BUTTON: Row = Row::new(
    (P::Browsing, G::HoverPreview, 86),
    "hover-pin-button",
    "hover.pin_button",
    |p, _| {
        use super::super::rows::{card, switch};
        card(
            Icon::Pin,
            t!("hover.pin_button"),
            None,
            switch("hover-pin-button", p.s.hover_pin_button, |s| s.hover_pin_button = !s.hover_pin_button),
        )
    },
)
.holds(on_off!(hover_pin_button));
pub(super) const HOVER_FOLDERS: Row = Row::new(
    (P::Browsing, G::HoverFolders, 87),
    "hover-folders",
    "hover.folders",
    |p, _| {
        super::super::rows::card(
            Icon::Folder,
            t!("hover.folders"),
            Some(t!("hover.folders_desc")),
            super::super::rows::switch("hover-folders", p.s.hover_folders, |s| {
                s.hover_folders = !s.hover_folders
            }),
        )
    },
)
.holds(on_off!(hover_folders));
pub(super) const HOVER_ARCHIVE_PAIR: Row = Row::new(
    (P::Browsing, G::HoverFolders, 88),
    "hover-archive-pair",
    "hover.archive_pair",
    |p, _| super::super::rows::card(
        Icon::Folder,
        t!("hover.archive_pair"),
        None,
        super::super::rows::switch("hover-archive-pair", p.s.hover_archive_pair, |s| {
            s.hover_archive_pair = !s.hover_archive_pair
        }),
    ),
)
.holds(on_off!(hover_archive_pair));
pub(super) const HOVER_DELAY: Row = Row::new(
    (P::Browsing, G::HoverPreview, 88),
    "hover-delay",
    "hover.delay",
    |p, _| {
        use super::super::rows::{choice, sub_row};
        sub_row(
            t!("hover.delay"),
            choice(
                "hover-delay",
                &[0, 100, 200, 300, 400, 500, 600, 750, 1000, 1500, 2000, 3000]
                    .map(|ms| (ms, Cow::Owned(format!("{ms} ms")))),
                p.s.hover_delay_ms,
                |s, v| s.hover_delay_ms = v,
                p.ui,
            ),
        )
    },
)
.sub()
.holds(plain!(hover_delay_ms, |s| Cow::Owned(format!(
    "{} ms",
    s.hover_delay_ms
))));

pub(super) const HOVER_TABS: Row = Row::new(
    (P::Browsing, G::HoverPreview, 89),
    "hover-tabs",
    "hover.tabs",
    |p, _| {
        super::super::rows::card(
            Icon::Folder,
            t!("hover.tabs"),
            Some(t!("hover.tabs_desc")),
            super::super::rows::switch("hover-tabs", p.s.hover_tabs, |s| {
                s.hover_tabs = !s.hover_tabs
            }),
        )
    },
)
.holds(on_off!(hover_tabs));
pub(super) const TAB_HOVER_DELAY: Row = Row::new(
    (P::Browsing, G::HoverPreview, 90),
    "tab-hover-delay",
    "hover.tab_delay",
    |p, _| {
        use super::super::rows::{choice, sub_row};
        sub_row(
            t!("hover.tab_delay"),
            choice(
                "tab-hover-delay",
                &[0, 100, 200, 300, 400, 500, 600, 750, 1000, 1500, 2000, 3000]
                    .map(|ms| (ms, Cow::Owned(format!("{ms} ms")))),
                p.s.tab_hover_delay_ms,
                |s, v| s.tab_hover_delay_ms = v,
                p.ui,
            ),
        )
    },
)
.sub()
.holds(plain!(tab_hover_delay_ms, |s| Cow::Owned(format!(
    "{} ms",
    s.tab_hover_delay_ms
))));

pub(super) const FOLDER_CLOSE_DELAY: Row = Row::new(
    (P::Browsing, G::HoverFolders, 91),
    "folder-close-delay",
    "hover.folder_close_delay",
    |p, _| {
        use super::super::rows::{choice, sub_row};
        sub_row(
            t!("hover.folder_close_delay"),
            choice(
                "folder-close-delay",
                &[
                    0, 50, 100, 150, 200, 250, 300, 360, 400, 500, 750, 1000, 1500, 2000, 3000,
                ]
                .map(|ms| (ms, Cow::Owned(format!("{ms} ms")))),
                p.s.folder_close_delay_ms,
                |s, v| s.folder_close_delay_ms = v,
                p.ui,
            ),
        )
    },
)
.sub()
.holds(plain!(folder_close_delay_ms, |s| Cow::Owned(format!(
    "{} ms",
    s.folder_close_delay_ms
))));

pub(super) const FOLDER_MENU_WIDTH: Row = Row::new(
    (P::Browsing, G::HoverFolders, 92),
    "folder-menu-width",
    "hover.menu_width",
    |p, _| width_control(p, Width::Base),
)
.sub()
.holds(plain!(folder_menu_width, |s| Cow::Owned(format!(
    "{} px",
    s.folder_menu_width
))));
pub(super) const FOLDER_MENU_FIT: Row = Row::new(
    (P::Browsing, G::HoverFolders, 93),
    "folder-menu-fit",
    "hover.menu_fit",
    |p, _| {
        super::super::rows::sub_row(
            t!("hover.menu_fit"),
            super::super::rows::switch("folder-menu-fit", p.s.folder_menu_fit, |s| {
                s.folder_menu_fit = !s.folder_menu_fit
            }),
        )
    },
)
.sub()
.holds(on_off!(folder_menu_fit));
pub(super) const FOLDER_MENU_MAX_WIDTH: Row = Row::new(
    (P::Browsing, G::HoverFolders, 94),
    "folder-menu-max-width",
    "hover.menu_max_width",
    |p, _| width_control(p, Width::Maximum),
)
.sub()
.holds(plain!(folder_menu_max_width, |s| Cow::Owned(format!(
    "{} px",
    s.folder_menu_max_width
))));

pub(super) const HOVER_MEDIA_WIDTH: Row = Row::new(
    (P::Browsing, G::HoverPreview, 95),
    "hover-media-width",
    "hover.media_width",
    |p, _| width_control(p, Width::Media),
)
.sub()
.holds(plain!(hover_media_width, |s| Cow::Owned(format!(
    "{} px",
    s.hover_media_width
))));

pub(super) const CHILD_SORT_SWITCH: Row = plugin!(110, CHILD_SORT, Folder, Browsing);
pub(super) const HIDDEN_SCOPE_SWITCH: Row = plugin!(100, HIDDEN_SCOPE, Folder, Browsing);
pub(super) const HISTORY_SWITCH: Row = plugin!(90, HISTORY, History, Browsing);
pub(super) const HISTORY_LIMIT: Row = Row::new(
    (P::Browsing, G::Clicking, 102),
    "history-limit",
    "hist.limit",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::History,
            t!("hist.limit"),
            Some(t!("hist.limit_desc")),
            choice(
                "history-limit",
                &[10, 20, 30, 50].map(|n| (n, Cow::Owned(n.to_string()))),
                p.s.history_limit,
                |s, v| s.history_limit = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(history_limit, |s| Cow::Owned(
    s.history_limit.to_string()
)));

pub(super) const TAB_ROWS: Row = Row::new(
    (P::TabsWindows, G::Tabs, 60),
    "tab-rows",
    "xt.tab_rows",
    tab_actions::tab_rows,
)
.holds(plain!(tab_rows, |s| label_of(
    &tab_actions::tab_rows_options(),
    &s.tab_rows
)));

pub(super) const TAB_ICONS: Row = Row::new(
    (P::TabsWindows, G::Tabs, 61),
    "tab-icons",
    "xt.tab_icons",
    tab_actions::tab_icons,
)
.holds(plain!(tab_icons, |s| label_of(
    &tab_actions::tab_icons_options(),
    &s.tab_icons
)));

pub(super) const TAB_PROGRESS: Row = Row::new(
    (P::TabsWindows, G::Tabs, 62),
    "tab-progress",
    "xt.tab_progress",
    tab_actions::tab_progress,
)
.holds(on_off!(tab_progress));
pub(super) const TAB_FLOW: Row = Row::new(
    (P::TabsWindows, G::Tabs, 63),
    "tab-flow",
    "xt.tab_flow",
    tab_actions::tab_flow,
)
.holds(on_off!(tab_flow));
pub(super) const TAB_MRU: Row = Row::new(
    (P::TabsWindows, G::Tabs, 64),
    "tab-mru",
    "xt.tab_mru",
    tab_actions::tab_mru,
)
.holds(on_off!(tab_mru));

pub(super) const TAB_INSERT: Row = Row::new(
    (P::TabsWindows, G::Tabs, 65),
    "tab-insert",
    "xt.tab_insert",
    tab_actions::tab_insert,
)
.holds(plain!(tab_insert, |s| label_of(
    &tab_actions::tab_insert_options(),
    &s.tab_insert
)));

pub(super) const TAB_AFTER: Row = Row::new(
    (P::TabsWindows, G::Tabs, 66),
    "tab-after",
    "xt.tab_after",
    tab_actions::tab_after,
)
.holds(plain!(tab_after, |s| label_of(
    &tab_actions::tab_after_options(),
    &s.tab_after
)));

pub(super) const TAB_FORCE: Row = Row::new(
    (P::TabsWindows, G::Tabs, 67),
    "tab-force",
    "xt.tab_force",
    tab_actions::tab_force,
)
.holds(on_off!(tab_force));

pub(super) const TAB_CLOSE_DELAY: Row = Row::new(
    (P::TabsWindows, G::Tabs, 68),
    "tab-close-delay",
    "xt.tab_close_delay",
    tab_actions::tab_close_delay,
)
.holds(plain!(tab_close_delay, |s| label_of(
    &tab_actions::tab_close_delay_options(),
    &s.tab_close_delay
)));

pub(super) const TAB_UNDO: Row = Row::new(
    (P::TabsWindows, G::Tabs, 69),
    "tab-undo",
    "xt.tab_undo",
    tab_actions::tab_undo,
)
.holds(plain!(tab_undo, |s| label_of(
    &tab_actions::tab_undo_options(),
    &s.tab_undo
)));

pub(super) const SHOW_TOP_PIN: Row = Row::new(
    (P::Appearance, G::Colors, 32),
    "show-top-pin",
    "xt.show_top_pin",
    tab_actions::show_top_pin,
)
.holds(on_off!(show_top_pin));

pub(super) const REMEMBER_TOP: Row = Row::new(
    (P::Appearance, G::Colors, 33),
    "remember-top",
    "xt.remember_top",
    tab_actions::remember_top,
)
.holds(on_off!(remember_top));

pub(super) const FILE_STYLE: Row = Row::new(
    (P::Appearance, G::Type, 50),
    "file-style",
    "settings.file_style",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::FileExt,
            t!("settings.file_style"),
            None,
            choice(
                "file-style",
                &[
                    (0, t!("density.standard")),
                    (1, t!("settings.win_icons")),
                    (2, t!("settings.app_icons")),
                ],
                p.s.file_style,
                |s, v| s.file_style = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(file_style, |s| label_of(
    &[
        (0, t!("density.standard")),
        (1, t!("settings.win_icons")),
        (2, t!("settings.app_icons"))
    ],
    &s.file_style
)));

pub(super) const THUMB_START: Row = Row::new(
    (P::Appearance, G::Type, 51),
    "thumb-start",
    "settings.thumb_start",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Image,
            t!("settings.thumb_start"),
            None,
            choice(
                "thumb-start",
                &[
                    (0, t!("settings.view_details")),
                    (1, t!("ctx.view_list")),
                    (2, t!("ctx.view_icons_small")),
                    (3, t!("ctx.view_icons_medium")),
                    (4, t!("ctx.view_icons")),
                    (5, t!("ctx.view_icons_xl")),
                    (6, t!("onboarding.off")),
                ],
                p.s.thumb_start,
                |s, v| s.thumb_start = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(thumb_start, |s| label_of(
    &[
        (0, t!("settings.view_details")),
        (1, t!("ctx.view_list")),
        (2, t!("ctx.view_icons_small")),
        (3, t!("ctx.view_icons_medium")),
        (4, t!("ctx.view_icons")),
        (5, t!("ctx.view_icons_xl")),
        (6, t!("onboarding.off"))
    ],
    &s.thumb_start
)));

pub(super) const THUMB_IMAGES: Row = Row::new(
    (P::Appearance, G::Type, 52),
    "thumb-images",
    "place.pictures",
    |p, _| {
        use super::super::rows::{sub_row, switch};
        sub_row(
            t!("place.pictures"),
            switch("thumb-images", p.s.thumb_images, |s| {
                s.thumb_images = !s.thumb_images
            }),
        )
    },
)
.sub()
.holds(on_off!(thumb_images));

pub(super) const THUMB_VIDEO: Row = Row::new(
    (P::Appearance, G::Type, 53),
    "thumb-video",
    "place.videos",
    |p, _| {
        use super::super::rows::{sub_row, switch};
        sub_row(
            t!("place.videos"),
            switch("thumb-video", p.s.thumb_video, |s| {
                s.thumb_video = !s.thumb_video
            }),
        )
    },
)
.sub()
.holds(on_off!(thumb_video));

pub(super) const THUMB_ZIP: Row = Row::new(
    (P::Appearance, G::Type, 54),
    "thumb-zip",
    "settings.thumb_zip",
    |p, _| {
        use super::super::rows::{sub_row, switch};
        sub_row(
            t!("settings.thumb_zip"),
            switch("thumb-zip", p.s.thumb_zip, |s| s.thumb_zip = !s.thumb_zip),
        )
    },
)
.sub()
.holds(on_off!(thumb_zip));

pub(super) const THUMB_PDF: Row = Row::new(
    (P::Appearance, G::Type, 55),
    "thumb-pdf",
    "settings.thumb_pdf",
    |p, _| {
        use super::super::rows::{sub_row, switch};
        sub_row(
            t!("settings.thumb_pdf"),
            switch("thumb-pdf", p.s.thumb_pdf, |s| s.thumb_pdf = !s.thumb_pdf),
        )
    },
)
.sub()
.holds(on_off!(thumb_pdf));

pub(super) const THUMB_FOLDERS: Row = Row::new(
    (P::Appearance, G::Type, 56),
    "thumb-folders",
    "settings.folders",
    |p, _| {
        use super::super::rows::{sub_row, switch};
        sub_row(
            t!("settings.folders"),
            switch("thumb-folders", p.s.thumb_folders, |s| {
                s.thumb_folders = !s.thumb_folders
            }),
        )
    },
)
.sub()
.holds(on_off!(thumb_folders));

pub(super) const HOVER_INACTIVE: Row = Row::new(
    (P::Browsing, G::HoverPreview, 96),
    "hover-inactive",
    "hover.inactive",
    |p, _| {
        use super::super::rows::{sub_row, switch};
        sub_row(
            t!("hover.inactive"),
            switch("hover-inactive", p.s.hover_inactive, |s| {
                s.hover_inactive = !s.hover_inactive
            }),
        )
    },
)
.sub()
.holds(on_off!(hover_inactive));

pub(super) const HOVER_ORDER: Row = Row::new(
    (P::Browsing, G::HoverFolders, 97),
    "hover-order",
    "hover.order",
    |p, _| {
        use super::super::rows::{choice, sub_row};
        sub_row(
            t!("hover.order"),
            choice(
                "hover-order",
                &[
                    (0, t!("hover.follow")),
                    (1, t!("col.name")),
                    (2, t!("col.modified")),
                    (3, t!("col.type")),
                    (4, t!("col.size")),
                ],
                p.s.hover_order,
                |s, v| s.hover_order = v,
                p.ui,
            ),
        )
    },
)
.sub()
.holds(plain!(hover_order, |s| label_of(
    &[
        (0, t!("hover.follow")),
        (1, t!("col.name")),
        (2, t!("col.modified")),
        (3, t!("col.type")),
        (4, t!("col.size"))
    ],
    &s.hover_order
)));

pub(super) const HOVER_REVERSE: Row = Row::new(
    (P::Browsing, G::HoverFolders, 98),
    "hover-reverse",
    "settings.sort_direction",
    |p, _| {
        use super::super::rows::{choice, sub_row};
        sub_row(
            t!("settings.sort_direction"),
            choice(
                "hover-reverse",
                &[
                    (false, t!("settings.ascending")),
                    (true, t!("settings.descending")),
                ],
                p.s.hover_reverse,
                |s, v| s.hover_reverse = v,
                p.ui,
            ),
        )
    },
)
.sub()
.when(|s| s.s.hover_order != 0)
.holds(plain!(hover_reverse, |s| label_of(
    &[
        (false, t!("settings.ascending")),
        (true, t!("settings.descending"))
    ],
    &s.hover_reverse
)));

pub(super) const HOVER_PLACEMENT: Row = Row::new(
    (P::Browsing, G::HoverFolders, 99),
    "hover-placement",
    "hover.placement",
    |p, _| {
        use super::super::rows::{choice, sub_row};
        sub_row(
            t!("hover.placement"),
            choice(
                "hover-placement",
                &[
                    (0, t!("hover.follow_placement")),
                    (1, t!("settings.folders_always_first")),
                    (2, t!("hover.last")),
                    (3, t!("settings.folders_mixed")),
                ],
                p.s.hover_placement,
                |s, v| s.hover_placement = v,
                p.ui,
            ),
        )
    },
)
.sub()
.holds(plain!(hover_placement, |s| label_of(
    &[
        (0, t!("hover.follow_placement")),
        (1, t!("settings.folders_always_first")),
        (2, t!("hover.last")),
        (3, t!("settings.folders_mixed"))
    ],
    &s.hover_placement
)));

pub(super) const HOVER_SIDEBAR: Row = Row::new(
    (P::Browsing, G::HoverFolders, 100),
    "hover-sidebar",
    "jump.hover_sidebar",
    |p, _| {
        use super::super::rows::{card, switch};
        card(
            Icon::Sidebar,
            t!("jump.hover_sidebar"),
            None,
            switch("hover-sidebar", p.s.hover_sidebar, |s| {
                s.hover_sidebar = !s.hover_sidebar
            }),
        )
    },
)
.holds(on_off!(hover_sidebar));

pub(super) const HOVER_GRID: Row = Row::new(
    (P::Browsing, G::HoverFolders, 101),
    "hover-grid",
    "jump.hover_grid",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Folder,
            t!("jump.hover_grid"),
            None,
            choice(
                "hover-grid",
                &[
                    (0, t!("view.list")),
                    (1, t!("cmd.view_icons_small")),
                    (2, t!("cmd.view_icons_medium")),
                    (3, t!("cmd.view_icons")),
                ],
                p.s.hover_grid,
                |s, v| s.hover_grid = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(hover_grid, |s| label_of(
    &[
        (0, t!("view.list")),
        (1, t!("cmd.view_icons_small")),
        (2, t!("cmd.view_icons_medium")),
        (3, t!("cmd.view_icons"))
    ],
    &s.hover_grid
)));

pub(super) const SCROLL_ENDS: Row = Row::new(
    (P::Browsing, G::ViewSort, 16),
    "scroll-ends",
    "jump.ends",
    |p, _| super::super::rows::card(
        Icon::Sort, t!("jump.ends"), None,
        super::super::rows::switch("scroll-ends", p.s.scroll_ends, |s| s.scroll_ends = !s.scroll_ends),
    ),
)
.holds(on_off!(scroll_ends));
pub(super) const SCROLL_MARKERS: Row = Row::new(
    (P::Browsing, G::ViewSort, 15),
    "scroll-markers",
    "jump.scroll_markers",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Sort,
            t!("jump.scroll_markers"),
            None,
            choice(
                "scroll-markers",
                &[
                    (0, t!("onboarding.off")),
                    (1, t!("jump.split")),
                    (2, t!("jump.sorted")),
                ],
                p.s.scroll_markers,
                |s, v| s.scroll_markers = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(scroll_markers, |s| label_of(
    &[
        (0, t!("onboarding.off")),
        (1, t!("jump.split")),
        (2, t!("jump.sorted"))
    ],
    &s.scroll_markers
)));

pub(super) const TILE_SIZE_PX: Row = Row::new(
    (P::SidebarHome, G::Sidebar, 26),
    "tile-size-px",
    "jump.tile_size_px",
    |p, _| {
        use super::super::rows::{card, choice};
        card(
            Icon::Image,
            t!("jump.tile_size_px"),
            None,
            choice(
                "tile-size-px",
                &[
                    (0, t!("xt2.auto")),
                    (16, Cow::Borrowed("16 px")),
                    (20, Cow::Borrowed("20 px")),
                    (24, Cow::Borrowed("24 px")),
                    (32, Cow::Borrowed("32 px")),
                    (40, Cow::Borrowed("40 px")),
                    (48, Cow::Borrowed("48 px")),
                    (56, Cow::Borrowed("56 px")),
                    (64, Cow::Borrowed("64 px")),
                ],
                p.s.tile_size_px,
                |s, v| s.tile_size_px = v,
                p.ui,
            ),
        )
    },
)
.holds(plain!(tile_size_px, |s| label_of(
    &[
        (0, t!("xt2.auto")),
        (16, Cow::Borrowed("16 px")),
        (20, Cow::Borrowed("20 px")),
        (24, Cow::Borrowed("24 px")),
        (32, Cow::Borrowed("32 px")),
        (40, Cow::Borrowed("40 px")),
        (48, Cow::Borrowed("48 px")),
        (56, Cow::Borrowed("56 px")),
        (64, Cow::Borrowed("64 px"))
    ],
    &s.tile_size_px
)));

pub(super) const TILE_NAMES: Row = Row::new(
    (P::SidebarHome, G::Sidebar, 27),
    "tile-names",
    "jump.tile_names",
    |p, _| {
        use super::super::rows::{card, switch};
        card(
            Icon::Tag,
            t!("jump.tile_names"),
            None,
            switch("tile-names", p.s.tile_names, |s| {
                s.tile_names = !s.tile_names
            }),
        )
    },
)
.holds(on_off!(tile_names));

pub(super) const TILE_IMAGES: Row = Row::new(
    (P::SidebarHome, G::Sidebar, 28),
    "tile-images",
    "jump.tile_images",
    |p, _| {
        use super::super::rows::{card, switch};
        card(
            Icon::Image,
            t!("jump.tile_images"),
            None,
            switch("tile-images", p.s.tile_images, |s| {
                s.tile_images = !s.tile_images
            }),
        )
    },
)
.holds(on_off!(tile_images));

pub(super) const TILE_FIXED: Row = Row::new(
    (P::SidebarHome, G::Sidebar, 29),
    "tile-fixed",
    "jump.tile_fixed",
    |p, _| {
        use super::super::rows::{card, switch};
        card(
            Icon::Sidebar,
            t!("jump.tile_fixed"),
            None,
            switch("tile-fixed", p.s.tile_fixed, |s| {
                s.tile_fixed = !s.tile_fixed
            }),
        )
    },
)
.holds(on_off!(tile_fixed));

pub(super) const JUMP_EXPLORER: Row = Row::new(
    (P::Integration, G::WindowsShell, 27),
    "jump-explorer",
    "settings.jump_explorer",
    |p, _| {
        use super::super::rows::{card, guarded_switch, needs};
        let enabled = !crate::paths::is_portable();
        needs(enabled, card(
            Icon::WindowStart,
            t!("settings.jump_explorer"),
            None,
            guarded_switch(enabled, "jump-explorer", p.s.jump_explorer, |s| {
                s.jump_explorer = !s.jump_explorer;
            }),
        ))
    },
)
.windows()
.holds(on_off!(jump_explorer));

pub(super) const MINIMUM: Row = Row::new(
    (P::TabsWindows, G::Tabs, 16),
    "tab-minimum",
    "settings.tab_minimum",
    tab_layout::tab_minimum,
)
.holds(plain!(tab_minimum, |s| if s.tab_minimum == 0 {
    t!("xt2.auto")
} else {
    Cow::Owned(format!("{} px", s.tab_minimum))
}));
