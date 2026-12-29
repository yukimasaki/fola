// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Native, opt-in ratings. Keep the old profile store in place for upgrades.
use crate::{labs, settings::SettingsStore};
use gpui::App;

pub(crate) fn preference(cx: &App) -> Option<bool> {
    SettingsStore::try_global(cx).and_then(|s| s.read(cx).settings.rating_plugin)
}
pub(crate) fn follow(cx: &mut App) {
    let store = SettingsStore::global(cx);
    let mut ready = store.read(cx).loaded;
    if ready {
        labs::reload(cx);
    }
    let mut last = preference(cx);
    cx.observe(&store, move |_, cx| {
        let current = preference(cx);
        if !ready {
            if SettingsStore::global(cx).read(cx).loaded {
                ready = true;
                last = current;
                labs::reload(cx);
            }
            return;
        }
        if last != current {
            last = current;
            labs::request_rating(current.unwrap_or(false), cx);
        }
    })
    .detach();
}
pub(crate) fn adopt_previous(cx: &mut App) {
    if preference(cx).is_none() && labs::view(|r| r.enabled(super::RATINGS.id)) {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|s| super::RATINGS.set(s, true), cx));
    }
}
