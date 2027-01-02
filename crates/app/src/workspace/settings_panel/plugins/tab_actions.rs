// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::rows::{card, switch};
use super::super::{Page, SettingsPanel};
use crate::assets::Icon;
use gpui::{AnyElement, Context};
use rust_i18n::t;
pub(in crate::workspace::settings_panel) fn middle_click_foreground(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("settings.middle_click_foreground"),
        Some(if p.s.tab_force {
            t!("settings.middle_click_ctrl")
        } else {
            std::borrow::Cow::Owned(
                t!("settings.middle_click_ctrl")
                    .replace("Ctrl", "Shift")
                    .replace("Strg", "Shift"),
            )
        }),
        switch(
            "middle-click-foreground",
            p.s.middle_click_foreground,
            |st| {
                st.middle_click_foreground = !st.middle_click_foreground;
            },
        ),
    )
}

pub(in crate::workspace::settings_panel) fn tab_rows_options()
-> [(u8, std::borrow::Cow<'static, str>); 11] {
    [
        (0, "∞".into()),
        (1, "1".into()),
        (2, "2".into()),
        (3, "3".into()),
        (4, "4".into()),
        (5, "5".into()),
        (6, "6".into()),
        (7, "7".into()),
        (8, "8".into()),
        (9, "9".into()),
        (10, "10".into()),
    ]
}
pub(in crate::workspace::settings_panel) fn tab_rows(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_rows"),
        None,
        super::super::rows::choice(
            "tab-rows",
            &tab_rows_options(),
            p.s.tab_rows,
            |s, v| s.tab_rows = v,
            p.ui,
        ),
    )
}

pub(in crate::workspace::settings_panel) fn tab_icons_options()
-> [(u8, std::borrow::Cow<'static, str>); 3] {
    [
        (0, t!("xt.all")),
        (1, t!("xt.special")),
        (2, t!("onboarding.off")),
    ]
}
pub(in crate::workspace::settings_panel) fn tab_icons(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_icons"),
        None,
        super::super::rows::choice(
            "tab-icons",
            &tab_icons_options(),
            p.s.tab_icons,
            |s, v| s.tab_icons = v,
            p.ui,
        ),
    )
}

type Preferences = crate::settings::Settings;

pub(in crate::workspace::settings_panel) fn progress_mode(s: &Preferences) -> u8 {
    if s.tab_progress { 1 + u8::from(s.tab_flow) } else { 0 }
}

fn set_progress_mode(s: &mut Preferences, mode: u8) {
    s.tab_progress = mode != 0;
    // Preserve the previous animation preference while progress is hidden.
    if s.tab_progress { s.tab_flow = mode == 2; }
}

pub(in crate::workspace::settings_panel) fn progress_options()
-> [(u8, std::borrow::Cow<'static, str>); 3] {
    [(0, t!("xt.no_progress")), (1, t!("xt.level")), (2, t!("xt.level_motion"))]
}

pub(in crate::workspace::settings_panel) fn tab_progress(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_progress"),
        None,
        super::super::rows::choice(
            "tab-progress", &progress_options(), progress_mode(p.s), set_progress_mode, p.ui,
        ),
    )
}

#[test]
fn old_progress_flags_and_the_three_choices_agree() {
    for (enabled, flow, expected) in [(false,false,0),(false,true,0),(true,false,1),(true,true,2)] {
        let mut s = Preferences { tab_progress: enabled, tab_flow: flow, ..Preferences::default() };
        assert_eq!(progress_mode(&s), expected);
        for mode in [0, 1, 2, 0] {
            set_progress_mode(&mut s, mode);
            assert_eq!(progress_mode(&s), mode);
        }
    }
}
pub(in crate::workspace::settings_panel) fn tab_mru(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_mru"),
        None,
        switch("tab-mru", p.s.tab_mru, |s| s.tab_mru = !s.tab_mru),
    )
}

pub(in crate::workspace::settings_panel) fn tab_insert_options()
-> [(u8, std::borrow::Cow<'static, str>); 4] {
    [
        (0, t!("xt.insert_auto")),
        (1, t!("xt.end")),
        (2, t!("xt.right")),
        (3, t!("xt.related")),
    ]
}
pub(in crate::workspace::settings_panel) fn tab_insert(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_insert"),
        None,
        super::super::rows::choice(
            "tab-insert",
            &tab_insert_options(),
            p.s.tab_insert,
            |s, v| s.tab_insert = v,
            p.ui,
        ),
    )
}

pub(in crate::workspace::settings_panel) fn tab_after_options()
-> [(u8, std::borrow::Cow<'static, str>); 5] {
    [
        (0, t!("xt.after_auto")),
        (1, t!("xt.left")),
        (2, t!("xt.right")),
        (3, t!("xt.recent")),
        (4, t!("xt.parent")),
    ]
}
pub(in crate::workspace::settings_panel) fn tab_after(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_after"),
        None,
        super::super::rows::choice(
            "tab-after",
            &tab_after_options(),
            p.s.tab_after,
            |s, v| s.tab_after = v,
            p.ui,
        ),
    )
}

pub(in crate::workspace::settings_panel) fn tab_force(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsTop,
        t!("pref5.modifier"),
        None,
        super::super::rows::choice(
            "tab-force",
            &[
                (false, std::borrow::Cow::Borrowed("Ctrl")),
                (true, std::borrow::Cow::Borrowed("Shift")),
            ],
            p.s.tab_force,
            |s, v| s.tab_force = v,
            p.ui,
        ),
    )
}

pub(in crate::workspace::settings_panel) fn tab_close_delay_options()
-> [(u16, std::borrow::Cow<'static, str>); 8] {
    [
        (0, t!("onboarding.off")),
        (250, "250".into()),
        (400, "400".into()),
        (600, "600".into()),
        (800, "800".into()),
        (1000, "1000".into()),
        (1500, "1500".into()),
        (2000, "2000".into()),
    ]
}
pub(in crate::workspace::settings_panel) fn tab_close_delay(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_close_delay"),
        None,
        super::super::rows::choice(
            "tab-close-delay",
            &tab_close_delay_options(),
            p.s.tab_close_delay,
            |s, v| s.tab_close_delay = v,
            p.ui,
        ),
    )
}

pub(in crate::workspace::settings_panel) fn tab_undo_options()
-> [(u16, std::borrow::Cow<'static, str>); 5] {
    [
        (10, "10".into()),
        (20, "20".into()),
        (50, "50".into()),
        (100, "100".into()),
        (200, "200".into()),
    ]
}
pub(in crate::workspace::settings_panel) fn tab_undo(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.tab_undo"),
        None,
        super::super::rows::choice(
            "tab-undo",
            &tab_undo_options(),
            p.s.tab_undo,
            |s, v| s.tab_undo = v,
            p.ui,
        ),
    )
}

pub(in crate::workspace::settings_panel) fn show_top_pin(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.show_top_pin"),
        None,
        switch("show-top-pin", p.s.show_top_pin, |s| {
            s.show_top_pin = !s.show_top_pin
        }),
    )
}

pub(in crate::workspace::settings_panel) fn remember_top(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabOpen,
        t!("xt.remember_top"),
        None,
        switch("remember-top", p.s.remember_top, |s| {
            s.remember_top = !s.remember_top
        }),
    )
}
