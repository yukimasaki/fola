// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Quick Look's video player (#37). A video Quick Look shows is played in a video host
//! (`video_host.rs`, through [`crate::shell::Shell::open_video`]); its frames come back as a ring
//! of shared textures GPUI draws as a surface, letterboxed in black.
//!
//! - It starts playing, with sound, when Quick Look shows the video; moving to another item or
//!   closing Quick Look closes it in the host. Nothing of this runs while no video is shown.
//! - Until the first frame arrives, and for good when the video can't be played here (no codec,
//!   another graphics adapter, the host crashed or stopped making progress), the stage shows what
//!   it showed before: the poster frame and the details. A failure adds a short note and Open.
//! - The UI thread never waits for the host: commands are queued, and reports arrive on a task
//!   that takes everything that came meanwhile at once. A new frame only stores which texture to
//!   draw and asks the window to present again (`Window::request_present`): the pane doesn't
//!   render for it. The pane renders when something it shows changes: the video opens, plays or
//!   pauses, or the time in the visible controls moves by [`POSITION_STEP`].
//! - The controls lie over the bottom of the picture on a soft scrim and hide [`HIDE_AFTER`]
//!   without activity while it plays (fading out, unless animations are off); the pointer moving
//!   over the picture, a key, pausing, or holding the seek bar brings them back. In fullscreen
//!   the pointer hides with them.
//! - Keys: K plays and pauses (Space keeps closing Quick Look), Left and Right seek by
//!   [`SEEK_STEP`] seconds, F (or a double click on the picture) switches fullscreen, Esc leaves
//!   fullscreen before it closes Quick Look.
//! - Fullscreen is the window's own (`Window::toggle_fullscreen`, which puts the window's
//!   placement back when it ends), with the picture over all of it. It ends with Quick Look, with
//!   the item, or with the video.

mod handoff;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use arke_core::Entry;
use arke_core::filetype::{FileKind, known_kind};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, DispatchPhase, Div, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Stateful, WeakEntity, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, size, svg,
};
use rust_i18n::t;

use super::Preview;
use super::pane::PreviewPane;
use super::quick_look::{floating_at, open_button};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::settings::SettingsStore;
use crate::theme;
use crate::video_host::{Command, PlayState, Report, VideoSession};

/// Left and Right seek by this many seconds.
pub(crate) const SEEK_STEP: f64 = 5.;
/// The controls hide after this long without activity while the video plays.
const HIDE_AFTER: Duration = Duration::from_secs(2);
/// A changed volume goes to the settings once it has stayed put for this long.
const SOUND_SAVE_AFTER: Duration = Duration::from_millis(300);
/// A playing video that makes no progress for this long (no frame, no position) is given up: its
/// host is ended and the poster frame comes back. Longer than any seek or buffering on local files.
const STALL: Duration = Duration::from_secs(5);
/// How often a playing video's progress is checked.
const WATCH_EVERY: Duration = Duration::from_secs(1);
/// While the controls show, the pane renders again when the position moved this far (the time and
/// the seek bar); frames alone never render it.
const POSITION_STEP: f64 = 0.25;

/// The id of the next ring of textures (a video that changes size gets a new ring).
static NEXT_RING: AtomicU64 = AtomicU64::new(1);

/// The video Quick Look plays (or tried to), with its session in the host.
pub(super) struct VideoView {
    // The same decoder survives detaching the preview from the Explorer window.
    target: gpui::AnyWindowHandle,
    started: Instant,
    pub(super) path: PathBuf,
    /// Closed on failure or while a pinned video is frozen.
    session: Option<VideoSession>,
    #[cfg(windows)]
    freeze_timer: Option<gpui::Task<()>>,
    #[cfg(windows)]
    auto_paused: bool,
    #[cfg(windows)]
    resume_cover: Option<crate::video_host::HeldFrame>,
    // Own exactly one immutable texture until fresh playback is ready.
    #[cfg(windows)]
    still: Option<crate::video_host::HeldFrame>,
    #[cfg(windows)]
    preroll: bool,
    #[cfg(windows)]
    output_limit: (u32, u32),
    status: Status,
    /// Takes the session's reports to the UI thread; dropped with the view.
    _reports: Option<gpui::Task<()>>,
    /// Gives up on a video that stops making progress; dropped with the view.
    _watchdog: Option<gpui::Task<()>>,
    controls: Controls,
    seek: Rc<Track>,
    volume: Rc<Track>,
    /// The pointer is over the sound button: its volume slider shows.
    handoff: handoff::Handoff,
    sound_hover: bool,
    theater: bool,
    looping: bool,
    rate: usize,
    #[cfg(all(feature = "labs", windows, not(test)))]
    viewport: Option<(u32, u32)>,
}

/// Whether the controls show, and what keeps them up.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of one overlay: shown, fading, hovered, a hide pending"
)]
struct Controls {
    shown: bool,
    /// Hidden but still fading out (drawn inert).
    fading: bool,
    /// The last activity (executor time): pointer moves, keys, clicks.
    active_at: Instant,
    /// The pointer is over the controls themselves.
    hovered: bool,
    /// The task that hides them once they've been left alone long enough, and whether it still
    /// runs.
    hide: Option<gpui::Task<()>>,
    hide_pending: bool,
}

/// A thin bar the pointer drags: where it was drawn, whether it is held, and where the pointer
/// is over it (0 to 1).
#[derive(Default)]
struct Track {
    bounds: Cell<Bounds<Pixels>>,
    dragging: Cell<bool>,
    hover: Cell<Option<f32>>,
    hit: Cell<Bounds<Pixels>>,
}

enum Status {
    /// Videos can't be played here at all: Quick Look shows what it showed before, with no note.
    Unavailable,
    /// The host is opening it; retain the last displayed video frame if available.
    Opening,
    Ready(Playback),
    /// It can't be played here: the poster frame and a note.
    Failed,
}

struct Playback {
    texture: crate::platform::SharedTexture,
    /// The ring the picture moved to after a size change, drawn from its first frame on.
    next_ring: Option<crate::platform::SharedTexture>,
    /// The first frame is ready to replace the previous video.
    shown: bool,
    position: f64,
    /// The position the pane last rendered with.
    drawn_position: f64,
    duration: Option<f64>,
    has_audio: bool,
    /// An audio file: no picture, no textures, no frames; the stage shows its icon and the bar
    /// always shows.
    audio_only: bool,
    state: PlayState,
    /// The last frame or move of the position (executor time).
    progress_at: Instant,
}

/// Fullscreen for the video Quick Look plays: asked for, carried out, and whether the window was
/// made fullscreen for it (a window already fullscreen stays so after).
#[derive(Default)]
pub(super) struct FullScreen {
    wanted: bool,
    active: bool,
    toggled_window: bool,
}

/// What the player shows, for tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoShown {
    Unavailable,
    Opening,
    /// Ready, before its first frame.
    Waiting,
    Playing,
    Paused,
    Ended,
    Failed,
}

/// The volume and mute of the video shown: what the last one was left at, kept in the settings
/// (#1482), so the next one starts with them in any window, also after a restart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sound {
    pub(super) volume: f64,
    pub(super) muted: bool,
}

impl Sound {
    /// What the settings hold.
    fn saved(cx: &mut App) -> Self {
        let settings = &SettingsStore::global(cx).read(cx).settings;
        Self {
            volume: f64::from(settings.video_volume.min(100)) / 100.,
            muted: settings.video_muted,
        }
    }
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            volume: 1.,
            muted: false,
        }
    }
}

/// Whether Quick Look plays this item, if it has it on the disk: a video or audio file with
/// content (an online-only file isn't downloaded by looking at it).
fn plays(path: &Path, entry: &Entry) -> bool {
    // A `.ts` recording once its preview has read it (D703).
    matches!(known_kind(path, entry), FileKind::Video | FileKind::Audio)
        && !entry.is_dir_like()
        && !entry.is_cloud_placeholder()
        && entry.size > 0
}

const RATES: [f64; 8] = [0.25, 0.5, 1., 1.25, 1.5, 2., 3., 4.];

/// `seconds` as the time Quick Look's details show lengths in.
fn clock(seconds: f64) -> String {
    arke_core::media_info::format_duration((seconds.max(0.) * 1000.) as u64)
}

