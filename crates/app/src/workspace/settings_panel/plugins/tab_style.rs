// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::rows::{card, choice};
use super::super::{Page, SettingsPanel};
use crate::assets::Icon;
use crate::settings::TabDesign;
use gpui::{AnyElement, Context};
use rust_i18n::t;
use std::borrow::Cow;

pub(in crate::workspace::settings_panel) fn tab_design_options()
-> [(TabDesign, Cow<'static, str>); 3] {
    [
        (TabDesign::Classic, t!("settings.tab_classic")),
        (TabDesign::Outline, t!("settings.tab_outline")),
        (TabDesign::Card, t!("settings.tab_card")),
    ]
}

pub(in crate::workspace::settings_panel) fn tab_design(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsSide,
        t!("settings.tab_design"),
        None,
        choice(
            "tab-design",
            &tab_design_options(),
            p.s.tab_design,
            |st, v| st.tab_design = v,
            p.ui,
        ),
    )
}
