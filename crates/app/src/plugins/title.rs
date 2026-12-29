// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use crate::theme;
use gpui::{AnyElement, App, Window, div, prelude::*};

/// Beneath the title controls and above the frame, never over a separate strip of tabs.
/// An absolute, non-interactive layer keeps the caption hit tests and pane geometry intact.
pub(crate) fn highlight(window: &Window, cx: &App) -> Option<AnyElement> {
    use crate::settings::{SettingsStore, TitleStyle};
    if !crate::plugins::TITLE.active(cx) || !window.is_window_active() {
        return None;
    }
    let look = SettingsStore::try_global(cx)?
        .read(cx)
        .settings
        .title_highlight;
    if look.style == TitleStyle::Off {
        return None;
    }
    let ink = look.ink();
    #[cfg(windows)]
    let ink = if let Some((item, _)) =
        super::profiles::view().filter(|(p, _)| p.tint && super::PROFILES.active(cx))
    {
        gpui::rgb(item.color).into()
    } else {
        ink
    };
    let mut fill = ink;
    fill.a = f32::from(look.opacity.min(100)) / 100.;
    if super::glass::frosted() {
        fill.a *= 0.5;
    }
    let mut reflection = fill;
    reflection.a *= 1. - 0.76 * super::glass::strength();
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(theme::h_bar())
            .when(
                matches!(look.style, TitleStyle::Both | TitleStyle::Fill),
                |d| {
                    d.debug_selector(|| "title-highlight-fill".to_owned())
                        .when(!super::glass::enabled(), |d| d.bg(fill))
                        .when(super::glass::enabled(), |d| {
                            d.bg(gpui::linear_gradient(
                                super::glass::angle(),
                                gpui::linear_color_stop(fill, 0.),
                                gpui::linear_color_stop(reflection, 1.),
                            ))
                            .border_b_1()
                            .border_color(super::glass::sheen(0.7, 0.16))
                        })
                },
            )
            .when(
                matches!(look.style, TitleStyle::Both | TitleStyle::Line),
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w_full()
                            .debug_selector(|| "title-highlight-line".to_owned())
                            .h(theme::scaled_px(f32::from(look.thickness.clamp(1, 5))))
                            .bg(ink),
                    )
                },
            )
            .into_any_element(),
    )
}

#[cfg(windows)]
pub(crate) fn top(window: &Window) -> bool {
    crate::shell::window_ref(window).is_some_and(crate::platform::is_top)
}
#[cfg(not(windows))]
pub(crate) fn top(_: &Window) -> bool {
    false
}
pub(crate) fn set_top(window: &mut Window, on: bool) {
    #[cfg(windows)]
    if let Some(h) = crate::shell::window_ref(window) {
        crate::platform::set_top(h, on);
        window.refresh();
    }
    #[cfg(not(windows))]
    let _ = (window, on);
}
pub(crate) fn show_pin(window: &Window, cx: &App) -> bool {
    cfg!(windows)
        && crate::plugins::TITLE.active(cx)
        && crate::settings::SettingsStore::try_global(cx)
            .is_some_and(|s| s.read(cx).settings.show_top_pin)
        && !crate::workspace::picker::is_picker(window.window_handle().window_id())
}
pub(crate) fn pin_width(window: &Window, cx: &App) -> gpui::Pixels {
    if show_pin(window, cx) {
        theme::h_ctl() + theme::s_2()
    } else {
        gpui::px(0.)
    }
}
pub(crate) fn pin(window: &Window, cx: &App) -> Option<AnyElement> {
    use crate::a11y::A11yExt as _;
    use crate::keynav::KeyStop as _;
    if !show_pin(window, cx) {
        return None;
    }
    let enabled = top(window);
    let name = rust_i18n::t!("cmd.toggle_top").into_owned();
    Some(
        div()
            .id("pin-window")
            .debug_selector(|| "pin-window".into())
            .a11y_button(name.clone())
            .key_stop()
            .on_key_down(|e: &gpui::KeyDownEvent, w, cx| {
                let k = &e.keystroke;
                if k.key == "tab" && !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
                    if k.modifiers.shift { crate::keynav::prev(w,cx); } else { crate::keynav::next(w,cx); }
                    cx.stop_propagation();
                }
            })
            .size(theme::h_ctl())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::r_4())
            .cursor_pointer()
            .when(enabled, |d| {
                let mut wash = theme::signal();
                wash.a = if theme::is_dark() { 0.14 } else { 0.085 };
                d.bg(wash)
                    .text_color(theme::signal())
                    .hover(|s| s.bg(theme::wash_strong()))
            })
            .when(!enabled, |d| {
                d.text_color(theme::text_muted())
                    .hover(|s| s.bg(theme::wash_strong()))
            })
            .child(
                gpui::svg()
                    .path(crate::assets::Icon::Pin.path())
                    .text_color(if enabled {
                        theme::signal()
                    } else {
                        theme::text_muted()
                    })
                    .size(theme::icon()),
            )
            .tooltip(crate::workspace::tooltip(name))
            .on_click(|_, w, cx| {
                cx.stop_propagation();
                w.dispatch_action(Box::new(crate::explorer::ToggleTop), cx);
            })
            .into_any_element(),
    )
}
