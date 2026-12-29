// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Built-in layout extension for the top strip.
use super::*;

pub(in crate::workspace) const WIDTH_MIN: u16 = 80;
pub(in crate::workspace) const WIDTH_MAX: u16 = 320;

pub(in crate::workspace) fn custom_width(cx: &App) -> Option<Pixels> {
    if !crate::plugins::TAB_LAYOUT.active(cx) {
        return None;
    }
    let value = cx
        .try_global::<crate::settings::GlobalSettings>()?
        .0
        .read(cx)
        .settings
        .top_tab_width?;
    Some(theme::scaled_px(f32::from(
        value.clamp(WIDTH_MIN, WIDTH_MAX),
    )))
}

impl Workspace {
    pub(in crate::workspace) fn multi_row_tabs(cx: &App) -> bool {
        Self::strip_own_row(cx)
            && crate::plugins::TAB_LAYOUT.active(cx)
            && cx
                .try_global::<crate::settings::GlobalSettings>()
                .is_some_and(|g| g.0.read(cx).settings.multi_row_tabs)
    }

    pub(in crate::workspace) fn strip_height(&self, cx: &App) -> gpui::Pixels {
        if Self::multi_row_tabs(cx) {
            self.strips.iter().take(if self.sides.is_some() {2} else {1}).map(|s| s.scroll.bounds().size.height + s.top_height.get()).max().unwrap_or_default()
                .max(theme::h_bar())
        } else {
            theme::h_bar()
        }
    }

    /// Reserve the close button even on inactive tabs so hover never changes row breaks.
    pub(in crate::workspace) fn fitted_tab_width(
        &self,
        ix: usize,
        base: Pixels,
        window: &Window,
        cx: &App,
    ) -> Pixels {
        let Some(row) = self.sidebar.read(cx).props.tabs.rows.get(ix) else {
            return base;
        };
        if row.page.is_some() && !row.is_split() {
            return base;
        }
        let text = row
            .titles
            .iter()
            .enumerate()
            .map(|(pane, title)| {
                let run = gpui::TextRun {
                    len: title.len(),
                    font: theme::ui_font_at(gpui::FontWeight::NORMAL),
                    color: gpui::Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_line(title.clone(), theme::fs_14(), &[run], None)
                    .width
                    + row.hint_width(pane)
            })
            .fold(Pixels::ZERO, Pixels::max);
        // Split panes have equal shares, including their individual padding and icons.
        let contents = if row.is_split() {
            (text + theme::icon() + theme::s_4() + theme::s_6() * 2.) * 2. + theme::s_4() * 2.
        } else {
            text + if row.show_icon(0, cx) {
                theme::icon() + theme::s_8()
            } else {
                Pixels::ZERO
            } + theme::s_8()
        };
        let needed = contents
            + theme::s_6()
            + close_room()
            + theme::s_2();
        needed.ceil().min(theme::scaled_px(320.)).max(base)
    }
}
