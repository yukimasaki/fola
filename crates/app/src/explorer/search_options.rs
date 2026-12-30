// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The filter chips are independent of the regular expression. In particular,
//! an expression that resembles a command or contains spaces stays literal.
use arke_core::index_query::{self as iq, NameMatch};
use gpui::{App, Context};

use super::Explorer;
use super::scope::{PcTarget, Scope, SearchMethod};

impl Explorer {
    pub(super) fn reset_search_options(&mut self) {
        self.search.method = SearchMethod::Normal;
        self.search.target = PcTarget::All;
        self.panel.presets = super::search_presets::Presets::default();
        self.panel.strip_open = false;
        self.panel.dismissed = false;
        self.panel.extra = None;
        self.panel.menu = None;
        self.search.expression = None;
        self.similar.close();
    }

    pub(super) fn refresh_expression(&mut self, cx: &App) {
        if self.search.method != SearchMethod::Regex {
            self.search.expression = None;
            return;
        }
        let input = self.filter_input.read(cx).query_text();
        if input.is_empty() {
            self.search.expression = None;
        } else if self
            .search
            .expression
            .as_ref()
            .is_none_or(|(old, _)| old != &input)
        {
            let compiled = iq::NameRegex::compile(&input);
            self.search.expression = Some((input, compiled));
        }
    }

    pub(super) fn invalid_expression(&self) -> bool {
        self.search
            .expression
            .as_ref()
            .is_some_and(|(_, expr)| !expr.valid())
    }

    /// The part for the native command parser. Never send a regular expression
    /// to the wildcard, content, media or tag parsers.
    pub(super) fn query_syntax(&self) -> &str {
        match &self.search.expression {
            Some((raw, _)) => self.query.strip_suffix(raw).unwrap_or_default().trim_end(),
            None => &self.query,
        }
    }

    pub(super) fn method_query(&self, text: &str) -> iq::Query {
        let mut query = iq::Query::parse(text, crate::platform::sys::clock());
        query.expression = self
            .search
            .expression
            .as_ref()
            .map(|(_, expr)| expr.clone());
        query.names = if self.search.method == SearchMethod::Similar {
            NameMatch::Similar
        } else {
            NameMatch::Exact
        };
        if self.search.global {
            query.content = None;
        }
        query
    }

    pub(super) fn filter_query(&self) -> iq::Query {
        self.method_query(self.query_syntax())
    }

    pub(crate) fn set_search_method(&mut self, method: SearchMethod, cx: &mut Context<Self>) {
        self.panel.menu = None;
        self.panel.extra = None;
        self.panel.presets.editor = None;
        if self.search.method == method {
            cx.notify();
            return;
        }
        if method == SearchMethod::Regex && iq::has_content_term(&self.query) {
            // Contents is a literal text search. Preserve the words when
            // changing to name-only regular expressions.
            let typed = self.filter_input.read(cx).text();
            let words = iq::set_content_search(typed, false);
            self.filter_input
                .update(cx, |input, cx| input.replace_text(words, cx));
            self.query = self.box_query(cx);
        }
        self.search.method = method;
        self.similar.close();
        self.filter.clear();
        self.search.results = None;
        self.search.cursor = None;
        self.on_query_changed(cx);
    }

    pub(crate) fn set_pc_target(&mut self, target: PcTarget, cx: &mut Context<Self>) {
        self.panel.menu = None;
        self.search.target = target;
        self.similar.close();
        if self.active_scope() == Scope::Computer {
            self.search.results = None;
            self.update_search(cx);
        } else {
            self.set_scope(Scope::Computer, cx);
        }
        cx.notify();
    }
}
