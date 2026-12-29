// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::{SettingsPanel, rows};
use crate::{
    assets::Icon,
    components::{Button, Switch},
    settings::{Settings, SettingsStore},
    tab_book::Rule,
    theme,
};
use gpui::{AnyElement, App, Context, div, prelude::*};
use rust_i18n::t;

fn edit(cx: &mut App, apply: impl FnOnce(&mut Settings)) {
    SettingsStore::global(cx).update(cx, |s, cx| s.update(apply, cx));
}

fn pick(include: bool, window: &gpui::Window, cx: &mut App) {
    crate::pick_file::folders(
        window,
        true,
        t!("book.add").into_owned(),
        cx,
        move |paths, cx| {
            let recursive = SettingsStore::global(cx)
                .read(cx)
                .settings
                .history_policy
                .recursive;
            let purge = SettingsStore::global(cx)
                .read(cx)
                .settings
                .history_policy
                .purge_old;
            crate::tab_book::add_rules(
                cx,
                paths.into_iter().map(|path| Rule {
                    path,
                    recursive,
                    include,
                }),
                purge,
            );
        },
    );
}

impl SettingsPanel {
    pub(super) fn history_cards(&self, section: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let store = SettingsStore::global(cx);
        let s = &store.read(cx).settings;
        let p = &s.history_policy;
        let mut cards = Vec::new();
        let mut controls = Vec::new();
        if section == 0 {
            for (i, (name, on)) in [
                (t!("hist.files"), p.files),
                (t!("hist.folders"), s.remember_folders),
                (t!("hist.tabs"), p.tabs),
            ]
            .into_iter()
            .enumerate()
            {
                let switch = Switch::new(("history-enabled", i), on)
                    .key_stop()
                    .label(name.to_string())
                    .on_toggle(move |v, _, cx| {
                        edit(cx, |s| match i {
                            0 => s.history_policy.files = v,
                            1 => s.remember_folders = v,
                            _ => s.history_policy.tabs = v,
                        })
                    });
                controls.push(rows::card(
                    Icon::History,
                    name.into_owned(),
                    None,
                    switch.into_any_element(),
                ));
            }
        }
        for (i, (name, value, min, max)) in [
            (t!("hist.limit"), s.history_limit, 1, 50),
            (t!("book.closed"), p.windows, 0, 100),
            (t!("book.auto"), p.generations, 0, 50),
            (t!("book.minutes"), p.minutes, 1, 60),
        ]
        .into_iter()
        .enumerate()
        {
            if section != usize::from(i != 0) {
                continue;
            }
            let step = |up: bool| {
                Button::new(
                    ("history-step", 2 * i + usize::from(up)),
                    if up { "+" } else { "−" },
                )
                .in_row()
                .key_stop()
                .on_click(move |_, _, cx| {
                    edit(cx, |s| {
                        let v = match i {
                            0 => &mut s.history_limit,
                            1 => &mut s.history_policy.windows,
                            2 => &mut s.history_policy.generations,
                            _ => &mut s.history_policy.minutes,
                        };
                        *v = if up {
                            v.saturating_add(1)
                        } else {
                            v.saturating_sub(1)
                        }
                        .clamp(min, max);
                    });
                })
            };
            controls.push(rows::card(
                Icon::History,
                name.into_owned(),
                (min == 0).then(|| t!("book.zero")),
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .child(step(false))
                    .child(value.to_string())
                    .child(step(true))
                    .into_any_element(),
            ));
        }
        if section != 2 {
            return vec![rows::group(None, controls)];
        }
        controls.push(rows::card(
            Icon::Folder,
            t!("book.recursive"),
            Some(t!("book.add")),
            Switch::new("recursive-default", p.recursive)
                .key_stop()
                .label(t!("book.recursive").into_owned())
                .on_toggle(|v, _, cx| edit(cx, |s| s.history_policy.recursive = v))
                .into_any_element(),
        ));
        cards.push(rows::group(None, controls));
        cards.push(rows::group(
            None,
            vec![rows::card(
                Icon::History,
                t!("book.purge"),
                Some(t!("book.priority")),
                Switch::new("history-purge", p.purge_old)
                    .key_stop()
                    .label(t!("book.purge").into_owned())
                    .on_toggle(|v, _, cx| edit(cx, |s| s.history_policy.purge_old = v))
                    .into_any_element(),
            )],
        ));
        for include in [false, true] {
            let name = if include {
                t!("book.include")
            } else {
                t!("book.exclude")
            };
            let mut list = vec![rows::card(
                Icon::Folder,
                name.into_owned(),
                None,
                rows::text_button(
                    if include {
                        "allow-history"
                    } else {
                        "exclude-history"
                    },
                    t!("book.add"),
                    move |_, w, cx| pick(include, w, cx),
                ),
            )];
            for (ix, r) in p
                .rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.include == include)
            {
                let path = r.path.clone();
                let target = path.clone();
                let buttons = div()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .child(
                        Switch::new(("history-recursive", ix), r.recursive)
                            .key_stop()
                            .label(t!("book.recursive").into_owned())
                            .on_toggle(move |v, _, cx| {
                                edit(cx, |s| {
                                    if let Some(r) =
                                        s.history_policy.rules.iter_mut().find(|r| r.path == target)
                                    {
                                        r.recursive = v;
                                    }
                                });
                            }),
                    )
                    .child(
                        Button::new(("remove-rule", ix), t!("hist.remove").into_owned())
                            .in_row()
                            .key_stop()
                            .on_click(move |_, _, cx| {
                                edit(cx, |s| s.history_policy.rules.retain(|r| r.path != path))
                            }),
                    );
                list.push(rows::card(
                    Icon::Folder,
                    crate::place_names::path_caption(r.path.display().to_string()),
                    Some(t!("book.recursive")),
                    buttons.into_any_element(),
                ));
            }
            cards.push(rows::group(None, list));
        }
        cards
    }
}
