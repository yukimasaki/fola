// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::{SettingsPanel, rows};
use crate::{assets::Icon, components::Switch, labs, theme};
use gpui::{AnyElement, Context, div, prelude::*};
use rust_i18n::t;

impl SettingsPanel {
    pub(super) fn rating_cards(
        &self,
        window: &gpui::Window,
        ui: &super::Ui,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let busy = labs::busy();
        let title = div()
            .map(theme::type_page_title)
            .child(t!("plugins.ratings").into_owned());
        let store = crate::settings::SettingsStore::global(cx);
        let active = crate::plugins::RATINGS.enabled(&store.read(cx).settings);
        let switch = Switch::new("ratings-active", active)
            .key_stop()
            .disabled(busy)
            .label(t!("plugins.ratings").into_owned())
            .on_toggle(|v, _, cx| {
                crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
                    s.update(|s| crate::plugins::RATINGS.set(s, v), cx)
                })
            });
        let mut cards = vec![
            title.into_any_element(),
            rows::group(
                None,
                vec![rows::card(
                    Icon::Settings,
                    t!("plugins.ratings").into_owned(),
                    Some(t!("plugins.ratings_desc")),
                    switch.into_any_element(),
                )],
            ),
        ];
        if labs::view(|r| !r.errors.is_empty()) {
            cards.push(rows::text_button(
                "retry-rating",
                t!("ratings.retry"),
                |_, _, cx| labs::reload(cx),
            ));
        }
        if !active {
            return cards;
        }
        if let Some(o) = labs::rating::options() {
            let kinds = [
                t!("filter.type_image"),
                t!("filter.type_video"),
                t!("filter.type_audio"),
                t!("filter.type_folder"),
                t!("ratings.books"),
                t!("filter.type_document"),
                t!("group.other"),
            ];
            let mut targets = Vec::new();
            for (i, name) in kinds.into_iter().enumerate() {
                let control = Switch::new(("rating-kind", i), o.kinds[i])
                    .key_stop()
                    .label(name.to_string())
                    .disabled(busy)
                    .on_toggle(move |on, _, cx| labs::rating::change(cx, move |o| o.kinds[i] = on));
                targets.push(rows::card(
                    Icon::Settings,
                    name.into_owned(),
                    None,
                    control.into_any_element(),
                ));
            }
            let input = self.labs_extensions.clone();
            targets.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    .pl(rows::under_title())
                    .pr(theme::s_16())
                    .py(theme::s_12())
                    .child(t!("ratings.rules").into_owned())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::s_8())
                            .child(div().flex_1().min_w_0().child(crate::components::field(&input, window, cx)))
                            .child(rows::text_button(
                                "rating-save",
                                t!("profile.save"),
                                move |_, _, cx| {
                                    let text = input.read(cx).text().trim().to_owned();
                                    if !labs::busy() {
                                        labs::rating::change(cx, move |o| o.extensions = text);
                                    }
                                },
                            )),
                    )
                    .into_any_element(),
            );
            cards.push(rows::group(Some(t!("ratings.targets")), targets));
            let mode = rows::choice(
                "rating-mode",
                &[
                    (0u8, t!("ratings.always")),
                    (1, t!("ratings.eligible")),
                    (2, t!("ratings.rated")),
                    (3, t!("ratings.never")),
                ],
                crate::prefs::rating_mode(),
                |s, v| {
                    s.show_rating = v != 3;
                    s.rating_auto = if v == 3 { 0 } else { v };
                },
                ui,
            );
            let mut controls = vec![rows::card(
                Icon::Settings,
                t!("ratings.column").into_owned(),
                None,
                mode,
            )];
            for (i, (name, on)) in [
                (t!("ratings.empty"), o.empty),
                (t!("ratings.click"), o.click),
                (t!("ratings.stars"), o.preview),
                (t!("ratings.keys"), o.keys),
            ]
            .into_iter()
            .enumerate()
            {
                let control = Switch::new(("rating-option", i), on)
                    .key_stop()
                    .label(name.to_string())
                    .disabled(busy)
                    .on_toggle(move |v, _, cx| {
                        labs::rating::change(cx, move |o| match i {
                            0 => o.empty = v,
                            1 => o.click = v,
                            2 => o.preview = v,
                            _ => o.keys = v,
                        })
                    });
                controls.push(rows::card(
                    Icon::Settings,
                    name.into_owned(),
                    None,
                    control.into_any_element(),
                ));
            }
            cards.push(rows::group(Some(t!("plugins.ratings")), controls));
        }
        #[cfg(windows)]
        if labs::view(|r| r.columns.iter().any(|col| col.id == "star-rating")) {
            let sync = Switch::new("labs-write", labs::windows::allowed())
                .key_stop()
                .label(t!("ratings.write").into_owned())
                .disabled(busy)
                .on_toggle(|v, _, cx| labs::windows::enable(v, cx));
            cards.push(rows::group(
                None,
                vec![rows::card(
                    Icon::Settings,
                    t!("ratings.write").into_owned(),
                    Some(t!("ratings.push")),
                    sync.into_any_element(),
                )],
            ));
        }
        Self::import_controls(&mut cards, busy);
        cards
    }
    pub(super) fn import_controls(cards: &mut Vec<AnyElement>, busy: bool) {
        #[cfg(windows)]
        if labs::windows::batch::enabled() {
            use labs::windows::batch;
            let mut imports = Vec::new();
            let status = batch::status();
            let title = labs::import_title().into_owned();
            let detail = match status {
                Some(s) => format!("{} · {s}", labs::import_hint()),
                None => labs::import_hint().into_owned(),
            };
            let action = if batch::active() {
                rows::text_button("labs-import-stop", t!("ratings.import_stop"), |_, _, _| {
                    batch::stop()
                })
            } else {
                super::rows::needs(
                    !busy,
                    rows::text_button("labs-import", t!("ratings.import_direct"), |_, w, cx| {
                        pick_import(false, w, cx)
                    }),
                )
            };
            imports.push(rows::card(Icon::Folder, title, Some(detail.into()), action));
            if !batch::active() {
                imports.push(super::rows::needs(
                    !busy,
                    rows::card(
                        Icon::Folder,
                        t!("ratings.import_tree"),
                        None,
                        rows::text_button("labs-tree", labs::import_title(), |_, w, cx| {
                            pick_import(true, w, cx)
                        }),
                    ),
                ));
            }
            cards.push(rows::group(None, imports));
        }
    }
}
#[cfg(windows)]
fn pick_import(recursive: bool, window: &gpui::Window, cx: &mut gpui::App) {
    crate::pick_file::folders(
        window,
        true,
        labs::import_title().into_owned(),
        cx,
        move |paths, cx| {
            labs::windows::batch::start(
                paths.into_iter().map(|p| (p, true)).collect(),
                recursive,
                None,
                cx,
            )
        },
    );
}
