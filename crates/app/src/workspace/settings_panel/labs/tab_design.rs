// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::{SettingsPanel, Ui, rows};
use crate::{
    assets::Icon,
    components::Switch,
    labs::tabs::{self, Accent, Align, Design, Shape},
    theme,
};
use gpui::{AnyElement, App, prelude::*};
use rust_i18n::t;
use std::borrow::Cow;

fn choice<T: Copy + PartialEq + 'static>(
    ui: &Ui,
    id: &'static str,
    title: Cow<'static, str>,
    options: &[(T, Cow<'static, str>)],
    current: T,
    pick: fn(&mut Design, T),
) -> AnyElement {
    rows::sub_row(
        title,
        rows::choice_with(
            id,
            options,
            current,
            move |value, cx| tabs::edit(cx, |d| pick(d, value)),
            None,
            ui,
        ),
    )
}

impl SettingsPanel {
    pub(super) fn tab_design_lab(&self, cards: &mut Vec<AnyElement>, ui: &Ui, cx: &App) {
        let state = tabs::current(cx);
        let d = state.draft;
        let mode = if theme::is_dark() {
            t!("settings.theme_dark")
        } else {
            t!("settings.theme_light")
        };
        let title = format!("{} · {mode}", t!("tablab.title"));
        let switch = Switch::new("lab-tabs", state.enabled)
            .key_stop()
            .label(title.clone())
            .on_toggle(|on, _, cx| tabs::change(cx, |s| s.enabled = on));
        let hint = if tabs::failed(cx) {
            t!("tablab.error")
        } else {
            t!("tablab.hint")
        };
        let header = rows::card(Icon::TabsSide, title, Some(hint), switch.into_any_element());
        let mut main = vec![header];
        if !state.enabled {
            cards.push(rows::group(None, main));
            return;
        }
        let shape = [
            (Shape::Card, t!("settings.tab_card")),
            (Shape::Hanging, t!("tablab.hanging")),
            (Shape::Flat, t!("tablab.flat")),
        ];
        main.push(choice(
            ui,
            "lab-shape",
            t!("tablab.shape"),
            &shape,
            d.shape,
            Design::shape,
        ));
        let palette_label = t!("tablab.glass");
        let palette = Switch::new("lab-tab-glass", d.use_glass)
            .key_stop()
            .label(palette_label.to_string())
            .on_toggle(|on, _, cx| tabs::edit(cx, |d| d.use_glass = on));
        main.push(rows::sub_row(palette_label, palette.into_any_element()));
        main.push(choice(
            ui,
            "lab-align",
            t!("tablab.align"),
            &[
                (Align::Top, t!("tablab.top")),
                (Align::Bottom, t!("tablab.bottom")),
                (Align::Independent, t!("tablab.independent")),
            ],
            d.align,
            |d, v| d.align = v,
        ));
        main.push(choice(
            ui,
            "lab-direction",
            t!("tablab.direction"),
            &[(false, t!("tablab.down")), (true, t!("tablab.up"))],
            d.reverse,
            |d, v| d.reverse = v,
        ));
        let copy = rows::text_button("lab-copy", t!("menu.copy"), move |_, _, cx| {
            if let Ok(json) = serde_json::to_string_pretty(&d) {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(json));
            }
        });
        let restore = rows::text_button("lab-restore", t!("tablab.restore"), |_, _, cx| {
            tabs::change(cx, |s| {
                s.enabled = false;
                s.draft = Design::default();
            });
        });
        main.push(rows::sub_row(
            t!("tablab.values"),
            rows::two_controls(copy, theme::s_8(), restore),
        ));
        cards.push(rows::group(None, main));

        macro_rules! slider {
            ($index:expr, $key:literal, $name:ident, $min:expr, $max:expr, $unit:literal $(, $read:ident, $edit:ident)?) => {{
                let label = t!($key);
                rows::sub_row(
                    label.clone(),
                    rows::range_slider(
                        concat!("lab-tabs-", stringify!($name)),
                        label,
                        d.$($read().)?$name,
                        ($min, $max, $unit),
                        self.tab_lab_drag[$index].clone(),
                        |v, cx| tabs::edit(cx, |d| d.$($edit().)?$name = v),
                    ),
                )
            }};
        }
        cards.push(rows::group(
            Some(t!("tablab.background")),
            vec![
                slider!(
                    0,
                    "settings.active_tab_strength",
                    active,
                    0,
                    100,
                    "%",
                    tone,
                    tone_mut
                ),
                slider!(1, "tablab.inactive", inactive, 0, 100, "%", tone, tone_mut),
                slider!(2, "tablab.lift", lift, 0, 30, "%", tone, tone_mut),
                choice(
                    ui,
                    "lab-accent",
                    t!("tablab.accent"),
                    &[
                        (Accent::Top, t!("tablab.leading")),
                        (Accent::Bottom, t!("tablab.bottom")),
                        (Accent::None, t!("settings.value_none")),
                    ],
                    d.accent,
                    |d, v| d.accent = v,
                ),
                slider!(3, "tablab.thickness", thickness, 1, 6, " px"),
            ],
        ));
        cards.push(rows::group(
            Some(t!("tablab.size")),
            vec![
                slider!(4, "tablab.upper", top, 0, 16, " px"),
                slider!(5, "tablab.lower", bottom, 0, 16, " px"),
                slider!(6, "tablab.height", height, 26, 48, " px"),
                slider!(7, "tablab.gap", gap, 0, 20, " px"),
                slider!(8, "tablab.rows", row_gap, 0, 20, " px"),
            ],
        ));

        let mut borders = vec![];
        for (i, label) in [
            t!("tablab.top"),
            t!("tablab.right"),
            t!("tablab.bottom"),
            t!("tablab.left"),
        ]
        .into_iter()
        .enumerate()
        {
            let toggle = Switch::new(("lab-tab-edge", i), d.edges[i])
                .key_stop()
                .label(label.to_string())
                .on_toggle(move |on, _, cx| tabs::edit(cx, |d| d.edges[i] = on));
            borders.push(rows::sub_row(label, toggle.into_any_element()));
        }
        borders.extend([
            slider!(9, "tablab.stroke", stroke, 0, 4, " px"),
            slider!(10, "tablab.opacity", opacity, 0, 100, "%"),
            slider!(11, "tablab.shadow", shadow, 0, 60, "%", tone, tone_mut),
            slider!(12, "tablab.blur", blur, 0, 16, " px", tone, tone_mut),
        ]);
        cards.push(rows::group(Some(t!("tablab.edges")), borders));

        let mut slots = Vec::new();
        for (i, (save_id, apply_id)) in [
            ("lab-save-a", "lab-use-a"),
            ("lab-save-b", "lab-use-b"),
            ("lab-save-c", "lab-use-c"),
        ]
        .into_iter()
        .enumerate()
        {
            let name = ["A", "B", "C"][i];
            let saved = state.slots[i];
            let save = rows::text_button(
                save_id,
                if saved.is_some() {
                    t!("tablab.overwrite")
                } else {
                    t!("tablab.save")
                },
                move |_, _, cx| tabs::change(cx, |s| s.slots[i] = Some(s.draft)),
            );
            let (label, actions) = if let Some(saved) = saved {
                let kind = &shape.iter().find(|(k, _)| *k == saved.shape).unwrap().1;
                let mark = if saved == d { "  ✓" } else { "" };
                let glass = if saved.use_glass {
                    format!(" · {}", t!("tablab.glass"))
                } else {
                    String::new()
                };
                let apply = rows::text_button(apply_id, t!("tablab.use"), move |_, _, cx| {
                    tabs::edit(cx, |d| *d = saved)
                });
                (
                    format!("{name}  ·  {kind}{glass}  {}%{mark}", saved.tone().active),
                    rows::two_controls(apply, theme::s_8(), save),
                )
            } else {
                (name.to_owned(), save)
            };
            slots.push(rows::sub_row(Cow::Owned(label), actions));
        }
        cards.push(rows::group(Some(t!("tablab.presets")), slots));
    }
}
