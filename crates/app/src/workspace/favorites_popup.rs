// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The Favorites button's popup: the current favorites as a lightweight list, following the same
//! panel pattern as the history popup (`workspace/history.rs`). A left click opens the folder in
//! the current tab, a middle click in a new tab.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, Pixels, Point, Window, div,
    prelude::*, px,
};
use rust_i18n::t;

use super::Workspace;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::theme;

pub(super) struct Popup {
    at: Point<Pixels>,
    rows: Vec<(PathBuf, String, Icon)>,
}

impl Workspace {
    /// Opens the favorites popup at `at`, from the Favorites button.
    pub(super) fn open_favorites_popup(
        &mut self,
        at: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_history(cx);
        let places = Arc::clone(&self.active_view().read(cx).places);
        let rows = super::sidebar::home_favorites(&places, cx);
        self.favorites_popup = Some(Popup { at, rows });
        cx.notify();
    }

    /// Closes the favorites popup, if open.
    pub(super) fn dismiss_favorites_popup(&mut self, cx: &mut Context<Self>) {
        if self.favorites_popup.take().is_some() {
            cx.notify();
        }
    }

    fn choose_favorite(
        &mut self,
        path: PathBuf,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_favorites_popup(cx);
        if new_tab {
            let at = self.end_of_tabs();
            self.open_folder_tab(path, at, true, window, cx);
        } else {
            self.take_home_here();
            self.focus_active(window, cx);
            let view = self.active_view().clone();
            view.update(cx, |e, cx| e.navigate(path, arke_core::NavKind::New, cx));
        }
    }

    /// Draws the favorites popup over the window, with a backdrop that dismisses it on a click.
    pub(super) fn favorites_popup(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let popup = self.favorites_popup.as_ref()?;
        let viewport = window.viewport_size();
        let width = theme::scaled_px(320.).min(viewport.width * 0.88);
        let x = (popup.at.x - theme::s_16()).clamp(px(0.), (viewport.width - width).max(px(0.)));
        let y = (popup.at.y + theme::s_16()).min((viewport.height - theme::s_16()).max(px(0.)));
        let h = (viewport.height - y - theme::s_16())
            .max(px(0.))
            .min(theme::scaled_px(480.));
        let mut list = div()
            .id("favorites-popup-list")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll();
        if popup.rows.is_empty() {
            list = list.child(
                div()
                    .p(theme::s_16())
                    .text_color(theme::text_muted())
                    .child(t!("layout.favorites_empty").into_owned()),
            );
        }
        for (ix, (path, label, icon)) in popup.rows.iter().enumerate() {
            let label = label.clone();
            let path_middle = path.clone();
            let path = path.clone();
            let icon = *icon;
            list = list.child(
                div()
                    .id(("favorites-popup-entry", ix))
                    .debug_selector(move || format!("favorites-popup-entry-{ix}"))
                    .a11y_menu_item(label.clone(), true, false, false)
                    .flex()
                    .flex_none()
                    .items_center()
                    .px(theme::s_8())
                    .gap(theme::s_8())
                    .h(theme::scaled_px(40.))
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::wash_strong()))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.choose_favorite(path_middle.clone(), true, window, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.choose_favorite(path.clone(), false, window, cx);
                    }))
                    .child(
                        gpui::svg()
                            .path(icon.path())
                            .size(theme::icon())
                            .flex_none()
                            .text_color(theme::text_muted()),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(label)),
            );
        }
        let header = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .px(theme::s_8())
            .h(theme::h_bar())
            .flex_none()
            .text_color(theme::text_muted())
            .child(
                gpui::svg()
                    .path(Icon::Pin.path())
                    .size(theme::icon())
                    .flex_none(),
            )
            .child(t!("layout.favorites_button").into_owned());
        let panel = div()
            .id("favorites-popup")
            .debug_selector(|| "favorites-popup".to_owned())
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
            .child(list);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_favorites_popup(cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.dismiss_favorites_popup(cx);
                        cx.stop_propagation();
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}
