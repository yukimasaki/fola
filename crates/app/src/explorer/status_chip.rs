// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The status row (#528): the folder's item count and, with a selection, how many are selected
//! and their size, in a thin row along the bottom of each pane's paper, like File Explorer's
//! status bar. It used to be in the pane row, where it took room from the path bar.
//!
//! - A row of its own under the list (and the preview pane beside it), so it never covers a row:
//!   the list ends above it. Each pane of a split tab has its own; it doesn't reach the sidebar.
//! - Quiet: small subtle text on the paper itself, starting where the Name column does; on the
//!   right only what the mouse rests on (`hover_info.rs`, #865) and the tags' corner
//!   (`tagging/list.rs`, #312), which a right click on the row turns off. Only spacing sets it off
//!   from the list: a hairline sat right under the list's sideways scrollbar and looked cramped,
//!   in a split pane most of all. It has no background, so the paper's rounded bottom corners stay
//!   as they are.
//! - The size is what the selection's totals already know (`selection_totals.rs`): files, and
//!   folders once their size has been computed; nothing is computed for it. Where the list
//!   doesn't work out folder sizes, it says how many selected folders that leaves out, with
//!   "Calculate size" after it, which works out just those (#991, `asked_sizes.rs`).
//! - With one item selected the row adds when it was modified and created, from the same totals.
//! - A click on the item count shows the folder's own size after it (`status_total.rs`, #775),
//!   another click hides it again.
//! - Settings › Browsing hides it and the list takes the room. Screen readers still find
//!   the counts then, in a status line of no size.

use arke_core::format::{format_count, format_size};
use gpui::{
    AnyElement, App, ClickEvent, Context, MouseButton, MouseDownEvent, Window, div, prelude::*,
};
use rust_i18n::t;

use super::Explorer;
use crate::a11y::A11yExt as _;
use crate::theme;

impl Explorer {
    /// What the row says: the folder's or the search's info ("6 items"), and with a selection
    /// "1 selected · 12 B". `None` where no list is shown for it to count (a folder that failed to
    /// open, an empty disc).
    fn status_texts(&self, cx: &App) -> Option<(String, Option<String>)> {
        let blank_disc =
            self.blank_disc.is_some() && self.view().is_none_or(|entries| entries.is_empty());
        if self.failed.is_some() || blank_disc {
            return None;
        }
        // The folder's size follows the count once it was asked for (`status_total.rs`).
        let mut parts = self.info_parts(cx);
        parts.extend(self.status_total_parts());
        let info = parts.join(" · ");
        let selection = self.chip_selection_text();
        (!info.is_empty() || selection.is_some()).then_some((info, selection))
    }

    /// "3 selected · 1.2 MB": the size as far as the selection's totals know it (folders count
    /// once their size is known). In search results only the count, once something is selected
    /// (until then the hit under the cursor only stands in for a selection).
    fn chip_selection_text(&self) -> Option<String> {
        let count = if self.search.mode {
            if !self.search_pick.picked {
                return None;
            }
            self.search_selected_count()
        } else {
            self.selection.len()
        };
        if count == 0 {
            return None;
        }
        let mut text = t!("sel.count", count = format_count(count)).into_owned();
        if let Some(size) = self.selected_size().filter(|_| !self.search.mode) {
            text.push_str(" · ");
            text.push_str(&format_size(size));
            // Folders whose size the list doesn't work out here: how many the total leaves out
            // ("Calculate size" follows, `asked_sizes.rs`).
            if let Some(totals) = self.selection_totals()
                && totals.unsized_dirs > 0
            {
                text.push_str(&tn!("sel.left_out", totals.unsized_dirs));
            }
        }
        if !self.search.mode
            && self
                .selection_totals()
                .is_some_and(|t| t.asked_dirs_computing > 0)
        {
            text.push_str(" · ");
            text.push_str(&t!("props.calculating"));
        }
        // One file or folder: when it was changed and made, as File Explorer's details line has
        // them. Dates come from the totals already taken, formatted once a minute at most.
        if count == 1
            && !self.search.mode
            && let Some(totals) = self.selection_totals()
        {
            let full = crate::prefs::full_dates();
            if let Some((_, modified)) = totals.modified {
                let date = self.date_text(Some(modified), full);
                text.push_str(" · ");
                text.push_str(&t!("sel.modified", date = date.to_string()));
            }
            if let Some(created) = totals.created {
                let date = self.date_text(Some(created), full);
                text.push_str(" · ");
                text.push_str(&t!("sel.created", date = date.to_string()));
            }
        }
        Some(text)
    }

