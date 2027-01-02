// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! General > Settings data. Only explicit Apply writes to the current profile.

use super::{Page, SettingsPanel, registry, rows};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonVariant};
use crate::settings::{
    SettingsStore,
    share::{self, Plan, Scope},
};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Entity, SharedString, Window, div,
    prelude::*,
};
use rust_i18n::t;
use std::borrow::Cow;

pub(super) struct State {
    pub(super) input: Entity<TextInput>,
    scope: Scope,
    note: Option<Note>,
}

enum Note {
    Copied,
    Invalid,
    CannotGenerate,
    Blocked,
    Unchanged(Scope),
    Review { plan: Plan, names: String },
    Applied(Plan),
    Stale,
    Undone,
}

impl State {
    pub(super) fn new(cx: &mut Context<SettingsPanel>) -> Self {
        let input = cx.new(|cx| {
            let mut field = TextInput::new(t!("sharecode.paste").into_owned(), cx).key_stop();
            // More than the decoder limit, so overlong pastes do not get silently accepted.
            field.set_max_len(512);
            field
        });
        Self {
            input,
            scope: Scope::All,
            note: None,
        }
    }
}

fn label(scope: Scope) -> Cow<'static, str> {
    match scope {
        Scope::All => t!("sharecode.all"),
        Scope::Display => t!("sharecode.display"),
        Scope::Tabs => t!("settings.page_tabs_windows"),
        Scope::Preview => t!("pref5.preview"),
        Scope::Operations => t!("settings.page_file_ops"),
    }
}

impl SettingsPanel {
    fn generate_share_code(&mut self, cx: &mut Context<Self>) {
        let store = SettingsStore::global(cx);
        self.share_code.note = Some(
            match share::generate(&store.read(cx).settings, self.share_code.scope) {
                Ok(code) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                    self.share_code.input.update(cx, |field, cx| {
                        field.set_text(code, cx);
                        field.select_all_text(cx);
                    });
                    Note::Copied
                }
                Err(_) => Note::CannotGenerate,
            },
        );
        cx.notify();
    }

    fn review_share_code(&mut self, cx: &mut Context<Self>) {
        let text = self.share_code.input.read(cx).committed_text();
        let store = SettingsStore::global(cx);
        let st = &store.read(cx).settings;
        let review = Plan::review(&text, st);
        if let Ok(plan) = &review {
            // A pasted code defines its own scope, regardless of the last export.
            self.share_code.scope = plan.scope;
        }
        self.share_code.note = Some(match review {
            Err(_) => Note::Invalid,
            Ok(plan) if plan.changed().next().is_none() => Note::Unchanged(plan.scope),
            Ok(plan) => {
                let mut next = st.clone();
                if plan.apply(&mut next, false).is_err() {
                    Note::Invalid
                } else {
                    // Reuse localized names from the settings registry. Do not print paths or commands.
                    let mut titles = Vec::new();
                    for row in registry::ROWS {
                        if let Some(v) = row.value()
                            && (v.differs)(st, &next)
                            && !titles.contains(&row.title)
                        {
                            titles.push(row.title);
                        }
                    }
                    let mut names = titles
                        .iter()
                        .take(6)
                        .map(|key| t!(*key).into_owned())
                        .collect::<Vec<_>>()
                        .join(&t!("settings.reset_names_separator"));
                    if titles.len() > 6 {
                        names.push('…');
                    }
                    Note::Review { plan, names }
                }
            }
        });
        cx.notify();
    }

    fn commit_share_code(&mut self, undo: bool, cx: &mut Context<Self>) {
        let plan = match (undo, self.share_code.note.take()) {
            (false, Some(Note::Review { plan, .. })) | (true, Some(Note::Applied(plan))) => plan,
            (_, note) => {
                self.share_code.note = note;
                return;
            }
        };
        if !undo && SettingsStore::global(cx).read(cx).import_blocked() {
            self.share_code.note = Some(Note::Blocked);
            cx.notify();
            return;
        }
        let mut ok = false;
        rows::set(cx, |st| ok = plan.apply(st, undo).is_ok());
        self.share_code.note = Some(if !ok {
            Note::Stale
        } else if undo {
            Note::Undone
        } else {
            Note::Applied(plan)
        });
        cx.notify();
    }

    pub(super) fn on_share_code_input(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Changed => {
                self.share_code.note = None;
                cx.notify();
            }
            InputEvent::Confirm => {
                self.review_share_code(cx);
                window.focus(&self.focus, cx);
            }
            InputEvent::Cancel => {
                self.share_code.note = None;
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }
}

