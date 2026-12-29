// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Extend a pending exit or row switch only while the pointer approaches the
//! actual near edge of a popup. Share the deadline with existing timers.
use gpui::{BackgroundExecutor, Bounds, Pixels, Point, px};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(super) struct Aim {
    last: Rc<Cell<Option<Point<Pixels>>>>,
    until: Rc<Cell<Option<Instant>>>,
}

pub(super) fn moving_away(anchor: Point<Pixels>, pos: Point<Pixels>, rect: Bounds<Pixels>) -> bool {
    if anchor.x >= rect.left() && anchor.x <= rect.right() {
        let dy = pos.y - anchor.y;
        return dy.abs() >= px(8.)
            && dy.abs() > (pos.x - anchor.x).abs()
            && ((anchor.y < rect.top() && dy < px(0.))
                || (anchor.y > rect.bottom() && dy > px(0.)));
    }
    let dx = pos.x - anchor.x;
    // Ignore jitter and predominantly vertical movement to a neighbouring row.
    dx.abs() >= px(8.)
        && dx.abs() > (pos.y - anchor.y).abs()
        && ((anchor.x < rect.left() && dx < px(0.)) || (anchor.x > rect.right() && dx > px(0.)))
}

fn approaches(from: Point<Pixels>, to: Point<Pixels>, rect: Bounds<Pixels>) -> bool {
    let distance = if from.x < rect.left() {
        rect.left() - from.x
    } else if from.x > rect.right() {
        rect.right() - from.x
    } else {
        return false;
    };
    let fraction = (to.x - from.x) / distance;
    if fraction <= 0. || fraction >= 1. {
        return false;
    }
    let y = to.y - from.y;
    // A short menu ends before a curved path toward the seek bar has
    // flattened out. Also allow a steep approach within the popup's height.
    if to.y >= rect.top() && to.y <= rect.bottom() && y.abs() <= (to.x - from.x).abs() * 6. {
        return true;
    }
    // Also allow the projected near corners, with a small tremor tolerance.
    let slack = px(2.);
    y >= (rect.top() - from.y) * fraction - slack
        && y <= (rect.bottom() - from.y) * fraction + slack
}

impl Aim {
    pub(super) fn track(
        &self,
        start: Point<Pixels>,
        pos: Point<Pixels>,
        bounds: Bounds<Pixels>,
        now: Instant,
    ) {
        let (start, pos, bounds) =
            if start.x >= bounds.left() && start.x <= bounds.right() && !bounds.contains(&start) {
                let flip = |p: Point<Pixels>| gpui::point(p.y, p.x);
                (
                    flip(start),
                    flip(pos),
                    Bounds::new(
                        flip(bounds.origin),
                        gpui::size(bounds.size.height, bounds.size.width),
                    ),
                )
            } else {
                (start, pos, bounds)
            };
        let from = self.last.get().unwrap_or(start);
        if pos == from {
            return;
        }
        let gap = |p: Point<Pixels>| (bounds.left() - p.x).max(p.x - bounds.right()).max(px(0.));
        let previous = gap(from);
        let remaining = gap(pos);
        let active = self.until.get().is_some_and(|end| now < end);
        // Keep the closest sample as the reference through jitter. Only
        // actual progress can extend the deadline, never a stationary wobble.
        if active
            && previous > px(0.)
            && remaining > px(0.)
            && remaining >= previous
            && remaining <= previous + px(6.)
            && (pos.y - from.y).abs() <= px(16.)
            && pos.y >= bounds.top() - px(8.)
            && pos.y <= bounds.bottom() + px(8.)
        {
            return;
        }
        self.last.set(Some(pos));
        self.until
            .set(approaches(from, pos, bounds).then(|| now + Duration::from_millis(400)));
    }
    pub(super) fn reset(&self) {
        self.last.set(None);
        self.until.set(None);
    }

    pub(super) async fn settle(&self, executor: &BackgroundExecutor) {
        while let Some(deadline) = self.until.get() {
            let left = deadline.saturating_duration_since(executor.now());
            if left.is_zero() {
                break;
            }
            executor.timer(left.min(Duration::from_millis(40))).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hover_direction_follows_both_edges() {
        let p = |x, y| gpui::point(px(x), px(y));
        let rect = Bounds::new(p(100., 50.), gpui::size(px(200.), px(200.)));
        assert!(approaches(p(50., 100.), p(80., 170.), rect));
        assert!(approaches(p(350., 100.), p(320., 170.), rect));
        assert!(!approaches(p(50., 100.), p(40., 100.), rect));
        assert!(!approaches(p(50., 100.), p(50., 115.), rect));
        assert!(!approaches(p(50., 100.), p(51., 130.), rect));
        assert!(!approaches(p(160., 150.), p(90., 150.), rect));
    }
}
