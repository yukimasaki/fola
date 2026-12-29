// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Owned dialogs stay in the caller's monitor and minimize with the owner.
//! A native top-level owner (not a WS_CHILD) keeps the dialog independently draggable.
use gpui::{App, Bounds, DisplayId, Pixels, Size, Window, point, px, size};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Copy)]
pub(crate) struct Parent {
    pub hwnd: isize,
    pub pid: u32,
}

impl Parent {
    pub(crate) fn restore_focus_from(self, child: Self) {
        let (Some(parent), Some(window)) = (self.valid(), child.valid()) else {
            return;
        };
        // SAFETY: the foreground handle is borrowed and only used for comparison.
        if unsafe { GetForegroundWindow() } == window
            // SAFETY: parent was checked against its owning process.
            && unsafe { IsIconic(parent) } == 0
            // SAFETY: the same borrowed parent is queried for visibility.
            && unsafe { IsWindowVisible(parent) } != 0
        {
            // SAFETY: the active dialog belongs to this visible, restored owner.
            unsafe { SetForegroundWindow(parent) };
        }
    }
    pub(crate) fn here(window: &Window) -> Self {
        Self {
            hwnd: crate::shell::window_ref(window).map_or(0, |h| h.raw()),
            pid: std::process::id(),
        }
    }
    fn valid(self) -> Option<HWND> {
        let h = self.hwnd as HWND;
        if h.is_null() {
            return None;
        }
        let mut pid = 0;
        // SAFETY: USER32 validates the handle and writes one DWORD.
        unsafe {
            GetWindowThreadProcessId(h, &raw mut pid);
        }
        (pid != 0 && pid == self.pid).then_some(h)
    }
    pub(crate) fn attach(self, window: &Window, compact: bool) {
        let Some(h) = crate::shell::window_ref(window) else {
            return;
        };
        let hwnd = h.raw() as HWND;
        let owner = self.valid();
        if let Some(parent) = owner.filter(|p| *p != hwnd) {
            // SAFETY: hwnd is this top-level window. The owner was verified above.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, parent as isize) };
            // SAFETY: read a scalar style from the live dialog.
            let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
            let taskbar = WS_EX_APPWINDOW.cast_signed() as isize;
            // SAFETY: change only the taskbar bit on the same window.
            unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !taskbar) };
        }
        if compact {
            // SAFETY: read the current style of the GPUI dialog.
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
            let buttons = (WS_MINIMIZEBOX | WS_MAXIMIZEBOX).cast_signed() as isize;
            // SAFETY: remove the minimize and maximize bits on this dialog only.
            unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, style & !buttons) };
        }
        // SAFETY: apply frame changes without moving, resizing or changing the z-order.
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER,
            );
        }
    }
    pub(crate) fn place(self, want: Size<Pixels>, cx: &App) -> (Bounds<Pixels>, Option<DisplayId>) {
        let source = self
            .valid()
            .and_then(|h| {
                let mut rect = RECT::default();
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                // SAFETY: h was checked against the owner and the monitor is borrowed.
                let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
                // SAFETY: rect is a writable RECT.
                if unsafe { GetWindowRect(h, &raw mut rect) } == 0
                    // SAFETY: info includes the correct size and is writable.
                    || unsafe { GetMonitorInfoW(mon, &raw mut info) } == 0
                    // SAFETY: Win32 validates the window handle.
                    || unsafe { IsIconic(h) } != 0
                {
                    return None;
                }
                let d = cx.find_display(DisplayId::new(mon as u64))?;
                let screen = d.bounds();
                let m = info.rcMonitor;
                let scale = f32::from(screen.size.width) / (m.right - m.left).max(1) as f32;
                let mid = screen.origin
                    + point(
                        px((rect.left.midpoint(rect.right) - m.left) as f32 * scale),
                        px((rect.top.midpoint(rect.bottom) - m.top) as f32 * scale),
                    );
                Some((d, mid))
            })
            .or_else(|| {
                cx.primary_display().map(|d| {
                    let mid = d.visible_bounds().center();
                    (d, mid)
                })
            });
        match source {
            Some((d, mid)) => (fit(d.visible_bounds(), mid, want), Some(d.id())),
            None => (Bounds::centered(None, want, cx), None),
        }
    }
}

fn fit(area: Bounds<Pixels>, mid: gpui::Point<Pixels>, want: Size<Pixels>) -> Bounds<Pixels> {
    let axis = |origin: Pixels, span: Pixels, center: Pixels, dim: Pixels| {
        let pad = px(10.).min(span / 4.);
        let extent = dim.min(span - pad * 2.);
        (
            (center - extent / 2.)
                .max(origin + pad)
                .min(origin + span - pad - extent),
            extent,
        )
    };
    let (x, w) = axis(area.left(), area.size.width, mid.x, want.width);
    let (y, h) = axis(area.top(), area.size.height, mid.y, want.height);
    Bounds::new(point(x, y), size(w, h))
}

pub(crate) fn response_server_exe() -> Option<std::path::PathBuf> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, System::Pipes::GetNamedPipeServerProcessId};
    let mut pid = 0;
    // SAFETY: borrowed stdout remains live throughout the query. The helper
    // owns the read (server) end of the anonymous response pipe.
    if unsafe {
        GetNamedPipeServerProcessId(HANDLE(std::io::stdout().as_raw_handle()), &raw mut pid)
    }
    .is_err()
    {
        return None;
    }
    super::pipe::process_exe(pid)
}

#[test]
fn dialog_uses_owner_center_and_stays_inside_work_area() {
    let area = Bounds::new(point(px(-800.), px(-150.)), size(px(800.), px(540.)));
    let mid = point(px(-515.), px(115.));
    assert_eq!(fit(area, mid, size(px(380.), px(180.))).center(), mid);
    let b = fit(area, point(px(60.), px(-190.)), size(px(1200.), px(750.)));
    assert_eq!(b.origin, point(px(-790.), px(-140.)));
    assert_eq!(b.size, size(px(780.), px(520.)));
}
