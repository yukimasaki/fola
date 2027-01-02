// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::super::{SettingsPanel, Ui, rows};
use crate::{
    assets::Icon,
    components::Switch,
    labs::tabs::{self, Design, Shape},
    theme,
};
use gpui::{AnyElement, App, prelude::*};
use rust_i18n::t;
use std::borrow::Cow;

impl SettingsPanel {
    pub(super) fn window_color_lab(&self, cards: &mut Vec<AnyElement>, ui: &Ui, cx: &App) {
        let lab = tabs::current(cx).window;
        let mode = if theme::is_dark() { t!("settings.theme_dark") } else { t!("settings.theme_light") };
        let title = format!("{} · {mode}", t!("window.color"));
        let switch = Switch::new("lab-window-color", lab.enabled)
            .key_stop()
            .label(title.clone())
            .on_toggle(|on, _, cx| tabs::change(cx, |s| s.window.enabled = on));
        let hint = if tabs::failed(cx) { t!("tablab.error") } else { t!("winlab.hint") };
        let mut rows = vec![rows::card(Icon::Brush, title, Some(hint), switch.into_any_element())];
        if lab.enabled {
            let opacity = lab.opacity.unwrap_or_else(crate::plugins::title::active_opacity);
            let active = t!("winlab.active");
            rows.push(rows::sub_row(active.clone(), rows::range_slider(
                "lab-window-active", active, opacity.min(100), (0, 100, "%"),
                self.window_lab_drag[0].clone(),
                |v, cx| tabs::change(cx, |s| s.window.opacity = Some(v)),
            )));
            let mut options = vec![(None, t!("winlab.same"))];
            options.extend(crate::workspace::tab_tools::palette()
                .map(|(name, color)| (color, Cow::Owned(name))));
            rows.push(rows::sub_row(t!("winlab.color"), rows::choice_with(
                "lab-window-inactive", &options, lab.inactive,
                |color, cx| tabs::change(cx, |s| s.window.inactive = color), None, ui,
            )));
            let inactive = t!("winlab.ratio");
            rows.push(rows::sub_row(inactive.clone(), rows::range_slider(
                "lab-window-ratio", inactive, lab.percent.min(100), (0, 100, "%"),
                self.window_lab_drag[1].clone(),
                |v, cx| tabs::change(cx, |s| s.window.percent = v),
            )));
            rows.push(rows::sub_row(t!("tablab.values"), rows::text_button(
                "lab-window-reset", t!("tablab.restore"), |_, _, cx| {
                    tabs::change(cx, |s| s.window = tabs::WindowTint::default())
                },
            )));
        }
        cards.push(rows::group(None, rows));
    }

    pub(super) fn tab_design_lab(&self, cards: &mut Vec<AnyElement>, cx: &App) {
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
        let palette_label = t!("tablab.glass");
        let palette = Switch::new("lab-tab-glass", d.use_glass)
            .key_stop()
            .label(palette_label.to_string())
            .on_toggle(|on, _, cx| tabs::edit(cx, |d| d.use_glass = on));
        main.push(rows::sub_row(palette_label, palette.into_any_element()));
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

        // Older presets retain their geometry. Only the palette is still under test.
        let fixed = crate::plugins::tab_style::title_strength(
            crate::explorer::tabs_in_title_bar(cx), theme::is_dark(),
        );
        macro_rules! slider {
            ($index:expr, $key:literal, $name:ident, $max:expr) => {{
                let label = t!($key);
                rows::sub_row(
                    label.clone(),
                    rows::range_slider(
                        concat!("lab-tabs-", stringify!($name)),
                        label,
                        d.tone().$name,
                        (0, $max, "%"),
                        self.tab_lab_drag[$index].clone(),
                        |v, cx| tabs::edit(cx, |d| d.tone_mut().$name = v),
                    ),
                )
            }};
        }
        cards.push(rows::group(
            Some(t!("tablab.background")),
            vec![
                if let Some(fixed) = fixed {
                    rows::sub_row(
                        t!("settings.active_tab_strength"),
                        gpui::div()
                            .debug_selector(|| "lab-tabs-active-fixed".to_owned())
                            .child(format!("{fixed}%"))
                            .into_any_element(),
                    )
                } else {
                    slider!(0, "settings.active_tab_strength", active, tabs::Tone::MAX_ACTIVE)
                },
                slider!(1, "tablab.inactive", inactive, 100),
                slider!(2, "tablab.lift", lift, 30),
            ],
        ));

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
                    format!("{name}  ·  {kind}{glass}  {}%{mark}", fixed.unwrap_or(saved.tone().active)),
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
