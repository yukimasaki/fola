// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::{FolderSelection, PreviewBody, PreviewEvent, PreviewPane};
use crate::{
    a11y::A11yExt as _,
    explorer::checks::{Check, check_box},
    theme,
};
use gpui::{
    AnyElement, Context, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, canvas, div, point, prelude::*, px,
};
use rust_i18n::t;

pub(super) struct Sweep {
    start: Point<Pixels>,
    at: Point<Pixels>,
    pub(super) before: FolderSelection,
    add: bool,
    moved: bool,
    range: Option<(usize, usize, usize, usize)>,
}

fn strip() -> Pixels {
    theme::scaled_px(13.)
}

impl PreviewPane {
    pub(super) fn set_rows(&mut self, from: usize, end: usize, add: bool) {
        self.set_area(from, end, add, 1, 0, 0);
    }
    fn set_area(
        &mut self,
        from: usize,
        end: usize,
        add: bool,
        cols: usize,
        left: usize,
        right: usize,
    ) {
        let Some(p) = &self.preview else { return };
        let PreviewBody::Folder { entries, .. } = &p.body else {
            return;
        };
        let mut next = FolderSelection::default();
        if add && let Some(s) = &self.sweep {
            next.indices.clone_from(&s.before.indices);
        }
        self.key_row = None;
        next.indices.extend(
            (from..end.min(entries.len())).filter(|i| (left..=right).contains(&(i % cols))),
        );
        next.anchor = next.indices.first().copied();
        next.items = std::sync::Arc::new(
            next.indices
                .iter()
                .map(|&i| {
                    let item = &entries[i];
                    (p.path.join(&*item.name), item.is_dir_like())
                })
                .collect(),
        );
        self.folder_selection = next;
    }

    pub(super) fn folder_check(
        &self,
        len: usize,
        total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = self.folder_selection.indices.len();
        let state = if chosen == 0 {
            Check::Off
        } else if chosen == len {
            Check::On
        } else {
            Check::Some
        };
        let tip = if total > len {
            t!(
                "preview.select_loaded",
                count = arke_core::format::format_count(len)
            )
            .into_owned()
        } else {
            t!("checks.select_all").into_owned()
        };
        div()
            .id("pane-select-all")
            .debug_selector(|| "pane-select-all".to_string())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(theme::scaled_px(28.))
            .h(theme::s_24())
            .a11y(gpui::Role::CheckBox, tip.clone())
            .aria_toggled(match state {
                Check::Off => gpui::Toggled::False,
                Check::On => gpui::Toggled::True,
                Check::Some => gpui::Toggled::Mixed,
            })
            .cursor_pointer()
            .child(check_box(state, true))
            .tooltip(crate::workspace::tooltip(tip))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.sweep = None;
                if state == Check::On {
                    this.clear_folder_selection(cx);
                } else {
                    this.set_rows(0, len, false);
                }
                cx.emit(PreviewEvent::PaneSelection);
                cx.notify();
            }))
            .into_any_element()
    }

    fn sweep_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let scroll = &self.previewer.scroll;
        let (cols, pitch, _) = self.layout_spec();
        let Some(s) = self.sweep.as_mut() else { return };
        s.at = at;
        let delta = at - (s.start + scroll.offset());
        let threshold = cx.drag_threshold();
        if !s.moved && delta.x.abs() < threshold.width && delta.y.abs() < threshold.height {
            return;
        }
        s.moved = true;
        let view = scroll.bounds();
        let y0 = s.start.y - view.top();
        let y1 = at.y.clamp(view.top(), view.bottom()) - view.top() - scroll.offset().y;
        let from = (y0.min(y1) / pitch).floor() as usize * cols;
        let end = (y0.max(y1) / pitch).ceil() as usize * cols;
        let add = s.add;
        let col = |x: Pixels| {
            ((((x - view.left()) / view.size.width.max(px(1.))) * cols as f32).floor() as usize)
                .min(cols - 1)
        };
        let x = col(s.start.x);
        let y = col(at.x);
        let area = (from, end, x.min(y), x.max(y));
        if s.range.replace(area) != Some(area) {
            self.set_area(from, end, add, cols, area.2, area.3);
        }
        cx.notify();
    }

    fn end_sweep(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.sweep.take() {
            if !s.moved && !s.add {
                self.folder_selection = Default::default();
            }
            cx.notify();
        }
    }

    fn scroll_sweep(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.sweep.as_ref().filter(|s| s.moved) else {
            return;
        };
        let at = s.at;
        let scroll = &self.previewer.scroll;
        let view = scroll.bounds();
        let edge = theme::scaled_px(16.).min(view.size.height * 0.25);
        let distance = at.y - at.y.clamp(view.top() + edge, view.bottom() - edge);
        let old = scroll.offset();
        let step = (distance * 0.55).clamp(-theme::s_24(), theme::s_24());
        let y = (old.y - step).clamp(-scroll.max_offset().y, px(0.));
        if y != old.y {
            scroll.set_offset(point(old.x, y));
            self.sweep_move(at, cx);
        }
    }

    pub(super) fn sweep_list(
        &self,
        list: AnyElement,
        len: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity();
        let active = self.sweep.is_some();
        let overlay = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                // A short press may be released before the first repaint.
                let release = owner.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && e.button == MouseButton::Left
                        && release.read(cx).sweep.is_some()
                    {
                        release.update(cx, |p, cx| {
                            p.sweep_move(e.position, cx);
                            p.end_sweep(cx);
                        });
                    }
                });
                if !active {
                    return;
                }
                let target = owner.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        target.update(cx, |p, cx| {
                            if e.pressed_button == Some(MouseButton::Left) {
                                p.sweep_move(e.position, cx);
                            } else {
                                p.end_sweep(cx);
                            }
                        });
                    }
                });
                window.on_next_frame(move |_, cx| owner.update(cx, Self::scroll_sweep));
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let scroll = &self.previewer.scroll;
        let view = scroll.bounds();
        let origin = view.origin - point(strip(), px(0.));
        let selection = self.sweep.as_ref().filter(|s| s.moved).and_then(|s| {
            crate::explorer::marquee::marquee_box(
                s.start + scroll.offset() - origin,
                s.at - origin,
                gpui::size(view.size.width + strip(), view.size.height),
            )
        });
        div()
            .id("pane-range")
            .relative()
            .size_full()
            .pl(strip())
            .child(list)
            .child(overlay)
            .children(selection)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let scroll = &this.previewer.scroll;
                    let view = scroll.bounds();
                    let at = e.position;
                    // A press inside a real row belongs to its file drag.
                    let (cols, h, _) = this.layout_spec();
                    let n = ((at.y - view.top() - scroll.offset().y) / h).floor() as usize;
                    let col = (((at.x - view.left()) / view.size.width.max(px(1.))) * cols as f32)
                        .floor() as usize;
                    if at.x >= view.left() && n * cols + col < len {
                        return;
                    }
                    cx.stop_propagation();
                    this.sweep = Some(Sweep {
                        start: at - scroll.offset(),
                        at,
                        before: this.folder_selection.clone(),
                        add: e.modifiers.control,
                        moved: false,
                        range: None,
                    });
                    cx.emit(PreviewEvent::PaneSelection);
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}
