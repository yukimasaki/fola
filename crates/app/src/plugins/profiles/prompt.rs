// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Profile changes are owned by the window that requested them. Never open
//! a second native window for file operations.
use crate::components::{Button, ButtonVariant, Dialog, DialogWidth};
use crate::theme;
use gpui::{
    ClickEvent, Context, FocusHandle, KeyDownEvent, MouseDownEvent, Render, Window, div, prelude::*,
};
use rust_i18n::t;

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Wait,
    CancelJobs,
}

pub(crate) struct SwitchPrompt {
    scope: FocusHandle,
    default_button: FocusHandle,
    previous: Option<FocusHandle>,
    sender: Option<flume::Sender<Choice>>,
    waiting: bool,
}

impl SwitchPrompt {
    pub(super) fn open(
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (gpui::Entity<Self>, flume::Receiver<Choice>) {
        let (sender, receiver) = flume::bounded(1);
        let previous = window.focused(cx);
        let default_button = cx.focus_handle();
        window.focus(&default_button, cx);
        let prompt = cx.new(|cx| Self {
            scope: cx.focus_handle(),
            default_button,
            previous,
            sender: Some(sender),
            waiting: false,
        });
        (prompt, receiver)
    }

    fn choose(&mut self, choice: Option<Choice>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.waiting {
            if let Some(previous) = self.previous.take() {
                window.focus(&previous, cx);
            }
            if let (Some(choice), Some(tx)) = (choice, &self.sender) {
                self.waiting = tx.try_send(choice).is_ok();
                cx.notify();
                return;
            }
        }
        self.close(cx);
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.sender = None;
        cx.notify();
    }
}

impl Render for SwitchPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(_) = self.sender else {
            return gpui::Empty.into_any_element();
        };
        let stay = Button::new("switch-stay", t!("profile.ops_stay").into_owned())
            .variant(ButtonVariant::Standard)
            .key_stop()
            .on_click(cx.listener(|s, _: &ClickEvent, w, cx| s.choose(None, w, cx)));
        if self.waiting {
            // Leave the rest of the window usable for conflict and pause controls.
            return div()
                .absolute()
                .top(theme::scaled_px(56.))
                .left_0()
                .right_0()
                .px(theme::s_12())
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("switch-pending")
                        .occlude()
                        .w(theme::dialog_w_wide())
                        .max_w_full()
                        .rounded(theme::r_12())
                        .bg(theme::overlay())
                        .shadow(theme::elev_3())
                        .p(theme::s_12())
                        .flex()
                        .items_center()
                        .gap(theme::s_12())
                        .child(
                            theme::type_detail(div().flex_1().min_w_0())
                                .child(t!("profile.ops_pending").into_owned()),
                        )
                        .child(stay),
                )
                .into_any_element();
        }
        Dialog::new("switch-operations", t!("profile.switch").into_owned())
            .width(DialogWidth::Form)
            .focus_scope(&self.scope)
            .message(t!("profile.ops_question").into_owned())
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    s.choose(None, w, cx);
                    cx.stop_propagation();
                }
            }))
            .on_dismiss(cx.listener(|s, _: &MouseDownEvent, w, cx| s.choose(None, w, cx)))
            .buttons(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    .child(
                        Button::new("switch-wait", t!("profile.ops_wait").into_owned())
                            .variant(ButtonVariant::Primary)
                            .key_stop()
                            .track_focus(&self.default_button)
                            .on_click(cx.listener(|s, _: &ClickEvent, w, cx| {
                                s.choose(Some(Choice::Wait), w, cx)
                            })),
                    )
                    .child(
                        Button::new("switch-stop", t!("profile.ops_stop").into_owned())
                            .variant(ButtonVariant::DangerOutline)
                            .key_stop()
                            .on_click(cx.listener(|s, _: &ClickEvent, w, cx| {
                                s.choose(Some(Choice::CancelJobs), w, cx)
                            })),
                    )
                    .child(stay),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[gpui::test]
fn switch_prompt_escape_does_not_cancel_jobs(cx: &mut gpui::TestAppContext) {
    let (sender, receiver) = flume::bounded(1);
    let (_view, cx) = cx.add_window_view(move |window, cx| {
        let default_button = cx.focus_handle();
        window.focus(&default_button, cx);
        SwitchPrompt {
            scope: cx.focus_handle(),
            default_button,
            previous: None,
            sender: Some(sender),
            waiting: false,
        }
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(matches!(receiver.try_recv(), Err(flume::TryRecvError::Disconnected)));
}
