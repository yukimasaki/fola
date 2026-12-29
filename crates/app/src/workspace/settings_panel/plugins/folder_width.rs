// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::{Page, rows};
use crate::{a11y::A11yExt as _, keynav::KeyStop as _, theme};
use gpui::{AnyElement, App, div, prelude::*};
use rust_i18n::t;

#[derive(Clone, Copy)]
pub(in crate::workspace::settings_panel) enum Width {
    Base,
    Maximum,
    Media,
}
fn change(kind: Width, value: u16, cx: &mut App) {
    rows::set(cx, |s| match kind {
        Width::Media => s.hover_media_width = value.clamp(300, 1200),
        Width::Maximum => {
            s.folder_menu_max_width = value.clamp(300, 1200);
            s.folder_menu_width = s.folder_menu_width.min(s.folder_menu_max_width);
        }
        Width::Base => {
            s.folder_menu_width = value.clamp(160, 600);
            s.folder_menu_max_width = s.folder_menu_max_width.max(s.folder_menu_width);
        }
    });
}

pub(in crate::workspace::settings_panel) fn control(p: &Page<'_>, kind: Width) -> AnyElement {
    let (id, label, lo, hi, value) = match kind {
        Width::Media => (
            "hover-media-width-slider",
            t!("hover.media_width"),
            300,
            1200,
            p.s.hover_media_width,
        ),
        Width::Maximum => (
            "folder-menu-max-width-slider",
            t!("hover.menu_max_width"),
            300,
            1200,
            p.s.folder_menu_max_width,
        ),
        Width::Base => (
            "folder-menu-width-slider",
            t!("hover.menu_width"),
            160,
            600,
            p.s.folder_menu_width,
        ),
    };
    let value = value.clamp(lo, hi);
    let range = f32::from(hi - lo);
    let track = crate::slider::slider(
        f32::from(value - lo) / range,
        p.panel.hover_width_drag[kind as usize].clone(),
        std::rc::Rc::new(move |fraction, _, cx| {
            change(kind, lo + (fraction * range).round() as u16, cx)
        }),
    )
    .w_full();
    let slider = div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .w(theme::scaled_px(180.))
        .min_w_0()
        .a11y(gpui::Role::Slider, label.to_string())
        .a11y_node(move |n| {
            n.set_numeric_value(f64::from(value));
            n.set_min_numeric_value(f64::from(lo));
            n.set_max_numeric_value(f64::from(hi));
            n.set_numeric_value_step(1.);
        })
        .key_stop()
        .rounded(theme::r_8())
        .on_key_down(move |e: &gpui::KeyDownEvent, _, cx| {
            if e.keystroke.modifiers.modified() {
                return;
            }
            let to = match e.keystroke.key.as_str() {
                "left" | "down" => value - 1,
                "right" | "up" => value + 1,
                "pagedown" => value - 20,
                "pageup" => value + 20,
                "home" => lo,
                "end" => hi,
                _ => return,
            };
            cx.stop_propagation();
            change(kind, to, cx);
        })
        .child(track);
    rows::sub_row(
        label,
        div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(slider)
            .child(
                div()
                    .flex_none()
                    .w(theme::scaled_px(68.))
                    .child(format!("{value} px")),
            )
            .into_any_element(),
    )
}
