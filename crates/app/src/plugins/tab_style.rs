// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::TAB_STYLE;
use crate::settings::{Settings, TabDesign};
use crate::theme;
use gpui::{Div, div, prelude::*};

/// Applied only to the active tab on the dark title strip. Never persist this
/// override: other placements use the user's own strength and Labs presets.
pub(crate) fn title_strength(in_title: bool, dark: bool) -> Option<u16> {
    (in_title && dark).then_some(270)
}

pub(crate) fn active_alpha(base: f32, percent: u16) -> f32 {
    if percent <= 100 {
        return base * (0.9 * (f32::from(percent) / 100.));
    }
    let normal = base * 0.9;
    let extra = f32::from(percent - 100) / 100.;
    (normal + extra * normal.min(1. - normal)).min(1.)
}

pub(crate) fn tab_style(s: &Settings) -> TabDesign {
    if TAB_STYLE.enabled(s) {
        s.tab_design
    } else {
        TabDesign::Classic
    }
}

/// All active-tab underlines start with the same application accent.
pub(crate) fn underline(surface: Option<gpui::Rgba>) -> gpui::Rgba {
    theme::title_tab_underline(theme::signal(), surface)
}

/// Draw inside the hit target so decorations never change the title or close button geometry.
pub(crate) fn decoration(
    style: TabDesign,
    active: bool,
    overlay: Option<gpui::Rgba>,
    line_surface: Option<gpui::Rgba>,
) -> Option<Div> {
    let layer = div().absolute().inset_0().rounded(theme::r_8());
    match style {
        TabDesign::Outline => Some(layer.border_1().border_color(if active {
            theme::signal_line()
        } else {
            theme::line()
        })),
        TabDesign::Card if active => Some(layer.bg(overlay?).child(
            div()
                .absolute()
                .bottom_0()
                .left(theme::s_8())
                .right(theme::s_8())
                .h(theme::s_2())
                .rounded(theme::r_8())
                .bg(underline(line_surface)),
        )),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_title_strength_only_overrides_embedded_dark_tabs() {
        assert_eq!(title_strength(true, true), Some(270));
        assert_eq!(title_strength(true, false), None);
        assert_eq!(title_strength(false, true), None);
        assert_eq!(title_strength(false, false), None);
        assert!((active_alpha(0.11, 270) - 0.2673).abs() < 0.00001);
        assert_eq!(active_alpha(1., 270), 1.);
    }
}