/// A new ring of textures from a host's handles; its first frame is texture 0. On Linux the one
/// handle is the ring's shared memory, mapped here.
fn ring(handles: Vec<u64>, width: u32, height: u32) -> crate::platform::SharedTexture {
    let id = NEXT_RING.fetch_add(1, Ordering::Relaxed);
    let handles: Arc<[u64]> = Arc::from(handles);
    let current = Arc::new(AtomicUsize::new(0));
    #[cfg(target_os = "linux")]
    return crate::platform::SharedTexture::new(id, handles, current, width, height);
    #[cfg(not(target_os = "linux"))]
    crate::platform::SharedTexture {
        id,
        handles,
        current,
        width,
        height,
    }
}

#[cfg(windows)]
fn freeze_frame(session: &VideoSession, texture: &crate::platform::SharedTexture) -> Option<crate::video_host::HeldFrame> {
    let handle = *texture.handles.get(texture.current.load(Ordering::Acquire))?;
    // Use a distinct ring id so the renderer drops the old three-frame view.
    session.hold_frame(&ring(vec![handle], texture.width, texture.height))
}

/// The frame `texture` holds, as GPUI draws it, over the whole stage.
fn picture(texture: &crate::platform::SharedTexture) -> AnyElement {
    #[cfg(windows)]
    return gpui::surface(texture.clone())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element();
    #[cfg(target_os = "linux")]
    if let Some(frames) = texture.frames() {
        return gpui::surface(frames)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element();
    }
    // Nothing to draw: the ring couldn't be mapped (Linux), or no system draws one (elsewhere).
    #[cfg(not(windows))]
    {
        let _ = texture;
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element()
    }
}

#[cfg(windows)]
#[derive(Default)]
struct ActivePreviews(Vec<(gpui::WindowId, gpui::WeakEntity<PreviewPane>)>);
#[cfg(windows)]
impl gpui::Global for ActivePreviews {}

impl PreviewPane {
    #[cfg(windows)]
    fn reserve_playback(target: gpui::AnyWindowHandle, automatic: bool, cx: &mut Context<Self>) -> bool {
        let current = cx.weak_entity();
        let parent = super::floating::parent_of(current.entity_id(), cx).unwrap_or(target.window_id());
        let mut active = std::mem::take(&mut cx.default_global::<ActivePreviews>().0);
        active.retain(|(id, pane)| {
            if pane.entity_id() == current.entity_id() { return false; }
            let Some(other) = pane.upgrade() else { return false };
            *id != parent || other.read(cx).previewer.video.as_ref().is_some_and(|v|
                v.session.is_some() && !v.auto_paused && matches!(&v.status,
                    Status::Opening | Status::Ready(Playback { state: PlayState::Playing, .. })))
        });
        if automatic && active.iter().filter(|(id,_)| *id == parent).count() >= 2 {
            cx.default_global::<ActivePreviews>().0 = active;
            return false;
        }
        if automatic {
            cx.default_global::<ActivePreviews>().0 = active;
            return true;
        }
        active.push((parent, current));
        let evict = if active.iter().filter(|(id,_)| *id == parent).count() > 2 {
            active.iter().position(|(id,_)| *id == parent).map(|i| active.remove(i).1)
        } else { None };
        cx.default_global::<ActivePreviews>().0 = active;
        if let Some(previous) = evict {
            let _ = previous.update(cx, |pane, cx| pane.pause_from_list(cx));
        }
        true
    }

    #[cfg(windows)]
    fn claim_playback(target: gpui::AnyWindowHandle, cx: &mut Context<Self>) {
        Self::reserve_playback(target, false, cx);
    }

    #[cfg(windows)]
    pub(super) fn pause_from_list(&mut self, cx: &mut Context<Self>) {
            let pane = self;
            if let Some(v) = &mut pane.previewer.video
                && let Some(session) = &v.session {
                if let Status::Ready(play) = &mut v.status {
                    if play.state != PlayState::Playing { return; }
                    play.state = PlayState::Paused;
                }
                v.auto_paused = true;
                v.preroll = false;
                session.send(Command::Pause);
                cx.notify();
            }
    }

    /// Called on every render: starts the video Quick Look shows, or closes the one it no longer
    /// shows, and makes the window's fullscreen follow the player's. Compares two paths when
    /// nothing changed.
    pub(in crate::explorer) fn sync_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self
            .preview
            .as_ref()
            .filter(|p| self.props.look_open || self.previewer.pane_movie.as_ref() == Some(&p.path))
            .filter(|p| plays(&p.path, &p.entry) && self.on_disk(&p.path).is_some())
            .map(|p| p.path.as_path());
        let current = self.previewer.video.as_ref().map(|v| v.path.as_path());
        if wanted != current {
            let wanted = wanted.map(Path::to_path_buf);
            #[cfg(windows)]
            if wanted.is_some() && self.preview.as_ref().is_some_and(|p| known_kind(&p.path,&p.entry)==FileKind::Video) {
                if let Some(view) = &self.previewer.video
                    && let Status::Ready(play) = &view.status
                    && play.shown && !play.audio_only
                    && let Some(session) = &view.session
                {
                    self.previewer.held_frame = session.hold_frame(&play.texture);
                }
            } else {
                self.previewer.held_frame = None;
            }
            // Closes the one before, in the host too; fullscreen ends with it.
            self.previewer.video = None;
            self.previewer.full.wanted = false;
            if let Some(path) = wanted {
                #[cfg(windows)]
                if self.props.hover_at.is_some() && !Self::reserve_playback(window.window_handle(),true,cx) {
                    self.previewer.held_frame = None;
                    return;
                }
                self.start_video(path, window, cx);
            }
        }

        #[cfg(windows)]
        if !self.waiting_for_video() {
            self.previewer.held_frame = None;
        }

