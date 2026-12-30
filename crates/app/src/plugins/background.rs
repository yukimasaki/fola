// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The same white removal for a small, live preview and the final background.
//! Pixels are straight-alpha RGBA, before conversion to a GPUI texture.

mod disk;
mod display;
pub(crate) use display::{Display, configure, image, track_drag};

use crate::settings::Settings;
use arke_core::thumbs::Thumbnail;
use std::collections::VecDeque;

pub(crate) const MAX_TOLERANCE: u8 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct White {
    tolerance: u8,
    edges: bool,
}

impl White {
    pub(crate) fn from_settings(s: &Settings) -> Option<Self> {
        (s.background_transparent && super::BACKGROUND.enabled(s)).then_some(Self {
            tolerance: s.background_tolerance.min(MAX_TOLERANCE),
            edges: s.background_edges,
        })
    }

    /// Fully transparent pixels can connect an existing transparent border to white.
    /// A near-white pixel retains a proportional share of its previous alpha. Remove
    /// the corresponding white matte to avoid pale outlines over a dark surface.
    fn fade(self, pixel: &mut [u8]) -> bool {
        let distance = 255 - pixel[0].min(pixel[1]).min(pixel[2]);
        if pixel[3] == 0 {
            return true;
        }
        if distance > self.tolerance {
            return false;
        }
        if distance == 0 {
            pixel.fill(0);
        } else {
            let span = u16::from(self.tolerance) + 1;
            let d = u16::from(distance);
            pixel[3] = ((u16::from(pixel[3]) * d + span / 2) / span) as u8;
            for channel in &mut pixel[..3] {
                *channel = (255 - (u16::from(255 - *channel) * span + d / 2) / d) as u8;
            }
        }
        true
    }

    pub(crate) fn apply(self, thumb: &mut Thumbnail) {
        let w = thumb.width as usize;
        let h = thumb.height as usize;
        let (pixels, rest) = thumb.rgba.as_chunks_mut::<4>();
        if w == 0 || h == 0 || w.checked_mul(h) != Some(pixels.len()) || !rest.is_empty() {
            return;
        }
        if !self.edges || w < 3 || h < 3 {
            for pixel in pixels {
                self.fade(pixel);
            }
            return;
        }
        // Four-connected flood fill. Mark at enqueue time, so each pixel is
        // considered only once even on a completely white page.
        let mut seen = vec![0_u8; pixels.len().div_ceil(8)];
        let mut queue = VecDeque::new();
        let mut visit = |i: usize, queue: &mut VecDeque<usize>| {
            let byte = &mut seen[i / 8];
            let bit = 1 << (i % 8);
            if *byte & bit == 0 {
                *byte |= bit;
                if self.fade(&mut pixels[i]) {
                    queue.push_back(i);
                }
            }
        };
        for x in 0..w {
            visit(x, &mut queue);
            visit((h - 1) * w + x, &mut queue);
        }
        for y in 1..h - 1 {
            visit(y * w, &mut queue);
            visit((y + 1) * w - 1, &mut queue);
        }
        while let Some(i) = queue.pop_front() {
            if i >= w {
                visit(i - w, &mut queue);
            }
            if i < (h - 1) * w {
                visit(i + w, &mut queue);
            }
            if !i.is_multiple_of(w) {
                visit(i - 1, &mut queue);
            }
            if !(i + 1).is_multiple_of(w) {
                visit(i + 1, &mut queue);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_enclosed_white_and_diagonal_gaps_and_source_alpha() {
        let white = White {
            tolerance: 12,
            edges: true,
        };
        let mut image = Thumbnail {
            width: 5,
            height: 5,
            rgba: vec![255; 100],
        };
        for i in [7, 11, 13, 17] {
            image.rgba[4 * i..4 * i + 4].copy_from_slice(&[0, 0, 0, 255]);
        }
        let original = image.clone();
        white.apply(&mut image);
        assert_eq!(image.rgba[3], 0);
        assert_eq!(image.rgba[4 * 12 + 3], 255);
        assert_eq!(image.rgba[4 * 17 + 3], 255);
        let mut all = original.clone();
        White {
            edges: false,
            ..white
        }
        .apply(&mut all);
        assert_eq!(all.rgba[4 * 12 + 3], 0);
        assert_eq!(original.rgba[3], 255);
        let mut faint = [249, 250, 255, 128];
        assert!(
            !White {
                tolerance: 0,
                ..white
            }
            .fade(&mut faint)
        );
        assert!(white.fade(&mut faint));
        assert_eq!(faint, [242, 244, 255, 59]);
        let mut outside = [242, 255, 255, 255];
        assert!(!white.fade(&mut outside));
        assert_eq!(outside[3], 255);
    }

    #[test]
    fn legacy_and_disabled_settings_do_not_enable_white_removal() {
        let mut s = Settings::default();
        assert_eq!(White::from_settings(&s), None);
        s.background_transparent = true;
        assert_eq!(
            White::from_settings(&s),
            Some(White {
                tolerance: 12,
                edges: true
            })
        );
        super::super::BACKGROUND.set(&mut s, false);
        assert_eq!(White::from_settings(&s), None);
    }
}
