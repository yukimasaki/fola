// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-window title highlight. Changing the local color never changes the theme accent.
use std::borrow::Cow;
use std::rc::Rc;

use gpui::{AnyElement, App, Context, Entity, Focusable as _, Window, div, prelude::*};
use rust_i18n::t;

use super::super::rows::{choice, expander, set};
use super::super::{Page, SettingsPanel};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::keynav::KeyStop as _;
use crate::settings::{Accent, SettingsStore, TitleStyle};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

pub(in crate::workspace::settings_panel) fn modes() -> [(TitleStyle, Cow<'static, str>); 4] {
    [
        (TitleStyle::Off, t!("settings.title_off")),
        (TitleStyle::Fill, t!("settings.title_fill")),
        (TitleStyle::Line, t!("settings.title_line")),
        (TitleStyle::Both, t!("settings.title_both")),
    ]
}

fn line(label: Cow<'static, str>, control: AnyElement) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme::s_8())
        .when(crate::a11y::active(), |d| {
            d.child(crate::a11y::label_scope(label.to_string().into()))
        })
        .child(label.into_owned())
        .child(control)
        .when(crate::a11y::active(), |d| {
            d.child(crate::a11y::end_label_scope())
        })
}

pub(in crate::workspace::settings_panel) fn card(
    p: &Page<'_>,
    cx: &mut Context<SettingsPanel>,
) -> AnyElement {
    let look = p.s.title_highlight;
    let styles = modes();
    let summary = div()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(super::super::registry::label_of(&styles, &look.style).into_owned());
    let color = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s_8())
        .child(
            div()
                .size(theme::s_16())
                .rounded(theme::r_4())
                .bg(look.ink())
                .border_1()
                .border_color(theme::line()),
        )
        .child(choice(
            "title-color-mode",
            &[(false, t!("tint.accent")), (true, t!("settings.custom"))],
            look.custom,
            |s, v| s.title_highlight.custom = v,
            p.ui,
        ))
        .when(look.custom, |d| {
            d.child(
                crate::components::field(&p.panel.title_color_input, p.window, cx)
                    .debug_selector(|| "title-color-code".to_owned())
                    .w(theme::scaled_px(112.)),
            )
        });
    let widths = [1u8, 2, 3, 4, 5].map(|n| (n, Cow::Owned(format!("{n} px"))));
    let body = div()
        .flex()
        .flex_col()
        .gap(theme::s_12())
        .child(line(
            t!("settings.title_style"),
            choice(
                "title-style",
                &styles,
                look.style,
                |s, v| s.title_highlight.style = v,
                p.ui,
            ),
        ))
        .when(look.style != TitleStyle::Off, |d| {
            d.child(line(t!("settings.title_color"), color.into_any_element()))
        })
        .when(
            matches!(look.style, TitleStyle::Fill | TitleStyle::Both),
            |d| d.child(line(t!("settings.title_opacity"), strength(p))),
        )
        .when(
            matches!(look.style, TitleStyle::Line | TitleStyle::Both),
            |d| {
                d.child(line(
                    t!("settings.title_thickness"),
                    choice(
                        "title-thickness",
                        &widths,
                        look.thickness.clamp(1, 5),
                        |s, v| s.title_highlight.thickness = v,
                        p.ui,
                    ),
                ))
            },
        );
    expander(
        "title-highlight",
        Icon::Accent,
        t!("settings.title_highlight"),
        t!("settings.title_desc"),
        summary.into_any_element(),
        p.panel.expanded.contains("title-highlight"),
        body.into_any_element(),
        cx,
    )
}

fn set_strength(value: u8, cx: &mut App) {
    let value = value.min(100);
    if SettingsStore::global(cx)
        .read(cx)
        .settings
        .title_highlight
        .opacity
        != value
    {
        set(cx, |s| s.title_highlight.opacity = value);
    }
}

fn strength(p: &Page<'_>) -> AnyElement {
    let value = p.s.title_highlight.opacity.min(100);
    let track = crate::slider::slider(
        f32::from(value) / 100.,
        Rc::clone(&p.panel.title_strength_drag),
        Rc::new(|fraction, _, cx| set_strength((fraction * 100.).round() as u8, cx)),
    )
    .w(theme::scaled_px(180.));
    let slider = div()
        .id("title-strength")
        .debug_selector(|| "title-strength".to_owned())
        .a11y(
            gpui::Role::Slider,
            t!("settings.title_opacity").into_owned(),
        )
        .a11y_node(move |node| {
            node.set_numeric_value(f64::from(value));
            node.set_min_numeric_value(0.);
            node.set_max_numeric_value(100.);
            node.set_numeric_value_step(1.);
        })
        .key_stop()
        .rounded(theme::r_8())
        .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.modifiers.modified() {
                return;
            }
            let to = match event.keystroke.key.as_str() {
                "left" | "down" => value.saturating_sub(1),
                "right" | "up" => value + 1,
                "pagedown" => value.saturating_sub(10),
                "pageup" => value + 10,
                "home" => 0,
                "end" => 100,
                _ => return,
            };
            cx.stop_propagation();
            set_strength(to, cx);
        })
        .child(track);
    div()
        .flex()
        .items_center()
        .gap(theme::s_12())
        .child(slider)
        .child(div().w(theme::scaled_px(48.)).child(format!("{value}%")))
        .into_any_element()
}

impl SettingsPanel {
    pub(in crate::workspace::settings_panel) fn on_title_color(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = input.read(cx).committed_text();
        if *event != InputEvent::Cancel
            && (text.trim().trim_start_matches('#').len() == 6 || *event == InputEvent::Confirm)
            && let Some(color) = Accent::parse_hex(&text)
        {
            set(cx, |s| s.title_highlight.color = color);
        }
        if matches!(event, InputEvent::Confirm | InputEvent::Cancel) {
            window.focus(&self.focus, cx);
            self.sync_title_color(window, cx);
        }
    }

    pub(in crate::workspace::settings_panel) fn sync_title_color(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.title_color_input.focus_handle(cx).is_focused(window) {
            let text = Accent::hex(
                SettingsStore::global(cx)
                    .read(cx)
                    .settings
                    .title_highlight
                    .color,
            );
            self.title_color_input.update(cx, |input, cx| {
                if input.text() != text {
                    input.set_text(text, cx);
                }
            });
        }
    }
}
