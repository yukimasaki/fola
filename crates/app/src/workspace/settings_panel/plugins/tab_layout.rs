// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::super::tabstrip::{WIDTH_MAX, WIDTH_MIN};
use super::super::rows::{card, switch};
use super::super::{Page, SettingsPanel};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::keynav::KeyStop as _;
use crate::settings::TabLayout;
use crate::theme;
use gpui::{AnyElement, Context};
use gpui::{App, div, prelude::*};
use rust_i18n::t;
pub(in crate::workspace::settings_panel) fn multi_row_tabs(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsSide,
        t!("settings.multi_row_tabs"),
        None,
        switch("multi-row-tabs", p.s.multi_row_tabs, |st| {
            st.multi_row_tabs = !st.multi_row_tabs;
            if st.multi_row_tabs {
                st.tab_layout = TabLayout::Horizontal;
                st.tab_strip_place = crate::settings::TabStripPlace::OwnRow;
            }
        }),
    )
}

pub(in crate::workspace::settings_panel) fn width_value(s: &crate::settings::Settings) -> u16 {
    let wrapped = s.multi_row_tabs && s.tab_strip_place == crate::settings::TabStripPlace::OwnRow;
    s.top_tab_width
        .unwrap_or(if wrapped { 160 } else { 200 })
        .clamp(WIDTH_MIN, WIDTH_MAX)
}

fn set_width(value: u16, cx: &mut App) {
    let value = value.clamp(WIDTH_MIN, WIDTH_MAX);
    if crate::settings::SettingsStore::global(cx)
        .read(cx)
        .settings
        .top_tab_width
        != Some(value)
    {
        super::super::rows::set(cx, |s| s.top_tab_width = Some(value));
    }
}

pub(in crate::workspace::settings_panel) fn top_tab_width(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    const STEP: u16 = 5;
    const RANGE: u16 = WIDTH_MAX - WIDTH_MIN;
    let value = width_value(p.s);
    let track = crate::slider::slider(
        f32::from(value - WIDTH_MIN) / f32::from(RANGE),
        p.panel.tab_width_drag.clone(),
        std::rc::Rc::new(|fraction, _, cx| {
            let steps = (fraction * f32::from(RANGE / STEP)).round() as u16;
            set_width(WIDTH_MIN + steps * STEP, cx);
        }),
    )
    .w_full();
    let slider = div()
        .id("top-tab-width-slider")
        .w(theme::scaled_px(180.))
        .min_w_0()
        .debug_selector(|| "top-tab-width-slider".to_owned())
        .a11y(
            gpui::Role::Slider,
            t!("settings.top_tab_width").into_owned(),
        )
        .a11y_node(move |node| {
            node.set_numeric_value(f64::from(value));
            node.set_min_numeric_value(f64::from(WIDTH_MIN));
            node.set_max_numeric_value(f64::from(WIDTH_MAX));
            node.set_numeric_value_step(f64::from(STEP));
        })
        .key_stop()
        .rounded(theme::r_8())
        .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.modifiers.modified() {
                return;
            }
            let to = match event.keystroke.key.as_str() {
                "left" | "down" => value - STEP,
                "right" | "up" => value + STEP,
                "pagedown" => value - 20,
                "pageup" => value + 20,
                "home" => WIDTH_MIN,
                "end" => WIDTH_MAX,
                _ => return,
            };
            cx.stop_propagation();
            set_width(to, cx);
        })
        .child(track);
    card(
        Icon::TabsSide,
        t!("settings.top_tab_width"),
        None,
        div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(slider)
            .child(
                div()
                    .flex_none()
                    .w(theme::scaled_px(60.))
                    .child(format!("{value} px")),
            )
            .into_any_element(),
    )
}

pub(in crate::workspace::settings_panel) fn fit_tab_titles(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsSide,
        t!("settings.fit_tab_titles"),
        None,
        switch("fit-tab-titles", p.s.fit_tab_titles, |st| {
            st.fit_tab_titles = !st.fit_tab_titles;
        }),
    )
}

