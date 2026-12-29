// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Live explorer HWNDs and one-use Labs update placement.
pub(crate) use super::pipe::{forward_to_profile, process_exe};
use crate::shell::WindowRef;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::{
        EnumWindows, GetPropW, GetWindowThreadProcessId, IsWindowVisible, SetPropW,
    },
};

const ACTIVE: *const u16 = windows_sys::w!("Flutto.Explorer.LastActivation.1");
pub(crate) fn mark(window: &gpui::Window, active: bool) {
    if let Some(w) = crate::shell::window_ref(window) {
        if !active && stamp(w) != 0 {
            return;
        }
        let now = if !active {
            1
        } else {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as usize
        };
        // SAFETY: the property value is a stamp, not a dereferenced pointer.
        unsafe {
            SetPropW(w.raw() as HWND, ACTIVE, now as *mut _);
        }
    }
}
pub(crate) fn stamp(w: WindowRef) -> usize {
    // SAFETY: GetPropW returns null for stale windows. Never dereference the result.
    unsafe { GetPropW(w.raw() as HWND, ACTIVE) as usize }
}
#[derive(Clone, Copy)]
pub(crate) struct Candidate {
    pub(crate) window: WindowRef,
    pub(crate) pid: u32,
    pub(crate) at: usize,
}
unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
    let window = WindowRef::from_raw(hwnd as isize);
    let at = stamp(window);
    // SAFETY: EnumWindows supplies hwnd to this synchronous callback.
    if at != 0 && unsafe { IsWindowVisible(hwnd) } != 0 {
        let mut pid = 0;
        // SAFETY: pid is a writable DWORD.
        unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
        // SAFETY: candidates keeps the vector exclusively borrowed until enumeration ends.
        unsafe { &mut *(data as *mut Vec<Candidate>) }.push(Candidate { window, pid, at });
    }
    1
}

pub(crate) fn candidates() -> Vec<Candidate> {
    let mut candidates: Vec<Candidate> = Vec::new();
    // SAFETY: the vector outlives the synchronous enumeration.
    unsafe {
        EnumWindows(Some(collect), (&raw mut candidates) as LPARAM);
    }
    candidates
}
/// Only the local Labs updater provides this one-use handoff. Do not store
/// desktop IDs in user settings or reapply them on subsequent launches.
#[cfg(feature = "labs")]
pub(crate) fn restore_after_update(root: &std::path::Path, cx: &mut gpui::App) {
    let Ok(token) = std::env::var("FLUTTO_LABS_RESTORE") else {
        return;
    };
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    let file = root.join(format!(
        "restart-{token}-{}.json",
        crate::platform::paths::profile_id()
    ));
    let Ok(data) = std::fs::read(&file) else {
        return;
    };
    let _ = std::fs::remove_file(file);
    #[derive(serde::Deserialize)]
    struct Placement {
        title: String,
        desktop: String,
    }
    let Ok(mut places) = serde_json::from_slice::<Vec<Placement>>(&data) else {
        return;
    };
    // The initial session snapshot precedes placement. Re-read the actual
    // desktop after Windows accepts a move, even for an inactive window.
    let (tx, rx) = flume::unbounded::<WindowRef>();
    cx.spawn(async move |cx| {
        while let Ok(moved) = rx.recv_async().await {
            cx.update(|cx| {
                for handle in cx.windows() {
                    if let Some(handle) = handle.downcast::<crate::workspace::Workspace>() {
                        let _ = handle.update(cx, |_, window, cx| {
                            if crate::shell::window_ref(window)
                                .is_some_and(|w| w.raw() == moved.raw())
                            {
                                crate::session::note_desktop(window, cx);
                            }
                        });
                    }
                }
            });
        }
    })
    .detach();
    let _ = std::thread::Builder::new()
        .name("labs-restore".into())
        .spawn(move || {
            use windows::Win32::{
                System::Com::{
                    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                    CoUninitialize,
                },
                UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager},
            };
            use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
            // SAFETY: this worker initializes its own COM apartment.
            if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
                return;
            }
            // SAFETY: create the manager in this apartment and drop it before uninitializing.
            let manager: windows::core::Result<IVirtualDesktopManager> =
                unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) };
                if let Ok(manager) = manager {
                    let mut used = Vec::new();
                    for _ in 0..16 {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        for w in candidates() {
                            if w.pid != std::process::id() || used.contains(&w.window.raw()) {
                                continue;
                            }
                            let mut buf = [0u16; 512];
                            // SAFETY: this is our own window and buf is writable at this capacity.
                            let n = unsafe { GetWindowTextW(
                                w.window.raw() as HWND,
                                buf.as_mut_ptr(),
                                buf.len() as i32,
                            ) };
                            let title = String::from_utf16_lossy(&buf[..n as usize]);
                            let Some(i) = places.iter().position(|p| p.title == title) else {
                                continue;
                            };
                            let Ok(id) = u128::from_str_radix(&places[i].desktop, 16) else {
                                continue;
                            };
                            let desk = windows::core::GUID::from_u128(id);
                            let h = windows::Win32::Foundation::HWND(w.window.raw() as _);
                            // SAFETY: the COM manager validates this process's candidate HWND.
                            if unsafe { manager.GetWindowDesktopId(h) }.ok() == Some(desk)
                                // SAFETY: the manager and destination GUID are live for the call.
                                || unsafe { manager.MoveWindowToDesktop(h, &raw const desk) }.is_ok()
                            {
                                used.push(w.window.raw());
                                let _ = tx.send(w.window);
                                places.remove(i);
                            }
                        }
                        if places.is_empty() {
                            break;
                        }
                    }
                }
            // SAFETY: balances initialization above after the manager has dropped.
            unsafe { CoUninitialize() };
        });
}
