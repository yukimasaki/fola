// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Promote a hover to an owned, modeless window only on an explicit pin or drag.
//! Keep one PreviewPane, one decoder and the original Explorer event subscription.
use super::{Explorer, PreviewPane};
use rust_i18n::t;
use crate::theme;
use gpui::{
    AppContext, Bounds, Context, Render, WeakEntity, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::*,
};

/// GPUI zoom on Windows only maximizes. Restore asynchronously to avoid
/// re-entering the borrowed window from WM_SIZE.
pub(super) fn toggle_maximized(window:&Window){
    if window.is_maximized() && let Some(id)=crate::shell::window_ref(window){
        // SAFETY: this is our live floating window on its own UI thread.
        unsafe {ShowWindowAsync(id.raw() as HWND,SW_RESTORE);}
    }else{
        window.zoom_window();
    }
}

pub(in crate::explorer) struct Pin {
    pub(super) pane: gpui::Entity<PreviewPane>,
    pub(super) look: super::QuickLook,
    _subscription: gpui::Subscription,
}

// Share the budget across tabs and split views without retaining closed tabs.
struct Slot {
    parent: gpui::WindowId,
    pane: WeakEntity<PreviewPane>,
    life: WeakEntity<()>,
    window: gpui::WindowHandle<Floating>,
}

#[derive(Default)]
struct Slots(Vec<Slot>);
impl gpui::Global for Slots {}

pub(super) fn parent_of(pane: gpui::EntityId, cx: &gpui::App) -> Option<gpui::WindowId> {
    cx.try_global::<Slots>()?.0.iter().find(|s| s.pane.entity_id() == pane).map(|s| s.parent)
}

struct Floating {
    keys: gpui::FocusHandle,
    pane: WeakEntity<PreviewPane>,
    owner: WeakEntity<Explorer>,
    shell: std::sync::Arc<dyn crate::shell::Shell>,
    token: gpui::WeakEntity<()>,
}

