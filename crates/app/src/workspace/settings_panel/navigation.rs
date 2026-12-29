// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use registry::PageId::{self, *};

impl SettingsPanel {
    pub(super) fn profile_busy_for_help(&self) -> bool {
        #[cfg(windows)]
        if self.profiles.edit.is_some() || self.profiles.switch_prompt.is_some() {
            return true;
        }
        self.dropdown.is_some() || self.menu_editor.is_some()
    }
    pub(super) fn select_section(&mut self, page: PageId, section: usize, cx: &mut Context<Self>) {
        self.show_category(page.ix(), cx);
        self.section_jump.set(Some(section));
        self.diagnostic_open = false;
        self.dropdown = None;
        self.row_menu = None;
        self.reset_note = None;
        if sections::tabs(page).is_empty() {
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        crate::components::Switch::settle();
        cx.notify();
    }
    pub(super) fn section_tabs(&self, page: PageId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let titles = sections::tabs(page);
        if titles.is_empty() {
            return None;
        }
        Some(
            div()
                .id("settings-sections")
                .flex()
                .flex_wrap()
                .gap(theme::s_4())
                .border_b_1()
                .border_color(theme::line())
                .a11y(gpui::Role::Group, page_title(&PAGES[page.ix()]))
                .children(titles.iter().enumerate().map(|(n, k)| {
                    let name = t!(*k).into_owned();
                    div()
                        .id(("settings-section", n))
                        .debug_selector(move || format!("settings-section-{n}"))
                        .a11y(gpui::Role::Link, name.clone())
                        .key_stop_plain()
                        .focus_visible(|d| d.shadow(theme::focus_ring()))
                        .cursor_pointer()
                        .px(theme::s_8())
                        .py(theme::s_8())
                        .text_size(theme::fs_14())
                        .text_color(theme::signal())
                        .hover(|d| d.underline())
                        .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, _, cx| {
                            let len = titles.len();
                            let next = match e.keystroke.key.as_str() {
                                "left" => (n + len - 1) % len,
                                "right" => (n + 1) % len,
                                "home" => 0,
                                "end" => len - 1,
                                "enter" | "space" => n,
                                _ => return,
                            };
                            this.select_section(page, next, cx);
                            cx.stop_propagation();
                        }))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.select_section(page, n, cx)),
                        )
                        .child(name)
                }))
                .into_any_element(),
        )
    }
    pub(super) fn index_sections(&self, page: PageId, p: &Page<'_>, cx: &mut Context<Self>) {
        search::keywords(&[]);
        for (idx, key) in sections::tabs(page).iter().enumerate() {
            search::section(idx, false);
            search::note(&t!(*key), None);
        }
        if page == History {
            for (idx, key) in [
                (0, "hist.files"),
                (0, "hist.folders"),
                (0, "hist.limit"),
                (0, "hist.tabs"),
                (1, "book.closed"),
                (1, "book.auto"),
                (1, "book.minutes"),
                (2, "book.exclude"),
                (2, "book.include"),
            ] {
                search::section(idx, false);
                search::note(&t!(key), None);
            }
        }
        if page == Profiles {
            for (idx, key) in [
                (0, "profile.add"),
                (1, "profile.name"),
                (2, "profile.verify_export"),
                (3, "profile.masking"),
                (3, "profile.mask_rule"),
                (4, "profile.restore"),
            ] {
                search::section(idx, false);
                search::note(&t!(key), None);
            }
        }
        if page == Browsing {
            search::section(2, false);
            self.rating_cards(p.window, p.ui, cx);
        }
    }
    pub(super) fn all_sections(
        &self,
        page: PageId,
        p: &Page<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let titles = sections::tabs(page);
        let jump = self.section_jump.take();
        if titles.is_empty() {
            return self.section_cards(page, 0, p, cx);
        }
        let mut result = Vec::new();
        for (n, key) in titles.iter().enumerate() {
            let cards = self.section_cards(page, n, p, cx);
            if cards.is_empty() {
                continue;
            }
            let title = t!(*key).into_owned();
            let heading = div()
                .id(("settings-heading", n))
                .a11y(gpui::Role::Heading, title.clone())
                .aria_level(2)
                .relative()
                .pt(theme::s_12())
                .pb(theme::s_4())
                .text_size(theme::fs_14())
                .font_weight(theme::FW_STRONG)
                .child(title);
            let scroll = self.scroll.clone();
            let heading = heading.when(jump == Some(n), |d| {
                d.child(
                    gpui::canvas(
                        move |bounds, window, _| {
                            let y = scroll.offset().y + scroll.bounds().top() - bounds.top();
                            scroll.set_offset(point(px(0.), y.min(px(0.))));
                            window.refresh();
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            });
            result.push(
                div()
                    .id(("settings-block", n))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    .child(heading)
                    .children(cards)
                    .into_any_element(),
            );
        }
        result
    }

    fn section_cards(
        &self,
        page: PageId,
        n: usize,
        p: &Page<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut cards = registry::draw_page(page, p, n, false, false, cx);
        search::keywords(&[]);
        for (dest, tab, key, plugin) in [
            (
                TabsWindows,
                0,
                "plugin-TAB_LAYOUT",
                crate::plugins::TAB_LAYOUT,
            ),
            (
                TabsWindows,
                1,
                "plugin-TAB_ACTIONS",
                crate::plugins::TAB_ACTIONS,
            ),
            (
                Browsing,
                0,
                "plugin-HIDDEN_SCOPE",
                crate::plugins::HIDDEN_SCOPE,
            ),
            (Browsing, 0, "plugin-CHILD_SORT", crate::plugins::CHILD_SORT),
            (FileOps, 2, "plugin-ORGANIZER", crate::plugins::ORGANIZER),
            (History, 0, "plugin-HISTORY", crate::plugins::HISTORY),
            (Profiles, 0, "plugin-PROFILES", crate::plugins::PROFILES),
        ] {
            if page == dest && n == tab && !plugin.enabled(p.s) {
                if let Some(row) = registry::ROWS.iter().find(|r| r.key == key) {
                    cards.extend(registry::draw_row(row, p, cx));
                }
            }
        }
        match page {
            Browsing if n == 2 => {
                super::rows::begin_texts("ratings-section");
                cards.extend(self.rating_cards(p.window, p.ui, cx).into_iter().skip(1));
                super::rows::end_texts();
            }
            History => cards.extend(self.history_cards(n, cx)),
            #[cfg(windows)]
            Profiles if crate::plugins::PROFILES.enabled(p.s) => {
                if n==3 {cards.extend(self.mask_cards(p.window,cx));}
                else {cards.extend(self.profile_cards(if n==4{3}else{n},cx))}
            }
            #[cfg(feature = "labs")]
            Labs => cards.extend(self.labs_cards(p.window, p.ui, cx).into_iter().skip(1)),
            _ => {}
        }
        cards.extend(registry::draw_page(page, p, n, true, false, cx));
        let related: &[(PageId, usize, &str)] = match (page, n) {
            (FileOps, 0) => &[
                (TabsWindows, 1, "pref5.scope"),
                (ContextMenu, 0, "settings.context_menu"),
            ],

            (TabsWindows, 1) => &[
                (Shortcuts, 0, "pref5.modifier"),
                (History, 0, "pref5.history"),
                (FileOps, 0, "pref5.swipe"),
            ],
            (SidebarHome, _) => &[(Appearance, 2, "view.icons"), (History, 0, "pref5.history")],
            (Preview, 0) => &[
                (Browsing, 2, "plugins.ratings"),
                (Shortcuts, 0, "settings.shortcuts"),
            ],
            (Browsing, 0) => &[
                (Appearance, 2, "view.icons"),
                (Preview, 1, "hover.group_preview"),
            ],
            (Integration, _) => &[(Profiles, 1, "plugins.profiles")],
            (Search, 0) => &[(History, 0, "pref5.history")],
            (History, 0) => &[
                (Appearance, 4, "settings.layout"),
                (SidebarHome, 0, "settings.page_sidebar_home"),
            ],
            (ContextMenu, _) => &[
                (FileOps, 2, "pref5.organize"),
                (Shortcuts, 0, "settings.shortcuts"),
            ],
            (Shortcuts, _) => &[(TabsWindows, 1, "pref5.actions")],
            (Appearance, 2) => &[(SidebarHome, 0, "settings.page_sidebar_home")],
            _ => &[],
        };
        if !related.is_empty() {
            cards.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_16())
                    .pt(theme::s_12())
                    .children(related.iter().enumerate().map(|(idx, &(dest, tab, key))| {
                        crate::components::Link::new(
                            ["related-a", "related-b", "related-c"][idx],
                            format!("{} →", t!(key)),
                        )
                        .key_stop()
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.select_section(dest, tab, cx)),
                        )
                    }))
                    .into_any_element(),
            );
        }
        cards
    }
}
