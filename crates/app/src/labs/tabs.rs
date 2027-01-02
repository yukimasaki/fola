// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Profile-local previews. Only this Labs build reads this file, never the settings codec.
use crate::theme;
use gpui::{App, Global, Pixels};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Shape {
    #[default]
    Card,
    Hanging,
    Flat,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Align {
    #[default]
    Top,
    Bottom,
    Independent,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Accent {
    Top,
    #[default]
    Bottom,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Tone {
    pub active: u16,
    pub inactive: u8,
    pub lift: u8,
    pub shadow: u8,
    pub blur: u8,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            active: 100,
            inactive: 55,
            lift: 0,
            shadow: 0,
            blur: 4,
        }
    }
}

impl Tone {
    pub(crate) const MAX_ACTIVE: u16 = 400;

    fn active_fraction(&self) -> f32 {
        f32::from(self.active) / 100.
    }

    fn valid(&self) -> bool {
        self.active <= Self::MAX_ACTIVE
            && self.inactive <= 100
            && self.lift <= 30
            && self.shadow <= 60
            && self.blur <= 16
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Design {
    pub shape: Shape,
    pub top: u8,
    pub bottom: u8,
    pub height: u8,
    pub gap: u8,
    pub row_gap: u8,
    /// Top, right, bottom, left. Geometry stays independent of the border.
    pub edges: [bool; 4],
    pub stroke: u8,
    pub opacity: u8,
    // Keep dev.213's field names at the top level for existing drafts and saved designs.
    #[serde(flatten)]
    pub labs_tone: Tone,
    pub use_glass: bool,
    pub glass_tone: Tone,
    pub accent: Accent,
    pub thickness: u8,
    pub align: Align,
    pub reverse: bool,
}
impl Default for Design {
    fn default() -> Self {
        Self {
            shape: Shape::Card,
            top: 8,
            bottom: 8,
            height: 32,
            gap: 4,
            row_gap: 4,
            edges: [true; 4],
            stroke: 1,
            opacity: 12,
            labs_tone: Tone::default(),
            use_glass: false,
            glass_tone: Tone {
                active: 95,
                inactive: 100,
                ..Tone::default()
            },
            accent: Accent::Bottom,
            thickness: 2,
            align: Align::Top,
            reverse: false,
        }
    }
}

impl Design {
    // Build legacy presets for compatibility tests without a shape editor.
    #[cfg(test)]
    pub(crate) fn shape(&mut self, shape: Shape) {
        self.shape = shape;
        (self.top, self.bottom, self.edges, self.labs_tone.shadow) = match shape {
            Shape::Card => (8, 8, [true; 4], 0),
            Shape::Hanging => (0, 10, [false, true, true, true], 12),
            Shape::Flat => (0, 0, [false; 4], 0),
        };
    }

    pub(crate) fn tone(&self) -> &Tone {
        if self.use_glass {
            &self.glass_tone
        } else {
            &self.labs_tone
        }
    }

    pub(crate) fn tone_mut(&mut self) -> &mut Tone {
        if self.use_glass {
            &mut self.glass_tone
        } else {
            &mut self.labs_tone
        }
    }

    pub(crate) fn px(value: u8) -> Pixels {
        theme::scaled_px(f32::from(value))
    }
    pub(crate) fn height_px(self) -> Pixels {
        Self::px(self.height).max(theme::h_ctl_sm())
    }
    fn valid(&self) -> bool {
        self.top <= 16
            && self.bottom <= 16
            && (26..=48).contains(&self.height)
            && self.gap <= 20
            && self.row_gap <= 20
            && self.stroke <= 4
            && self.opacity <= 100
            && self.labs_tone.valid()
            && self.glass_tone.valid()
            && (1..=6).contains(&self.thickness)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ThemeState {
    pub enabled: bool,
    pub window: WindowTint,
    pub draft: Design,
    pub slots: [Option<Design>; 3],
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    #[serde(skip_serializing_if = "Option::is_none")]
    pin_limit: Option<u8>,
    light: ThemeState,
    dark: ThemeState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct WindowTint {
    pub enabled: bool,
    pub opacity: Option<u8>,
    pub inactive: Option<arke_core::tags::TagColor>,
    pub percent: u8,
}

impl Default for WindowTint {
    fn default() -> Self {
        Self {
            enabled: false,
            opacity: None,
            inactive: None,
            percent: crate::plugins::title::INACTIVE_PERCENT,
        }
    }
}

impl Book {
    fn pin_limit(&self) -> u8 {
        self.pin_limit.unwrap_or(4).clamp(2, 8)
    }
    fn mode(&mut self, dark: bool) -> &mut ThemeState {
        if dark {
            &mut self.dark
        } else {
            &mut self.light
        }
    }
    fn load(path: &Path) -> io::Result<Self> {
        let data = match super::bounded(path, 65536) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let book: Self = serde_json::from_str(&data)?;
        if [book.light, book.dark]
            .iter()
            .all(|s| s.draft.valid() && s.slots.iter().flatten().all(Design::valid))
        {
            Ok(book)
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }
    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        arke_core::fs::replace_file(
            path,
            &path.with_extension("tmp"),
            serde_json::to_vec_pretty(self)?,
        )
    }
}

#[derive(Default)]
pub(crate) struct Lab {
    book: Book,
    path: Option<PathBuf>,
    failed: bool,
    pending: Option<gpui::Task<()>>,
}
impl Global for Lab {}

pub(super) fn init(cx: &mut App) {
    let path = super::directory().join("tab-design.json");
    let mut lab = Lab::default();
    match Book::load(&path) {
        Ok(book) => {
            lab.book = book;
            lab.path = Some(path);
        }
        Err(e) => {
            // Protect unreadable or newer files from a subsequent slider drag.
            log::warn!("tab-design.json: {e}");
            lab.failed = true;
        }
    }
    cx.set_global(lab);
    cx.on_app_quit(|cx| {
        if cx.global_mut::<Lab>().pending.take().is_some() {
            flush(cx);
        }
        async {}
    })
    .detach();
}
pub(crate) fn pin_limit(cx: &App) -> u8 {
    cx.try_global::<Lab>().map_or(4, |lab| lab.book.pin_limit())
}

pub(crate) fn set_pin_limit(value: u8, cx: &mut App) {
    cx.default_global::<Lab>().book.pin_limit = Some(value.clamp(2, 8));
    flush(cx);
}

#[test]
fn preview_pin_limits() {
    let mut book: Book = serde_json::from_str("{}").unwrap();
    assert_eq!(book.pin_limit(), 4);
    for n in 0..=9 {
        book.pin_limit = Some(n);
        let saved = serde_json::to_value(&book).unwrap();
        assert_eq!(serde_json::from_value::<Book>(saved).unwrap().pin_limit(), n.clamp(2, 8));
    }
}

pub(crate) fn current(cx: &App) -> ThemeState {
    cx.try_global::<Lab>()
        .map_or_else(ThemeState::default, |s| {
            if theme::is_dark() {
                s.book.dark
            } else {
                s.book.light
            }
        })
}
pub(crate) fn active(cx: &App) -> Option<Design> {
    let s = current(cx);
    s.enabled.then_some(s.draft)
}
pub(crate) fn failed(cx: &App) -> bool {
    cx.try_global::<Lab>().is_some_and(|lab| lab.failed)
}
fn flush(cx: &mut App) {
    let lab = cx.global_mut::<Lab>();
    if let Some(path) = &lab.path {
        lab.failed = lab
            .book
            .write(path)
            .inspect_err(|e| log::warn!("tab-design.json: {e}"))
            .is_err();
        cx.set_global(super::SettingsChanged);
    }
}
pub(crate) fn change(cx: &mut App, edit: impl FnOnce(&mut ThemeState)) {
    let dark = theme::is_dark();
    let lab = cx.default_global::<Lab>();
    let state = lab.book.mode(dark);
    let before = *state;
    edit(state);
    if *state == before {
        return;
    }
    let immediate = state.enabled != before.enabled || state.slots != before.slots
        || state.window.enabled != before.window.enabled || state.window.inactive != before.window.inactive;
    lab.pending = None;
    if immediate {
        flush(cx);
    } else if lab.path.is_some() {
        // Coalesce continuous dragging. Saving a slot or switching the preview flushes immediately.
        let timer = cx.background_executor().timer(Duration::from_millis(200));
        let task = cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                flush(cx);
                cx.global_mut::<Lab>().pending = None;
            });
        });
        cx.global_mut::<Lab>().pending = Some(task);
    }
    cx.set_global(super::SettingsChanged);
}
pub(crate) fn edit(cx: &mut App, edit: impl FnOnce(&mut Design)) {
    change(cx, |state| {
        state.enabled = true;
        edit(&mut state.draft);
    });
}
impl Design {
    pub(crate) fn corners<T: gpui::Styled>(&self, mut layer: T) -> T {
        let corners = &mut layer.style().corner_radii;
        corners.top_left = Some(Self::px(self.top).into());
        corners.top_right = corners.top_left;
        corners.bottom_left = Some(Self::px(self.bottom).into());
        corners.bottom_right = corners.bottom_left;
        layer
    }

    pub(crate) fn fill(&self, active: bool) -> gpui::Rgba {
        let tone = self.tone();
        let mut fill = theme::here_fill();
        if active && tone.lift != 0 {
            let a = fill.a;
            fill = theme::blend(fill, theme::glass_highlight(), f32::from(tone.lift) / 100.);
            fill.a = a;
        }
        fill.a = if active {
            crate::plugins::tab_style::active_alpha(fill.a, tone.active)
        } else if self.use_glass {
            0.
        } else {
            fill.a * (0.65 * (f32::from(tone.inactive) / 100.))
        };
        fill
    }

    fn accent_ink(&self, surface: Option<gpui::Rgba>) -> Option<gpui::Rgba> {
        match self.accent {
            Accent::Bottom => Some(crate::plugins::tab_style::underline(surface)),
            Accent::Top if self.use_glass => Some(crate::plugins::glass::blue()),
            Accent::Top => Some(theme::signal()),
            Accent::None => None,
        }
    }

    // Paint under badges, labels, the group underline and the tab's individual color.
    pub(crate) fn layer(
        self,
        active: bool,
        horizontal: bool,
        grouped: bool,
        colored: bool,
        fill: gpui::Rgba,
        line_surface: Option<gpui::Rgba>,
    ) -> gpui::Div {
        use gpui::{div, point, prelude::*, px};
        let percent = |n| f32::from(n) / 100.;
        let tone = self.tone();
        let mut border = if active {
            theme::signal()
        } else {
            theme::text()
        };
        if self.use_glass {
            border = if active {
                theme::signal_line()
            } else {
                theme::line()
            };
            border.a = (border.a * f32::from(self.opacity) / 12.).min(1.);
        } else {
            border.a = percent(self.opacity);
        }
        let w = Self::px(self.stroke);
        let mut base = self
            .corners(div().absolute().inset_0())
            .bg(fill)
            .when(self.edges[0], |d| d.border_t(w))
            .when(self.edges[1], |d| d.border_r(w))
            .when(self.edges[2], |d| d.border_b(w))
            .when(self.edges[3], |d| d.border_l(w))
            .border_color(border);
        if tone.shadow > 0 {
            let mut color = gpui::rgb(0);
            color.a = percent(tone.shadow);
            base = base.shadow(vec![gpui::BoxShadow {
                color: color.into(),
                offset: point(px(0.), Self::px(2)),
                blur_radius: Self::px(tone.blur),
                spread_radius: px(0.),
                inset: false,
            }]);
        }
        let mut layer = div().absolute().inset_0();
        // The active gradient has already faded out at 100%. At maximum
        // strength the fill can be opaque, so avoid dividing by zero here.
        if self.use_glass && (!active || tone.active < 100) {
            use crate::plugins::glass;
            // Match the usual tab gradient, compensating for the active fill drawn over it.
            let weight = if active {
                (1. - tone.active_fraction()) / (1. - fill.a)
            } else {
                percent(tone.inactive)
            };
            if weight > 0. {
                let glass = self
                    .corners(div().absolute().inset_0())
                    .bg(glass::frosted_facet())
                    .when(!active && self.edges[0] && self.stroke > 0, |d| {
                        d.border_t_1().border_color(glass::sheen(0.95, 0.29))
                    })
                    .opacity(weight);
                layer = layer.child(glass);
            }
        }
        layer = layer.child(base);
        if active && let Some(ink) = self.accent_ink(line_surface) {
            let line = div().absolute().rounded(theme::R_FULL).bg(ink);
            let thick = Self::px(self.thickness);
            let line = if !horizontal && self.accent == Accent::Top {
                line.top(theme::s_6())
                    .bottom(theme::s_6())
                    .left(if colored { theme::s_6() } else { px(0.) })
                    .w(thick)
            } else {
                let line = line.left(theme::s_8()).right(theme::s_8()).h(thick);
                if self.accent == Accent::Top {
                    line.top_0()
                } else {
                    line.bottom(if grouped { px(3.) } else { px(0.) })
                }
            };
            layer = layer.child(line);
        }
        layer
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_lab_bottom_uses_the_accent_in_both_palettes() {
        for use_glass in [false, true] {
            let mut design = Design { use_glass, accent: Accent::Bottom, ..Design::default() };
            let accent = theme::signal();
            assert_eq!(design.accent_ink(None), Some(accent));
            let surface = Some(accent);
            assert_eq!(design.accent_ink(surface), Some(theme::title_tab_underline(accent, surface)));
            design.accent = Accent::Top;
            let top = if use_glass { crate::plugins::glass::blue() } else { accent };
            assert_eq!(design.accent_ink(surface), Some(top));
            design.accent = Accent::None;
            assert_eq!(design.accent_ink(surface), None);
        }
    }

    #[test]
    fn tab_lab_legacy_palette_round_trip() {
        let old = r#"{"light":{"enabled":true,"draft":{"shape":"Hanging","top":0,"bottom":10,
            "active":0,"inactive":0,"shadow":12,"align":"Independent","reverse":true},
            "slots":[{"active":75,"inactive":30,"shadow":9},null,null]}}"#;
        let mut book: Book = serde_json::from_str(old).unwrap();
        let d = &mut book.light.draft;
        assert!(!d.use_glass);
        assert_eq!(d.tone().active, 0);
        assert_eq!(d.tone().inactive, 0);
        assert_eq!(d.tone().shadow, 12);
        assert_eq!(book.light.slots[0].unwrap().tone().active, 75);
        d.use_glass = true;
        assert_eq!(
            (d.tone().active, d.tone().inactive, d.tone().shadow),
            (95, 100, 0)
        );
        assert_eq!(d.shape, Shape::Hanging);
        assert!(d.reverse && d.align == Align::Independent);
        d.tone_mut().active = 88;
        d.tone_mut().shadow = 2;
        d.shape(Shape::Flat);
        assert_eq!(d.tone().shadow, 2);
        d.shape(Shape::Hanging);
        d.use_glass = false;
        assert_eq!(
            (d.tone().active, d.tone().inactive, d.tone().shadow),
            (0, 0, 12)
        );
        d.use_glass = true;
        assert_eq!(d.tone().active, 88);
        book.light.slots[1] = Some(*d);
        let saved = serde_json::to_value(book).unwrap();
        assert_eq!(saved["light"]["draft"]["active"], 0);
        assert_eq!(serde_json::from_value::<Book>(saved).unwrap(), book);
    }

    #[test]
    fn tab_lab_higher_strength_preserves_previous_fill_and_stays_bounded() {
        for base in [0.1_f32, 0.5, 0.8, 1.] {
            let mut prev = 0.;
            for active in 0..=Tone::MAX_ACTIVE {
                let alpha = crate::plugins::tab_style::active_alpha(base, active);
                if active <= 100 {
                    assert_eq!(alpha, base * (0.9 * (f32::from(active) / 100.)));
                } else if active <= 200 {
                    let normal = base * 0.9;
                    let extra = f32::from(active - 100) / 100.;
                    assert_eq!(alpha, normal + extra * normal.min(1. - normal));
                }
                assert!((0.0..=1.0).contains(&alpha));
                assert!(active == 0 || alpha > prev || (prev == 1. && alpha == prev));
                prev = alpha;
            }
            assert!((prev - (base * 3.6).min(1.)).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn tab_lab_save_is_profile_local_and_checks_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tab-design.json");
        let mut book = Book::load(&path).unwrap();
        book.light.enabled = true;
        book.light.draft.reverse = true;
        book.light.draft.align = Align::Independent;
        book.light.draft.labs_tone.active = 95;
        book.light.draft.shape(Shape::Hanging);
        assert!(book.light.draft.reverse);
        assert_eq!(book.light.draft.align, Align::Independent);
        assert_eq!(book.light.draft.labs_tone.active, 95);
        assert_eq!(book.light.draft.top, 0);
        book.light.slots[1] = Some(book.light.draft);
        book.dark.draft.shape(Shape::Flat);
        book.dark.draft.labs_tone.lift = 12;
        book.write(&path).unwrap();
        assert_eq!(Book::load(&path).unwrap(), book);
        assert_eq!(book.dark.slots, [None; 3]);
        book.dark.draft.labs_tone.active = Tone::MAX_ACTIVE;
        book.dark.draft.glass_tone.active = 300;
        book.dark.slots[0] = Some(book.dark.draft);
        book.write(&path).unwrap();
        assert_eq!(Book::load(&path).unwrap(), book);
        book.dark.draft.labs_tone.active = Tone::MAX_ACTIVE + 1;
        book.write(&path).unwrap();
        assert!(Book::load(&path).is_err());
        book.dark.draft.labs_tone.active = 200;
        book.dark.slots[0].as_mut().unwrap().glass_tone.active = 401;
        book.write(&path).unwrap();
        assert!(Book::load(&path).is_err());
        book.dark.slots[0] = None;
        book.light.draft.height = 0;
        book.write(&path).unwrap();
        assert!(Book::load(&path).is_err());
    }
}
