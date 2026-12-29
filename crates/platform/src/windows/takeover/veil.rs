// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keep newly created Explorer frames transparent during shell lookup.
//! All state belongs to the watcher's message loop. Never modify an existing
//! layered window: its owner may use a colour key or per-pixel alpha.
use super::{
    HWND, Instant, RefCell, VIEW_TIMEOUT, above_us, class_name, is_explorer_process, open_kept,
    shift_down, window_pid, windows_directory,
};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongW,
    WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP,
};

struct Frame {
    id: isize,
    pid: u32,
    since: Instant,
}

thread_local! {
    static KNOWN: RefCell<super::HashSet<isize>> = RefCell::default();
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn active() -> bool {
    FRAMES.with(|v| v.try_borrow().is_ok_and(|v| !v.is_empty()))
}

pub(super) fn masked(id: isize) -> bool {
    FRAMES.with(|v| v.try_borrow().is_ok_and(|v| v.iter().any(|f| f.id == id)))
}

const LAYER: i32 = WS_EX_LAYERED.0.cast_signed();

impl Frame {
    fn alive(&self) -> bool {
        window_pid(HWND(self.id as *mut _)) == self.pid
    }

    fn restore(self) {
        if !self.alive() {
            return;
        }
        let hwnd = HWND(self.id as *mut _);
        // Only remove our bit, retaining style changes made during startup.
        let style = styles(hwnd);
        if style & LAYER != 0 {
            // SAFETY: the same Explorer frame owns the style, not a pointer.
            unsafe { SetWindowLongW(hwnd, GWL_EXSTYLE, style & !LAYER) };
            if styles(hwnd) & LAYER != 0 {
                let _ = opacity(hwnd, 255);
            }
        }
    }
}

fn styles(hwnd: HWND) -> i32 {
    // SAFETY: GWL_EXSTYLE reads an integer and tolerates a closed frame.
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) }
}

fn opacity(hwnd: HWND, alpha: u8) -> bool {
    // SAFETY: only a verified Explorer frame is passed, with scalar attributes.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) }.is_ok()
}

// A restored/minimized Explorer is not a fresh launch. Discard dead handles
// with the existing watcher scan, and never mask the same frame twice.
pub(super) fn remember(seen: &super::HashSet<isize>) {
    KNOWN.with(|known| {
        let mut known = known.borrow_mut();
        known.retain(|id| seen.contains(id) || window_pid(HWND(*id as *mut _)) != 0);
        known.extend(seen);
    });
}

pub(super) fn decided(id: isize) {
    KNOWN.with(|known| known.borrow_mut().insert(id));
}

pub(super) unsafe extern "system" fn on_show(
    _: super::HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if hwnd.0.is_null()
        || object != super::OBJID_WINDOW.0
        || child != 0
        || class_name(hwnd) != "CabinetWClass"
        || !KNOWN.with(|k| {
            k.try_borrow_mut()
                .is_ok_and(|mut v| v.insert(hwnd.0 as isize))
        })
        || shift_down()
        || super::is_pre_hidden(hwnd.0 as isize)
    {
        return;
    }
    let pid = window_pid(hwnd);
    if pid == 0 {
        return;
    }
    let Some(process) = open_kept(pid) else {
        return;
    };
    if !is_explorer_process(&process, &windows_directory())
        || above_us(hwnd)
        || window_pid(hwnd) != pid
    {
        return;
    }
    let frame = Frame {
        id: hwnd.0 as isize,
        pid,
        since: Instant::now(),
    };
    let style = styles(hwnd);
    if style & (LAYER | WS_EX_NOREDIRECTIONBITMAP.0.cast_signed()) != 0 {
        return;
    }
    // SAFETY: GWL_EXSTYLE takes an integer. Only opt in a verified new frame.
    unsafe { SetWindowLongW(hwnd, GWL_EXSTYLE, style | LAYER) };
    if !opacity(hwnd, 0) {
        frame.restore();
        return;
    }
    log::debug!("takeover: masked new Explorer frame {:x}", frame.id);
    FRAMES.with(|v| v.borrow_mut().push(frame));
    super::wake_loop();
}

// Release the borrow before changing styles: shell calls can pump messages.
pub(super) fn restore(id: isize) -> bool {
    let frame = FRAMES.with(|v| {
        let mut v = v.borrow_mut();
        let index = v.iter().position(|f| f.id == id)?;
        Some(v.swap_remove(index))
    });
    if let Some(frame) = frame {
        frame.restore();
        return true;
    }
    false
}

// Quit is asynchronous. A frame that survives it, or never registers with
// IShellWindows, must not be left invisible.
pub(super) fn reap(watched: impl Fn(isize) -> bool, stopping: bool) {
    let expired = FRAMES.with(|v| {
        let mut v = v.borrow_mut();
        v.retain(Frame::alive);
        v.iter()
            .filter(|f| stopping || (!watched(f.id) && f.since.elapsed() >= VIEW_TIMEOUT))
            .map(|f| f.id)
            .collect::<Vec<_>>()
    });
    for id in expired {
        restore(id);
    }
}
