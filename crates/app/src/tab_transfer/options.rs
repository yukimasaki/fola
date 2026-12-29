// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Runtime tuning exists only in Labs. Other builds use the same constant defaults.
macro_rules! options {
    ($name:ident { $($key:ident: $ty:ty = $default:expr),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        #[cfg_attr(feature="labs", derive(serde::Serialize, serde::Deserialize), serde(default, deny_unknown_fields))]
        pub(super) struct $name { $(pub(super) $key: $ty),+ }
        impl Default for $name {
            fn default() -> Self { Self { $($key: $default),+ } }
        }
    }
}
options!(Animation {
    fps: u32 = 60,
    vsync: bool = true,
    start_delay_ms: u64 = 300,
    fade_in_ms: u64 = 200,
    fade_out_ms: u64 = 250,
});
options!(Water {
    smoothing_ms: u64 = 180,
    opacity: f32 = 0.55,
    surface_thickness: f32 = 1.0
});
options!(Trail {
    speed: f32 = 1.,
    thickness: f32 = 1.,
    length: f32 = 1.,
    count: usize = 7,
    opacity: f32 = 0.75,
    glow: f32 = 0.4,
    fade: bool = true,
    curvature: f32 = 1.,
    segments: usize = 22,
});
options!(Options {
    animation: Animation = Animation::default(),
    water: Water = Water::default(),
    steam: Trail = Trail {
        thickness: 1.2,
        ..Trail::default()
    },
    rain: Trail = Trail::default(),
});
#[cfg(feature = "labs")]
impl Options {
    pub(super) fn valid(&self) -> bool {
        let a = self.animation;
        (1..=120).contains(&a.fps)
            && a.start_delay_ms <= 5000
            && a.fade_in_ms <= 3000
            && a.fade_out_ms <= 3000
            && self.water.smoothing_ms <= 2000
            && (0.0..=1.).contains(&self.water.opacity)
            && (0.0..=5.).contains(&self.water.surface_thickness)
            && [self.steam, self.rain].iter().all(|t| {
                (0.05..=5.).contains(&t.speed)
                    && (0.1..=6.).contains(&t.thickness)
                    && (0.05..=3.).contains(&t.length)
                    && (1..=20).contains(&t.count)
                    && (0.0..=1.).contains(&t.opacity)
                    && (0.0..=1.).contains(&t.glow)
                    && (0.0..=4.).contains(&t.curvature)
                    && (2..=64).contains(&t.segments)
            })
    }
}