    /// The status row along the bottom of the paper, under the list. Always drawn while the
    /// setting is on and a list is shown, also while it has nothing to say yet, so the list
    /// doesn't change height as a folder loads. With the setting off, only a status line for
    /// screen readers.
    #[expect(clippy::too_many_lines, reason = "the row's parts, from left to right")]
    pub(super) fn render_status_row(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let texts = self.status_texts(cx);
        let spoken = crate::a11y::active()
            .then(|| {
                texts
                    .as_ref()
                    .map(|(info, selection)| join(info, selection.as_deref(), ", "))
            })
            .flatten();
        if !self.display.status_chip {
            let spoken = spoken?;
            return Some(
                div()
                    .id("status-row-a11y")
                    .a11y(gpui::Role::Status, spoken)
                    .absolute()
                    .size_0()
                    .into_any_element(),
            );
        }
        if self.failed.is_some() {
            return None;
        }
        let (info, selection) = texts.unwrap_or_default();
        let corner = self.render_tag_corner(window, cx);
        // A click on the count shows or hides the folder's size; the tooltip says so.
        let toggle = self.status_total_available().then(|| {
            (
                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_status_total(cx)),
                if self.status_total_shown() {
                    t!("info.size_hide")
                } else {
                    t!("info.size_show")
                },
            )
        });
        Some(
            div()
                .id("status-row")
                .debug_selector(|| "status-row".to_owned())
                .a11y_lazy(gpui::Role::Status, move || spoken.unwrap_or_default())
                .flex_none()
                .h(theme::s_24())
                .flex()
                .items_center()
                .gap(theme::s_16())
                // Where the Name column starts (the list's inset and the row's padding).
                .pl(theme::list_inset() + super::layout::row_pad_l())
                .pr(if corner.is_some() {
                    theme::s_8()
                } else {
                    theme::s_16()
                })
                .overflow_hidden()
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_status_menu(event.position, window, cx);
                        // Else the list takes the keyboard from the menu.
                        window.prevent_default();
                    }),
                )
                .when(!info.is_empty(), |d| {
                    d.child(
                        div()
                            .id("status-row-count")
                            .debug_selector(|| "status-row-info".to_owned())
                            // The selection's details give way first: "8 items" is short, and
                            // cut to "8 …" it says nothing.
                            .flex_shrink_0()
                            .truncate()
                            .when_some(toggle, |d, (on_click, hint)| {
                                d.cursor_pointer()
                                    .on_click(on_click)
                                    .tooltip(crate::workspace::tooltip(hint))
                            })
                            .child(info),
                    )
                })
                .children(selection.map(|selection| {
                    // In a narrow pane it is cut short, not the tags' corner pushed out.
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme::s_8())
                        .child(
                            div()
                                .debug_selector(|| "status-row-selection".to_owned())
                                .min_w_0()
                                .truncate()
                                .child(selection),
                        )
                        // Selected folders with no size: worked out on a click (#991).
                        .when(self.offers_selected_sizes(), |d| {
                            d.child(
                                div()
                                    .id("status-row-calculate")
                                    .debug_selector(|| "status-row-calculate".to_owned())
                                    .a11y(gpui::Role::Button, t!("sel.calculate_size"))
                                    .cursor_pointer()
                                    .text_color(theme::text_muted())
                                    .underline()
                                    .hover(|s| s.text_color(theme::text()))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.calculate_selected_sizes(cx);
                                    }))
                                    .child(t!("sel.calculate_size")),
                            )
                        })
                }))
                .map(|row| {
                    #[cfg(windows)]
                    let row=row.children(self.pin_status(window,cx));
                    row
                })
                .children(self.render_hover_info())
                .children(corner)
                .when(crate::plugins::HOVER.active(cx), |d| {
                    d.child(div().flex_1().min_w_0()).child(self.hover_button(window,cx))
                })
                .into_any_element(),
        )
    }

    /// What the mouse rests on (`hover_info.rs`), in the room the row has left.
    fn render_hover_info(&self) -> Option<gpui::Div> {
        self.hover_info_text().map(|text| {
            div()
                .debug_selector(|| "status-row-hover".to_owned())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .child(text)
        })
    }

    /// Whether the row offers to work out the selected folders' size (`asked_sizes.rs`).
    fn offers_selected_sizes(&self) -> bool {
        !self.search.mode && self.selection_totals().is_some_and(|t| t.unsized_dirs > 0)
    }

    /// The row's text as a screen reader reads it ("6 items, 1 selected · 12 B"), for the
    /// window's status bar (`workspace/render.rs`), also while the row is hidden.
    pub(crate) fn status_line(&self, cx: &App) -> Option<String> {
        self.status_texts(cx)
            .map(|(info, selection)| join(&info, selection.as_deref(), ", "))
    }
}