        if !crate::plugins::HOVER.active(cx)
            && let Some(v) = self.previewer.video.as_mut()
        {
            v.theater = false;
            v.looping = false;
            if v.rate != 2
                && let Some(s) = v.session.as_ref()
            {
                s.send(Command::Rate { speed: 1. });
                v.rate = 2;
            }
        }
        if let Some(view) = self.previewer.video.as_mut() {
            view.target = window.window_handle();
        }
        #[cfg(windows)]
        self.schedule_freeze(cx);
        self.sync_fullscreen(window);
        #[cfg(all(feature = "labs", windows, not(test)))]
        if self
            .previewer
            .video
            .as_ref()
            .is_some_and(|v| v.viewport.is_some())
        {
            let target = self.preview_output_size(window);
            if let Some(v) = self.previewer.video.as_mut()
                && v.viewport != Some(target)
                && let Some(session) = &v.session
            {
                v.viewport = Some(target);
                session.send(Command::Viewport {
                    width: target.0,
                    height: target.1,
                });
            }
        }
    }

    pub(super) fn has_video_window(&self) -> bool {
        self.previewer.video.is_some() || self.previewer.full.active || self.previewer.full.wanted
    }

    /// The window goes fullscreen while the player is asked to be, and comes back (as it was)
    /// once it isn't, or once there's no video to show.
    fn sync_fullscreen(&mut self, window: &mut Window) {
        let ready = self.props.look_open && self.video_ready();
        let full = &mut self.previewer.full;
        if full.wanted && ready {
            if !full.active {
                full.active = true;
                full.toggled_window = !window.is_fullscreen();
                if full.toggled_window {
                    window.toggle_fullscreen();
                }
            }
        } else if full.active {
            // Toggled back even when the switch in isn't done yet: both run in order.
            if full.toggled_window {
                window.toggle_fullscreen();
            }
            *full = FullScreen::default();
        } else {
            full.wanted = false;
        }
    }

    #[cfg(all(feature = "labs", windows, not(test)))]
    fn preview_output_size(&self, window: &Window) -> (u32, u32) {
        if self.large_video() {
            return (0, 0);
        }
        let size = self
            .hover_stage_limit()
            .map(|(_, s)| s)
            .unwrap_or_else(|| super::quick_look::look_card(window.viewport_size()));
        let physical = |v: Pixels| (f32::from(v) * self.props.screen.1).ceil().max(1.) as u32;
        (physical(size.width), physical(size.height))
    }

    fn start_video(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let scale = self.props.screen.1;
        let device = |v: Pixels| (f32::from(v) * scale).ceil().max(1.) as u32;
        // Fullscreen is the screen's size: frames are made for the larger of the two.
        let screen = window
            .display(cx)
            .map_or_else(Default::default, |d| d.bounds().size);
        let max = (
            device(theme::ql_max_w().max(screen.width)),
            device(theme::ql_max_h().max(screen.height)),
        );
        let now = cx.background_executor().now();
        #[cfg(all(feature = "labs", windows, not(test)))]
        let reduced = crate::platform::sys::video_labs::preview_scaling();
        #[cfg(all(feature = "labs", windows, not(test)))]
        let max = if reduced {
            self.preview_output_size(window)
        } else {
            max
        };
        let target = window.window_handle();
        let view = |status, session, reports, watchdog| VideoView {
            target,
            started: now,
            path: path.clone(),
            session,
            #[cfg(windows)]
            freeze_timer: None,
            #[cfg(windows)]
            auto_paused: false,
            #[cfg(windows)]
            resume_cover: None,
            #[cfg(windows)]
            still: None,
            #[cfg(windows)]
            preroll: false,
            #[cfg(windows)]
            output_limit: max,
            status,
            _reports: reports,
            _watchdog: watchdog,
            controls: Controls {
                shown: true,
                fading: false,
                active_at: now,
                hovered: false,
                hide: None,
                hide_pending: false,
            },
            seek: Rc::default(),
            volume: Rc::default(),
            handoff: handoff::Handoff::default(),
            sound_hover: false,
            theater: false,
            looping: false,
            rate: 2,
            #[cfg(all(feature = "labs", windows, not(test)))]
            viewport: reduced.then_some(max),
        };
        let file = self.on_disk(&path).unwrap_or(&path);
        let Some(session) = self.services.shell.open_video(file, max) else {
            self.previewer.video = Some(view(Status::Unavailable, None, None, None));
            return;
        };
        let opening = session.id;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(super::MEDIA_WAIT).await;
            let _ = this.update(cx, |pane, cx| {
                if pane.waiting_for_video() && pane.previewer.video.as_ref()
                    .and_then(|v| v.session.as_ref()).is_some_and(|s| s.id == opening) {
                    cx.notify();
                }
            });
        }).detach();
        // File Explorer's and Photos' way: it plays at once, with sound.
        if self.previewer.sound_save.is_none() {
            self.previewer.sound = Sound::saved(cx);
        }
        if self.props.hover_at.is_some() && !self.preview.as_ref().is_some_and(|p| known_kind(&path,&p.entry)==FileKind::Audio) {
            self.previewer.sound.muted = true;
        }
        let sound = self.previewer.sound;
        if sound.volume < 1. {
            session.send(Command::Volume {
                level: sound.volume,
            });
        }
        if sound.muted {
            session.send(Command::Mute { muted: true });
        }
        #[cfg(windows)]
        Self::claim_playback(target, cx);
        session.send(Command::Play);
        let (reports, watchdog) = Self::watch_session(&session, cx);
        self.detect_player(path.clone(), cx);
        self.previewer.video = Some(view(
            Status::Opening,
            Some(session),
            Some(reports),
            Some(watchdog),
        ));
        self.video_activity(cx);
    }

    fn watch_session(session: &VideoSession, cx: &mut Context<Self>) -> (gpui::Task<()>, gpui::Task<()>) {
        let (id, reports) = (session.id, session.reports.clone());
        // A window-bound task would keep presenting to the original window after
        // detaching. Resolve the live destination for each batch instead.
        let reports = cx.spawn(async move |this, cx| {
            while let Ok(first) = reports.recv_async().await {
                let mut batch = vec![first];
                batch.extend(reports.try_iter());
                let Ok(target) = this.update(cx, |pane, cx| {
                    if pane.video_reports(id, batch, cx) {
                        pane.previewer.video.as_ref().map(|v| v.target)
                    } else {
                        None
                    }
                }) else { break };
                if let Some(target) = target {
                    let _ = target.update(cx, |_, window, _| window.request_present());
                }
            }
        });
        let watchdog = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH_EVERY).await;
                let watching = this.update(cx, |this, cx| this.video_watch(id, cx));
                if !matches!(watching, Ok(true)) {
                    break;
                }
            }
        });
        (reports, watchdog)
    }

    #[cfg(windows)]
    pub(super) fn schedule_freeze(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.previewer.video.as_mut() else { return };
        if (self.props.floating.is_none() && self.previewer.pane_movie.is_none()) || view.session.is_none() || view.still.is_some()
            || !matches!(&view.status, Status::Ready(p) if p.shown && !p.audio_only && p.state == PlayState::Paused)
            || view.seek.dragging.get()
        {
            view.freeze_timer = None;
            return;
        }
        if view.freeze_timer.is_some() { return; }
        let delay = Duration::from_secs(if view.auto_paused { 3 } else { 10 });
        view.freeze_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |pane, cx| {
                let Some(view) = pane.previewer.video.as_mut() else { return };
                view.freeze_timer = None;
                let Status::Ready(play) = &mut view.status else { return };
                if (pane.props.floating.is_none() && pane.previewer.pane_movie.is_none()) || play.state != PlayState::Paused
                    || view.seek.dragging.get() || view.still.is_some() { return; }
                let Some(session) = &view.session else { return };
                let Some(still) = freeze_frame(session, &play.texture) else { return };
                play.texture = still.texture.clone();
                play.next_ring = None;
                view.still = Some(still);
                view._reports = None;
                view._watchdog = None;
                view.session = None;
                cx.notify();
            });
        }));
    }

    // Reopen only on playback or explicit navigation. Keep the controls and
    // frozen frame in Ready while the asynchronous open and seek complete.
    #[cfg(windows)]
    fn thaw_video(&mut self, play_now: bool, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.previewer.video.as_ref() else { return false };
        if view.still.is_none() || view.session.is_some() { return false; }
        let file = self.on_disk(&view.path).unwrap_or(&view.path);
        let Some(session) = self.services.shell.open_video(file, view.output_limit) else { return false };
        if play_now { Self::claim_playback(view.target, cx); }
        let sound = self.previewer.sound;
        let Some(view) = self.previewer.video.as_mut() else { return false };
        let Status::Ready(play) = &mut view.status else { return false };
        let (reports, watchdog) = Self::watch_session(&session, cx);
        session.send(Command::Volume { level: sound.volume });
        session.send(Command::Mute { muted: sound.muted });
        if view.rate != 2 { session.send(Command::Rate { speed: RATES[view.rate] }); }
        session.send(Command::Seek { seconds: play.position });
        view.auto_paused = false;
        view.started = cx.background_executor().now();
        let opening = session.id;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let _ = this.update(cx, |pane, cx| {
                if let Some(v) = &pane.previewer.video
                    && v.still.is_some() && v.session.as_ref().is_some_and(|s| s.id == opening)
                {
                    cx.notify();
                }
            });
        }).detach();
        view.preroll = play_now;
        if play_now {
            session.send(Command::Play);
            play.state = PlayState::Playing;
        }
        play.progress_at = cx.background_executor().now();
        view._reports = Some(reports);
        view._watchdog = Some(watchdog);
        view.session = Some(session);
        self.video_activity(cx);
        cx.notify();
        true
    }

    /// Reports from session `id`, in order. Renders the pane only for what it shows; returns
    /// whether a new frame needs only a present.
    #[expect(
        clippy::too_many_lines,
        reason = "each report in one match, so the order they act in reads top to bottom"
    )]
    fn video_reports(&mut self, id: u64, reports: Vec<Report>, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let Some(view) = self
            .previewer
            .video
            .as_mut()
            .filter(|v| v.session.as_ref().is_some_and(|s| s.id == id))
        else {
            return false;
        };
        let visible = self.previewer.pane_movie.is_some() || view.controls.shown || (self.props.hover_at.is_some() && !view.theater && !self.previewer.full.active);
        let (mut notify, mut present, mut failed, mut unavailable) = (false, false, false, false);
        for report in reports {
            match (report, &mut view.status) {
                (
                    Report::Opened {
                        width,
                        height,
                        duration,
                        has_audio,
                        handles,
                        ..
                    },
                    status @ Status::Opening,
                ) => {
                    if let Some(session) = &view.session {
                        session.keep_handles(&handles);
                    }
                    // The host's answer for a file with sound and no picture: no size.
                    let audio_only = width == 0 && height == 0 && has_audio;
                    *status = Status::Ready(Playback {
                        texture: ring(handles, width, height),
                        next_ring: None,
                        // No first frame to wait for.
                        shown: audio_only,
                        position: 0.,
                        drawn_position: 0.,
                        duration,
                        has_audio,
                        audio_only,
                        state: if view.auto_paused { PlayState::Paused } else { PlayState::Playing },
                        progress_at: now,
                    });
                    notify = true;
                }
                #[cfg(windows)]
                (Report::Opened { handles, width, height, .. }, Status::Ready(play)) if view.still.is_some() => {
                    if let Some(session) = &view.session { session.keep_handles(&handles); }
                    play.next_ring = Some(ring(handles, width, height));
                }
                (Report::Opened { handles, .. }, _)
                | (
                    Report::Resized { handles, .. },
                    Status::Opening | Status::Unavailable | Status::Failed,
                ) => {
                    // Not expected; its handles are closed with the session all the same.
                    if let Some(session) = &view.session {
                        session.keep_handles(&handles);
                    }
                }
                (
                    Report::Resized {
                        width,
                        height,
                        handles,
                        ..
                    },
                    Status::Ready(play),
                ) => {
                    if let Some(session) = &view.session {
                        session.keep_handles(&handles);
                    }
                    // A size change before the last one was drawn: that ring is done with.
                    if let (Some(skipped), Some(session)) = (play.next_ring.take(), &view.session) {
                        session.release_handles(&skipped.handles);
                    }
                    play.next_ring = Some(ring(handles, width, height));
                }
                (
                    Report::Frame {
                        index, position, ..
                    },
                    Status::Ready(play),
                ) => {
                    #[cfg(windows)]
                    if view.still.is_some() {
                        if play.next_ring.is_none() || position + 0.12 < play.position {
                            continue;
                        }
                        // A decoder may present a blank initialization frame on seek.
                        // Keep the still until playback advances. Paused seeking and
                        // the last frame may only produce a single tick.
                        if std::mem::take(&mut view.preroll)
                            && play.state == PlayState::Playing
                            && play.duration.is_none_or(|end| end - position > 0.25)
                        {
                            continue;
                        }
                    }
                    if let Some(next) = play.next_ring.take() {
                        let old = std::mem::replace(&mut play.texture, next);
                        // HeldFrame closes its own handle. It does not belong to the new session.
                        #[cfg(windows)]
                        let from_session = if let Some(frame) = view.still.take() {
                            // Keep the old handle alive across the first presents of the new ring.
                            view.resume_cover = Some(frame);
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_millis(65)).await;
                                let _ = this.update(cx, |pane, cx| {
                                    if let Some(v) = &mut pane.previewer.video
                                        && v.session.as_ref().is_none_or(|s| s.id == id)
                                    {
                                        v.resume_cover = None;
                                        cx.notify();
                                    }
                                });
                            }).detach();
                            false
                        } else { true };
                        #[cfg(not(windows))]
                        let from_session = true;
                        if from_session && let Some(session) = &view.session {
                            session.release_handles(&old.handles);
                        }
                        notify = true;
                    }
                    play.texture.current.store(index, Ordering::Release);
                    play.progress_at = now;
                    play.position = position;
                    if play.shown {
                        present = true;
                    } else {
                        play.shown = true;
                        notify = true;
                    }
                }
                (Report::Position { position, .. }, Status::Ready(play)) => {
                    #[cfg(windows)]
                    if view.still.is_some() { continue; }
                    if (position - play.position).abs() > 1e-3 {
                        play.progress_at = now;
                    }
                    play.position = position;
                }
                (Report::State { state, .. }, Status::Ready(play)) => {
                    if state == PlayState::Ended {
                        play.position = play.duration.unwrap_or(play.position);
                        if view.looping
                            && let Some(session) = view.session.as_ref()
                        {
                            session.send(Command::Play);
                            play.position = 0.;
                            play.progress_at = now;
                            play.state = PlayState::Playing;
                            notify = true;
                            continue;
                        }
                    }
                    if state == PlayState::Playing && play.state != PlayState::Playing {
                        play.progress_at = now;
                    }
                    notify |= play.state != state;
                    play.state = state;
                }
                // Already logged by the session's thread (`video_host.rs`).
                (Report::Error { .. }, _) => {
                    failed = true;
                    break;
                }
                // Nothing plays here (no GStreamer): shown as without a player, with no note.
                (Report::Unavailable { .. }, _) => {
                    unavailable = true;
                    break;
                }
                _ => {}
            }
        }
        #[cfg(windows)]
        if (failed || unavailable) && view.still.is_some() {
            view.session = None;
            if let Status::Ready(play) = &mut view.status {
                play.state = PlayState::Paused;
                play.next_ring = None;
            }
            cx.notify();
            return false;
        }
        if unavailable {
            view.status = Status::Unavailable;
            view.session = None;
            notify = true;
        }
        if let Status::Ready(play) = &mut view.status
            && visible
            && (play.position - play.drawn_position).abs() >= POSITION_STEP
        {
            notify = true;
        }
        if failed {
            view.status = Status::Failed;
            // Closes it in the host (if it still runs) and its textures here. The reports end
            // with it.
            view.session = None;
            notify = true;
        }
        let paused =
            matches!(&view.status, Status::Ready(play) if play.state != PlayState::Playing);
        if paused && !view.controls.shown {
            view.controls.shown = true;
            view.controls.fading = false;
            notify = true;
        }
        if notify {
            if let Status::Ready(play) = &mut view.status {
                play.drawn_position = play.position;
            }
            cx.notify();
        }
        #[cfg(windows)]
        if notify && !self.waiting_for_video() {
            self.previewer.held_frame = None;
        }
        present && !notify
    }

    /// The watchdog's check of session `id`: a playing video that made no progress for
    /// [`STALL`] is given up like a crash. Returns whether to keep watching.
    fn video_watch(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let Some(view) = self
            .previewer
            .video
            .as_mut()
            .filter(|v| v.session.as_ref().is_some_and(|s| s.id == id))
        else {
            return false;
        };
        let Status::Ready(play) = &view.status else {
            return true;
        };
        #[cfg(windows)]
        if view.still.is_some() && now.saturating_duration_since(play.progress_at) >= STALL {
            if let Some(session) = view.session.take() { session.abandon(); }
            if let Status::Ready(play) = &mut view.status {
                play.state = PlayState::Paused;
                play.next_ring = None;
            }
            cx.notify();
            return false;
        }
        if play.state != PlayState::Playing
            || now.saturating_duration_since(play.progress_at) < STALL
        {
            return true;
        }
        log::info!(
            "video {}: no progress for {} s while playing, ending its host",
            view.path.display(),
            STALL.as_secs()
        );
        if let Some(session) = view.session.take() {
            session.abandon();
        }
        view.status = Status::Failed;
        #[cfg(windows)]
        { self.previewer.held_frame = None; }
        cx.notify();
        false
    }

    /// The ready video Quick Look plays, if any.
    fn video_ready(&self) -> bool {
        self.previewer
            .video
            .as_ref()
            .is_some_and(|v| matches!(v.status, Status::Ready(_)))
    }

    /// The video Quick Look plays, when it is ready.
    fn playing_video(&mut self) -> Option<(&VideoSession, &mut Playback)> {
        if !self.props.look_open && self.previewer.pane_movie.is_none() {
            return None;
        }
        let view = self.previewer.video.as_mut()?;
        let Status::Ready(play) = &mut view.status else {
            return None;
        };
        Some((view.session.as_ref()?, play))
    }

    /// The pointer moved over the picture, a key or a click went to the player: the controls
    /// show, and hide again after [`HIDE_AFTER`] of quiet while it plays.
    fn video_activity(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(view) = self.previewer.video.as_mut() else {
            return;
        };
        view.controls.active_at = now;
        if !view.controls.shown || view.controls.fading {
            view.controls.shown = true;
            view.controls.fading = false;
            cx.notify();
        }
        if !view.controls.hide_pending {
            view.controls.hide_pending = true;
            view.controls.hide = Some(cx.spawn(async move |this, cx| {
                let mut wait = HIDE_AFTER;
                loop {
                    cx.background_executor().timer(wait).await;
                    match this.update(cx, Self::video_maybe_hide) {
                        Ok(Some(left)) => wait = left,
                        _ => break,
                    }
                }
            }));
        }
    }

    /// The hide timer went off: hides the controls if they've been left alone long enough, else
    /// says how much longer to wait (`None`: done).
    fn video_maybe_hide(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let now = cx.background_executor().now();
        let full = self.previewer.full.active;
        let view = self.previewer.video.as_mut()?;
        let playing = matches!(&view.status, Status::Ready(p) if p.state == PlayState::Playing);
        let held = view.controls.hovered
            || view.handoff.offer.is_some()
            || view.seek.dragging.get()
            || view.volume.dragging.get()
            || view.sound_hover;
        let quiet = now.saturating_duration_since(view.controls.active_at);
        if self.previewer.pane_movie.is_some() {
            view.controls.hide_pending = false;
            return None;
        }
        // The bar of an audio file is all there is to see: it stays.
        if matches!(&view.status, Status::Ready(p) if p.audio_only) {
            view.controls.hide_pending = false;
            return None;
        }
        if !view.controls.shown {
            view.controls.hide_pending = false;
            return None;
        }
        if !playing || held || quiet < HIDE_AFTER {
            // Paused or held: look again later (activity restarts the count).
            return Some(
                HIDE_AFTER
                    .saturating_sub(quiet)
                    .max(Duration::from_millis(250)),
            );
        }
        view.controls.shown = false;
        view.controls.hide_pending = false;
        if full {
            cx.hide_cursor_until_mouse_moves();
        }
        if crate::motion::enabled() {
            view.controls.fading = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(crate::motion::EXIT).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(view) = this.previewer.video.as_mut()
                        && !view.controls.shown
                        && view.controls.fading
                    {
                        view.controls.fading = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
        None
    }

    /// K, the play button and a click on the picture: plays or pauses (from the start again
    /// after the end). Returns whether there was a video to do it to.
    pub(in crate::explorer) fn video_toggle_play(&mut self, cx: &mut Context<Self>) -> bool {
        #[cfg(windows)]
        if self.thaw_video(true, cx) { return true; }
        #[cfg(windows)]
        if let Some(v) = &mut self.previewer.video {
            v.auto_paused = false;
            v.freeze_timer = None;
            v.preroll = false;
        }
        let now = cx.background_executor().now();
        let Some((session, play)) = self.playing_video() else {
            return false;
        };
        if play.state == PlayState::Playing {
            session.send(Command::Pause);
            play.state = PlayState::Paused;
        } else {
            #[cfg(windows)]
            if let Some(v) = self.previewer.video.as_ref() {
                Self::claim_playback(v.target, cx);
            }
            let Some((session, play)) = self.playing_video() else { return false; };
            session.send(Command::Play);
            play.state = PlayState::Playing;
            play.progress_at = now;
        }
        self.video_activity(cx);
        cx.notify();
        true
    }

    /// Left and Right: back or forward by `seconds`. Returns whether there was a video to seek.
    pub(in crate::explorer) fn video_seek_by(
        &mut self,
        seconds: f64,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(to) = self.video_playback().map(|p| p.position + seconds) else { return false };
        self.video_seek_to(to, cx);
        self.video_activity(cx);
        true
    }

    fn video_playback(&self) -> Option<&Playback> {
        if !self.props.look_open && self.previewer.pane_movie.is_none() { return None; }
        match &self.previewer.video.as_ref()?.status {
            Status::Ready(p) => Some(p),
            _ => None,
        }
    }

    /// Goes to `seconds` from the start, within the video.
    fn video_seek_to(&mut self, seconds: f64, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.thaw_video(false, cx);
            if let Some(v) = self.previewer.video.as_mut() {
                v.freeze_timer = None;
                v.auto_paused = false;
            }
        }
        let now = cx.background_executor().now();
        let Some((session, play)) = self.playing_video() else {
            return;
        };
        let to = match play.duration {
            Some(duration) => seconds.clamp(0., duration),
            None => seconds.max(0.),
        };
        session.send(Command::Seek { seconds: to });
        play.position = to;
        play.drawn_position = to;
        play.progress_at = now;
        if play.state == PlayState::Ended {
            play.state = PlayState::Paused;
        }
        cx.notify();
    }

    /// F, the fullscreen button and a double click on the picture: in or out of fullscreen.
    /// Returns whether there was a video to do it to.
    pub(in crate::explorer) fn video_toggle_fullscreen(&mut self, cx: &mut Context<Self>) -> bool {
        // No picture to enlarge in an audio file.
        if !self.props.look_open
            || !self.video_ready()
            || self
                .playing_video()
                .is_some_and(|(_, play)| play.audio_only)
        {
            return false;
        }
        let full = &mut self.previewer.full;
        full.wanted = !(full.wanted || full.active);
        self.video_activity(cx);
        cx.notify();
        true
    }

    /// Esc: out of fullscreen, if the player is in it. Returns whether it was.
    pub(in crate::explorer) fn video_leave_fullscreen(&mut self, cx: &mut Context<Self>) -> bool {
        let full = &mut self.previewer.full;
        if !(full.wanted || full.active) {
            if let Some(v) = self.previewer.video.as_mut()
                && v.theater
            {
                v.theater = false;
                cx.notify();
                return true;
            }

            return false;
        }
        full.wanted = false;
        cx.notify();
        true
    }

    /// Whether the player fills the window.
    pub(super) fn video_fullscreen(&self) -> bool {
        self.previewer.full.wanted && self.props.look_open && self.video_ready()
    }

    pub(super) fn video_theater(&self) -> bool {
        self.props.look_open
            && !self.playback_fallback()
            && self.previewer.video.as_ref().is_some_and(|v| v.theater)
    }
    pub(super) fn large_video(&self) -> bool {
        self.video_fullscreen() || self.video_theater()
    }

    pub(in crate::explorer) fn extended_video_key(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.props.look_open || !self.video_ready() || !crate::plugins::HOVER.active(cx) {
            return false;
        }
        #[cfg(windows)]
        if matches!(key, "," | ".") {
            self.thaw_video(false, cx);
            if let Some(v) = self.previewer.video.as_mut() {
                v.freeze_timer = None;
                v.auto_paused = false;
            }
        }
        let Some(view) = self.previewer.video.as_mut() else {
            return false;
        };
        let session = view.session.as_ref();
        let Status::Ready(play) = &mut view.status else {
            return false;
        };
        match key.to_ascii_lowercase().as_str() {
            "p" => return self.video_toggle_play(cx),
            "m" => self.video_toggle_mute(cx),
            "l" => view.looping = !view.looping,
            "t" if !play.audio_only => view.theater = !view.theater,
            "cycle" if cfg!(windows) => {
                view.rate = (view.rate + 1) % RATES.len();
                if let Some(session) = session { session.send(Command::Rate { speed: RATES[view.rate] }); }
            }
            "[" | "]" if cfg!(windows) => {
                view.rate = if key == "[" {
                    view.rate.saturating_sub(1)
                } else {
                    (view.rate + 1).min(RATES.len() - 1)
                };
                if let Some(session) = session { session.send(Command::Rate { speed: RATES[view.rate] }); }
            }
            "," | "." if !play.audio_only && cfg!(windows) => {
                let Some(session) = session else { return false };
                session.send(Command::Frame {
                    forward: key == ".",
                });
                play.state = PlayState::Paused;
            }
            _ => return false,
        }
        self.video_activity(cx);
        cx.notify();
        true
    }
    /// The volume slider: `level` 0 to 1; moving it up unmutes.
    fn video_set_volume(&mut self, level: f64, cx: &mut Context<Self>) {
        let level = level.clamp(0., 1.);
        let unmute = self.previewer.sound.muted && level > 0.;
        if self.video_playback().is_none() { return; }
        if let Some((session, _)) = self.playing_video() {
            session.send(Command::Volume { level });
            if unmute { session.send(Command::Mute { muted: false }); }
        }
        self.previewer.sound.volume = level;
        if unmute {
            self.previewer.sound.muted = false;
        }
        self.save_sound(cx);
        cx.notify();
    }

    /// Keeps the sound in the settings, once it has stayed put for [`SOUND_SAVE_AFTER`]: every
    /// window takes in a settings change, too much for each step of the slider.
    fn save_sound(&mut self, cx: &mut Context<Self>) {
        if self.props.hover_at.is_some() {
            return;
        }
        let sound = self.previewer.sound;
        self.previewer.sound_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SOUND_SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                this.previewer.sound_save = None;
                SettingsStore::global(cx).update(cx, |store, cx| {
                    store.update(
                        |st| {
                            st.video_volume = (sound.volume * 100.).round() as u8;
                            st.video_muted = sound.muted;
                        },
                        cx,
                    );
                });
            });
        }));
    }

    fn video_toggle_mute(&mut self, cx: &mut Context<Self>) {
        let muted = !self.previewer.sound.muted;
        if self.video_playback().is_none() { return; }
        if let Some((session, _)) = self.playing_video() { session.send(Command::Mute { muted }); }
        self.previewer.sound.muted = muted;
        self.save_sound(cx);
        cx.notify();
    }

    pub(super) fn waiting_for_video(&self) -> bool {
        self.previewer.video.as_ref().is_some_and(|v| {
            self.preview.as_ref().is_some_and(|p| p.path == v.path
                && known_kind(&p.path, &p.entry) == FileKind::Video)
                && match &v.status {
                    Status::Opening => true,
                    Status::Ready(play) => !play.shown && !play.audio_only,
                    _ => false,
                }
        })
    }

    pub(super) fn video_wait_elapsed(&self, cx: &App) -> bool {
        self.previewer.video.as_ref().is_some_and(|v|
            cx.background_executor().now().saturating_duration_since(v.started) >= super::MEDIA_WAIT)
    }

    pub(super) fn held_picture(&self) -> Option<AnyElement> {
        #[cfg(windows)]
        if let Some(frame) = &self.previewer.held_frame {
            return Some(picture(&frame.texture));
        }
        None
    }

    /// The ready video of `preview`, if Quick Look plays it.
    fn ready_video(&self, preview: &Preview) -> Option<(&VideoView, &Playback)> {
        let view = self
            .previewer
            .video
            .as_ref()
            .filter(|v| v.path == preview.path)?;
        match &view.status {
            Status::Ready(play) => Some((view, play)),
            _ => None,
        }
    }

    /// Whether Quick Look shows the player for `preview` (its keys in the bottom bar, its black
    /// stage, its time instead of the details' length).
    pub(super) fn video_keys_shown(&self, preview: &Preview) -> bool {
        self.ready_video(preview).is_some()
    }

    /// Whether the item Quick Look plays is an audio file (no picture, no fullscreen).
    pub(super) fn audio_shown(&self, preview: &Preview) -> bool {
        self.ready_video(preview)
            .is_some_and(|(_, play)| play.audio_only)
    }

    /// Stopped players have no controls. Let the ordinary hover footer own Open.
    pub(super) fn playback_fallback(&self) -> bool {
        self.previewer.video.as_ref().is_some_and(|v| {
            matches!(v.status, Status::Failed | Status::Unavailable)
                && self.preview.as_ref().is_some_and(|p| p.path == v.path)
        })
    }

    pub(super) fn playback_failed(&self, preview: &Preview) -> bool {
        self.previewer
            .video
            .as_ref()
            .is_some_and(|v| v.path == preview.path && matches!(v.status, Status::Failed))
    }

    pub(super) fn dock_video(&self) -> bool {
        self.props.hover_at.is_some()
            && !self.playback_fallback()
            && !self.large_video()
            && self
                .preview
                .as_ref()
                .is_some_and(|p| known_kind(&p.path, &p.entry) == FileKind::Video)
    }

    pub(super) fn docked_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.dock_video() && self.previewer.video.is_none() {
            let path = self.preview.as_ref()?.path.clone();
            self.on_disk(&path)?;
            return Some(div().id("hover-manual-play").size_full().cursor_pointer().flex().items_center().justify_center()
                .child(gpui::svg().path(crate::assets::Icon::PlayBadge.path()).size(px(26.)).text_color(gpui::white()))
                .tooltip(crate::workspace::tooltip(t!("preview.video_play")))
                .on_click(cx.listener(move |this,_,w,cx| {
                    cx.stop_propagation();
                    if this.previewer.video.is_none() && this.preview.as_ref().is_some_and(|p| p.path==path) {
                        this.start_video(path.clone(),w,cx);
                        cx.notify();
                    }
                })).into_any_element());
        }
        let (view, play) = self.ready_video(self.preview.as_ref()?)?;
        Some(self.video_controls(view, play, cx).into_any_element())
    }

    pub(super) fn controls_height() -> Pixels {
        theme::scaled_px(16.) + theme::s_2() + theme::h_ctl()
    }

    /// The stage while the video plays: its frame, letterboxed in black, and the controls over
    /// its bottom. `None` before the first frame and when it isn't played, so the poster frame
    /// shows.
    pub(super) fn video_player(
        &self,
        preview: &Preview,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (view, play) = self.ready_video(preview)?;
        if !play.shown {
            return None;
        }
        // An audio file has no picture: its kind's icon, large, in the middle of the stage.
        let picture = if play.audio_only {
            if let super::PreviewBody::Image{image,..}=&preview.body{
                gpui::img(Arc::clone(image)).size_full().object_fit(gpui::ObjectFit::Contain).into_any_element()
            }else{div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(super::pane::preview_icon(preview, theme::icon_hero()))
                .into_any_element()}
        } else {
            let scale=self.movie_scale;
            let stage = div().absolute().left(gpui::relative((1.-scale)*0.5)).top(gpui::relative((1.-scale)*0.5))
                .w(gpui::relative(scale)).h(gpui::relative(scale)).child(picture(&play.texture));
            #[cfg(windows)]
            let stage = stage.children(view.resume_cover.as_ref().map(|frame| picture(&frame.texture)));
            stage.into_any_element()
        };
        let controls = (self.props.look_open && !self.dock_video() && (view.controls.shown || view.controls.fading))
            .then(|| self.video_controls(view, play, cx))
            .map(|bar| {
                if view.controls.shown {
                    bar.into_any_element()
                } else {
                    crate::motion::leave(bar, "ql-video-controls-leave", 0., 0.)
                }
            });
        #[cfg(windows)]
        let loading = view.still.is_some() && view.session.is_some() && play.state == PlayState::Playing
            && cx.background_executor().now().saturating_duration_since(view.started) >= Duration::from_millis(200);
        #[cfg(not(windows))]
        let loading = false;
        Some(
            div()
                .id("ql-video")
                .debug_selector(|| "ql-video".into())
                .on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, _, cx| {
                    let y = e.delta.pixel_delta(gpui::px(20.)).y;
                    if y == gpui::px(0.) { return; }
                    if e.modifiers.control {
                        this.movie_scale=(this.movie_scale+0.1*f32::from(y).signum()).clamp(0.5,3.);
                        cx.notify();cx.stop_propagation();return;
                    }
                    cx.stop_propagation();
                    let sound = this.previewer.sound;
                    if let Some(level) = wheel_level(sound.volume, sound.muted, y > gpui::px(0.)) {
                        this.video_set_volume(level, cx);
                        this.video_activity(cx);
                    }
                }))
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(theme::video_stage())
                .child(picture)
                .when(loading, |stage| stage.child(div().absolute().top(theme::s_8()).right(theme::s_8())
                    .px(theme::s_8()).py(theme::s_2()).rounded(theme::r_4()).bg(theme::video_tip())
                    .text_size(theme::fs_12()).text_color(theme::video_ink())
                    .child(t!("info.loading").into_owned())))
                .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| {
                    this.video_activity(cx);
                }))
                // A click plays or pauses; a double click switches fullscreen (and puts the
                // first click's pause back).
                .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                    if this.dock_video()
                        && let Some(bounds) = this.card_bounds.get()
                        && let Some(at) = e.mouse_position()
                    {
                        let fraction = (at.x - bounds.origin.x) / bounds.size.width.max(px(1.));
                        if !(0.30..0.70).contains(&fraction) {
                            if e.click_count() == 2 { this.video_toggle_fullscreen(cx); }
                            return;
                        }
                    }
                    this.video_toggle_play(cx);
                    if this.props.look_open && e.click_count() == 2 {
                        this.video_toggle_fullscreen(cx);
                    }
                }))
                .children(controls)
                .into_any_element(),
        )
    }

    /// The controls over the bottom of the picture: the seek bar, then play or pause, the time,
    /// the sound and fullscreen, light on a scrim that fades up into the picture.
    fn video_controls(
        &self,
        view: &VideoView,
        play: &Playback,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let docked = !self.props.look_open || self.dock_video();
        let playing = play.state == PlayState::Playing;
        let (icon, tip) = if playing {
            (Icon::Pause, t!("preview.video_pause"))
        } else {
            (Icon::PlayBadge, t!("preview.video_play"))
        };
        let duration = play.duration.filter(|d| *d > 0.);
        let this = cx.entity().downgrade();
        let seek_row = video_seek_row(view, play, this.clone(), cx);
        let time = match duration {
            Some(duration) => format!("{} / {}", clock(play.position), clock(duration)),
            None => clock(play.position),
        };

        let full = self.previewer.full.wanted;
        let (full_icon, full_tip) = if full {
            (Icon::FullscreenExit, t!("preview.video_exit_fullscreen"))
        } else {
            (Icon::Fullscreen, t!("preview.video_fullscreen"))
        };
        let buttons = div()
            .flex()
            .items_center()
            .gap(theme::s_4())
            .child(player_button(
                "ql-video-play",
                icon,
                format!("{tip} (K)"),
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.video_toggle_play(cx);
                }),
            ))
            .child(
                div()
                    .debug_selector(|| "ql-video-time".into())
                    .when(self.can_launch_hover(), |d| d.min_w_0().truncate())
                    .ml(theme::s_4())
                    .text_color(theme::video_ink_muted())
                    .child(time),
            )
            .child(div().flex_1())
            .when(self.props.look_open && crate::plugins::HOVER.active(cx), |d| {
                let control = |id: &'static str,
                               label: String,
                               tip: SharedString,
                               key: &'static str,
                               active: bool| {
                    div()
                        .id(id)
                        .debug_selector(move || id.to_string())
                        .a11y_button(tip.clone())
                        .h(theme::h_ctl())
                        .px(theme::s_4())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::r_8())
                        .when(active, |d| d.bg(theme::video_wash()))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::video_wash()))
                        .tooltip(crate::workspace::tooltip(tip))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.extended_video_key(key, cx);
                            cx.stop_propagation();
                        }))
                        .child(label)
                };
                d.when(cfg!(windows), |d| {
                    d.child(control(
                        "ql-rate",
                        format!("{}×", RATES[view.rate]),
                        t!("hover.speed").into(),
                        "cycle",
                        view.rate != 2,
                    ))
                })
                .child(control(
                    "ql-loop",
                    "↻".to_owned(),
                    t!("hover.loop").into(),
                    "l",
                    view.looping,
                ))
            })
            .children(play.has_audio.then(|| self.video_sound(view, this, cx)))
            .children(if !docked && self.can_launch_hover(){self.edit_button(true,cx)}else{None})
            .children((!docked && self.can_launch_hover()).then(|| {
                player_button(
                    "hover-open-default",
                    Icon::External,
                    t!("toast.open_default").into_owned(),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.launch_hover(cx)),
                )
            }))
            .children((self.props.look_open && !play.audio_only).then(|| {
                player_button(
                    "ql-video-fullscreen",
                    full_icon,
                    format!("{full_tip} (F)"),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.video_toggle_fullscreen(cx);
                    }),
                )
            }));
        div()
            .id("ql-video-controls")
            .debug_selector(|| "ql-video-controls".into())
            .occlude()
            .flex()
            .flex_col()
            .gap(theme::s_2())
            .when(docked, |d| d.flex_none().h(Self::controls_height())
                .px(theme::s_8()).bg(theme::video_stage()))
            .when(!docked, |d| d.absolute().left_0().right_0().bottom_0()
                .pt(theme::s_32()).px(theme::s_16()).pb(theme::s_8())
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(theme::video_scrim_clear(), 0.),
                    // Reach full strength by the seek row. Keep the top edge clear.
                    linear_color_stop(theme::player_scrim(), 0.43),
                )))
            .text_size(theme::fs_12())
            .text_color(theme::video_ink())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if let Some(view) = this.previewer.video.as_mut() {
                    view.controls.hovered = *hovered;
                }
                this.video_activity(cx);
            }))
            // Clicks on the bar are its own: they don't play or pause the picture under it.
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(seek_row)
            .child(buttons)
    }

    /// The sound button (mute on click) and, while the pointer is on it, its volume slider.
    fn video_sound(
        &self,
        view: &VideoView,
        this: WeakEntity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sound = self.previewer.sound;
        let (icon, tip) = if sound.muted {
            (Icon::VolumeMuted, t!("preview.video_unmute"))
        } else {
            (Icon::Volume, t!("preview.video_mute"))
        };
        let level = if sound.muted { 0. } else { sound.volume as f32 };
        let slider = (view.sound_hover || view.volume.dragging.get() || (self.dock_video() && view.seek.bounds.get().size.width >= theme::scaled_px(380.))).then(|| {
            div()
                .debug_selector(|| "ql-video-volume".into())
                .w(theme::scaled_px(
                    if self.can_launch_hover()
                        && view.seek.bounds.get().size.width < theme::scaled_px(350.)
                    {
                        40.
                    } else {
                        72.
                    },
                ))
                .h(theme::scaled_px(16.))
                .mr(theme::s_4())
                .relative()
                .child(track(&view.volume, level, this, |this, fraction, cx| {
                    this.video_set_volume(f64::from(fraction), cx);
                }))
        });
        div()
            .id("ql-video-sound")
            .flex()
            .items_center()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if let Some(view) = this.previewer.video.as_mut()
                    && view.sound_hover != *hovered
                {
                    view.sound_hover = *hovered;
                    cx.notify();
                }
            }))
            .child(player_button(
                "ql-video-mute",
                icon,
                tip.into_owned(),
                cx.listener(|this, _: &ClickEvent, _, cx| this.video_toggle_mute(cx)),
            ))
            .children(slider)
            .into_any_element()
    }

    /// Keep the failure visible while the poster loads. Once loading finishes
    /// without a poster, the empty state takes over the message and action.
    pub(super) fn video_note(
        &self,
        preview: &Preview,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !matches!(
            preview.body,
            super::PreviewBody::Image { .. } | super::PreviewBody::Loading(_)
        ) || !self.playback_failed(preview)
        {
            return None;
        }
        Some(floating_at(
            div()
                .id("ql-video-note")
                .debug_selector(|| "ql-video-note".into())
                .child(
                    div()
                        .pl(theme::s_12())
                        .pr(theme::s_8())
                        .child(t!("preview.video_cant_play").into_owned()),
                )
                .when(!self.can_launch_hover(), |row| {
                    row.child(open_button(
                        "ql-video-open",
                        false,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.look_open(cx)),
                    ))
                }),
            false,
            if self.props.hover_at.is_some() {
                theme::h_ctl() + theme::s_12()
            } else {
                px(0.)
            },
        ))
    }

    /// Tests: what the player shows (`None`: no video).
    #[cfg(test)]
    pub(crate) fn video_shown_for_test(&self) -> Option<VideoShown> {
        let view = self.previewer.video.as_ref()?;
        Some(match &view.status {
            Status::Unavailable => VideoShown::Unavailable,
            Status::Opening => VideoShown::Opening,
            Status::Ready(play) if !play.shown => VideoShown::Waiting,
            Status::Ready(play) => match play.state {
                PlayState::Playing => VideoShown::Playing,
                PlayState::Paused => VideoShown::Paused,
                PlayState::Ended => VideoShown::Ended,
            },
            Status::Failed => VideoShown::Failed,
        })
    }

    /// Tests: the position the player shows, in seconds.
    #[cfg(test)]
    pub(crate) fn video_position_for_test(&self) -> Option<f64> {
        match &self.previewer.video.as_ref()?.status {
            Status::Ready(play) => Some(play.position),
            _ => None,
        }
    }

    /// Tests: which texture of the ring the next present draws.
    #[cfg(test)]
    pub(crate) fn video_frame_for_test(&self) -> Option<usize> {
        match &self.previewer.video.as_ref()?.status {
            Status::Ready(play) => Some(play.texture.current_index()),
            _ => None,
        }
    }

    /// Tests: whether the controls show (not fading out).
    #[cfg(test)]
    pub(crate) fn video_controls_shown_for_test(&self) -> bool {
        self.previewer
            .video
            .as_ref()
            .is_some_and(|v| v.controls.shown)
    }
}

