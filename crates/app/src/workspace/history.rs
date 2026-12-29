// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-window history menus. Entries are shared by the Arke settings store.
//! A snapshot keeps a row stable if another window opens something meanwhile.
mod book;
use super::{ClosedTab, Workspace};
use crate::{
    a11y::A11yExt as _, assets::Icon, explorer::Explorer, plugins::HISTORY,
    settings::SettingsStore, theme,
};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, MouseButton, MouseDownEvent, Pixels, Point, Window,
    div, point, prelude::*, px,
};
use rust_i18n::t;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Files,
    Folders,
    Tabs,
}
impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Files => "hist.files",
            Self::Folders => "hist.folders",
            Self::Tabs => "hist.tabs",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Files => "history-files",
            Self::Folders => "history-folders",
            Self::Tabs => "history-tabs",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Files => Icon::FileExt,
            Self::Folders => Icon::Folder,
            Self::Tabs => Icon::History,
        }
    }
    fn rows(self, store: &SettingsStore) -> Vec<Item> {
        let s = &store.settings;
        let state = store.state.get();
        let n = usize::from(s.history_limit.clamp(1, 50));
        match self {
            Self::Tabs => s
                .history_tabs
                .iter()
                .filter_map(|tab| {
                    Some(Item {
                        path: tab.history_path()?.to_owned(),
                        tab: Some(tab.clone()),
                    })
                })
                .take(n)
                .collect(),
            _ => {
                let paths = if self == Self::Files {
                    &s.history_files
                } else {
                    &state.recent
                };
                paths
                    .iter()
                    .filter(|p| p.is_absolute() && !arke_core::site::off_disk(p))
                    .take(n)
                    .map(|p| Item {
                        path: p.clone(),
                        tab: None,
                    })
                    .collect()
            }
        }
    }
}
#[derive(Clone)]
struct Item {
    path: PathBuf,
    tab: Option<ClosedTab>,
}
pub(super) struct Menu {
    cursor: Option<usize>,
    scroll: gpui::ScrollHandle,
    kind: Kind,
    at: Point<Pixels>,
    view: Entity<Explorer>,
    rows: Vec<Item>,
    confirm: bool,
    hover: Option<usize>,
    book: book::State,
    _watch: gpui::Subscription,
}
pub(super) fn basename(p: &Path) -> String {
    p.file_name()
        .unwrap_or_else(|| p.as_os_str())
        .to_string_lossy()
        .into_owned()
}
impl Workspace {
    pub(super) fn key_history(&mut self, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !HISTORY.active(cx) {
            return;
        }
        self.end_group_panel(w, cx);
        self.clock(w, cx);
        let m = self.history_menu.as_mut().unwrap();
        m.kind = [Kind::Files, Kind::Folders, Kind::Tabs][n];
        m.rows = m.kind.rows(SettingsStore::global(cx).read(cx));
        m.cursor = (!m.rows.is_empty()).then_some(0);
        if n == 2 {
            self.query_book(|_| false, cx);
        }
    }
    pub(super) fn history_step(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(m) = self.history_menu.as_ref() else {
            return false;
        };
        if m.confirm || m.book.dialog_open() {
            return false;
        }
        if !matches!(key, "up" | "down" | "home" | "end" | "enter") {
            return false;
        }
        let count = m.rows.len();
        let offset = if m.kind == Kind::Tabs {
            self.book_rows(true, w, cx).len()
        } else {
            0
        };
        let m = self.history_menu.as_mut().unwrap();
        if key == "enter" {
            if let Some(i) = m.cursor {
                self.choose_history(i, false, gpui::Modifiers::none(), w, cx);
            }
            return true;
        }

        if count == 0 {
            return true;
        }
        let i = match key {
            "home" => 0,
            "end" => count - 1,
            "up" => m.cursor.unwrap_or(count).saturating_sub(1).min(count - 1),
            _ => m.cursor.map_or(0, |i| (i + 1).min(count - 1)),
        };
        m.cursor = Some(i);
        m.scroll.scroll_to_item(i + offset);
        cx.notify();
        true
    }
    pub(super) fn history_buttons(cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !HISTORY.active(cx) {
            return Vec::new();
        }
        [Kind::Files, Kind::Folders, Kind::Tabs]
            .into_iter()
            .map(|kind| {
                crate::components::IconButton::new(kind.id(), kind.icon(), t!(kind.title()))
                    .when(Self::tabs_in_title(cx), |b| {
                        b.size(crate::components::IconButtonSize::Compact)
                    })
                    .into_div_with_glyph(crate::file_icons::tool(kind.icon()))
                    .debug_selector(move || kind.id().to_owned())
                    .tooltip(crate::workspace::tooltip(t!(kind.title()).into_owned()))
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        let same = this.history_menu.as_ref().is_some_and(|m| m.kind == kind);
                        this.dismiss_favorites_popup(cx);
                        this.dismiss_history(cx);
                        if !same {
                            let rows = kind.rows(SettingsStore::global(cx).read(cx));
                            this.history_menu = Some(Menu {
                                cursor: None,
                                scroll: Default::default(),
                                book: Default::default(),
                                _watch: cx.observe(this.active_view(), |_, _, cx| cx.notify()),
                                kind,
                                at: e.position(),
                                rows,
                                view: this.active_view().clone(),
                                confirm: false,
                                hover: None,
                            });
                            if kind == Kind::Tabs {
                                this.query_book(|_| false, cx);
                            }
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }
    pub(super) fn dismiss_history(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self.history_menu.take() {
            menu.view.update(cx, |v, cx| v.end_history_hover(cx));
            cx.notify();
        }
    }
    fn choose_history(
        &mut self,
        ix: usize,
        middle: bool,
        mods: gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &self.history_menu else {
            return;
        };
        let kind = menu.kind;
        let Some(item) = menu.rows.get(ix).cloned() else {
            return;
        };
        self.dismiss_history(cx);
        match kind {
            Kind::Files => self
                .active_view()
                .clone()
                .update(cx, |v, cx| v.open_file_elsewhere(item.path, cx)),
            Kind::Folders if middle => self.open_middle_clicked(item.path, mods, window, cx),
            Kind::Folders => self.open_clicked(item.path, mods, window, cx),
            Kind::Tabs => {
                if let Some(tab) = item.tab {
                    self.reopen(tab.into(), window, cx);
                }
            }
        }
    }
    fn remove_history(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let Some(menu) = self.history_menu.as_mut() else {
            return;
        };
        if ix.is_none() && !menu.confirm {
            menu.confirm = true;
            cx.notify();
            return;
        }
        menu.view.update(cx, |v, cx| v.end_history_hover(cx));
        let kind = menu.kind;
        let item = match ix {
            Some(i) => {
                let Some(r) = menu.rows.get(i) else {
                    return;
                };
                Some(r.clone())
            }
            None => None,
        };
        let store = SettingsStore::global(cx);
        store.update(cx, |store, cx| {
            if kind == Kind::Folders {
                store.state.change(|st| {
                    st.recent
                        .retain(|p| item.as_ref().is_some_and(|r| r.path != *p))
                });
                cx.notify();
                return;
            }
            store.update(
                |s| {
                    let keep = |p: &PathBuf| item.as_ref().is_some_and(|r| r.path != *p);
                    match kind {
                        Kind::Files => {
                            s.history_files.retain(keep);
                            s.history_file_times.retain(|path, _| keep(path));
                        }
                        Kind::Folders => (),
                        Kind::Tabs => s.history_tabs.retain(|t| {
                            item.as_ref()
                                .and_then(|r| r.tab.as_ref())
                                .is_some_and(|r| !t.same_history(r))
                        }),
                    }
                },
                cx,
            )
        });
        menu.rows = kind.rows(store.read(cx));
        menu.confirm = false;
        menu.hover = None;
        cx.notify();
    }
    pub(super) fn history_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.history_menu.as_ref()?;
        if !HISTORY.active(cx) || &menu.view != self.active_view() {
            self.dismiss_history(cx);
            return None;
        }
        let kind = menu.kind;
        let viewport = window.viewport_size();
        let width = theme::scaled_px(402.).min(viewport.width * 0.88);
        let x =
            (menu.at.x - width + theme::s_16()).clamp(px(0.), (viewport.width - width).max(px(0.)));
        let y = (menu.at.y + theme::s_16()).min(viewport.height * 0.35);
        let h = (viewport.height - y - theme::s_16())
            .max(px(0.))
            .min(theme::scaled_px(570.));
        let preview_x = if x >= viewport.width - x - width {
            x
        } else {
            x + width
        };
        let mut list = div()
            .id(kind.id().to_owned() + "-list")
            .flex()
            .flex_col()
            .min_h_0()
            .track_scroll(&menu.scroll)
            .overflow_y_scroll();
        if let Some(body) = self.book_dialog(window, cx) {
            return Some(body);
        }
        if kind == Kind::Tabs {
            list = list.children(self.book_rows(true, window, cx));
        }
        if menu.rows.is_empty() {
            list = list.child(
                div()
                    .p(theme::s_16())
                    .text_color(theme::text_muted())
                    .child(t!("hist.empty").into_owned()),
            );
        }
        for (ix, item) in menu.rows.iter().enumerate() {
            let label = item
                .tab
                .as_ref()
                .map_or_else(|| basename(&item.path), ClosedTab::history_label);
            let detail = crate::place_names::path_caption(item.path.to_string_lossy().into_owned());
            let path = item.path.clone();
            let exclude = if kind == Kind::Files {
                path.parent().map(Path::to_path_buf)
            } else {
                Some(path.clone())
            };
            let row = div()
                .id(("history-entry", ix))
                .when(menu.cursor == Some(ix), |d| {
                    d.bg(theme::signal_wash()).shadow(theme::focus_ring())
                })
                .debug_selector(move || format!("history-entry-{ix}"))
                .a11y_menu_item(label.clone(), true, false, false)
                .flex()
                .flex_none()
                .items_center()
                .px(theme::s_8())
                .gap(theme::s_8())
                .h(theme::scaled_px(48.))
                .rounded(theme::r_8())
                .cursor_pointer()
                .hover(|s| s.bg(theme::wash_strong()))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        if let Some(p) = exclude.clone() {
                            this.exclude_history(p, w, cx);
                        }
                    }),
                )
                .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                    let Some(m) = this.history_menu.as_mut() else {
                        return;
                    };
                    if *over {
                        m.hover = Some(ix);
                        let at = point(preview_x, window.mouse_position().y);
                        m.view.update(cx, |v, cx| {
                            v.history_hover(path.clone(), at, preview_x > x, window, cx)
                        });
                    } else if m.hover == Some(ix) {
                        m.hover = None;
                        m.view.update(cx, |v, cx| v.leave_history_row(cx));
                    }
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.choose_history(ix, true, e.modifiers, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.choose_history(ix, false, e.modifiers(), window, cx);
                }))
                .child(
                    gpui::svg()
                        .path(kind.icon().path())
                        .size(theme::icon())
                        .flex_none()
                        .text_color(theme::text_muted()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().child(label))
                        .child(
                            div()
                                .truncate()
                                .text_size(theme::fs_12())
                                .text_color(theme::text_muted())
                                .child(detail),
                        ),
                )
                .child(
                    crate::components::IconButton::new(
                        ("history-remove", ix),
                        Icon::Close,
                        t!("hist.remove"),
                    )
                    .into_div()
                    .debug_selector(move || format!("history-remove-{ix}"))
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.remove_history(Some(ix), cx);
                        },
                    )),
                );
            list = list.child(row);
        }
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .px(theme::s_8())
            .h(theme::h_bar())
            .flex_none()
            .child(format!("{}  {}", t!(kind.title()), menu.rows.len()))
            .when(!menu.rows.is_empty(), |d| {
                d.child(
                    crate::components::Button::new(
                        "history-clear",
                        if menu.confirm {
                            t!("hist.confirm")
                        } else {
                            t!("hist.clear")
                        }
                        .into_owned(),
                    )
                    .in_row()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.remove_history(None, cx);
                    })),
                )
            });
        let panel = div()
            .id("history-panel")
            .debug_selector(|| "history-panel".to_owned())
            .absolute()
            .left(x)
            .top(y)
            .occlude()
            .w(width)
            .max_h(h)
            .flex()
            .flex_col()
            .p(theme::s_4())
            .rounded(theme::r_12())
            .shadow(theme::elev_3())
            .bg(theme::overlay())
            .border_1()
            .border_color(theme::line())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(list)
            .when(kind == Kind::Tabs, |d| d.child(self.book_footer(cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_history(cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_history(cx);
                        cx.stop_propagation();
                    }),
                )
                .child(panel)
                .children(self.book_preview(x, y, width, h, window, cx))
                .into_any_element(),
        )
    }
}