impl Explorer {
    pub(super) fn can_pin(&mut self, window: &Window, path: &std::path::Path, cx: &mut Context<Self>) -> bool {
        let parent = window.window_handle().window_id();
        let limit = pin_limit(cx);
        cx.default_global::<Slots>().0.retain(|s| s.life.upgrade().is_some());
        let mut count = 0;
        for slot in &cx.global::<Slots>().0 {
            if slot.parent != parent { continue; }
            if let Some(pane) = slot.pane.upgrade()
                && pane.read(cx).preview.as_ref().is_some_and(|p| arke_core::path::same(&p.path, path))
            {
                let handle = slot.window;
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, w, _| w.activate_window());
                });
                return false;
            }
            count += 1;
        }
        if count >= limit {
            self.preview.update(cx, |pane, cx| {
                let timer = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                    let _ = this.update(cx, |pane, cx| {
                        pane.pin_notice = None;
                        cx.notify();
                    });
                });
                pane.pin_notice = Some((pane.previewer.generation, timer));
                cx.notify();
            });
            cx.notify();
            return false;
        }
        true
    }

    fn detach_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut look = std::mem::take(&mut self.quick_look);
        let (next, subscription) = look.side_folder.take().unwrap_or_else(|| {
            let next = cx.new(|cx| PreviewPane::new(self.services.clone(), self.events_tx.clone(), cx));
            let sub = cx.subscribe_in(&next, window, Self::on_preview_event);
            (next, std::mem::replace(&mut self.preview_subscription, sub))
        });
        let pane = std::mem::replace(&mut self.preview, next);
        if let Some((ix, _, at)) = &look.hover.visible {
            self.quick_look.hover.dismissed = Some((*ix, *at, cx.background_executor().now()
                + std::time::Duration::from_millis(150)));
        }
        self.pins.push(Pin { pane, look, _subscription: subscription });
        self.after_quick_look(cx);
        cx.notify();
    }

    pub(super) fn float_preview(
        &mut self,
        window: &mut Window,
        drag: Option<(u32, gpui::Point<gpui::Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = crate::shell::window_ref(window) else {
            return;
        };
        let Some(card) = self.preview.read(cx).card_bounds.get() else {
            return;
        };
        let min = size(px(240.), px(150.));
        let extent = size(
            card.size.width.max(min.width),
            card.size.height.max(min.height),
        );
        let token = cx.new(|_| ());
        self.quick_look.hover.floating = Some((token.clone(), extent));
        self.push_preview_props(cx);
        // open_window can render the first frame while Explorer is still
        // leased by the pin/resize event. Capture the service before opening.
        let shell = self.services.shell.clone();
        let owner = cx.weak_entity();
        let pane = self.preview.clone();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                window.bounds().origin + card.origin,
                extent,
            ))),
            titlebar: None,
            window_min_size: Some(min),
            is_resizable: true,
            is_minimizable: false,
            focus: false,
            ..Default::default()
        };
        let scale = window.scale_factor();
        let mut at = POINT {
            x: (f32::from(card.origin.x) * scale).round() as i32,
            y: (f32::from(card.origin.y) * scale).round() as i32,
        };
        // SAFETY: parent belongs to this live GPUI window, at is writable.
        let positioned = unsafe { ClientToScreen(parent.raw() as HWND, &mut at) != 0 };
        let id = pane.entity_id();
        let life = token.downgrade();
        let result = cx.open_window(options, move |w, cx| {
            if let Some(child) = crate::shell::window_ref(w) {
                let hwnd = child.raw() as HWND;
                // SAFETY: both HWNDs are live on this UI thread. Set the owner
                // (not WS_CHILD), so the preview can cross the client boundary.
                unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, parent.raw()) };
                // SAFETY: this reads the extended style of the same live preview.
                let flags = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
                // SAFETY: update only the taskbar flags of the preview.
                unsafe {
                    SetWindowLongPtrW(
                        hwnd,
                        GWL_EXSTYLE,
                        ((flags & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW) as isize,
                    );
                }
                // SAFETY: the placement uses screen coordinates and no borrowed buffers.
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        at.x,
                        at.y,
                        0,
                        0,
                        SWP_FRAMECHANGED
                            | SWP_NOACTIVATE
                            | SWP_NOSIZE
                            | if positioned { 0 } else { SWP_NOMOVE },
                    );
                }
            }
            w.set_window_title("Flutto");
            cx.new(|cx: &mut Context<Floating>| {
                cx.observe(&pane, |_, _, cx| cx.notify()).detach();
                cx.observe_release_in(&token, w, |_, _, w, _| w.remove_window())
                    .detach();
                cx.observe_window_bounds(w, |this, w, cx| this.resize(w, cx))
                    .detach();
                let weak = owner.clone();
                let life = token.downgrade();
                w.on_window_should_close(cx, move |_, cx| {
                    if life.upgrade().is_some() {
                        let _ = weak.update(cx, |e, cx| e.with_preview(id, cx, Explorer::close_quick_look));
                    }
                    true
                });
                let keys = cx.focus_handle();
                w.focus(&keys, cx);
                Floating {
                    keys,
                    pane: pane.downgrade(),
                    owner,
                    shell,
                    token: token.downgrade(),
                }
            })
        });
        match result {
            Ok(handle) => {
                cx.default_global::<Slots>().0.push(Slot {
                    parent: window.window_handle().window_id(), pane: self.preview.downgrade(), life, window: handle,
                });
                self.detach_preview(window, cx);
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |this, w, cx| {
                        if this.token.upgrade().is_none() {
                            return;
                        }
                        this.resize(w, cx);
                        if let Some((edge, start)) = drag {
                            start_drag(w, edge, start - card.origin, cx);
                        }
                    });
                });
            }
            Err(err) => {
                log::warn!("Floating preview: {err}");
                self.quick_look.hover.floating = None;
                self.quick_look.hover.pinned = None;
                self.push_preview_props(cx);
            }
        }
    }
}