/// The info and the selection's text on one line, `sep` between them.
fn join(info: &str, selection: Option<&str>, sep: &str) -> String {
    match selection {
        Some(selection) if !info.is_empty() => format!("{info}{sep}{selection}"),
        Some(selection) => selection.to_owned(),
        None => info.to_owned(),
    }
}

#[derive(Default)]
pub(super) struct HoverMenu {
    row: Option<usize>,
    keyboard: bool,
    inside: [bool; 2],
    timer: Option<gpui::Task<()>>,
}

impl Explorer {
    pub(crate) fn has_hover_button(&self, cx: &App) -> bool {
        self.display.status_chip
            && self.failed.is_none()
            && crate::plugins::HOVER.active(cx)
            && self.status_texts(cx).is_some()
    }
    fn menu_hover(&mut self, part: usize, over: bool, cx: &mut Context<Self>) {
        self.hover_menu.inside[part] = over;
        let over = self.hover_menu.inside.contains(&true);
        if self.hover_menu.keyboard {
            return;
        }
        self.hover_menu.timer = None;
        if self.hover_menu.row.is_some() == over {
            return;
        }
        self.hover_menu.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(if over {
                    280
                } else {
                    180
                }))
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.hover_menu.keyboard {
                    this.hover_menu.row = over.then_some(0);
                    cx.notify();
                }
            });
        }));
    }
    fn hover_choice(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.hover_menu.timer = None;
        if i == 8 {
            self.hover_menu = Default::default();
            w.dispatch_action(Box::new(crate::workspace::OpenHoverSettings), cx);
        } else {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(
                    |s| {
                        if i == 4 {
                            s.hover_folders = !s.hover_folders;
                        } else {
                            s.hover_disabled_types ^= 1 << i;
                        }
                    },
                    cx,
                )
            });
        }
        cx.notify();
    }
    fn hover_button(&mut self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        use crate::settings::SettingsStore;
        let focused = self.hover_keys.is_focused(w);
        if self.hover_menu.keyboard && !focused {
            self.hover_menu = Default::default();
        }
        let s = &SettingsStore::global(cx).read(cx).settings;
        let on = s.hover_enabled;
        let state = if on {
            t!("onboarding.on")
        } else {
            t!("onboarding.off")
        };
        let tip = format!("{} · {state}", t!("hover.enabled"));
        let icon = if on {
            crate::assets::Icon::HoverView
        } else {
            crate::assets::Icon::EyeOff
        };
        let menu = self.hover_menu.row.map(|at| {
            let labels = [
                t!("filter.type_image"),
                t!("filter.type_video"),
                t!("hover.docs"),
                t!("hover.text_files"),
                t!("filter.type_folder"),
                t!("filter.type_archive"),
                t!("filter.type_audio"),
                t!("settings.font"),
                t!("settings.title"),
            ];
            let panel = div()
                .id("hover-types")
                .occlude()
                .flex()
                .flex_col()
                .p(theme::s_4())
                .bg(gpui::Rgba {
                    a: 1.,
                    ..theme::overlay()
                })
                .border_1()
                .border_color(theme::line())
                .rounded(theme::r_8())
                .shadow(theme::elev_menu())
                .text_color(theme::text())
                .text_size(theme::fs_14())
                .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(|this, b: &bool, _, cx| this.menu_hover(1, *b, cx)))
                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .children(labels.into_iter().enumerate().map(|(i, label)| {
                    let enabled = if i == 4 {
                        s.hover_folders
                    } else {
                        i < 8 && ((s.hover_disabled_types & (1 << i) == 0) != (i == 6))
                    };
                    let title = label.into_owned();
                    div()
                        .id(("hover-kind", i))
                        .debug_selector(move || format!("hover-kind-{i}"))
                        .when(i < 8, |d| d.a11y_toggle(title.clone(), enabled))
                        .when(i == 8, |d| {
                            d.a11y_button(title.clone())
                                .border_t_1()
                                .border_color(theme::line())
                        })
                        .flex()
                        .items_center()
                        .gap(theme::s_8())
                        .px(theme::s_8())
                        .h(theme::h_ctl_sm())
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .rounded(theme::r_4())
                        .when(self.hover_menu.keyboard && at == i, |d| {
                            d.bg(theme::wash_strong()).shadow(theme::focus_ring())
                        })
                        .hover(|d| d.bg(theme::wash()))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            this.hover_choice(i, w, cx);
                        }))
                        .child(div().w(theme::s_24()).flex().items_center().text_color(theme::signal())
                            .when(i == 8, |d| d.child(gpui::svg()
                                .path(crate::assets::Icon::Settings.path())
                                .size(theme::icon()).text_color(theme::text())))
                            .when(i != 8 && enabled, |d| d.child("✓")))
                        .child(title)
                }));
            div().absolute().bottom(theme::s_24()).right_0().child(
                gpui::deferred(
                    gpui::anchored()
                        .anchor(gpui::Anchor::BottomRight)
                        .snap_to_window_with_margin(theme::s_8())
                        .child(panel),
                )
                .with_priority(3),
            )
        });
        div()
            .id("hover-button-host")
            .size(theme::s_24())
            .relative()
            .flex_none()
            .child(
                div()
                    .id("status-hover-preview")
                    .debug_selector(|| "status-hover-preview".into())
                    .key_context("HoverToggle")
                    .track_focus(&self.hover_keys)
                    .focus_visible(|d| d.shadow(theme::focus_ring()))
                    .a11y_toggle(tip, on)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme::s_24())
                    .rounded(theme::r_4())
                    .text_color(if on {
                        theme::signal()
                    } else {
                        theme::text_muted()
                    })
                    .hover(|d| d.bg(theme::wash_strong()))
                    .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                    .on_hover(cx.listener(|this, b: &bool, _, cx| this.menu_hover(0, *b, cx)))
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| {
                        let k = &e.keystroke;
                        if k.modifiers != gpui::Modifiers::none() {
                            return;
                        }
                        let row = this.hover_menu.row.filter(|_| this.hover_menu.keyboard);
                        match k.key.as_str() {
                            "up" | "down" => {
                                let down = k.key == "down";
                                this.hover_menu.timer = None;
                                this.hover_menu.keyboard = true;
                                this.hover_menu.row =
                                    Some(row.map_or(if down { 0 } else { 8 }, |i| {
                                        (i + if down { 1 } else { 8 }) % 9
                                    }));
                            }
                            "enter" | "space" => {
                                if let Some(i) = row {
                                    this.hover_choice(i, w, cx);
                                } else {
                                    this.switch_hover(cx);
                                }
                            }
                            "escape" => {
                                if this.hover_menu.row.is_none() {
                                    w.focus(&this.list_focus, cx);
                                }
                                this.hover_menu = Default::default();
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.hover_menu = Default::default();
                        this.switch_hover(cx);
                    }))
                    .bg(gpui::Rgba {
                        a: 1.,
                        ..theme::overlay()
                    })
                    .child(
                        gpui::svg()
                            .path(icon.path())
                            .flex_none()
                            .size(theme::scaled_px(18.))
                            .text_color(if on { theme::signal() } else { theme::text() }),
                    ),
            )
            .children(menu)
            .into_any_element()
    }
}
