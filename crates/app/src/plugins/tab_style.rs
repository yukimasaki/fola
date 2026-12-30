// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::TAB_STYLE;
use crate::settings::{Settings, TabDesign};
use crate::theme;
use gpui::{Div, div, prelude::*};

pub(crate) fn tab_style(s: &Settings) -> TabDesign {
    if TAB_STYLE.enabled(s) {
        s.tab_design
    } else {
        TabDesign::Classic
    }
}

/// Draw inside the hit target so decorations never change the title or close button geometry.
pub(crate) fn decoration(s: &Settings, active: bool, strength: f32) -> Option<Div> {
    let layer = div().absolute().inset_0().rounded(theme::r_8());
    match tab_style(s) {
        TabDesign::Outline => Some(layer.border_1().border_color(if active {
            theme::signal_line()
        } else {
            theme::line()
        })),
        TabDesign::Card if active => Some(
            layer.bg(theme::blend(theme::wash(), theme::signal_wash(), strength)).child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(theme::s_8())
                    .right(theme::s_8())
                    .h(theme::s_2())
                    .rounded(theme::r_8())
                    .bg(theme::signal()),
            ),
        ),
        TabDesign::Card => Some(
            layer
                .bg(theme::wash())
                .border_1()
                .border_color(theme::line()),
        ),
        TabDesign::Classic => None,
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StripStyle {
    pub height: gpui::Pixels,
    pub gap: gpui::Pixels,
    pub row_gap: gpui::Pixels,
    pub reverse: bool,
    pub bottom: bool,
    pub independent: bool,
    pub hanging: bool,
    pub preview: bool,
}

pub(crate) fn strip(_cx: &gpui::App) -> StripStyle {
    #[cfg(feature = "labs")]
    if let Some(d) = crate::labs::tabs::active(_cx) {
        use crate::labs::tabs::{Align, Design, Shape};
        return StripStyle {
            height: d.height_px(),
            gap: Design::px(d.gap),
            row_gap: Design::px(d.row_gap),
            reverse: d.reverse,
            bottom: d.align == Align::Bottom,
            independent: d.align == Align::Independent,
            hanging: d.shape == Shape::Hanging,
            preview: true,
        }
    }
    StripStyle {
        height: theme::h_row(),
        gap: theme::s_4(),
        row_gap: theme::s_4(),
        ..Default::default()
    }
}
