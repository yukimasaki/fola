// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::Page;
use super::super::appearance::slider_w;
use super::super::rows::{choice, set};
use crate::a11y::A11yExt as _;
use crate::keynav::KeyStop as _;
use crate::settings::SettingsStore;
use crate::theme;
use gpui::{AnyElement, App, div, prelude::*};
use rust_i18n::t;
use std::rc::Rc;
pub(in crate::workspace::settings_panel) fn background_position(p: &Page<'_>) -> AnyElement {
    use crate::settings::BackgroundAnchor as A;
    let options = [
        (A::TopLeft, t!("settings.bg_top_left")),
        (A::TopRight, t!("settings.bg_top_right")),
        (A::Center, t!("settings.bg_center")),
        (A::BottomLeft, t!("settings.bg_bottom_left")),
        (A::BottomRight, t!("settings.bg_bottom_right")),
    ];
    div()
        .flex()
        .items_center()
        .gap(theme::s_12())
        .when(crate::a11y::active(), |d| {
            d.child(crate::a11y::label_scope(
                t!("settings.background_anchor").into_owned().into(),
            ))
        })
        .child(t!("settings.background_anchor").into_owned())
        .child(choice(
            "background-anchor",
            &options,
            p.s.background_anchor,
            |st, anchor| st.background_anchor = anchor,
            p.ui,
        ))
        .when(crate::a11y::active(), |d| {
            d.child(crate::a11y::end_label_scope())
        })
        .into_any_element()
}

fn set_scale_percent(value: u16, cx: &mut App) {
    let value = value.clamp(10, 300);
    if SettingsStore::global(cx).read(cx).settings.background_scale != value {
        set(cx, |s| s.background_scale = value);
    }
}

pub(in crate::workspace::settings_panel) fn background_scale(p: &Page<'_>) -> AnyElement {
    let value = p.s.background_scale.clamp(10, 300);
    let track = crate::slider::slider(
        f32::from(value - 10) / 290.,
        Rc::clone(&p.panel.background_scale_drag),
        Rc::new(|fraction, _, cx| {
            set_scale_percent(10 + (fraction * 58.).round() as u16 * 5, cx);
        }),
    )
    .w(slider_w());
    let slider = div()
        .id("background-scale")
        .debug_selector(|| "background-scale".to_owned())
        .a11y(
            gpui::Role::Slider,
            t!("settings.background_scale").into_owned(),
        )
        .a11y_node(move |node| {
            node.set_numeric_value(f64::from(value));
            node.set_min_numeric_value(10.);
            node.set_max_numeric_value(300.);
            node.set_numeric_value_step(5.);
        })
        .key_stop()
        .rounded(theme::r_8())
        .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.modifiers.modified() {
                return;
            }
            let to = match event.keystroke.key.as_str() {
                "left" | "down" => value - 5,
                "right" | "up" => value + 5,
                "pagedown" => value.saturating_sub(25),
                "pageup" => value + 25,
                "home" => 10,
                "end" => 300,
                _ => return,
            };
            cx.stop_propagation();
            set_scale_percent(to, cx);
        })
        .child(track);
    div()
        .flex()
        .items_center()
        .gap(theme::s_12())
        .child(slider)
        .child(
            div()
                .w(theme::scaled_px(48.))
                .text_color(theme::text_muted())
                .child(format!("{value}%")),
        )
        .into_any_element()
}
