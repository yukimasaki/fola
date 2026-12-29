// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Isolated WinEvent listener. Only hides a positively identified common file
//! dialog. EOF (including an unexpected GUI exit) restores the native window.
use super::{Command, Dialog};
use std::{
    cell::RefCell,
    io::{self, BufRead, Write},
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::Threading::*,
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

thread_local! {static STATE:RefCell<Option<Host>>=const{RefCell::new(None)};}
struct Host {
    parent: u32,
    exclusions: String,
    current: Option<Active>,
    seq: u64,
}
struct Active {
    id: u64,
    w: HWND,
    suppressed: bool,
    pid: u32,
    style: i32,
    policy: i32,
    edit: HWND,
    combo: HWND,
    folders: bool,
    ok: HWND,
    since: Instant,
    announced: bool,
    ready: bool,
    closing: bool,
}
fn visible(w: HWND) -> bool {
    // SAFETY: Win32 validates this opaque handle, including stale windows.
    unsafe { IsWindowVisible(w) != 0 }
}
fn owner(w: HWND) -> HWND {
    // SAFETY: GW_OWNER queries a borrowed handle which may be null.
    unsafe { GetWindow(w, GW_OWNER) }
}
fn style(w: HWND) -> i32 {
    // SAFETY: GWL_STYLE reads a scalar value without touching client memory.
    unsafe { GetWindowLongW(w, GWL_STYLE) }
}
fn control(w: HWND, id: i32) -> HWND {
    // SAFETY: the dialog manager validates the window and returns a borrowed child.
    unsafe { GetDlgItem(w, id) }
}
fn pid(w: HWND) -> u32 {
    let mut p = 0;
    // SAFETY: p is a writable DWORD. Invalid window handles simply fail.
    unsafe { GetWindowThreadProcessId(w, &raw mut p) };
    p
}
fn class(w: HWND) -> String {
    let mut b = [0; 80];
    // SAFETY: b is writable for all 80 UTF-16 units.
    let n = unsafe { GetClassNameW(w, b.as_mut_ptr(), 80) };
    String::from_utf16_lossy(&b[..n as usize])
}
fn app(p: u32) -> Option<String> {
    // SAFETY: Query-only access with a process id. The returned handle is checked below.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, p) };
    if h.is_null() {
        return None;
    }
    let mut b = [0u16; 4096];
    let mut n = b.len() as u32;
    // SAFETY: n starts at the capacity of the writable UTF-16 buffer.
    let ok = unsafe { QueryFullProcessImageNameW(h, 0, b.as_mut_ptr(), &raw mut n) };
    // SAFETY: OpenProcess returned this owned non-null handle and there are no further users.
    unsafe { CloseHandle(h) };
    if ok == 0 {
        return None;
    }
    Some(
        String::from_utf16_lossy(&b[..n as usize])
            .rsplit('\\')
            .next()?
            .to_lowercase(),
    )
}
/// Take a snapshot only when the profile editor asks. Use the same executable
/// name as dialog matching, without reading window titles or document names.
pub(crate) fn running_apps() -> Vec<String> {
    use std::collections::HashSet;
    unsafe extern "system" fn collect(w: HWND, data: LPARAM) -> i32 {
        if visible(w)
            && owner(w).is_null()
            // SAFETY: GWL_EXSTYLE requests an integer value from the enumerated window.
            && unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW == 0
            && !matches!(
                class(w).as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        {
            // SAFETY: the set lives through EnumWindows and is only used by this callback.
            unsafe { &mut *(data as *mut HashSet<u32>) }.insert(pid(w));
        }
        1
    }
    let mut processes = HashSet::<u32>::new();
    // SAFETY: the callback never retains the pointer or calls into the UI.
    unsafe { EnumWindows(Some(collect), (&raw mut processes) as LPARAM) };
    let mut names: Vec<_> = processes
        .into_iter()
        .filter_map(app)
        .filter(|s| {
            s.ends_with(".exe")
                && !s.starts_with("fola.profiles-")
                && !s.starts_with("flutto.profiles-")
                && !s.contains([';', ',', '、'])
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

const MESSAGE_TIMEOUT: Duration = Duration::from_millis(150);
fn send(w: HWND, msg: u32, a: usize, b: isize) -> Option<usize> {
    let mut result = 0;
    // SAFETY: Only system messages are used. The callers keep their text buffers live for this synchronous call and result is writable.
    (unsafe {
        SendMessageTimeoutW(
            w,
            msg,
            a,
            b,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            MESSAGE_TIMEOUT.as_millis() as u32,
            &raw mut result,
        )
    } != 0)
        .then_some(result)
}
fn label(w: HWND) -> String {
    let mut b = vec![0u16; 32768];
    let n = send(w, WM_GETTEXT, b.len(), b.as_mut_ptr() as isize)
        .unwrap_or(0)
        .min(b.len());
    String::from_utf16_lossy(&b[..n])
}
fn emit(id: u64, dialog: Option<Dialog>) -> bool {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &(id, dialog)).is_ok()
        && out.write_all(b"\n").is_ok()
        && out.flush().is_ok()
}
#[derive(Default)]
struct Controls {
    folder_edit: HWND,
    edit: HWND,
    combo: HWND,
    address: HWND,
    shell: bool,
}
unsafe extern "system" fn scan(w: HWND, data: LPARAM) -> i32 {
    // SAFETY: controls passes this unique pointer to synchronous EnumChildWindows.
    let c = unsafe { &mut *(data as *mut Controls) };
    // SAFETY: w is the borrowed child passed to this callback.
    let id = unsafe { GetDlgCtrlID(w) };
    match (class(w).as_str(), id) {
        ("Edit", 1152) => c.folder_edit = w,
        ("Edit", 1148) => c.edit = w,
        // SAFETY: GetParent only borrows the child HWND. class handles a missing parent.
        ("Edit", 1001) if c.edit.is_null() && class(unsafe { GetParent(w) }) == "ComboBox" => {
            c.edit = w
        }
        ("ComboBox", 0) if c.combo.is_null() && style(w) & 3 == 3 => c.combo = w,
        ("ComboBox", 1136) => c.combo = w,
        ("ToolbarWindow32", 1001) => c.address = w,
        ("SHELLDLL_DefView", _) | ("DirectUIHWND", _) => c.shell = true,
        _ => (),
    };
    1
}
fn controls(w: HWND) -> Controls {
    let mut c = Controls::default();
    // SAFETY: c stays exclusively borrowed for the synchronous enumeration.
    unsafe { EnumChildWindows(w, Some(scan), (&raw mut c) as isize) };
    c
}
fn identify(w: HWND, parent: u32, exclusions: &str) -> Option<(String, Controls)> {
    let p = pid(w);
    let owner = owner(w);
    if owner.is_null() || p == parent || pid(owner) == parent || class(w) != "#32770" {
        return None;
    }
    let ok = control(w, 1);
    if ok.is_null() || class(ok) != "Button" || control(w, 2).is_null() {
        return None;
    }
    let mut c = controls(w);
    // FOS_PICKFOLDERS uses edt1 (1152) instead of the file-name combo.
    // A missing type list on its own is not sufficient to identify this dialog.
    if !c.folder_edit.is_null()
        && c.combo.is_null()
        && c.edit.is_null()
        && control(w, 1152) == c.folder_edit
        && !control(w, 1090).is_null()
    {
        c.edit = c.folder_edit;
    } else if c.combo.is_null() || c.edit.is_null() {
        return None;
    }
    if !c.shell || c.address.is_null() {
        return None;
    }
    let caller = app(pid(owner))?;
    if super::excluded(&caller, exclusions) || super::excluded(&app(p)?, exclusions) {
        return None;
    }
    Some((caller, c))
}
impl Active {
    fn valid(&self) -> bool {
        !self.w.is_null()
            && pid(self.w) == self.pid
            // SAFETY: The HWND is only queried, never dereferenced.
            && unsafe { IsWindow(self.w) } != 0
            // SAFETY: IsChild validates both handles with the window manager.
            && unsafe { IsChild(self.w, self.edit) } != 0
    }
    fn restore(&self) {
        if !self.suppressed || !self.valid() {
            return;
        }
        // SAFETY: restore the scalar style saved from this dialog.
        unsafe { SetWindowLongW(self.w, GWL_STYLE, self.style | WS_VISIBLE.cast_signed()) };
        self.set_policy(self.policy);
        // SAFETY: a null region removes the empty region installed by suppress.
        unsafe { SetWindowRgn(self.w, std::ptr::null_mut(), 1) };
        self.refresh_frame();
        // SAFETY: null region and rectangle ask for a full client and frame redraw.
        unsafe {
            RedrawWindow(
                self.w,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
        // SAFETY: Win32 validates the dialog and handles any focus restrictions.
        unsafe { SetForegroundWindow(self.w) };
    }

    fn set_policy(&self, value: i32) -> bool {
        // SAFETY: the policy is one live 32-bit value for this synchronous call.
        unsafe {
            DwmSetWindowAttribute(
                self.w,
                DWMWA_NCRENDERING_POLICY as u32,
                (&raw const value).cast(),
                4,
            ) >= 0
        }
    }

    fn refresh_frame(&self) -> bool {
        // SAFETY: no z-order change, position, size or new owner is requested.
        unsafe {
            SetWindowPos(
                self.w,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) != 0
        }
    }

    fn suppress(&mut self) -> bool {
        // SAFETY: allocate an empty region. Null means allocation failed.
        let r = unsafe { CreateRectRgn(0, 0, 0, 0) };
        if r.is_null() {
            return false;
        }
        // SAFETY: we still own the non-null output region.
        let custom = unsafe { GetWindowRgn(self.w, r) } != 0;
        // SAFETY: ownership passes to the window manager only on success.
        if custom || unsafe { SetWindowRgn(self.w, r, 1) } == 0 {
            // SAFETY: SetWindowRgn was skipped or failed. We still own r.
            unsafe { DeleteObject(r) };
            return false;
        }
        // From here on Drop must restore the dialog even when setup fails.
        self.suppressed = true;
        if !self.set_policy(1) {
            return false;
        }
        // SAFETY: only remove caption and resize flags from the saved window style.
        unsafe {
            SetWindowLongW(
                self.w,
                GWL_STYLE,
                self.style & !(WS_CAPTION | WS_THICKFRAME).cast_signed(),
            );
        }
        self.refresh_frame()
    }
    fn read(&self, caller: String) -> Option<Dialog> {
        // A folder picker can be visible before its UI thread answers WM_GETTEXT.
        // Retry only this read; do not delay ordinary file dialogs or other messages.
        let deadline = Instant::now() + Duration::from_millis(1500);
        let button = loop {
            let button = label(self.ok)
                .replace("&", "")
                .split('(')
                .next()?
                .trim()
                .to_owned();
            if !self.folders {
                break button;
            }
            if !self.valid() || control(self.w, 1) != self.ok {
                return None;
            }
            if !button.is_empty() {
                break button;
            }
            // Leave room for one more bounded send after the retry interval.
            let pause = Duration::from_millis(25);
            if deadline.saturating_duration_since(Instant::now()) < pause + MESSAGE_TIMEOUT {
                return None;
            }
            std::thread::sleep(pause);
            if !self.valid() || Instant::now() + MESSAGE_TIMEOUT > deadline {
                return None;
            }
        };
        if self.folders {
            return Some(Dialog {
                caller,
                save: false,
                folders: true,
                button,
                types: Vec::new(),
                index: 0,
                folder: self.address(),
                name: String::new(),
            });
        }
        // Recognize the calling program's Windows captions, independently of
        // Flutto's display language. Leave unknown dialogs to the caller.
        let caption = button.to_lowercase();
        let save = include_str!("windows-buttons.tsv")
            .lines()
            .find_map(|line| {
                let mut fields = line.split('\t');
                fields.next()?;
                if fields.next()? == caption {
                    Some(false)
                } else if fields.any(|verb| verb == caption) {
                    Some(true)
                } else {
                    None
                }
            })?;
        let count = send(self.combo, CB_GETCOUNT, 0, 0)?;
        let index = send(self.combo, CB_GETCURSEL, 0, 0)?;
        if count > 1024 || index >= count {
            return None;
        }
        let mut types = Vec::new();
        let mut buf = vec![0u16; 65536];
        let mut total = 0usize;
        for i in 0..count {
            if self.since.elapsed() > Duration::from_secs(2) {
                return None;
            }
            let len = send(self.combo, CB_GETLBTEXTLEN, i, 0)?;
            if len > 4096 {
                return None;
            }
            let n = send(self.combo, CB_GETLBTEXT, i, buf.as_mut_ptr() as isize)?;
            total = total.saturating_add(n);
            if n > 4096 || total > 256 * 1024 {
                return None;
            }
            types.push(String::from_utf16_lossy(&buf[..n]));
        }
        let folder = self.address();
        Some(Dialog {
            caller,
            folders: false,
            save,
            button,
            types,
            index,
            folder,
            name: label(self.edit),
        })
    }
    fn address(&self) -> PathBuf {
        let text = label(controls(self.w).address);
        PathBuf::from(text.split_once(": ").map_or(text.as_str(), |(_, p)| p))
    }

    fn choose_type(&self, index: usize) -> bool {
        if index >= send(self.combo, CB_GETCOUNT, 0, 0).unwrap_or(0) || index >= 1024 {
            return false;
        }
        if send(self.combo, CB_GETCURSEL, 0, 0) == Some(index) {
            return true;
        }
        if send(self.combo, CB_SETCURSEL, index, 0) != Some(index) {
            return false;
        }
        // DirectUI's FloatNotifySink needs the commit and close notifications.
        // SELCHANGE alone can leave the caller using the previous file format.
        // SAFETY: The parent handle is borrowed from the current combo box.
        let parent = unsafe { GetParent(self.combo) };
        // SAFETY: GetDlgCtrlID accepts the borrowed combo box handle.
        let id = unsafe { GetDlgCtrlID(self.combo) } as usize;
        for notification in [CBN_SELENDOK, CBN_SELCHANGE, CBN_CLOSEUP] {
            if send(
                parent,
                WM_COMMAND,
                id | ((notification as usize) << 16),
                self.combo as isize,
            )
            .is_none()
            {
                return false;
            }
        }
        send(self.combo, CB_GETCURSEL, 0, 0) == Some(index)
    }
    fn submit(&self, path: String, index: usize) -> bool {
        if !self.valid() || path.contains('\0') || (!self.folders && !self.choose_type(index)) {
            return false;
        }
        if self.folders {
            let target = PathBuf::from(&path);
            if !target.is_absolute() {
                return false;
            }
            if self.address() == target && label(self.edit).is_empty() {
                return self.accept();
            }
            if !self.write_path(&path) || !self.accept() {
                return false;
            }
            // Entering an absolute path may navigate instead of completing.
            // Never press OK again on an unverified location or a child prompt.
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(1800) {
                std::thread::sleep(Duration::from_millis(60));
                if !self.valid() || !visible(self.w) {
                    return true;
                }
                // SAFETY: Read the modal popup from the validated dialog handle.
                if unsafe { GetLastActivePopup(self.w) } != self.w
                    || style(self.w) & WS_DISABLED.cast_signed() != 0
                {
                    return false;
                }
                if self.address() == target {
                    let name = label(self.edit);
                    if name.is_empty()
                        || target
                            .file_name()
                            .is_some_and(|leaf| leaf == std::ffi::OsStr::new(&name))
                    {
                        return self.accept();
                    }
                }
            }
            return false;
        }
        self.write_path(&path) && self.accept()
    }

    fn write_path(&self, path: &str) -> bool {
        let text = arke_core::wide(path);
        if text.len() > 32767 || send(self.edit, WM_SETTEXT, 0, text.as_ptr() as isize) != Some(1) {
            return false;
        }
        label(self.edit).eq_ignore_ascii_case(path)
    }
    fn accept(&self) -> bool {
        if !self.valid() || control(self.w, 1) != self.ok {
            return false;
        }
        // SAFETY: The OK handle is still a child. WM_COMMAND contains no pointer to local data.
        unsafe { PostMessageW(self.w, WM_COMMAND, 1, self.ok as isize) != 0 }
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        self.restore();
        if self.announced {
            emit(self.id, None);
        }
    }
}
unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    ev: u32,
    w: HWND,
    obj: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if w.is_null() || obj != 0 || child != 0 || ev != EVENT_OBJECT_SHOW || class(w) != "#32770" {
        return;
    }
    STATE.with(|s| {
        let Ok(mut state) = s.try_borrow_mut() else {
            return;
        };
        let Some(host) = state.as_mut() else { return };
        if host.current.as_ref().is_some_and(|a| a.valid()) {
            return;
        }
        host.current = None;
        let mut candidate = identify(w, host.parent, &host.exclusions);
        let source = pid(w);
        let office = candidate.is_none() && app(source).as_deref() == Some("soffice.bin");
        if candidate.is_none() && (office || !control(w, 1).is_null()) {
            // Some brokers finish constructing the child controls just after SHOW.
            for pause in [8, 8, 8, 8, 16, 32, 64, 96, 120, 160] {
                if (!office && pause > 8) || pid(w) != source {
                    break;
                }
                std::thread::sleep(Duration::from_millis(pause));
                if pid(w) != source || !visible(w) {
                    return;
                }
                candidate = identify(w, host.parent, &host.exclusions);
                if candidate.is_some() {
                    break;
                }
            }
        }
        let Some((caller, c)) = candidate else { return };
        if !crate::plugins::profiles::accepts(&caller, w as usize, pid(w)) {
            return;
        }
        host.seq += 1;
        let mut a = Active {
            id: host.seq,
            w,
            pid: pid(w),
            suppressed: false,
            style: style(w),
            policy: 0,
            edit: c.edit,
            combo: c.combo,
            folders: c.combo.is_null(),
            ok: control(w, 1),
            since: Instant::now(),
            announced: false,
            ready: false,
            closing: false,
        };
        // SAFETY: policy is writable for the requested 32-bit non-client policy.
        unsafe {
            DwmGetWindowAttribute(
                w,
                DWMWA_NCRENDERING_POLICY as u32,
                (&raw mut a.policy).cast(),
                4,
            )
        };
        if !a.suppress() {
            return;
        }
        // Allow the shell to populate the filter list and suggested file name.
        std::thread::sleep(Duration::from_millis(85));
        if !a.valid() {
            return;
        }
        // The selection and filter list can still be empty after SHOW.
        let mut dialog = a.read(caller.clone());
        if dialog.is_none() && !a.folders {
            for pause in [35, 70, 140, 240] {
                if a.since.elapsed() > Duration::from_millis(1400) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(pause));
                if pid(w) != source || !visible(w) {
                    break;
                }
                let Some((owner, c)) = identify(w, host.parent, &host.exclusions) else {
                    continue;
                };
                if owner != caller || c.combo.is_null() {
                    break;
                }
                a.edit = c.edit;
                a.combo = c.combo;
                a.ok = control(w, 1);
                dialog = a.read(caller.clone());
                if dialog.is_some() {
                    break;
                }
            }
        }
        let Some(dialog) = dialog else { return };
        // SAFETY: The foreground permission is requested for the host process id only.
        unsafe { AllowSetForegroundWindow(host.parent) };
        a.announced = emit(a.id, Some(dialog));
        if a.announced {
            host.current = Some(a)
        }
    });
}
pub(crate) fn run() -> ExitCode {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(cmd) = serde_json::from_str::<Command>(&line) else {
                break;
            };
            if tx.send(cmd).is_err() {
                break;
            }
        }
    });
    let Ok(Command::Start(parent, exclusions)) = rx.recv_timeout(Duration::from_secs(3)) else {
        return ExitCode::FAILURE;
    };
    STATE.with(|s| {
        *s.borrow_mut() = Some(Host {
            parent,
            exclusions,
            current: None,
            seq: 0,
        })
    });
    // SAFETY: The callback has static lifetime. The hook is removed on this same thread.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            std::ptr::null_mut(),
            Some(event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_null() {
        return ExitCode::FAILURE;
    }
    if let Ok(pending) = std::env::var("FLUTTO_PENDING_PICKER")
        && let Some((hwnd, owner)) = pending.split_once(':')
        && let (Ok(h), Ok(p)) = (hwnd.parse::<usize>(), owner.parse::<u32>())
    {
        let w = h as HWND;
        // SAFETY: this is the same validated SHOW path. Never forward a closed or reused dialog.
        if p != 0 && pid(w) == p && visible(w) {
            // SAFETY: Pass the checked dialog through the same event path without an event hook.
            unsafe {
                event(std::ptr::null_mut(), EVENT_OBJECT_SHOW, w, 0, 0, 0, 0);
            }
        }
    }
    'run: loop {
        let mut msg = MSG::default();
        // SAFETY: msg is writable. The null window filter selects this thread's queue.
        while unsafe { PeekMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            // SAFETY: PeekMessageW initialized the message for this thread.
            unsafe { TranslateMessage(&raw const msg) };
            // SAFETY: dispatch the same message before reusing msg.
            unsafe { DispatchMessageW(&raw const msg) };
        }
        // WinEvent callbacks run on this thread during message dispatch. Avoid
        // polling the desktop when there is no pending dialog.
        if STATE.with(|s| s.borrow().as_ref().is_some_and(|h| h.current.is_none())) {
            // SAFETY: The handle count is zero, so no array is required.
            unsafe {
                MsgWaitForMultipleObjectsEx(
                    0,
                    std::ptr::null(),
                    100,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
        }
        let cmd = match rx.recv_timeout(Duration::from_millis(1)) {
            Ok(Command::Stop) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break 'run,
            Ok(c) => Some(c),
            _ => None,
        };
        STATE.with(|s| {
            let mut state = s.borrow_mut();
            let Some(host) = state.as_mut() else { return };
            let Some(a) = host.current.as_mut() else {
                return;
            };
            if !a.valid() || !visible(a.w) {
                if let Some(a) = host.current.as_mut() {
                    a.w = std::ptr::null_mut();
                }
                host.current = None;
                return;
            }
            if (!a.ready && a.since.elapsed() > Duration::from_secs(4))
                || (a.closing && a.since.elapsed() > Duration::from_millis(750))
            {
                host.current = None;
                return;
            }
            match cmd {
                Some(Command::Ready(id)) if id == a.id => a.ready = true,
                Some(Command::Native(id)) if id == a.id && !a.closing => host.current = None,
                Some(Command::Cancel(id)) if id == a.id => {
                    // SAFETY: The dialog is still valid. WM_CLOSE carries no borrowed data.
                    unsafe { PostMessageW(a.w, WM_CLOSE, 0, 0) };
                    a.closing = true;
                    a.since = Instant::now()
                }
                Some(Command::Choose(id, path, index)) if id == a.id => {
                    if a.submit(path, index) {
                        a.closing = true;
                        a.since = Instant::now()
                    } else {
                        host.current = None
                    }
                }
                _ => (),
            }
        });
    }
    // SAFETY: The event hook was installed on this thread and has not been released.
    unsafe { UnhookWinEvent(hook) };
    STATE.with(|s| *s.borrow_mut() = None);
    ExitCode::SUCCESS
}

#[test]
fn declining_a_custom_shaped_picker_preserves_its_native_region() {
    use std::ptr::{null, null_mut};

    fn fixture(parent: HWND, flags: u32) -> HWND {
        let class = arke_core::wide("STATIC");
        // SAFETY: STATIC is a built-in class. No user data or visible window is requested.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                flags,
                0,
                0,
                40,
                40,
                parent,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        hwnd
    }
    let w = fixture(null_mut(), WS_POPUP);
    let edit = fixture(w, WS_CHILD);
    // SAFETY: allocate a small region for this test window.
    let original = unsafe { CreateRectRgn(2, 2, 32, 32) };
    assert!(!original.is_null());
    // SAFETY: pass ownership of the region to our hidden test window.
    assert_ne!(unsafe { SetWindowRgn(w, original, 0) }, 0);
    let mut active = Active {
        id: 1,
        w,
        pid: pid(w),
        style: style(w),
        suppressed: false,
        policy: 0,
        edit,
        combo: null_mut(),
        folders: false,
        ok: null_mut(),
        since: Instant::now(),
        announced: false,
        ready: false,
        closing: false,
    };
    assert!(active.valid());
    assert!(!active.suppress());
    drop(active);
    // SAFETY: allocate a local region for the window manager to populate.
    let after = unsafe { CreateRectRgn(0, 0, 0, 0) };
    assert!(!after.is_null());
    // SAFETY: after remains caller-owned and w is still live.
    let retained = unsafe { GetWindowRgn(w, after) } != 0;
    // SAFETY: release our copy after inspecting the result.
    unsafe { DeleteObject(after) };
    // SAFETY: this thread created w and owns it and its child.
    unsafe { DestroyWindow(w) };
    assert!(retained);
}
