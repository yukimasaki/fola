// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Ephemeral transfer overlays. No path resolution, directory reads or persisted transfer state.
use crate::{
    op_center::OpCenter, settings::SettingsStore, shell::FileOp, theme, workspace::sidebar::TabRow,
};
use gpui::{
    App, Bounds, Context, PathBuilder, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

mod options;
use options::Options;
#[cfg(feature = "labs")]
pub(crate) mod tuning;

fn options(_cx: &App) -> Options {
    #[cfg(feature = "labs")]
    if let Some(s) = _cx.try_global::<tuning::Tuning>() {
        return s.options;
    }
    Options::default()
}

// UI-only endpoints. A pane identity survives tab switches and reordering,
// without matching another tab that happens to show the same ancestor.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PopupTabs {
    // Ordinary drops prefer the pane only while it shows the exact folder.
    pub(crate) direct_source: Option<gpui::EntityId>,
    pub(crate) direct_dest: Option<gpui::EntityId>,
    pub(crate) source: Option<gpui::EntityId>,
    pub(crate) dest: Option<gpui::EntityId>,
}

#[derive(Debug)]
pub(crate) struct Route {
    pub(crate) tabs: PopupTabs,
    pub(crate) verb: &'static str,
    parents: HashSet<String>,
    dest: String,
    pub(crate) planned: std::sync::Arc<str>,
}

fn key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

// The operation centre is app-wide. Choosing independently per window would
// paint a second copy of the same job in every window showing a matching path.
#[derive(Default)]
struct OpenPanes(HashMap<gpui::WindowId, Vec<(gpui::EntityId, String)>>);
impl gpui::Global for OpenPanes {}

pub(crate) fn note_panes(
    window: gpui::WindowId,
    rows: &[TabRow],
    unchanged: bool,
    pane_id: &impl Fn(usize, usize) -> gpui::EntityId,
    cx: &mut App,
) {
    if !cx.has_global::<OpenPanes>() {
        cx.set_global(OpenPanes::default());
        cx.on_window_closed(|cx, id| {
            if cx.global_mut::<OpenPanes>().0.remove(&id).is_some()
                && OpCenter::jobs(cx)
                    .iter()
                    .any(|j| j.running() && j.route.is_some())
            {
                cx.refresh_windows();
            }
        })
        .detach();
    }
    let panes = || {
        rows.iter().enumerate().flat_map(|(i, row)| {
            row.folders
                .iter()
                .enumerate()
                .filter_map(move |(j, path)| path.as_ref().map(|p| (pane_id(i, j), p)))
        })
    };
    if let Some(last) = cx.global::<OpenPanes>().0.get(&window)
        && unchanged
        && last.iter().map(|p| p.0).eq(panes().map(|p| p.0))
    {
        return;
    }
    let snapshot: Vec<_> = panes().map(|(id, p)| (id, key(p))).collect();
    let windows = &mut cx.global_mut::<OpenPanes>().0;
    if windows.get(&window) == Some(&snapshot) {
        return;
    }
    windows.insert(window, snapshot);
    if windows.len() > 1
        && OpCenter::jobs(cx)
            .iter()
            .any(|j| j.running() && j.route.is_some())
    {
        cx.defer(|cx| cx.refresh_windows());
    }
}

// Publish completed operations without retaining paths in a global history.
// Partial changes from a failed or cancelled transfer also need a fresh list.
pub(crate) struct Completed(std::sync::Arc<std::sync::OnceLock<Route>>);
impl Completed {
    pub(crate) fn affects(&self, path: &Path) -> bool {
        self.0.get().is_some_and(|r| {
            let folder = key(path);
            folder == r.dest || r.parents.contains(&folder)
        })
    }
}
pub(crate) struct PreviewUpdates;
impl gpui::EventEmitter<Completed> for PreviewUpdates {}
struct Bus(gpui::Entity<PreviewUpdates>);
impl gpui::Global for Bus {}
pub(crate) fn preview_updates(cx: &mut App) -> gpui::Entity<PreviewUpdates> {
    if let Some(bus) = cx.try_global::<Bus>() { return bus.0.clone(); }
    let bus = cx.new(|_| PreviewUpdates);
    cx.set_global(Bus(bus.clone()));
    bus
}
pub(crate) fn completed(cx: &mut App, route: std::sync::Arc<std::sync::OnceLock<Route>>) {
    if let Some(bus) = cx.try_global::<Bus>() {
        bus.0.clone().update(cx, |_, cx| cx.emit(Completed(route)));
    }
}

