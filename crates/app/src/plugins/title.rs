// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use crate::theme;
use gpui::{AnyElement, App, Window, div, prelude::*};

pub(crate) fn active_opacity() -> u8 {
    if theme::is_dark() { 70 } else { 100 }
}
pub(crate) const INACTIVE_PERCENT: u8 = 40;

/// Keep the search hint legible over a window color. A focused field already
/// has its own opaque background. Never tint a search moved to the path bar.
pub(crate) fn search_backdrop(
    input: &gpui::Entity<crate::text_input::TextInput>,
    colored: bool,
    focused: bool,
    cx: &mut App,
) -> Option<gpui::Rgba> {
    let tinted = colored && !focused;
    if input.read(cx).strong_placeholder() != tinted {
        input.update(cx, |field, cx| field.set_strong_placeholder(tinted, cx));
    }
    tinted.then(|| {
        // Frosted glass already halves the color underneath the field.
        let a = if super::glass::frosted() { 0.36 } else { 0.68 };
        gpui::Rgba { a, ..theme::surface() }
    })
}

/// Resolved once per window per frame, shared by the paint and the controls.
#[derive(Clone, Copy)]
pub(crate) struct Tint {
    ink: gpui::Rgba,
    opacity: u8,
    ratio: f32,
}

impl Tint {
    pub(crate) fn individual(color: arke_core::tags::TagColor, active: bool, _cx: &App) -> Self {
        let (opacity, percent) = (active_opacity(), INACTIVE_PERCENT);
        #[cfg(feature = "labs")]
        let (color, opacity, percent) = {
            let lab = crate::labs::tabs::current(_cx).window;
            if lab.enabled {
                let color = if active { color } else { lab.inactive.unwrap_or(color) };
                (color, lab.opacity.unwrap_or(opacity), lab.percent)
            } else {
                (color, opacity, percent)
            }
        };
        let ratio = if active { 1. } else { f32::from(percent.min(100)) / 100. };
        Self { ink: theme::tag(color), opacity, ratio }
    }

    fn stops(self) -> [gpui::Rgba; 2] {
        let mut fill = self.ink;
        fill.a *= self.ratio * f32::from(self.opacity.min(100)) / 100.;
        if super::glass::frosted() {
            fill.a *= 0.5;
        }
        let mut reflection = fill;
        if super::glass::enabled() {
            reflection.a *= 1. - 0.76 * super::glass::strength();
        }
        [fill, reflection]
    }

    // Estimate the tint over the frame, including the direction of the glass
    // gradient. DWM's desktop pixels are deliberately never read back.
    pub(crate) fn backdrop(self, right: bool) -> Option<gpui::Rgba> {
        self.estimate_backdrop(right, false)
    }

    // A thin stroke near the pane is sensitive to the glass layer's
    // opacity. Keep the existing title text and icon estimates unchanged.
    pub(crate) fn underline_backdrop(self, right: bool) -> Option<gpui::Rgba> {
        (super::glass::enabled() && theme::mica())
            .then(|| self.estimate_backdrop(right, true))
            .flatten()
    }

    fn estimate_backdrop(self, right: bool, composite_glass: bool) -> Option<gpui::Rgba> {
        let [start, end] = self.stops();
        if start.a == 0. {
            return None;
        }
        let mut base = theme::frame_solid();
        let mut fill = start;
        if super::glass::enabled() {
            let [a, b] = super::glass::frame_stops();
            let direction = super::glass::angle().to_radians().sin();
            let t = 0.5 + (if right { 0.4 } else { -0.3 }) * direction;
            base = theme::blend(a, b, t);
            if composite_glass {
                base = theme::blend(theme::paper(), base, base.a);
            }
            fill = theme::blend(start, end, t);
        }
        Some(gpui::Rgba { a: 1., ..theme::blend(base, fill, fill.a) })
    }
}

// Lookup shared by title painting and contrast estimation on uncolored windows.
fn resolve(
    individual: Option<Tint>,
    active: bool,
    cx: &App,
) -> Option<(crate::settings::TitleHighlight, Tint)> {
    use crate::settings::{SettingsStore, TitleStyle};
    let enabled = crate::plugins::TITLE.active(cx);
    if individual.is_none() && (!enabled || !active) {
        return None;
    }
    let mut look = SettingsStore::try_global(cx)?.read(cx).settings.title_highlight;
    let tint = if let Some(tint) = individual {
        if !enabled || look.style != TitleStyle::Both {
            look.style = TitleStyle::Fill;
        }
        tint
    } else {
        if look.style == TitleStyle::Off {
            return None;
        }
        let ink = look.ink();
        #[cfg(windows)]
        let ink = if let Some((item, _)) =
            super::profiles::view().filter(|(p, _)| p.tint && super::PROFILES.active(cx))
        {
            gpui::rgb(item.color)
        } else {
            ink
        };
        Tint { ink, opacity: look.opacity, ratio: 1. }
    };
    Some((look, tint))
}

pub(crate) fn default_tab_backdrop(active: bool, right: bool, cx: &App) -> gpui::Rgba {
    use crate::settings::TitleStyle;
    resolve(None, active, cx)
        .filter(|(look, _)| matches!(look.style, TitleStyle::Both | TitleStyle::Fill))
        .and_then(|(_, tint)| tint.backdrop(right))
        .unwrap_or_else(theme::frame_solid)
}

/// Beneath the title controls and above the frame, never over a separate strip of tabs.
/// An absolute, non-interactive layer keeps the caption hit tests and pane geometry intact.
pub(crate) fn highlight(
    window: &Window,
    individual: Option<Tint>,
    cx: &App,
) -> Option<AnyElement> {
    use crate::settings::TitleStyle;
    let (look, tint) = resolve(individual, window.is_window_active(), cx)?;
    let Tint { mut ink, ratio, .. } = tint;
    if ratio == 0. {
        return None;
    }
    ink.a *= ratio;
    let [fill, reflection] = tint.stops();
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
                            .border_color(super::glass::sheen(0.7 * ratio, 0.16 * ratio))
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
/// Shared tail of page, settings and integrated tab titles.
pub(crate) fn page_controls(tint: Option<Tint>, window: &Window, cx: &App) -> AnyElement {
    theme::with_title_icons(tint.and_then(|t| t.backdrop(true)), || {
        div().flex().items_center()
            .children(pin(window, cx))
            .child(crate::explorer::caption_buttons(window))
            .into_any_element()
    })
}

pub(crate) fn pin(window: &Window, cx: &App) -> Option<AnyElement> {
    use crate::a11y::A11yExt as _;
    use crate::keynav::KeyStop as _;
    if !show_pin(window, cx) {
        return None;
    }
    let enabled = top(window);
    let ink = theme::title_icon(if enabled { theme::signal() } else { theme::text_muted() });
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
                    .text_color(ink)
                    .size(theme::icon()),
            )
            // When the accent cannot distinguish the pinned state, mark it
            // inside the existing hit target without moving adjacent buttons.
            .when(enabled && ink != theme::signal(), |d| {
                d.relative().child(
                    div().absolute().bottom(theme::s_4())
                        .w(theme::scaled_px(12.)).h(theme::s_2()).bg(ink),
                )
            })
            .tooltip(crate::workspace::tooltip(name))
            .on_click(|_, w, cx| {
                cx.stop_propagation();
                w.dispatch_action(Box::new(crate::explorer::ToggleTop), cx);
            })
            .into_any_element(),
    )
}
