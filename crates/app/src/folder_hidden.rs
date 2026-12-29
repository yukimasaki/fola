// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Local overrides for the active directory. Never inherit a parent's choice.
use crate::{folder_views::folder_key, plugins::HIDDEN_SCOPE, settings::Settings};
use std::path::Path;
impl Settings {
    pub(crate) fn hidden_override(&self, path: Option<&Path>) -> Option<bool> {
        if self.folder_hidden.is_empty() || !HIDDEN_SCOPE.enabled(self) {
            return None;
        }
        self.folder_hidden.get(&folder_key(path?)).copied()
    }

    pub(crate) fn hidden_for(&self, path: Option<&Path>) -> bool {
        self.hidden_override(path).unwrap_or(self.show_hidden)
    }

    pub(crate) fn pin_hidden(&mut self, path: &Path, local: bool) {
        if !HIDDEN_SCOPE.enabled(self) {
            return;
        }
        let key = folder_key(path);
        if local {
            self.folder_hidden.entry(key).or_insert(self.show_hidden);
        } else {
            self.folder_hidden.remove(&key);
        }
    }

    pub(crate) fn flip_hidden_for(&mut self, path: Option<&Path>) {
        if HIDDEN_SCOPE.enabled(self)
            && !self.folder_hidden.is_empty()
            && let Some(path) = path
            && let Some(value) = self.folder_hidden.get_mut(&folder_key(path))
        {
            *value = !*value;
        } else {
            self.show_hidden = !self.show_hidden;
        }
    }
}

/// Only differing pins affect directory walks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Visibility {
    pub(crate) default_show: bool,
    hide_dotfiles: bool,
    show_protected: bool,
    exceptions: std::sync::Arc<std::collections::BTreeSet<String>>,
}
impl Visibility {
    pub(crate) fn of(settings: &Settings) -> Self {
        let default_show = settings.show_hidden;
        let exceptions = if HIDDEN_SCOPE.enabled(settings) {
            settings
                .folder_hidden
                .iter()
                .filter(|(_, v)| **v != default_show)
                .map(|(k, _)| k.clone())
                .collect()
        } else {
            Default::default()
        };
        Self {
            default_show,
            hide_dotfiles: settings.hide_dotfiles,
            show_protected: settings.show_protected,
            exceptions: std::sync::Arc::new(exceptions),
        }
    }
    /// Capture all rules once, before a preview starts listing on a worker thread.
    pub(crate) fn for_preview(&self, dir: &Path) -> PreviewVisibility {
        PreviewVisibility {
            show_hidden: self.shows(dir),
            hide_dotfiles: self.hide_dotfiles,
            show_protected: self.show_protected,
        }
    }

    pub(crate) fn shows(&self, dir: &Path) -> bool {
        self.default_show
            ^ (!self.exceptions.is_empty() && self.exceptions.contains(&folder_key(dir)))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PreviewVisibility {
    show_hidden: bool,
    hide_dotfiles: bool,
    show_protected: bool,
}

impl PreviewVisibility {
    pub(crate) fn conceals(self, entry: &arke_core::Entry) -> bool {
        entry.concealed_with(self.show_hidden, self.hide_dotfiles, self.show_protected)
    }
}