impl Route {
    pub(crate) fn endpoints(&self, cx: &App) -> [Option<gpui::EntityId>; 2] {
        let Some(open) = cx.try_global::<OpenPanes>() else {
            return [None; 2];
        };
        let mut best = [None; 2];
        for (id, folder) in open.0.values().flatten() {
            let dest = folder == &self.dest;
            for (index, popup, direct, exact) in [
                (
                    0,
                    self.tabs.source,
                    self.tabs.direct_source,
                    !dest && self.parents.contains(folder),
                ),
                (1, self.tabs.dest, self.tabs.direct_dest, dest),
            ] {
                let rank = if Some(*id) == popup {
                    0
                } else if !exact {
                    continue;
                } else if Some(*id) == direct {
                    1
                } else {
                    2
                };
                let score = (rank, id.as_u64());
                if best[index].is_none_or(|(prev, _)| score < prev) {
                    best[index] = Some((score, *id));
                }
            }
        }
        best.map(|pick| pick.map(|(_, id)| id))
    }

    pub(crate) fn new(op: &FileOp) -> Option<Self> {
        let (FileOp::Copy { sources, dest } | FileOp::Move { sources, dest }) = op else {
            return None;
        };
        let mut parents = HashSet::new();
        let mut last = None;
        for parent in sources.iter().filter_map(|s| s.parent()) {
            if last != Some(parent) {
                parents.insert(key(parent));
                last = Some(parent);
            }
        }
        Some(Self {
            verb: op.verb(),
            tabs: PopupTabs::default(),
            parents,
            dest: key(dest),
            planned: crate::explorer::ops::planned_target(sources, dest),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    id: u64,
    up: bool,
    done: u64,
    total: u64,
    bytes: bool,
    moving: bool,
    ended: Option<Instant>,
    demo: Option<Instant>,
    revision: u64,
}
#[derive(Clone, Debug, Default, PartialEq, IntoElement)]
pub(crate) struct Flow(Vec<Part>);

impl Flow {
    fn add(&mut self, p: Part) {
        if p.ended.is_none() {
            self.0.retain(|item| item.ended.is_none());
        } else if self.0.iter().any(|item| item.ended.is_none()) {
            return;
        }
        if !self.0.iter().any(|v| v.id == p.id && v.up == p.up) {
            self.0.push(p)
        }
    }
    // Never add bytes to file counts. Unknown work suppresses the level on that side.
    fn level(&self, up: bool) -> Option<f32> {
        let mut done = 0.;
        let mut total = 0.;
        let mut sum = 0.;
        let mut n = 0;
        let mut bytes = false;
        let mut items = false;
        for p in self.0.iter().filter(|p| p.up == up) {
            if p.total == 0 {
                return None;
            }
            done += p.done as f64;
            total += p.total as f64;
            sum += p.done as f64 / p.total as f64;
            n += 1;
            bytes |= p.bytes;
            items |= !p.bytes;
        }
        if n == 0 {
            return None;
        }
        let f = if bytes && items {
            sum / f64::from(n)
        } else {
            done / total
        };
        Some(if up { 1. - f as f32 } else { f as f32 })
    }
}

pub(crate) fn populate(
    rows: &mut [TabRow],
    previous: &[TabRow],
    pane_id: impl Fn(usize, usize) -> gpui::EntityId,
    cx: &App,
) {
    let jobs = OpCenter::jobs(cx);
    #[cfg(feature = "labs")]
    let (demo, revision) = cx
        .try_global::<tuning::Tuning>()
        .map_or((None, 0), |s| (s.demo, s.revision));
    #[cfg(not(feature = "labs"))]
    let (demo, revision): (Option<Instant>, u64) = (None, 0);
    let real = jobs.iter().any(|j| j.running() && j.route.is_some());
    if !real && let Some(start) = demo {
        let both = rows.len() == 1;
        for (ix, row) in rows.iter_mut().take(2).enumerate() {
            for up in [true, false] {
                if both || up == (ix == 0) {
                    row.flow.get_or_insert_with(Flow::default).add(Part {
                        id: u64::MAX,
                        up,
                        done: 0,
                        total: 1,
                        bytes: false,
                        moving: true,
                        ended: None,
                        demo: Some(start),
                        revision,
                    });
                }
            }
        }
        return;
    }
    if !real && !previous.iter().any(|r| r.flow.is_some()) {
        return;
    }
    let Some(store) = SettingsStore::try_global(cx) else {
        return;
    };
    let s = &store.read(cx).settings;
    if !s.tab_progress || !crate::plugins::TAB_ACTIONS.enabled(s) {
        return;
    }
    let cfg = options(cx).animation;
    let now = Instant::now();
    // Only fade successful jobs which actually had a visible meter.
    for old in previous.iter().filter(|r| r.flow.is_some()) {
        let Some(flow) = &old.flow else {
            continue;
        };
        let Some(row) = rows
            .iter_mut()
            .find(|r| r.id == old.id && r.folders == old.folders)
        else {
            continue;
        };
        for p in &flow.0 {
            if p.demo.is_some() {
                continue;
            }
            let Some(job) = jobs.iter().find(|j| j.id == p.id) else {
                continue;
            };
            if let crate::op_center::JobState::Done { took } = job.state
                && !job.progress.cancel.load(Ordering::Relaxed) {
                let end = job.started + took;
                if now.saturating_duration_since(end) < Duration::from_millis(cfg.fade_out_ms) {
                    row.flow.get_or_insert_with(Flow::default).add(Part {
                        done: 1,
                        total: 1,
                        ended: Some(end),
                        moving: false,
                        ..p.clone()
                    });
                }
            }
        }
    }
    for job in jobs {
        let Some(route) = job.route.as_ref().and_then(|r| r.get()) else {
            continue;
        };
        if !job.running()
            || job.queued()
            || job.progress.cancel.load(Ordering::Relaxed)
            || job.started.elapsed() < Duration::from_millis(cfg.start_delay_ms)
        {
            continue;
        }
        let w = job.progress.work();
        let moving =
            s.tab_flow && !job.paused() && !job.asks() && !job.asks_admin() && !w.is_complete();
        let [source, dest] = route.endpoints(cx);
        for (i, row) in rows.iter_mut().enumerate() {
            for (j, path) in row.folders.iter().enumerate() {
                if path.is_none() {
                    continue;
                }
                let pane = Some(pane_id(i, j));
                for (up, matches) in [(true, source == pane), (false, dest == pane)] {
                    if !matches {
                        continue;
                    }
                    row.flow.get_or_insert_with(Flow::default).add(Part {
                        id: job.id,
                        up,
                        done: w.done_clamped(),
                        total: w.total,
                        bytes: w.in_bytes,
                        moving,
                        ended: None,
                        demo: None,
                        revision,
                    });
                }
            }
        }
    }
}

pub(crate) fn group(rows: &[TabRow], id: u64) -> Option<Flow> {
    let mut flow = Flow::default();
    for row in rows.iter().filter(|r| r.folded == Some(id)) {
        if let Some(v) = &row.flow {
            for p in &v.0 {
                flow.add(p.clone())
            }
        }
    }
    (!flow.0.is_empty()).then_some(flow)
}

#[derive(Clone, Copy, Default)]
struct Tween {
    from: f32,
    to: f32,
    at: Option<Instant>,
}
impl Tween {
    fn sample(&mut self, target: f32, now: Instant, ms: u64) -> (f32, bool) {
        let Some(at) = self.at else {
            *self = Self {
                from: target,
                to: target,
                at: Some(now),
            };
            return (target, false);
        };
        if ms == 0 {
            self.from = target;
            self.to = target;
            self.at = Some(now);
            return (target, false);
        }
        let u = (now.saturating_duration_since(at).as_secs_f32() * 1000. / ms as f32).min(1.);
        let value = self.from + (self.to - self.from) * u;
        if target != self.to {
            *self = Self {
                from: value,
                to: target,
                at: Some(now),
            };
        }
        (value, (value - target).abs() > 0.00001)
    }
}
#[derive(Clone, Copy, Default)]
struct Motion {
    id: Option<u64>,
    started: Option<Instant>,
    levels: [Tween; 2],
    time: [f32; 2],
    last: Option<Instant>,
    next: Option<Instant>,
}
struct Layer(Flow, std::rc::Rc<std::cell::Cell<Motion>>);
#[derive(Default)]
struct Mounted {
    motion: std::rc::Rc<std::cell::Cell<Motion>>,
    // Cached views drop their temporary element tree after paint. Keep the
    // layer alive for frame callbacks, exactly as long as the tab is mounted.
    current: std::cell::RefCell<Option<gpui::Entity<Layer>>>,
}
impl RenderOnce for Flow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let outgoing = self.0.iter().any(|p| p.up);
        // The row can be rebuilt on each job tick. Keep the previous interpolation
        // endpoints on its GPUI element, not on a transient layer or global map.
        let state = window.use_keyed_state("transfer-motion", cx, |_, _| Mounted::default());
        let motion = state.read(cx).motion.clone();
        // Keep the water continuous while at least one job survives the update.
        let mut prior = motion.get();
        if prior.id.is_some() && let Some(previous) = state.read(cx).current.borrow().as_ref()
            && self.0.iter().any(|p| previous.read(cx).0.0.iter().any(|old| old.id == p.id))
        {
            prior.id = self.0.iter().map(|p| p.id).min();
            motion.set(prior);
        }
        let layer = cx.new(|_| Layer(self, motion));
        state.read(cx).current.replace(Some(layer.clone()));
        div()
            .debug_selector(move || {
                if outgoing {
                    "transfer-source".to_owned()
                } else {
                    "transfer-target".to_owned()
                }
            })
            .absolute()
            .inset_0()
            .rounded(theme::r_8())
            .overflow_hidden()
            .child(layer.cached(gpui::StyleRefinement::default().size_full()))
    }
}
fn wait_frame(window: &Window, weak: gpui::WeakEntity<Layer>, due: Instant) {
    window.on_next_frame(move |w, cx| {
        if !w.is_visible() || weak.upgrade().is_none() {
            return;
        }
        if Instant::now() + Duration::from_millis(1) < due {
            wait_frame(w, weak, due);
        } else {
            let _ = weak.update(cx, |_, cx| cx.notify());
        }
    });
}
fn ramp(dt: Duration, ms: u64) -> f32 {
    if ms == 0 {
        1.
    } else {
        (dt.as_secs_f32() * 1000. / ms as f32).min(1.)
    }
}
impl Render for Layer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let state = self.1.clone();
        let cfg = options(cx);
        let a = cfg.animation;
        let first = &self.0.0[0];
        let id = self.0.0.iter().map(|p| p.id).min().unwrap_or(first.id);
        let demo = first.demo;
        let end = self.0.0.iter().filter_map(|p| p.ended).max();
        let sides = [true, false].map(|up| {
            (
                self.0.0.iter().any(|p| p.up == up),
                self.0.level(up),
                self.0.0.iter().any(|p| p.up == up && p.moving),
            )
        });
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if !window.is_visible() || !window.content_mask().bounds.intersects(&bounds) {
                    return;
                }
                let now = Instant::now();
                let mut m = state.get();
                if m.id != Some(id) {
                    m = Motion {
                        id: Some(id),
                        started: Some(now),
                        ..Default::default()
                    };
                }
                let dt = now
                    .saturating_duration_since(m.last.replace(now).unwrap_or(now))
                    .as_secs_f32()
                    .min(0.1);
                let mut fade = ramp(
                    now.saturating_duration_since(m.started.unwrap_or(now)),
                    a.fade_in_ms,
                );
                let mut animate = fade < 1.;
                if let Some(end) = end {
                    fade *= 1. - ramp(now.saturating_duration_since(end), a.fade_out_ms);
                    if fade <= 0. {
                        return;
                    }
                    animate = true;
                }
                let demo_position = demo.map(|at| {
                    let dt = now.saturating_duration_since(at);
                    let delay = Duration::from_millis(a.start_delay_ms);
                    if dt < delay {
                        fade = 0.;
                    }
                    (dt.saturating_sub(delay).as_secs_f32() % 10.) / 10.
                });
                if let Some(p) = demo_position {
                    fade *= ramp(Duration::from_secs_f32(p * 10.), a.fade_in_ms)
                        * ramp(Duration::from_secs_f32((1. - p) * 10.), a.fade_out_ms);
                    #[cfg(feature = "labs")]
                    if sides[0].0 {
                        tuning::bench::sample(cx);
                    }
                }
                let split = sides[0].0 && sides[1].0;
                let width = f32::from(bounds.size.width) / if split { 2. } else { 1. };
                let h = f32::from(bounds.size.height);
                if width <= 0. || h <= 0. {
                    return;
                }
                // Pausing one direction must not advance it as the other runs.
                for (i, side) in sides.iter().enumerate() {
                    if side.2 { m.time[i] += dt; }
                }
                for (i, (present, level, moving)) in sides.into_iter().enumerate() {
                    if !present {
                        continue;
                    }
                    let x = bounds.origin.x + px(if split && i == 1 { width } else { 0. });
                    let top = bounds.origin.y;
                    let Some(level) = level else {
                        window.paint_quad(fill(
                            Bounds::new(point(x, top + px(h - 5.)), size(px(width), px(2.))),
                            theme::transfer_pending().opacity(fade),
                        ));
                        continue;
                    };
                    let up = i == 0;
                    let target = if let Some(p) = demo_position {
                        animate = true;
                        // Simulate the job centre's 200 ms samples, including
                        // the interpolation between them and a clean loop reset.
                        let p = (p * 50.).floor() / 50.;
                        let tween = &mut m.levels[i];
                        if (up && (1. - p) > tween.to) || (!up && p < tween.to) {
                            *tween = Tween::default();
                        }
                        if up { 1. - p } else { p }
                    } else {
                        level
                    };
                    let (level, tween) = m.levels[i].sample(target, now, cfg.water.smoothing_ms);
                    animate |= tween;
                    let bounds = Bounds::new(point(x, top), size(px(width), px(h)));
                    animate |= paint_water(window, bounds, &cfg, WaterFrame {
                        level, up, moving, fade, elapsed: m.time[i],
                    });
                }
                if animate {
                    let interval = Duration::from_secs_f64(1. / f64::from(a.fps));
                    let mut due = m.next.unwrap_or(now);
                    if due <= now + Duration::from_millis(1) {
                        due += interval;
                        if due <= now + Duration::from_millis(1) {
                            due = now + interval;
                        }
                    }
                    m.next = Some(due);
                    if a.vsync {
                        wait_frame(window, weak, due);
                    } else {
                        cx.spawn(async move |cx| {
                            cx.background_executor()
                                .timer(due.saturating_duration_since(Instant::now()))
                                .await;
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        })
                        .detach();
                    }
                }
                state.set(m);
            },
        )
        .size_full()
    }
}

