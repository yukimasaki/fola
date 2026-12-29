// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
use crate::{
    masking::{Config, Rule},
    settings::SettingsStore,
};
use rust_i18n::t;
struct MaskEdit {
    index: usize,
    find: Entity<TextInput>,
    replace: Entity<TextInput>,
    invalid: bool,
}
fn set_mask(cx: &mut gpui::App, change: impl FnOnce(&mut Config)) {
    SettingsStore::global(cx).update(cx, |s, cx| s.update(|s| change(&mut s.masking), cx));
}
impl SettingsPanel {
    pub(super) fn mask_cards(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if profile_id() == "guest" {
            return vec![];
        }
        let store = SettingsStore::global(cx);
        let cfg = &store.read(cx).settings.masking;
        let mut controls = vec![];
        let index = self.profiles.draft.as_ref().map(|d| d.index);
        let start = |i: usize, title: String, find: String, replace: String| {
            Button::new(("mask-edit", i), title)
                .in_row()
                .key_stop()
                .on_click(cx.listener(move |panel, _: &ClickEvent, w, cx| {
                    let mut input = |s: String| {
                        cx.new(|cx| {
                            let mut f = TextInput::new("", cx);
                            f.set_text(s, cx);
                            f
                        })
                    };
                    let draft = MaskEdit {
                        index: i,
                        find: input(find.clone()),
                        replace: input(replace.clone()),
                        invalid: false,
                    };
                    w.focus(
                        &if i < 4 {
                            draft.replace.read(cx).focus_handle(cx)
                        } else {
                            draft.find.read(cx).focus_handle(cx)
                        },
                        cx,
                    );
                    panel.profiles.draft = Some(draft);
                    cx.notify();
                }))
        };
        let row = || div().flex().flex_wrap().gap(theme::s_8()).items_center();
        for i in 0..(4 + cfg.rules.len()) {
            let (title, on, replace) = match i {
                0 => (
                    t!("profile.masking").into_owned(),
                    cfg.enabled,
                    String::new(),
                ),
                1 => (
                    t!("profile.mask_user").into_owned(),
                    cfg.username,
                    cfg.user_label.clone(),
                ),
                2 => (
                    t!("profile.mask_pc").into_owned(),
                    cfg.computer,
                    cfg.pc_label.clone(),
                ),
                3 => (
                    t!("profile.mask_network").into_owned(),
                    cfg.network,
                    cfg.network_label.clone(),
                ),
                _ => (
                    format!("{} · ••••••", i - 3),
                    cfg.rules[i - 4].enabled,
                    cfg.rules[i - 4].replace.clone(),
                ),
            };
            let mut buttons = row();
            if i > 0 && index.is_none() {
                let find = if i >= 4 {
                    cfg.rules[i - 4].find.clone()
                } else {
                    String::new()
                };
                buttons = buttons.child(start(
                    i,
                    t!("profile.edit").into_owned(),
                    find,
                    replace.clone(),
                ));
                if i >= 4 {
                    buttons = buttons.child(
                        Button::new(("mask-delete", i), t!("profile.delete").into_owned())
                            .in_row()
                            .key_stop()
                            .on_click(move |_, _, cx| {
                                set_mask(cx, |c| {
                                    if i - 4 < c.rules.len() {
                                        c.rules.remove(i - 4);
                                    }
                                });
                            }),
                    );
                }
            }
            buttons = buttons.child(
                Switch::new(("mask-toggle", i), on)
                    .key_stop()
                    .label(title.clone())
                    .on_toggle(move |v, _, cx| {
                        set_mask(cx, |c| match i {
                            0 => c.enabled = v,
                            1 => c.username = v,
                            2 => c.computer = v,
                            3 => c.network = v,
                            _ => {
                                if let Some(r) = c.rules.get_mut(i - 4) {
                                    r.enabled = v
                                }
                            }
                        });
                    }),
            );
            let desc = if i == 0 {
                t!("profile.mask_note")
            } else {
                format!(
                    "→ {}",
                    if replace.is_empty() {
                        "••••••"
                    } else {
                        &replace
                    }
                )
                .into()
            };
            controls.push(rows::card(
                Icon::KfUser,
                title,
                Some(desc),
                buttons.into_any_element(),
            ));
            if index == Some(i) {
                controls.push(self.mask_editor(window, cx));
            }
        }
        if index == Some(4 + cfg.rules.len()) {
            controls.push(self.mask_editor(window, cx));
        } else if cfg.rules.len() < 100 && index.is_none() {
            controls.push(rows::card(
                Icon::Settings,
                t!("profile.mask_rule").into_owned(),
                None,
                start(
                    4 + cfg.rules.len(),
                    t!("profile.add").into_owned(),
                    String::new(),
                    String::new(),
                )
                .into_any_element(),
            ));
        }
        vec![rows::group(None, controls)]
    }
    fn mask_editor(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let d = self.profiles.draft.as_ref().unwrap();
        let field_box = |name: String, input: &Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(theme::s_4())
                .child(label(name))
                .child(field(input, window, cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .p(theme::s_12())
            .child(
                div()
                    .flex()
                    .gap(theme::s_8())
                    .when(d.index >= 4, |v| {
                        v.child(field_box(t!("profile.mask_find").into_owned(), &d.find))
                    })
                    .child(field_box(
                        t!("profile.mask_replace").into_owned(),
                        &d.replace,
                    )),
            )
            .when(d.invalid, |v| {
                v.child(t!("profile.invalid_fields").into_owned())
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(theme::s_8())
                    .child(
                        Button::new("mask-cancel", t!("profile.cancel").into_owned()).key_stop().on_click(
                            cx.listener(|p, _: &ClickEvent, _, cx| {
                                p.profiles.draft = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        Button::new("mask-save", t!("profile.save").into_owned())
                            .key_stop()
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|p, _: &ClickEvent, _, cx| {
                                let Some(d) = p.profiles.draft.as_mut() else {
                                    return;
                                };
                                let i = d.index;
                                let find = d.find.read(cx).text().to_string();
                                let replace = d.replace.read(cx).text().trim().to_owned();
                                if (i >= 4 && find.trim().is_empty())
                                    || find.len() > 1024
                                    || replace.len() > 256
                                    || find.chars().chain(replace.chars()).any(char::is_control)
                                {
                                    d.invalid = true;
                                    cx.notify();
                                    return;
                                }
                                p.profiles.draft = None;
                                set_mask(cx, |c| match i {
                                    1 => c.user_label = replace,
                                    2 => c.pc_label = replace,
                                    3 => c.network_label = replace,
                                    _ => {
                                        if let Some(r) = c.rules.get_mut(i - 4) {
                                            r.find = find;
                                            r.replace = replace
                                        } else if c.rules.len() < 100 {
                                            c.rules.push(Rule {
                                                find,
                                                replace,
                                                enabled: true,
                                            })
                                        }
                                    }
                                });
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}