pub(in crate::workspace::settings_panel) fn tab_parents(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsSide,
        t!("settings.tab_parents"),
        None,
        switch("tab-parents", p.s.tab_parents, |s| {
            s.tab_parents = !s.tab_parents
        }),
    )
}

pub(in crate::workspace::settings_panel) fn tab_parent_width(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    let value = p.s.tab_parent_width.clamp(40, 200);
    let adjust = move |increase: bool, cx: &mut App| {
        super::super::rows::set(cx, move |s| {
            s.tab_parent_width = if increase { value + 5 } else { value - 5 }.clamp(40, 200)
        })
    };
    card(
        Icon::TabsSide,
        t!("settings.tab_parent_width"),
        None,
        div()
            .flex()
            .items_center()
            .gap(theme::s_6())
            .child(super::super::rows::text_button(
                "tab_parent_width-less",
                "−",
                move |_, _, cx| adjust(false, cx),
            ))
            .child(
                div()
                    .w(theme::scaled_px(58.))
                    .text_center()
                    .child(format!("{value} px")),
            )
            .child(super::super::rows::text_button(
                "tab_parent_width-more",
                "+",
                move |_, _, cx| adjust(true, cx),
            ))
            .into_any_element(),
    )
}

pub(in crate::workspace::settings_panel) fn tab_parent_scale(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    let value = p.s.tab_parent_scale.clamp(70, 100);
    let adjust = move |increase: bool, cx: &mut App| {
        super::super::rows::set(cx, move |s| {
            s.tab_parent_scale = if increase { value + 5 } else { value - 5 }.clamp(70, 100)
        })
    };
    card(
        Icon::TabsSide,
        t!("settings.tab_parent_scale"),
        None,
        div()
            .flex()
            .items_center()
            .gap(theme::s_6())
            .child(super::super::rows::text_button(
                "tab_parent_scale-less",
                "−",
                move |_, _, cx| adjust(false, cx),
            ))
            .child(
                div()
                    .w(theme::scaled_px(58.))
                    .text_center()
                    .child(format!("{value}%")),
            )
            .child(super::super::rows::text_button(
                "tab_parent_scale-more",
                "+",
                move |_, _, cx| adjust(true, cx),
            ))
            .into_any_element(),
    )
}

pub(in crate::workspace::settings_panel) fn tab_parent_smart(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsSide,
        t!("settings.tab_parent_smart"),
        None,
        switch("tab-parent-smart", p.s.tab_parent_smart, |s| {
            s.tab_parent_smart = !s.tab_parent_smart
        }),
    )
}

pub(in crate::workspace::settings_panel) fn tab_parent_grow(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    card(
        Icon::TabsSide,
        t!("settings.tab_parent_grow"),
        None,
        switch("tab-parent-grow", p.s.tab_parent_grow, |s| {
            s.tab_parent_grow = !s.tab_parent_grow
        }),
    )
}

pub(in crate::workspace::settings_panel) fn tab_minimum(
    p: &Page<'_>,
    _: &mut Context<SettingsPanel>,
) -> AnyElement {
    let ceiling = width_value(p.s);
    let auto = p.s.tab_minimum == 0;
    let value = if auto {
        ceiling.min(160)
    } else {
        p.s.tab_minimum.clamp(80, ceiling)
    };
    let adjust = move |increase: bool, cx: &mut App| {
        super::super::rows::set(cx, move |s| {
            s.tab_minimum = (if increase { value + 5 } else { value - 5 }).clamp(80, ceiling)
        })
    };
    card(
        Icon::TabsSide,
        t!("settings.tab_minimum"),
        None,
        div()
            .flex()
            .items_center()
            .gap(theme::s_6())
            .child(super::super::rows::text_button(
                "tab_minimum-less",
                "−",
                move |_, _, cx| adjust(false, cx),
            ))
            .child(
                div()
                    .min_w(theme::scaled_px(58.))
                    .text_center()
                    .child(if auto {
                        t!("xt2.auto").into_owned()
                    } else {
                        format!("{value} px")
                    }),
            )
            .child(super::super::rows::text_button(
                "tab_minimum-more",
                "+",
                move |_, _, cx| adjust(true, cx),
            ))
            .into_any_element(),
    )
}