/// The seek bar over the player's buttons, with the time under the pointer above it while the
/// pointer is on it or drags it.
fn video_seek_row(
    view: &VideoView,
    play: &Playback,
    this: WeakEntity<PreviewPane>,
    cx: &mut Context<PreviewPane>,
) -> Div {
    let duration = play.duration.filter(|d| *d > 0.);
    let fraction = duration.map_or(0., |d| (play.position / d) as f32);
    let seek = track(&view.seek, fraction, this, |this, fraction, cx| {
        let duration = this
            .video_playback()
            .and_then(|play| play.duration)
            .unwrap_or(0.);
        this.video_seek_to(f64::from(fraction) * duration, cx);
    });
    let offer = view
        .handoff
        .offer
        .zip(duration)
        .filter(|_| !view.seek.dragging.get());
    if offer.is_none() {
        view.seek.hit.set(Bounds::default());
    }
    let tip_at = (offer.is_none() && (view.seek.dragging.get() || view.seek.hover.get().is_some()))
        .then(|| view.seek.hover.get().unwrap_or(fraction))
        .zip(duration);
    div()
        .relative()
        .h(theme::scaled_px(16.))
        .w_full()
        .debug_selector(|| "ql-seek-track".into())
        .child(seek)
        .children(offer.map(|(at, duration)| handoff::offer(at, duration, view, cx)))
        .children(tip_at.map(|(at, duration)| {
            let width = view.seek.bounds.get().size.width;
            let label_w = theme::scaled_px(56.);
            let x = (width * at - label_w / 2.)
                .max(px(0.))
                .min((width - label_w).max(px(0.)));
            div()
                .absolute()
                .bottom(theme::scaled_px(20.))
                .left(x)
                .w(label_w)
                .py(theme::s_2())
                .flex()
                .justify_center()
                .rounded(theme::r_4())
                .bg(theme::video_tip())
                .text_color(theme::video_ink())
                .child(clock(f64::from(at) * duration))
        }))
}