struct WaterFrame {
    level: f32,
    up: bool,
    moving: bool,
    fade: f32,
    elapsed: f32,
}

/// Welcome owns the clock, including pause and replay. No live jobs or extra timers.
pub(crate) fn welcome_water(up: bool, progress: f32, elapsed: f32, fade: f32) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, cx| {
        let frame = WaterFrame {
            level: if up { 1. - progress } else { progress },
            up, moving: true, fade, elapsed,
        };
        paint_water(window, bounds, &options(cx), frame);
    }).size_full()
}

/// Returns whether the trails need another frame.
fn paint_water(window: &mut Window, bounds: Bounds<gpui::Pixels>, cfg: &Options, frame: WaterFrame) -> bool {
    let WaterFrame { level, up, moving, fade, elapsed } = frame;
    let (x, top) = (bounds.origin.x, bounds.origin.y);
    let (width, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if width <= 0. || h <= 0. { return false; }
    let y = h * (1. - level);
    let side = Bounds::new(point(x, top), size(px(width), px(h)));
    let round = theme::r_8().min(px(h.min(width) * 0.5));
    if level > 0. {
        for (height, color) in [
            (
                h - y,
                theme::transfer_water(level)
                    .opacity(fade * cfg.water.opacity / 0.66),
            ),
            (
                cfg.water.surface_thickness.min(h - y),
                theme::transfer_surface()
                    .opacity(fade * cfg.water.opacity / 0.7)
                    .into(),
            ),
        ] {
            if height <= 0. {
                continue;
            }
            let mask =
                Bounds::new(point(x, top + px(y)), size(px(width), px(height)));
            window.with_content_mask(
                Some(gpui::ContentMask { bounds: mask }),
                |w| {
                    w.paint_quad(fill(side, color).corner_radii(round));
                },
            );
        }
    }
    if !moving || y < 1. || width < 12. {
        return false;
    }
    let style = if up { cfg.steam } else { cfg.rain };
    // Clip the completed curves instead of flattening their ends against the water.
    let air = Bounds::new(point(x, top), size(px(width), px(y)));
    window.with_content_mask(Some(gpui::ContentMask { bounds: air }), |w| {
        let count = style.count.min((width / 12.).ceil() as usize);
        for k in 0..count {
            let time = elapsed * style.speed;
            let phase = k as f32 * 2.4;
            let t = (time * (0.72 + 0.09 * ((k * 7) % 5) as f32)
                + k as f32 * 0.383)
                .fract();
            let len = h * (0.38 + 0.063 * ((k * 3) % 5) as f32) * style.length;
            let head = if up { y - t * (y + len) } else { t * (y + len) };
            let pos = width * (k as f32 + 0.5) / count as f32;
            let alpha = fade
                * style.opacity
                * if style.fade {
                    (t * 6.).min((1. - t) * 5.).min(1.)
                } else {
                    1.
                };
            let steps = if up { style.segments } else { 1 };
            let mut path = PathBuilder::fill();
            let mut glow = PathBuilder::fill();
            for sign in [-1., 1.] {
                for j in 0..=steps {
                    let u =
                        if sign < 0. { j } else { steps - j } as f32 / steps as f32;
                    let bend = if up {
                        let angle = phase + time * 2.1;
                        ((angle + u * 4.9).sin() * (4.2 - 2.5 * u)
                            + (angle * 0.7).sin() * (1. - u) * 2.)
                            * style.curvature
                    } else {
                        0.
                    };
                    let r = if up {
                        0.12 + 0.88 * (std::f32::consts::PI * u.powf(0.65)).sin()
                    } else {
                        1. - u * 0.92
                    };
                    let line = if up { head + len * u } else { head - len * u };
                    let sample = |radius: f32| {
                        point(
                            x + px(pos
                                + bend
                                + sign * r * radius * style.thickness),
                            top + px(line),
                        )
                    };
                    if sign < 0. && j == 0 {
                        path.move_to(sample(0.95));
                        glow.move_to(sample(2.8));
                    } else {
                        path.line_to(sample(0.95));
                        glow.line_to(sample(2.8));
                    }
                }
            }
            let gradient = |color: gpui::Rgba| {
                gpui::linear_gradient(
                    if up { 180. } else { 0. },
                    gpui::linear_color_stop(color, 0.),
                    gpui::linear_color_stop(color.opacity(0.), 1.),
                )
            };
            if style.glow > 0. {
                glow.close();
                if let Ok(shape) = glow.build() {
                    w.paint_path(
                        shape,
                        gradient(
                            theme::transfer_glow()
                                .opacity(alpha * style.glow / 0.4),
                        ),
                    );
                }
            }
            path.close();
            if let Ok(shape) = path.build() {
                w.paint_path(
                    shape,
                    gradient(theme::transfer_light().opacity(alpha)),
                );
            }
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn water_retargets_from_visible_level_without_a_jump() {
        let mut l = Tween::default();
        let at = Instant::now();
        assert_eq!(l.sample(0., at, 200), (0., false));
        assert_eq!(l.sample(1., at, 200), (0., true));
        assert_eq!(
            l.sample(0.8, at + Duration::from_millis(100), 200),
            (0.5, true)
        );
        assert_eq!(
            l.sample(0.8, at + Duration::from_millis(300), 200),
            (0.8, false)
        );
        assert_eq!(l.sample(0.2, at, 0), (0.2, false));
    }
    fn part(id: u64, up: bool, done: u64, total: u64) -> Part {
        Part {
            id,
            up,
            done,
            total,
            bytes: true,
            moving: true,
            ended: None,
            demo: None,
            revision: 0,
        }
    }
    #[test]
    fn route_includes_all_source_parents() {
        let r = Route::new(&FileOp::Copy {
            sources: vec!["C:/one/a".into(), "c:/ONE/b".into(), "D:/two/c".into()],
            dest: "F:/out/".into(),
        })
        .unwrap();
        assert_eq!(r.parents.len(), 2);
        assert!(r.parents.contains("c:\\one"));
        assert_eq!(r.dest, "f:\\out");
    }
    #[test]
    fn group_deduplicates_and_keeps_both_directions() {
        let mut f = Flow::default();
        for p in [
            part(1, true, 1, 4),
            part(1, true, 1, 4),
            part(2, true, 3, 4),
            part(1, false, 1, 4),
        ] {
            f.add(p)
        }
        assert_eq!(f.level(true), Some(0.5));
        assert_eq!(f.level(false), Some(0.25));
        f.add(part(3, true, 0, 0));
        assert_eq!(f.level(true), None);
    }
    #[test]
    fn weight_bytes_but_never_mix_with_items() {
        let mut f = Flow(vec![part(1, false, 1, 2), part(2, false, 1, 8)]);
        assert_eq!(f.level(false), Some(0.2));
        f.0[0].bytes = false;
        assert_eq!(f.level(false), Some(0.3125));
    }
}
