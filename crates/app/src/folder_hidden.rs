// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Local visibility, inherited only from an explicitly shared directory.
#[cfg(test)]
use crate::folder_views::folder_key;
use crate::{plugins::HIDDEN_SCOPE, settings::Settings};
use std::path::Path;
impl Settings {
    pub(crate) fn hidden_override(&self, path: Option<&Path>) -> Option<bool> {
        if !HIDDEN_SCOPE.enabled(self) {
            return None;
        }
        self.folder_options.hidden(path?)
    }

    pub(crate) fn hidden_for(&self, path: Option<&Path>) -> bool {
        self.hidden_override(path).unwrap_or(self.show_hidden)
    }

    #[cfg(test)]
    pub(crate) fn pin_hidden(&mut self, path: &Path, local: bool) {
        if !HIDDEN_SCOPE.enabled(self) {
            return;
        }
        let key = folder_key(path);
        let mut o = self.local_options(&key);
        o.hidden = if local {
            Some(o.hidden.unwrap_or(self.show_hidden))
        } else {
            None
        };
        self.set_folder_options(key, o);
    }

    pub(crate) fn flip_hidden_for(&mut self, path: Option<&Path>) {
        if let Some(dir) = path
            && let Some(on) = self.hidden_override(path)
        {
            let key = crate::folder_views::folder_key(dir);
            let mut rule = self.local_options(&key);
            rule.hidden = Some(!on);
            self.set_folder_options(key, rule);
        } else {
            self.show_hidden = !self.show_hidden;
        }
    }
}

/// Keep explicit values even when they match the default: these can override a parent.
#[derive(Clone, Debug, Default)]
pub(crate) struct Visibility {
    pub(crate) default_show: bool,
    hide_dotfiles: bool,
    show_protected: bool,
    overrides: crate::folder_options::Rules,
}
impl PartialEq for Visibility {
    fn eq(&self, other: &Self) -> bool {
        self.default_show == other.default_show
            && self.hide_dotfiles == other.hide_dotfiles
            && self.show_protected == other.show_protected
            && self.overrides.same_visibility(&other.overrides)
    }
}
impl Eq for Visibility {}
impl Visibility {
    pub(crate) fn of(settings: &Settings) -> Self {
        let overrides = if HIDDEN_SCOPE.enabled(settings) {
            settings.folder_options.clone()
        } else {
            Default::default()
        };
        Self {
            default_show: settings.show_hidden,
            hide_dotfiles: settings.hide_dotfiles,
            show_protected: settings.show_protected,
            overrides,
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
        self.overrides.hidden(dir).unwrap_or(self.default_show)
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
