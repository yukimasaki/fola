// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::rows::{choice, sub_row};
use super::super::{Page, SettingsPanel};
use gpui::{AnyElement, Context};
use rust_i18n::t;
use std::borrow::Cow;
pub(in crate::workspace::settings_panel) fn scrollbar_opacity(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    sub_row(
        t!("settings.scrollbar_opacity"),
        choice(
            "scrollbar-opacity",
            &[10, 20, 30, 40, 50, 60, 70, 80, 90, 100]
                .map(|pct| (pct, Cow::Owned(format!("{pct}%")))),
            p.s.scrollbar_opacity,
            |st, v| st.scrollbar_opacity = v,
            p.ui,
        ),
    )
}