fn button(
    id: &'static str,
    text: Cow<'static, str>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id, text)
        .variant(if primary {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Standard
        })
        .key_stop()
        .on_click(on_click)
        .into_any_element()
}

fn note_line(note: &Note, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let text = match note {
        Note::Copied => t!("sharecode.copied"),
        Note::Invalid => t!("sharecode.invalid"),
        Note::Blocked => t!("settings.import_blocked"),
        Note::CannotGenerate => t!("sharecode.unsupported"),
        Note::Unchanged(s) => t!("sharecode.same", scope = label(*s)),
        Note::Review { plan, .. } => t!(
            "sharecode.changes",
            scope = label(plan.scope),
            count = plan.changed().count()
        ),
        Note::Applied(_) => t!("sharecode.applied"),
        Note::Stale => t!("sharecode.stale"),
        Note::Undone => t!("backup.undone"),
    }
    .into_owned();
    let error = matches!(note, Note::Invalid | Note::CannotGenerate | Note::Blocked | Note::Stale);
    let text = SharedString::from(text);
    let mut line = div()
        .id("share-code-note")
        .debug_selector(|| "share-code-note".to_owned())
        .a11y_live(
            if error {
                gpui::Role::Alert
            } else {
                gpui::Role::Status
            },
            text.clone(),
        )
        .flex()
        .flex_col()
        .gap(theme::s_6())
        .rounded(theme::r_8())
        .p(theme::s_12())
        .bg(theme::wash())
        .child(
            div()
                .text_size(theme::fs_14())
                .when(error, |d| d.text_color(theme::danger()))
                .child(text),
        );
    match note {
        Note::Review { names, .. } => {
            line = line
                .when(!names.is_empty(), |d| {
                    d.child(
                        div()
                            .text_color(theme::text_muted())
                            .text_size(theme::fs_12())
                            .child(names.clone()),
                    )
                })
                .child(
                    div()
                        .flex()
                        .gap(theme::s_8())
                        .child(button(
                            "share-cancel",
                            t!("confirm.cancel"),
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.share_code.note = None;
                                cx.notify();
                            }),
                        ))
                        .child(button(
                            "share-apply",
                            t!("sharecode.apply"),
                            true,
                            cx.listener(|this, _, _, cx| this.commit_share_code(false, cx)),
                        )),
                );
        }
        Note::Applied(_) => {
            line = line.child(div().flex().child(button(
                "share-undo",
                t!("backup.undo"),
                false,
                cx.listener(|this, _, _, cx| this.commit_share_code(true, cx)),
            )))
        }
        _ => {}
    }
    line.into_any_element()
}

pub(super) fn card(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let state = &p.panel.share_code;
    let view = cx.entity().downgrade();
    let scope = rows::choice_with(
        "share-scope",
        &Scope::LIST.map(|s| (s, label(s))),
        state.scope,
        move |s, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.share_code.scope == s {
                    return;
                }
                this.share_code.scope = s;
                if matches!(this.share_code.note, Some(Note::Copied)) {
                    this.share_code.input.update(cx, |f, cx| f.set_text("", cx));
                }
                // Never leave Apply available under a different scope label.
                if !matches!(this.share_code.note, Some(Note::Applied(_))) {
                    this.share_code.note = None;
                }
                cx.notify();
            });
        },
        None,
        p.ui,
    );
    let body = div()
        .flex()
        .flex_col()
        .gap(theme::s_12())
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(theme::s_8())
                .when(crate::a11y::active(), |d| {
                    d.child(crate::a11y::label_scope(t!("sharecode.title").into_owned().into()))
                })
                .child(scope)
                .when(crate::a11y::active(), |d| d.child(crate::a11y::end_label_scope()))
                .child(button(
                    "share-generate",
                    t!("sharecode.generate"),
                    true,
                    cx.listener(|this, _, _, cx| this.generate_share_code(cx)),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(
                    crate::components::field(&state.input, p.window, cx)
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "share-input".to_owned()),
                )
                .child(button(
                    "share-review",
                    t!("sharecode.review"),
                    false,
                    cx.listener(|this, _, _, cx| this.review_share_code(cx)),
                )),
        )
        .children(state.note.as_ref().map(|note| note_line(note, cx)));
    rows::expander(
        "share-code",
        Icon::Link,
        t!("sharecode.title"),
        t!("sharecode.desc"),
        div().into_any_element(),
        p.panel.expanded.contains("share-code"),
        body.into_any_element(),
        cx,
    )
}
