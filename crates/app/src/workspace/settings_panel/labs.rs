// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::{SettingsPanel, rows};
use crate::{assets::Icon, components::Switch, labs, theme};
use gpui::{AnyElement, Context, div, prelude::*};
use rust_i18n::t;

mod tab_design;

impl SettingsPanel {
    pub(super) fn labs_cards(
        &self,
        window: &gpui::Window,
        ui: &super::Ui,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let busy = labs::busy();
        let title = div()
            .map(theme::type_page_title)
            .child(t!("labs.page").into_owned());
        let header = rows::card(
            Icon::Bolt,
            t!("labs.dev").into_owned(),
            Some(t!("labs.note")),
            rows::text_button("labs-reload", t!("labs.reload"), |_, _, cx| {
                labs::reload(cx)
            }),
        );
        let mut cards = vec![title.into_any_element(), rows::group(None, vec![header])];
        #[cfg(windows)]
        {
            let limits = (2u8..=8).map(|n| (n, std::borrow::Cow::Owned(n.to_string()))).collect::<Vec<_>>();
            cards.push(rows::group(None, vec![rows::card(
                Icon::Pin,
                t!("labs.pin_limit").into_owned(),
                Some(t!("labs.pin_limit_hint")),
                rows::choice_with("labs-pin-limit", &limits, labs::tabs::pin_limit(cx),
                    labs::tabs::set_pin_limit, None, ui),
            )]));
        }
        self.window_color_lab(&mut cards, ui, cx);
        self.tab_design_lab(&mut cards, cx);
        #[cfg(windows)]
        {
            use crate::platform::sys::video_labs as engine;
            cards.push(rows::group(
                None,
                vec![rows::card(
                    Icon::Settings,
                    t!("labs.video").into_owned(),
                    Some(t!("labs.video_hint")),
                    rows::text_button("labs-video-engine", engine::selected(), |_, _, cx| {
                        if let Err(error) = engine::cycle() {
                            log::warn!("video engine: {error}");
                        }
                        cx.set_global(crate::labs::SettingsChanged);
                    }),
                )],
            ));
            if engine::selected() == "libde265" {
                let scaled = Switch::new("labs-video-scale", engine::preview_scaling())
                    .key_stop()
                    .label(t!("labs.video_scale").into_owned())
                    .on_toggle(|value, _, cx| {
                        if let Err(e) = engine::set_preview_scaling(value) {
                            log::warn!("video scaling: {e}");
                        }
                        cx.set_global(crate::labs::SettingsChanged);
                    });
                cards.push(rows::group(
                    None,
                    vec![rows::card(
                        Icon::Settings,
                        t!("labs.video_scale").into_owned(),
                        Some(t!("labs.video_scale_hint")),
                        scaled.into_any_element(),
                    )],
                ));
            }
        }
        #[cfg(feature="labs")]
        {
            use crate::tab_transfer::tuning;
            let demo = Switch::new("labs-transfer-demo", tuning::enabled(cx))
                .key_stop()
                .label(t!("labs.transfer").into_owned())
                .on_toggle(|v, _, cx| tuning::toggle(v, cx));
            let invalid = cx.try_global::<tuning::Tuning>().is_some_and(|s|s.invalid);
            cards.push(rows::group(None,vec![
                rows::card(Icon::Bolt,t!("labs.transfer").into_owned(),Some(t!("labs.transfer_hint")),demo.into_any_element()),
                rows::card(Icon::Settings,"transfer-animation.toml".to_owned(),
                    invalid.then(||t!("labs.transfer_error")),
                    rows::text_button("labs-edit-transfer", t!("labs.transfer_edit"), |_,_,cx|tuning::edit(cx))),
            ]));
        }
        let perf = Switch::new("labs-perf", labs::perf::enabled())
            .key_stop()
            .label(t!("tools.perf").into_owned())
            .on_toggle(|v, _, cx| {
                labs::perf::toggle(v);
                cx.set_global(crate::labs::SettingsChanged);
            });
        cards.push(rows::group(
            None,
            vec![rows::card(
                Icon::Bolt,
                t!("tools.perf").into_owned(),
                None,
                perf.into_any_element(),
            )],
        ));
        for line in labs::perf::report() {
            cards.push(
                div()
                    .text_size(theme::fs_13())
                    .child(line)
                    .into_any_element(),
            );
        }
        if labs::view(|r|r.columns.iter().any(|c|c.id=="tags")) { Self::import_controls(&mut cards,busy); }
        use crate::explorer::labs_media as media;
        let mut options = Vec::new();
        for (i, id) in media::FIELDS.into_iter().enumerate() {
            let name = media::title(id);
            let control = Switch::new(("labs-media", i), media::on(id))
                .key_stop()
                .label(name.clone())
                .disabled(busy)
                .on_toggle(move |v, _, cx| labs::toggle(id.into(), v, cx));
            let example = match id {
                media::DIM => "width:>=3840   height:>=2160   resolution:1920x1080",
                media::TIME => "duration:>30m",
                media::RATIO => "ratio:16:9",
                _ => "codec:H.265   codec:HEVC",
            };
            options.push(rows::card(
                Icon::Settings,
                name,
                Some(example.into()),
                control.into_any_element(),
            ));
        }
        cards.push(
            div()
                .text_size(theme::fs_13())
                .child(t!("labs.media_note").into_owned())
                .into_any_element(),
        );
        cards.push(rows::group(None, options));
        labs::view(|runtime| {
            let mut rows = Vec::new();
            for (i, id) in runtime.plugins.iter().enumerate() {
                let name = runtime
                    .columns
                    .iter()
                    .find(|c| &c.id == id)
                    .map(|c| c.title())
                    .unwrap_or_else(|| {
                        if id == "tags" {
                            t!("labs.tags").into_owned()
                        } else if id == "star-rating" {
                            t!("plugins.ratings").into_owned()
                        } else {
                            id.clone()
                        }
                    });
                let on = runtime.enabled(id);
                let key = id.clone();
                let control = Switch::new(("labs-enable", i), on)
                    .key_stop()
                    .label(name.clone())
                    .disabled(busy)
                    .on_toggle(move |value, _, cx| labs::toggle(key.clone(), value, cx));
                rows.push(rows::card(
                    Icon::Settings,
                    name,
                    Some(format!("{id} / main.rhai").into()),
                    control.into_any_element(),
                ));
            }
            if !rows.is_empty() {
                cards.push(rows::group(None, rows));
            }
            for e in &runtime.errors {
                cards.push(
                    div()
                        .text_size(theme::fs_13())
                        .child(format!("{}  {e}", t!("labs.retry")))
                        .into_any_element(),
                );
            }
        });
        if labs::view(|r| r.columns.iter().any(|c| c.id == "tags")) {
            let input = self.labs_tag.clone();
            let labels = labs::labels();
            let mut form = div()
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .child(t!("labs.taghelp").into_owned())
                .child(crate::components::field(&input, window, cx));
            form = form.child(rows::text_button(
                "labs-add",
                t!("labs.add"),
                move |_, _, cx| {
                    let name = input.read(cx).text().trim().to_owned();
                    if !labs::busy()
                        && !name.is_empty()
                        && name.chars().count() <= 32
                        && labs::labels().len() < 32
                    {
                        labs::label(name, true, cx);
                        input.update(cx, |field, cx| field.set_text("", cx));
                    }
                },
            ));
            for (i, name) in labels.into_iter().enumerate() {
                let mut line = div().flex().justify_between().child(name.clone());
                if labs::unused(&name) {
                    line = line.child(
                        div()
                            .id(("labs-label", i))
                            .cursor_pointer()
                            .child("×")
                            .on_click(move |_, _, cx| labs::label(name.clone(), false, cx)),
                    );
                }
                form = form.child(line);
            }
            cards.push(form.into_any_element());
        }
        cards.push(
            div()
                .text_color(theme::text_muted())
                .text_size(theme::fs_12())
                .child(crate::place_names::path_caption(labs::directory().join("plugins").display().to_string()))
                .into_any_element(),
        );
        cards
    }
}
