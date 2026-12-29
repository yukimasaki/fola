// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A fixed-height header on the root tab popup only. Read the same progress
//! object as the operation centre, independently of the animation preferences.
use super::{Cascade, Explorer, TAB_ROOT, row_h};
use crate::{
    assets::Icon,
    components::{IconButton, IconButtonSize},
    op_center::{Job, OpCenter},
    theme,
};
use gpui::{AnyElement, App, ClickEvent, Context, Pixels, div, prelude::*, px, relative};
use rust_i18n::t;
use std::sync::{Arc, atomic::Ordering};

impl Cascade {
    fn transfers<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = (&'a Job, &'static str)> + 'a {
        OpCenter::jobs(cx).iter().filter_map(move |job| {
            if self.root != TAB_ROOT
                || !job.running()
                || job.queued()
                || job.admin_shown().is_some()
                || job.progress.cancel.load(Ordering::Relaxed)
            {
                return None;
            }
            let route = job.route.as_ref()?.get()?;
            route
                .endpoints(cx)
                .contains(&Some(self.tab.as_ref()?.entity_id()))
                .then_some((job, route.verb))
        })
    }

    pub(super) fn transfer_height(&self, cx: &App) -> Pixels {
        if self.root == TAB_ROOT && self.transfers(cx).next().is_some() {
            row_h() + theme::scaled_px(18.)
        } else {
            px(0.)
        }
    }

    pub(super) fn transfer_header(&self, cx: &Context<Explorer>) -> Option<AnyElement> {
        let mut jobs = self.transfers(cx);
        let (job, verb) = jobs.next()?;
        let more = jobs.count();
        let id = job.id;
        let (detail, pace) = job.toast_lines();
        let title = t!("toast.op_detail", op = t!(verb), detail = detail).into_owned();
        let pause = job.can_pause().then(|| {
            let paused = job.paused();
            let (icon, label) = if paused {
                (Icon::PlayBadge, t!("ops.resume"))
            } else {
                (Icon::Pause, t!("ops.pause"))
            };
            let progress = Arc::clone(&job.progress);
            IconButton::new(("transfer-pause", id), icon, label.into_owned())
                .size(IconButtonSize::Small)
                .selector("cascade-transfer-pause")
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    OpCenter::set_paused(cx, &progress, !paused);
                    cx.notify();
                }))
        });
        let progress = Arc::clone(&job.progress);
        let cancel = IconButton::new(
            ("transfer-cancel", id),
            Icon::Close,
            t!("toast.cancel").into_owned(),
        )
        .size(IconButtonSize::Small)
        .selector("cascade-transfer-cancel")
        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            if OpCenter::jobs(cx)
                .iter()
                .any(|j| j.id == id && j.running() && Arc::ptr_eq(&progress, &j.progress))
            {
                progress.request_cancel();
                cx.notify();
            }
        }));
        let status = div()
            .id(("transfer-status", id))
            .cursor_pointer()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.dismiss_folders(cx);
                this.open_ops(cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_4())
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .when(more > 0, |el| el.child(format!("+{more}"))),
            )
            .children(pace.map(|text| {
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .truncate()
                    .child(text)
            }));
        Some(
            div()
                .debug_selector(|| "cascade-transfer".to_owned())
                .h(row_h() + theme::scaled_px(18.))
                .flex_none()
                .overflow_hidden()
                .flex()
                .flex_col()
                .px(theme::s_8())
                .text_size(theme::fs_13())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_1()
                        .gap(theme::s_4())
                        .child(status)
                        .children(pause)
                        .child(cancel),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(2.))
                        .bg(theme::text_muted().opacity(0.15))
                        .children(job.fraction().map(|f| {
                            div()
                                .h_full()
                                .w(relative(f.clamp(0., 1.)))
                                .bg(theme::accent_default())
                        })),
                )
                .into_any_element(),
        )
    }
}
