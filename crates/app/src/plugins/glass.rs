// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tint the existing DWM material once, leaving content and hit targets intact.
use crate::{settings::Settings, theme};
use gpui::Rgba;
use std::cell::Cell;

thread_local! {
    static TILE_ART: Cell<u8> = const { Cell::new(0) };
    static TOOL_ART: Cell<u8> = const { Cell::new(0) };
    static FILE_ART: Cell<bool> = const { Cell::new(false) };
    static FROSTED: Cell<bool> = const { Cell::new(false) };
    static STRENGTH: Cell<u8> = const { Cell::new(60) };
    static ANGLE: Cell<u16> = const { Cell::new(165) };
    static OPACITY: Cell<u8> = const { Cell::new(0) };
}

pub(crate) fn apply(s: &Settings) {
    FILE_ART.set(s.file_icons == crate::settings::FileIcons::Flutto);
    TILE_ART.set(s.tile_art);
    TOOL_ART.set(s.tool_art);
    FROSTED.set(s.frosted_glass);
    STRENGTH.set(s.glass_strength.min(100));
    ANGLE.set(s.glass_angle.min(360));
    OPACITY.set(if s.glass_style && s.glass_strength > 0 && theme::mica() {
        s.glass_opacity.clamp(70, 100)
    } else {
        0
    });
}

pub(crate) fn flutto_files() -> bool { FILE_ART.get() }

pub(crate) fn tile_art() -> u8 {
    match TILE_ART.get() {
        v @ 1..=3 => v,
        _ if frosted() => 3,
        _ if enabled() => 2,
        _ => 1,
    }
}

pub(crate) fn tool_art() -> u8 {
    match TOOL_ART.get() {
        v @ 1..=3 => v,
        _ if frosted() => 3,
        _ => 1,
    }
}

pub(crate) fn control_ink(icon: crate::assets::Icon) -> Option<Rgba> {
    use crate::assets::Icon;
    match tool_art() {
        2 => Some(match icon {
            Icon::Refresh | Icon::Plus => gpui::rgb(if theme::is_dark() { 0x76dfba } else { 0x157359 }),
            Icon::Settings => gpui::rgb(if theme::is_dark() { 0xc2b5ff } else { 0x6854a4 }),
            _ => blue(),
        }),
        3 => Some(gpui::rgb(if theme::is_dark() { 0xbad8ec } else { 0x395e78 })),
        _ => None,
    }
}

pub(crate) fn frosted() -> bool {
    enabled() && FROSTED.get()
}

pub(crate) fn blue() -> Rgba {
    gpui::rgb(if theme::is_dark() { 0x85bfed } else { 0x367fb3 })
}

pub(crate) fn angle() -> f32 {
    f32::from(ANGLE.get())
}

pub(crate) fn strength() -> f32 {
    f32::from(STRENGTH.get()) / 100.
}

pub(crate) fn enabled() -> bool {
    OPACITY.get() != 0
}

// The paper is above the frame. Solve for the top layer's alpha so the
// combined opacity matches the requested percentage, including at 100%.
fn layers(percent: u8, base: f32) -> (f32, f32) {
    let target = f32::from(percent) / 100.;
    if percent == 100 {
        return (1., 1.);
    }
    // Leave more of the desktop material exposed even with the paper tint.
    let frame = (base * (1. - 0.42 * strength()) * target).min(target - 0.24);
    (frame, (target - frame) / (1. - frame))
}

pub(crate) fn frame() -> Rgba {
    let mut color = theme::frame();
    if enabled() {
        color.a = layers(OPACITY.get(), color.a).0;
    }
    color
}

pub(crate) fn paper() -> Rgba {
    let mut color = theme::paper();
    if frosted() {
        let pearl = if theme::is_dark() { 0x1b212a } else { 0xfafcff };
        color = theme::blend(color, gpui::rgb(pearl), strength());
    }
    if enabled() {
        color.a = layers(OPACITY.get(), theme::frame().a).1;
    }
    color
}

// One gradient for the whole frame. Equal alpha at both ends keeps the
// composited file pane opacity independent of its position in the window.
pub(crate) fn frost() -> gpui::Background {
    let [start, end] = frame_stops();
    gpui::linear_gradient(
        angle(),
        gpui::linear_color_stop(start, 0.),
        gpui::linear_color_stop(end, 1.),
    )
}

pub(crate) fn frame_stops() -> [Rgba; 2] {
    let base = frame();
    let dark = theme::is_dark();
    if frosted() {
        let (light, shade) = if dark { (0x283e52, 0x182532) } else { (0xbad6ee, 0xe4f1fb) };
        let tint = |rgb| Rgba {
            a: base.a,
            ..theme::blend(base, gpui::rgb(rgb), strength().sqrt())
        };
        return [tint(light), tint(shade)];
    }
    let tint = |rgb| Rgba {
        a: base.a,
        ..theme::blend(base, gpui::rgb(rgb), strength() * if dark { 0.54 } else { 0.72 })
    };
    [
        tint(if dark { 0x255072 } else { 0x80cafa }),
        tint(if dark { 0x42375e } else { 0xd2bafb }),
    ]
}

fn facet_stops(frosted: bool) -> [Rgba; 2] {
    if frosted {
        [sheen(0.66, 0.18), sheen(0.37, 0.095)]
    } else {
        [sheen(0.88, 0.17), sheen(0.18, 0.028)]
    }
}

pub(crate) fn facet_center() -> Rgba {
    let [start, end] = facet_stops(frosted());
    theme::blend(start, end, 0.5)
}

fn facet_gradient(frosted: bool) -> gpui::Background {
    let [start, end] = facet_stops(frosted);
    gpui::linear_gradient(
        angle(),
        gpui::linear_color_stop(start, 0.),
        gpui::linear_color_stop(end, 1.),
    )
}

pub(crate) fn frosted_facet() -> gpui::Background {
    facet_gradient(true)
}

pub(crate) fn facet() -> gpui::Background {
    facet_gradient(frosted())
}

pub(crate) fn sheen(light: f32, dark: f32) -> Rgba {
    let mut white = theme::glass_highlight();
    white.a = strength() * if theme::is_dark() { dark } else { light };
    white
}

#[cfg(test)]
mod tests {
    #[test]
    fn glass_frame_keeps_material_visible_with_paper_tint() {
        let (frame, paper) = super::layers(90, 0.7);
        assert!(frame < 0.5 && paper > 0.8);
        assert_eq!(super::layers(100, 0.7), (1., 1.));
    }

    #[test]
    fn glass_layers_preserve_requested_opacity() {
        for base in [0., 0.35, 0.78, 1.] {
            for pct in 70..=100 {
                let (frame, paper) = super::layers(pct, base);
                assert!((0.0..=1.).contains(&paper));
                assert!((frame + (1. - frame) * paper - f32::from(pct) / 100.).abs() < 0.00001);
            }
        }
    }
}