/// A button of the player: a light icon in a square that gets a light wash under the pointer.
pub(super) fn player_button(
    id: &'static str,
    icon: Icon,
    tip: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tip = SharedString::from(tip);
    div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .a11y_button(tip.clone())
        .size(theme::h_ctl())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .hover(|s| s.bg(theme::video_wash()))
        .tooltip(crate::workspace::tooltip(tip))
        .on_click(move |e, window, cx| {
            on_click(e, window, cx);
            cx.stop_propagation();
        })
        .child(
            svg()
                .path(icon.path())
                .size(theme::icon())
                .text_color(theme::video_ink()),
        )
}

/// What dragging a [`track`] does with the position under the pointer (0 to 1).
type Slide = fn(&mut PreviewPane, f32, &mut Context<PreviewPane>);

/// A thin light bar at `fraction` (0 to 1): a translucent track, the part up to the position in
/// full ink. Under the pointer it thickens and shows a knob; pressing anywhere jumps there, and
/// dragging follows. Fills its parent; `state` keeps where it was drawn and the pointer's place.
fn track(
    state: &Rc<Track>,
    fraction: f32,
    this: WeakEntity<PreviewPane>,
    slide: Slide,
) -> impl IntoElement {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };
    let state = Rc::clone(state);
    canvas(
        |bounds, _, _| bounds,
        move |_, bounds: Bounds<Pixels>, window, _| {
            state.bounds.set(bounds);
            let active = state.dragging.get() || state.hover.get().is_some();
            let thick = theme::scaled_px(if active { 5. } else { 3. });
            let mid = bounds.origin.y + bounds.size.height / 2.;
            let line = Bounds::new(
                point(bounds.origin.x, mid - thick / 2.),
                size(bounds.size.width, thick),
            );
            let edge = theme::scaled_px(1.);
            window.paint_quad(gpui::fill(line.dilate(edge), theme::video_tip())
                .corner_radii(thick / 2. + edge));
            window.paint_quad(gpui::fill(line, theme::video_track()).corner_radii(thick / 2.));
            let done = Bounds::new(line.origin, size(bounds.size.width * fraction, thick));
            window.paint_quad(gpui::fill(done, theme::video_ink()).corner_radii(thick / 2.));
            if active {
                let knob = theme::scaled_px(11.);
                let x = bounds.origin.x + bounds.size.width * fraction;
                let dot = Bounds::new(point(x - knob / 2., mid - knob / 2.), size(knob, knob));
                window.paint_quad(gpui::fill(dot, theme::video_ink()).corner_radii(knob / 2.));
            }
            let at = move |x: Pixels| {
                ((x - bounds.origin.x) / bounds.size.width.max(px(1.))).clamp(0., 1.)
            };
            // Hovering counts a little above and below the thin line.
            let reach = bounds.dilate(theme::scaled_px(4.));
            let (s, this_down) = (Rc::clone(&state), this.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble
                    || e.button != MouseButton::Left
                    || !reach.contains(&e.position)
                {
                    return;
                }
                cx.stop_propagation();
                s.dragging.set(true);
                let f = at(e.position.x);
                let _ = this_down.update(cx, |this, cx| {
                    this.update_seek_offer(&s, None, cx);
                    slide(this, f, cx);
                    this.video_activity(cx);
                });
            });
            let (s, this_move) = (Rc::clone(&state), this.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let hit = s.hit.get();
                if hit.size.width > px(0.)
                    && !s.dragging.get()
                    && e.position.y < bounds.center().y
                    && e.position.x >= hit.left()
                    && e.position.x <= hit.right()
                    && e.position.y >= hit.top()
                {
                    return;
                }
                let hover = reach.contains(&e.position).then(|| at(e.position.x));
                let dragging = s.dragging.get() && e.pressed_button == Some(MouseButton::Left);
                if s.dragging.get() && !dragging {
                    s.dragging.set(false);
                }
                let changed = s.hover.replace(hover) != hover || dragging;
                if dragging {
                    cx.stop_propagation();
                }
                if changed {
                    let _ = this_move.update(cx, |this, cx| {
                        this.update_seek_offer(&s, hover.filter(|_| !dragging), cx);
                        if dragging {
                            slide(this, at(e.position.x), cx);
                        }
                        cx.notify();
                    });
                }
            });
            let (s, this_up) = (Rc::clone(&state), this.clone());
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && s.dragging.replace(false) {
                    cx.stop_propagation();
                    let _ = this_up.update(cx, |_, cx| cx.notify());
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .cursor_pointer()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn frozen_frame_only_owns_the_displayed_slot() {
        static CLOSED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
        let (tx, rx) = flume::unbounded();
        let session = VideoSession::new(1, tx, flume::unbounded().1, |h| CLOSED.lock().unwrap().push(h));
        let live = ring(vec![41, 42, 43], 3840, 2160);
        session.keep_handles(&live.handles);
        live.current.store(1, Ordering::Release);
        let still = freeze_frame(&session, &live).unwrap();
        assert_ne!(still.texture.id, live.id);
        assert_eq!(still.texture.handles.as_ref(), &[42]);
        drop(session);
        assert!(matches!(rx.try_recv(), Ok(Command::Close)));
        assert_eq!(*CLOSED.lock().unwrap(), [41, 43]);
        drop(still);
        assert_eq!(*CLOSED.lock().unwrap(), [41, 43, 42]);
    }

    /// Times read like the details' lengths.
    #[test]
    fn clock_reads_like_lengths() {
        assert_eq!(clock(0.), arke_core::media_info::format_duration(0));
        assert_eq!(clock(65.4), arke_core::media_info::format_duration(65_400));
        assert_eq!(clock(-1.), arke_core::media_info::format_duration(0));
    }

    /// Each ring gets an id of its own, and starts on its first texture.
    #[test]
    fn rings_are_told_apart() {
        let a = ring(vec![1, 2, 3], 64, 36);
        let b = ring(vec![1, 2, 3], 64, 36);
        assert_ne!(a.id, b.id);
        assert_eq!(a.current_index(), 0);
        assert_ne!(a, b);
    }
}

fn wheel_level(volume: f64, muted: bool, up: bool) -> Option<f64> {
    if muted && !up {
        return None;
    }
    Some((volume + if up { 0.05 } else { -0.05 }).clamp(0., 1.))
}
#[test]
fn wheel_up_restores_sound_and_down_never_unmutes() {
    assert_eq!(wheel_level(0., true, true), Some(0.05));
    assert_eq!(wheel_level(1., true, false), None);
    assert_eq!(wheel_level(1., false, true), Some(1.));
    assert_eq!(wheel_level(0., false, false), Some(0.));
}
