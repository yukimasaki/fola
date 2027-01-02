// Copyright (C) 2027 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Two independent writers share the existing corner notice. Dismissing it
//! changes only the presentation, never either writer's protection.
use std::path::PathBuf;

use super::SettingsStore;
use gpui::{App, Entity};

#[derive(Default)]
pub(crate) struct SaveNotices {
    pub(super) settings_blocked: bool,
    pub(super) views_blocked: bool,
    previous: bool,
    unshown: Vec<PathBuf>,
    settings_failed: bool,
    views_failed: bool,
    dismissed: bool,
}

impl SaveNotices {
    pub(super) fn loaded(&mut self, blocked: bool, views: bool, previous: Vec<PathBuf>) {
        self.settings_blocked = blocked;
        self.views_blocked = views;
        self.previous = !previous.is_empty();
        self.unshown = previous;
        self.dismissed = false;
    }

    pub(crate) fn awaiting_display(&self) -> bool {
        !self.unshown.is_empty()
    }

    pub(crate) fn shown(&mut self, cx: &mut App) {
        crate::json_store::clear_shown_flags(std::mem::take(&mut self.unshown), cx);
    }

    pub(crate) fn message(&self) -> Option<String> {
        use rust_i18n::t;
        if self.dismissed {
            return None;
        }
        let mut messages = Vec::new();
        if self.settings_blocked {
            messages.push(t!("settings.protected_settings"));
        }
        if self.views_blocked {
            messages.push(t!("settings.protected_views"));
        }
        if self.settings_failed || self.views_failed {
            messages.push(t!("settings.save_failed"));
        }
        if self.previous {
            messages.push(t!("settings.last_save_failed"));
        }
        (!messages.is_empty()).then(|| messages.join("\n"))
    }

    pub(crate) fn dismiss(&mut self) {
        self.dismissed = true;
        self.previous = false;
    }
}

pub(super) fn watch(
    store: &Entity<SettingsStore>,
    folders: bool,
    cx: &mut App,
) -> flume::Sender<bool> {
    let (send, changes) = flume::unbounded::<bool>();
    let weak = store.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(failed) = changes.recv_async().await {
            if weak
                .update(cx, |store, cx| {
                    let notes = &mut store.save_notices;
                    if folders {
                        notes.views_failed = failed;
                    } else {
                        notes.settings_failed = failed;
                    }
                    if failed {
                        notes.dismissed = false;
                    }
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    send
}