// Use screen coordinates for the entire drag. The cursor may already be
// outside both windows by the time GPUI finishes creating the swap chain.
pub(super) fn start_drag(
    w: &Window,
    edge: u32,
    grab: gpui::Point<gpui::Pixels>,
    cx: &mut gpui::App,
) {
    let Some(child) = crate::shell::window_ref(w) else {
        return;
    };
    let scale = w.scale_factor();
    let mut start = POINT {
        x: (f32::from(grab.x) * scale).round() as i32,
        y: (f32::from(grab.y) * scale).round() as i32,
    };
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    // SAFETY: start is writable and belongs to this drag of a live window.
    if unsafe { ClientToScreen(child.raw() as HWND, &raw mut start) } == 0
        // SAFETY: rect is a writable output buffer for the same child.
        || unsafe { GetWindowRect(child.raw() as HWND, &raw mut rect) } == 0
    {
        return;
    }
    let handle = w.window_handle();
    let min_w = (240. * scale).ceil() as i32;
    let min_h = (150. * scale).ceil() as i32;
    cx.spawn(async move |cx| {
        let mut last = (0, 0);
        loop {
            let mut cursor = POINT::default();
            // SAFETY: check only the active drag, never outside its lifetime.
            let held = unsafe {
                if GetCursorPos(&mut cursor) == 0 {
                    break;
                }
                crate::platform::left_button_held()
            };
            let (dx, dy) = (cursor.x - start.x, cursor.y - start.y);
            if last != (dx, dy) {
                let (mut x, mut y, mut r, mut b) = (rect.left, rect.top, rect.right, rect.bottom);
                if edge == 0 {
                    x += dx;
                    r += dx;
                    y += dy;
                    b += dy;
                } else {
                    if matches!(edge, 1 | 4 | 7) {
                        x = (x + dx).min(r - min_w);
                    }
                    if matches!(edge, 2 | 5 | 8) {
                        r = (r + dx).max(x + min_w);
                    }
                    if matches!(edge, 3..=5) {
                        y = (y + dy).min(b - min_h);
                    }
                    if edge >= 6 {
                        b = (b + dy).max(y + min_h);
                    }
                }
                // SetWindowPos dispatches WM_SIZE synchronously. Release the
                // window borrow first so GPUI can update its viewport even
                // when the first mouse sample is also the last one.
                if handle
                    .update(cx, |_, w, _| crate::shell::window_ref(w))
                    .ok()
                    .flatten()
                    != Some(child)
                {
                    break;
                }
                // SAFETY: verified the live HWND on this UI thread without
                // yielding. Neither focus nor z-order changes during the drag.
                if unsafe {
                    SetWindowPos(
                        child.raw() as HWND,
                        std::ptr::null_mut(),
                        x,
                        y,
                        r - x,
                        b - y,
                        SWP_NOZORDER | SWP_NOACTIVATE | if edge==0 {SWP_NOSIZE} else {0},
                    )
                } == 0
                {
                    break;
                }
                let _ = handle.update(cx, |_, w, _| w.refresh());
                last = (dx, dy);
            }
            if !held {
                break;
            }
            cx.background_executor()
                .timer(std::time::Duration::from_millis(12))
                .await;
        }
    })
    .detach();
}

impl Floating {
    fn resize(&self, w: &Window, cx: &mut Context<Self>) {
        let size = w.viewport_size();
        if size.width < px(1.) || size.height < px(1.) || self.token.upgrade().is_none() {
            return;
        }
        let _ = self.owner.update(cx, |e, cx| e.with_preview(self.pane.entity_id(), cx, |e, cx| {
            if let Some((_, current)) = &mut e.quick_look.hover.floating
                && *current != size
            {
                *current = size;
                e.push_preview_props(cx);
            }
        }));
    }
}

impl Render for Floating {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .pane
            .upgrade()
            .filter(|_| self.token.upgrade().is_some())
            .and_then(|pane| {
                pane.update(cx, |p, cx| {
                    p.sync_video(w, cx);
                    p.render_card(w, cx)
                })
            });
        let watcher = crate::workspace::Workspace::file_drag_watch(&self.shell, cx);
        div()
            .children(watcher)
            .children(crate::workspace::Workspace::render_drag_end_watch(cx))
            .track_focus(&self.keys)
            .size_full()
            .bg(crate::theme::overlay())
            .children(content)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && cx.has_active_drag() {
                    crate::explorer::stop_drag(window, cx);
                    window.refresh();
                    cx.stop_propagation();
                    return;
                }
                if this.token.upgrade().is_none() {
                    return;
                }
                if crate::explorer::Explorer::is_close_preview_key(&e.keystroke) {
                    cx.stop_propagation();
                    let _ = this.owner.update(cx, |owner, cx| owner.with_preview(this.pane.entity_id(), cx, Explorer::close_quick_look));
                    return;
                }
                if e.keystroke.modifiers != gpui::Modifiers::none() {
                    return;
                }
                if e.keystroke.key == "f11" {
                    toggle_maximized(window);
                    return;
                }
                let _ = this
                    .owner
                    .update(cx, |owner, cx| owner.with_preview(this.pane.entity_id(), cx, |owner, cx| match e.keystroke.key.as_str() {
                        "delete" if !e.is_held => {
                            let path = owner.preview.read(cx).shown().map(|p|p.path.clone());
                            if let Some(path) = path { owner.preview.update(cx, |_,cx| cx.emit(super::PreviewEvent::RecycleShown(path))); }
                        }
                        "escape" => owner.close_quick_look(cx),
                        "left" | "right" => {
                            let next=e.keystroke.key=="right";
                            if !owner.turn_hover_image(next,cx) && !owner.video_seek_by(if next {super::SEEK_STEP}else{-super::SEEK_STEP},cx){
                                owner.turn_pdf_page(if next{super::PageTurn::Next}else{super::PageTurn::Prev},cx);
                            }
                        }
                        "k"=>{
                            if !owner.preview.update(cx,|p,cx|p.toggle_animation(cx)){owner.video_toggle_play(cx);}
                        }
                        _ => {}
                    }));
            }))
    }
}

