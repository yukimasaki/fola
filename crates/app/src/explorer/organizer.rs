// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! File-list integration for the built-in folder organizer.
use super::{Explorer, confirm::ConfirmAction, ops::UndoHistory};
use crate::{plugins::ORGANIZER, settings::SettingsStore};
use arke_core::organize::{Mode, Plan};
use gpui::{App, AppContext, Context, Window};
use rust_i18n::t;
use std::{path::PathBuf, sync::Arc};

impl Explorer {
    pub(super) fn can_organize(&self, targets: &[(PathBuf, bool)], cx: &App) -> bool {
        ORGANIZER.active(cx)
            && !self.search.mode
            && !targets.is_empty()
            && targets.iter().all(|(path, dir)| {
                *dir && path.parent().is_some()
                    && path.parent() == self.current_path()
                    && !arke_core::site::off_disk(path)
                    && !arke_core::archive_path::in_archive(path)
            })
    }
    fn organize_message(&mut self, msg: String, cx: &mut Context<Self>) {
        self.notice.text = Some(msg);
        cx.notify();
    }
    pub(super) fn plan_organize(
        &mut self,
        mode: Mode,
        targets: Vec<(PathBuf, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() || self.confirm_dialog.is_open() || self.renaming.is_some() || !ORGANIZER.active(cx) {
            return;
        }
        if !self.can_organize(&targets, cx) {
            self.organize_message(t!("organizer.select").into_owned(), cx);
            return;
        }
        if self.running.count() != 0 || cx.default_global::<UndoHistory>().organizing {
            self.organize_message(t!("organizer.busy").into_owned(), cx);
            return;
        }
        self.organize_message(t!("organizer.scan").into_owned(), cx);
        let paths = targets.iter().map(|(p, _)| p.clone()).collect();
        let job = cx.background_spawn(async move { Plan::build(mode, paths) });
        cx.spawn_in(window, async move |this, cx| {
            let ready = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.notice.text.as_deref() == Some(t!("organizer.scan").as_ref()) {
                    this.notice.text = None;
                    cx.notify();
                }
                if this.confirm_dialog.is_open()
                    || this.renaming.is_some()
                    || !this.can_organize(&targets, cx)
                    || this.menu_targets() != targets
                {
                    return;
                }
                let plan = match ready {
                    Ok(plan) => Arc::new(plan),
                    Err(e) => {
                        this.organize_message(
                            t!("organizer.error", reason = e.to_string()).into_owned(),
                            cx,
                        );
                        return;
                    }
                };
                if plan.moved() == 0 && plan.removed() == 0 {
                    this.organize_message(t!("organizer.empty").into_owned(), cx);
                    return;
                }
                let ask = SettingsStore::try_global(cx)
                    .is_none_or(|s| s.read(cx).settings.confirm_organize);
                if !ask && plan.conflicts == 0 {
                    this.start_organize(plan, false, cx);
                    return;
                }
                let info = match mode {
                    Mode::Unwrap => "organizer.unwrap",
                    Mode::Gather => "organizer.gather",
                    Mode::Leaves => "organizer.leaves",
                    Mode::Rules => "tools.rules",
                };
                let mut body = t!(info).into_owned();
                body.push('\n');
                body.push_str(&t!(
                    "organizer.summary",
                    selected = plan.selected(),
                    moved = plan.moved(),
                    removed = plan.removed()
                ));
                if let Some(name) = plan.example() {
                    body.push('\n');
                    body.push_str(&t!(
                        "organizer.rename",
                        number = plan.conflicts,
                        example = name
                    ));
                }
                this.ask(
                    t!(mode.label()).into_owned(),
                    body,
                    t!("organizer.execute").into_owned(),
                    true,
                    ConfirmAction::Organize(plan),
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
    pub(super) fn start_organize(&mut self, plan: Arc<Plan>, undo: bool, cx: &mut Context<Self>) {
        if !undo && (!ORGANIZER.active(cx) || self.current_path() != plan.parent()) {
            return;
        }
        if self.running.count() != 0 || cx.default_global::<UndoHistory>().organizing {
            if undo {
                UndoHistory::record_organize(cx, plan);
            }
            self.organize_message(t!("organizer.busy").into_owned(), cx);
            return;
        }
        cx.default_global::<UndoHistory>().organizing = true;
        self.running.start();
        self.organize_message(t!("organizer.busy").into_owned(), cx);
        let view = cx.entity();
        let job = cx.background_spawn(async move {
            let result = plan.run(undo);
            (plan, result)
        });
        cx.spawn(async move |_, cx| {
            let (plan, result) = job.await;
            view.update(cx, |this, cx| {
                cx.default_global::<UndoHistory>().organizing = false;
                this.running.finish(None);
                let msg = match result {
                    Ok(()) if undo => t!("organizer.undone"),
                    Ok(()) => {
                        UndoHistory::record_organize(cx, plan);
                        t!("organizer.done")
                    }
                    Err(e) if e.incomplete => {
                        UndoHistory::push_blocked(cx, plan.mode.label());
                        t!("organizer.partial", reason = e.error.to_string())
                    }
                    Err(e) => {
                        if undo {
                            UndoHistory::record_organize(cx, plan);
                        }
                        t!("organizer.error", reason = e.error.to_string())
                    }
                };
                this.reload(cx);
                this.organize_message(msg.into_owned(), cx);
            });
        })
        .detach();
    }
}
