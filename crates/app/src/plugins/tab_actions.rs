// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use crate::commands::Overrides;
use crate::settings::{Settings, SettingsStore};
use gpui::{App, KeyBinding};
pub(crate) fn bind_keys(cx: &mut App) {
    let ctx = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new("ctrl-alt-f", crate::explorer::PointerTabFront, ctx),
        KeyBinding::new("ctrl-alt-b", crate::explorer::PointerTabBack, ctx),
    ]);
}

pub(crate) fn effective_keys(settings: &Settings) -> Overrides {
    let mut overrides = settings.shortcuts.clone();
    // An empty binding also removes the default binding. Keep the saved override intact.
    for plugin in crate::plugins::ALL {
        if !plugin.enabled(settings) {
            for &id in plugin.commands {
                overrides.insert(id.into(), Vec::new());
            }
        }
    }
    overrides
}

/// Only middle clicks use this preference. Explicit commands and Ctrl+left click keep their intent.
pub(crate) fn middle_activates(ctrl: bool, cx: &App) -> bool {
    ctrl ^ SettingsStore::try_global(cx).is_some_and(|s| {
        let settings = &s.read(cx).settings;
        crate::plugins::TAB_ACTIONS.enabled(settings) && settings.middle_click_foreground
    })
}

pub(crate) fn force_middle(m: gpui::Modifiers, cx: &App) -> bool {
    crate::plugins::TAB_ACTIONS.active(cx)
        && if SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.tab_force) {
            m.shift
        } else {
            m.control
        }
}
pub(crate) fn middle(m: gpui::Modifiers, cx: &App) -> bool {
    let invert = if !crate::plugins::TAB_ACTIONS.active(cx)
        || SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.tab_force)
    {
        m.control
    } else {
        m.shift
    };
    middle_activates(invert, cx)
}