fn pin_limit(_cx:&gpui::App)->usize{
    #[cfg(feature="labs")]
    { usize::from(crate::labs::tabs::pin_limit(_cx)) }
    #[cfg(not(feature="labs"))]
    { 4 }
}
impl Explorer {
    pub(in crate::explorer) fn pin_status(&mut self,w:&Window,cx:&mut Context<Self>)->Option<gpui::AnyElement>{
        let parent=w.window_handle().window_id();
        let pins:Vec<_>=cx.try_global::<Slots>()?.0.iter()
            .filter(|s|s.parent==parent && s.life.upgrade().is_some())
            .filter_map(|s|{
                let pane=s.pane.upgrade()?;
                let path=&pane.read(cx).preview.as_ref()?.path;
                Some((s.window,s.pane.clone(),path.clone()))
            }).collect();
        if pins.is_empty(){self.pins_open=false;return None;}
        let count=format!("{} / {}",pins.len(),pin_limit(cx));
        let popup=self.pins_open.then(||{
            let mut panel=div().id("pin-popup").occlude().flex().flex_col().p(theme::s_4())
                .w(theme::scaled_px(272.)).rounded(theme::r_8()).shadow(theme::elev_menu())
                .bg(gpui::Rgba{a:1.,..theme::overlay()}).text_color(theme::text()).text_size(theme::fs_14())
                .on_mouse_down_out(cx.listener(|this,_,_,cx|{this.pins_open=false;cx.notify();}));
            for (i,(handle,_,path)) in pins.iter().enumerate(){
                let handle=*handle;
                let title=path.display().to_string();
                panel=panel.child(div().id(("pin-select",i)).p(theme::s_6()).truncate().cursor_pointer()
                    .hover(|d|d.bg(theme::wash_strong())).tooltip(crate::workspace::tooltip(title))
                    .child(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
                    .on_click(cx.listener(move |this,_,_,cx|{
                        this.pins_open=false;
                        cx.defer(move |cx|{let _=handle.update(cx,|_,w,_|w.activate_window());});
                        cx.notify();
                    })));
            }
            for close in [false,true] {
                let pins=pins.clone();
                panel=panel.child(div().id(if close {"close-pins"}else{"pause-pins"}).p(theme::s_6())
                    .cursor_pointer().hover(|d|d.bg(theme::wash_strong()))
                    .child(if close {t!("preview.close_pins")}else{t!("preview.pause_pins")}.into_owned())
                    .on_click(cx.listener(move |this,_,_,cx|{
                        this.pins_open=false;
                        let pins=pins.clone();
                        cx.defer(move |cx|{
                            for (handle,pane,_) in pins {
                                if close {
                                    let _=handle.update(cx,|f,_,cx|{
                                        let _=f.owner.update(cx,|owner,cx|owner.with_preview(pane.entity_id(),cx,Explorer::close_quick_look));
                                    });
                                }else{
                                    let _=pane.update(cx,|v,cx|v.pause_from_list(cx));
                                }
                            }
                            cx.refresh_windows();
                        });
                        cx.notify();
                    })));
            }
            div().absolute().bottom(theme::s_24()).right_0().child(gpui::deferred(
                gpui::anchored().anchor(gpui::Anchor::BottomRight).snap_to_window_with_margin(theme::s_8()).child(panel)
            ).with_priority(3))
        });
        Some(div().relative().flex_none().children(popup)
            .child(div().id("pin-count").flex().gap(theme::s_4()).items_center().cursor_pointer()
                .tooltip(crate::workspace::tooltip(t!("preview.pins")))
                .child(gpui::svg().path(crate::assets::Icon::Pin.path()).size(theme::s_16()).text_color(theme::signal()))
                .child(count).on_click(cx.listener(|this,_,_,cx|{this.pins_open=!this.pins_open;cx.notify();})))
            .into_any_element())
    }
}
