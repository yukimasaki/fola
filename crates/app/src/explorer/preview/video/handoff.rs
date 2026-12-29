// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Position-aware controls are exclusive to hover playback with a known local handler.
use super::*;
use crate::explorer::preview::pane::PreviewEvent;

#[derive(Default)]
pub(super) struct Handoff {
    pub(super) supported: bool,
    pending: Option<gpui::Task<()>>,
    pub(super) offer: Option<f32>,
}

impl PreviewPane {
    pub(super) fn detect_player(&self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.can_launch_hover() {
            return;
        }
        let shell = Arc::clone(&self.services.shell);
        let (tx, rx) = flume::bounded(1);
        let check = path.clone();
        crate::platform::spawn_thread("hover-player", move || {
            let _ = tx.send(shell.timed_player(&check));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(true) = rx.recv_async().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(v) = this.previewer.video.as_mut().filter(|v| v.path == path) {
                        v.handoff.supported = true;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn launch_at(&mut self, seconds: f64, cx: &mut Context<Self>) {
        if !self.can_launch_hover() || !seconds.is_finite() {
            return;
        }
        let Some(v) = self.previewer.video.as_ref() else {
            return;
        };
        if !v.handoff.supported || !self.preview.as_ref().is_some_and(|p| p.path == v.path) {
            return;
        }
        let path = v.path.clone();
        self.previewer.video = None;
        cx.emit(PreviewEvent::PlayAt(
            path,
            (seconds.max(0.) * 1000.).round() as u64,
        ));
    }

    pub(super) fn update_seek_offer(
        &mut self,
        state: &Rc<Track>,
        at: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let Some(v) = self.previewer.video.as_mut() else {
            return;
        };
        if !v.handoff.supported || !Rc::ptr_eq(&v.seek, state) {
            return;
        }
        v.handoff.offer = None;
        v.handoff.pending = None;
        if let Some(at) = at {
            v.handoff.pending = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(280))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(v) = this.previewer.video.as_mut()
                        && v.seek.hover.get() == Some(at)
                        && !v.seek.dragging.get()
                    {
                        v.handoff.offer = Some(at);
                        cx.notify();
                    }
                });
            }));
        }
    }
}

pub(super) fn offer(
    at: f32,
    duration: f64,
    view: &VideoView,
    cx: &mut Context<PreviewPane>,
) -> AnyElement {
    let seek = Rc::clone(&view.seek);
    let width = seek.bounds.get().size.width;
    let w = theme::scaled_px(198.).min(width);
    let x = (width * at - w / 2.).clamp(px(0.), (width - w).max(px(0.)));
    let seconds = f64::from(at) * duration;
    let label = format!("{}  {}", clock(seconds), t!("hover.play_at"));
    div()
        .id("hover-seek-launch")
        .debug_selector(|| "hover-seek-launch".into())
        .a11y_button(label.clone())
        .absolute()
        .bottom(theme::scaled_px(21.))
        .left(x)
        .w(w)
        .occlude()
        .flex()
        .gap(theme::s_4())
        .h(theme::h_ctl())
        .rounded(theme::r_8())
        .bg(theme::video_tip())
        .text_color(theme::video_ink())
        .cursor_pointer()
        .items_center()
        .justify_center()
        .px(theme::s_4())
        .child(
            svg()
                .path(Icon::External.path())
                .size(theme::icon_sm())
                .flex_none()
                .text_color(theme::video_ink()),
        )
        .child(div().min_w_0().truncate().child(label))
        .child(
            canvas(
                |b, _, _| b,
                move |_, bounds: Bounds<Pixels>, _, _| seek.hit.set(bounds),
            )
            .absolute()
            .size_full()
            .top_0()
            .left_0(),
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            this.launch_at(seconds, cx);
        }))
        .into_any_element()
}
