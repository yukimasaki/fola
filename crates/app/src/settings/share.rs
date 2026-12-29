// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Share only the frozen, typed allowlist. This deliberately never serializes
//! session state, commands, paths, credentials, profile metadata or databases.

mod arith;
mod compact;
mod model;
mod schema;
#[cfg(test)]
mod share_code_tests;
mod values;

use super::Settings;
use compact::Version;
use schema::{EXTENSIONS, FIELDS, Field};
use serde_json::Value;
use std::collections::BTreeMap;

type Record = BTreeMap<&'static str, Value>;
#[derive(Debug)]
pub(crate) struct Error;
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Scope {
    #[default]
    All,
    Display,
    Tabs,
    Preview,
    Operations,
}

impl Scope {
    pub(crate) const LIST: [Self; 5] = [
        Self::All,
        Self::Display,
        Self::Tabs,
        Self::Preview,
        Self::Operations,
    ];

    fn includes(self, field: &Field) -> bool {
        self == Self::All || field.scope == self
    }

    // The original statistical model must always see exactly the v5 fields.
    fn fields(self) -> impl Iterator<Item = &'static Field> {
        self.covered(&[])
    }

    fn covered(self, extensions: &[Field]) -> impl Iterator<Item = &Field> {
        FIELDS
            .iter()
            .chain(extensions)
            .filter(move |f| self.includes(f))
    }

    fn read(self, settings: &Settings, extensions: &[Field]) -> Result<Record> {
        self.covered(extensions)
            .map(|f| Ok((f.name, (f.get)(settings)?)))
            .collect()
    }
}

pub(crate) fn generate(settings: &Settings, scope: Scope) -> Result<String> {
    generate_with(settings, scope, EXTENSIONS)
}

fn generate_with(settings: &Settings, scope: Scope, registry: &[Field]) -> Result<String> {
    if matches!(scope, Scope::All | Scope::Preview)
        && settings.folder_menu_width > settings.folder_menu_max_width
    {
        return Err(Error);
    }
    // An addition in another category must not change this category's code.
    let end = registry
        .iter()
        .rposition(|f| scope.includes(f))
        .map_or(0, |i| i + 1);
    let extensions = &registry[..end];
    let version = if end == 0 {
        Version::Base
    } else {
        Version::Extended
    };
    let data = scope.read(settings, extensions)?;
    compact::encode(version, model::encode(scope, &data, extensions)?)
}

/// Holds only shared fields. A second window can change settings between
/// preview and apply, so compare the previewed values again before committing.
pub(crate) struct Plan {
    pub scope: Scope,
    extensions: &'static [Field],
    before: Record,
    after: Record,
}

impl Plan {
    pub(crate) fn review(code: &str, settings: &Settings) -> Result<Self> {
        Self::review_with(code, settings, EXTENSIONS)
    }

    fn review_with(code: &str, settings: &Settings, registry: &'static [Field]) -> Result<Self> {
        let (version, bits) = compact::decode(code.trim())?;
        let registry = match version {
            Version::Base => &[][..],
            Version::Extended if registry.is_empty() => return Err(Error),
            Version::Extended => registry,
        };
        let (scope, after, end) = model::decode(bits, registry)?;
        let extensions = &registry[..end];
        let before = scope.read(settings, extensions)?;
        let plan = Self {
            scope,
            extensions,
            before,
            after,
        };
        // Also check the actual Rust types and any conversions (e.g. IconSize
        // rounds to a grid). Never offer a silently altered value to the user.
        let mut scratch = Settings::default();
        for f in scope.covered(extensions) {
            let value = plan.after.get(f.name).ok_or(Error)?;
            (f.set)(&mut scratch, value.clone())?;
            if (f.get)(&scratch)? != *value {
                return Err(Error);
            }
        }
        if matches!(scope, Scope::All | Scope::Preview)
            && scratch.folder_menu_width > scratch.folder_menu_max_width
        {
            return Err(Error);
        }
        Ok(plan)
    }

    pub(crate) fn changed(&self) -> impl Iterator<Item = (Scope, &'static str)> + '_ {
        self.scope
            .covered(self.extensions)
            .filter(|f| self.before[f.name] != self.after[f.name])
            .map(|f| (f.scope, f.name))
    }

    pub(crate) fn apply(&self, current: &mut Settings, undo: bool) -> Result<()> {
        let (from, to) = if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        let mut next = current.clone();
        for f in self.scope.covered(self.extensions) {
            let name = f.name;
            if undo && from[name] == to[name] {
                continue;
            }
            if (f.get)(current)? != from[name] {
                return Err(Error);
            }
            if from[name] != to[name] {
                (f.set)(&mut next, to[name].clone())?;
            }
        }
        if matches!(self.scope, Scope::All | Scope::Preview)
            && next.folder_menu_width > next.folder_menu_max_width
        {
            return Err(Error);
        }
        *current = next;
        Ok(())
    }
}
