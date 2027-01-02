// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

#[cfg(windows)]
mod prompt;
#[cfg(windows)]
pub(crate) use prompt::SwitchPrompt;

#[cfg(windows)]
mod win {
    mod desktop;
    pub(crate) fn register_explorer(window: &gpui::Window) {
        if paths::profile_id() != "guest" {
            desktop::mark(window, false);
        }
    }
    pub(crate) use desktop::{forward_external, fresh_request, shell_request, stamp};
    use crate::platform::paths;
    use serde::Deserialize;
    use std::{
        io::Write,
        path::PathBuf,
        process::Command,
        sync::{OnceLock, RwLock},
    };
    #[derive(Clone, Default, Deserialize, serde::Serialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub(crate) struct Item {
        pub id: String,
        pub name: String,
        pub color: u32,
        pub icon: String,
        pub apps: String,
        pub auth: i32,
        pub tint: bool,
        pub independent: bool,
        pub idle: i32,
        #[serde(default = "require_startup_by_default")]
        pub require_startup: bool,
        pub lock_switch: bool,
        pub lock_windows: bool,
        pub require_copy: bool,
        pub require_export: bool,
        pub require_delete: bool,
        pub require_reveal: bool,
        pub require_hidden: bool,
    }
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub(crate) struct Catalog {
        pub items: Vec<Item>,
        pub default: String,
        pub display: i32,
    }
    impl Catalog {
        /// User tasks displace favorites and recent destinations in the Windows
        /// jump list. Keep the default and active profiles, then catalog order.
        pub(crate) fn jump_profiles(self, active: &str) -> Vec<Item> {
            let mut result: Vec<Item> = Vec::with_capacity(3);
            let valid = |p: &&Item| {
                !p.name.trim().is_empty() && (p.id == "main"
                    || (p.id.len() == 32 && p.id.bytes().all(|b| b.is_ascii_hexdigit())))
            };
            let preferred = [self.default.as_str(), active].into_iter()
                .filter_map(|id| self.items.iter().find(|p| p.id == id));
            for item in preferred.chain(&self.items).filter(valid) {
                if !result.iter().any(|p| p.id == item.id) {
                    result.push(item.clone());
                    if result.len() == 3 {
                        break;
                    }
                }
            }
            result
        }
    }

    #[test]
    fn jump_list_leaves_room_for_folders_and_excludes_guest() {
        let mut items: Vec<_> = ["guest", "invalid", "main"].into_iter()
            .map(|id| Item { id: id.into(), name: id.into(), ..Item::default() }).collect();
        for i in 2..=65 {
            items.push(Item { id: format!("{i:032x}"), name: i.to_string(), ..Item::default() });
        }
        items[3].name.clear();
        let names = |active: &str| {
            Catalog { items: items.clone(), default: format!("{:032x}", 64), display: 0 }
                .jump_profiles(active).into_iter().map(|p| p.name).collect::<Vec<_>>()
        };
        assert_eq!(names(&format!("{:032x}", 65)), ["64", "65", "main"]);
        assert_eq!(names(&format!("{:032x}", 64)), ["64", "main", "3"]);
        assert_eq!(names("guest"), ["64", "main", "3"]);
    }

    static VIEW: RwLock<Option<(Item, i32)>> = RwLock::new(None);
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    #[cfg(not(test))]
    fn root() -> &'static PathBuf {
        ROOT.get_or_init(|| paths::base_dir().expect("Flutto profile folder"))
    }
    #[cfg(test)]
    static TEST_PROFILE_ROOT: parking_lot::RwLock<Option<PathBuf>> = parking_lot::RwLock::new(None);

    #[cfg(test)]
    fn root() -> PathBuf {
        TEST_PROFILE_ROOT.read().clone().unwrap_or_else(|| {
            ROOT.get_or_init(|| paths::base_dir().expect("Flutto profile folder"))
                .clone()
        })
    }

    // The helper runs on worker threads. Share the override only for the lifetime
    // of this test, and serialize tests which need their own writable catalog.
    #[cfg(test)]
    pub(crate) fn use_test_catalog(path: &std::path::Path) -> impl Drop {
        use parking_lot::{Mutex, MutexGuard};
        static SERIAL: Mutex<()> = Mutex::new(());
        struct CatalogGuard {
            _lock: MutexGuard<'static, ()>,
        }
        impl Drop for CatalogGuard {
            fn drop(&mut self) {
                *TEST_PROFILE_ROOT.write() = None;
            }
        }
        let guard = CatalogGuard {
            _lock: SERIAL.lock(),
        };
        *TEST_PROFILE_ROOT.write() = Some(path.to_owned());
        guard
    }
    fn catalog() -> Result<Catalog, ()> {
        match std::fs::read(root().join("profiles.json")) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| ()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Catalog::default()),
            _ => Err(()),
        }
    }
    fn helper(mode: &str) -> std::io::Result<Command> {
        let exe = std::env::current_exe()?;
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/Flutto.Profiles.exe"));
        let bin = root().join("tools").join(format!(
            "Flutto.Profiles-{:016x}.exe",
            arke_core::hash::fnv1a(bytes)
        ));
        std::fs::create_dir_all(bin.parent().unwrap())?;
        if std::fs::read(&bin).ok().as_deref() != Some(&bytes[..]) {
            let tmp = bin.with_extension(format!("{}.tmp", std::process::id()));
            std::fs::File::create_new(&tmp)?.write_all(bytes)?;
            if let Err(e) = std::fs::rename(&tmp, &bin) {
                let _ = std::fs::remove_file(tmp);
                if std::fs::read(&bin)? != bytes[..] {
                    return Err(e);
                }
            }
        }
        let mut cmd = Command::new(bin);
        cmd.env("FLUTTO_PROFILE_LANG", rust_i18n::locale().to_string())
            .arg(mode)
            .arg(root())
            .arg(exe)
            .arg(paths::profile_id())
            .arg(std::process::id().to_string());
        Ok(cmd)
    }
    pub(crate) fn check_visibility() -> bool {
        helper("visibility")
            .and_then(|mut cmd| cmd.status())
            .is_ok_and(|s| s.success())
    }
    pub(crate) fn manage(mode: &'static str) {
        std::thread::spawn(move || {
            if let Err(e) = helper(mode).and_then(|mut c| c.status()) {
                log::error!("Profiles: {e}")
            }
            refresh();
        });
    }
    pub(crate) fn snapshot() -> Result<Catalog, ()> {
        let mut c = catalog()?;
        if c.items.is_empty() && !root().join("profiles.json").exists() {
            c.default = "main".into();
            c.items.push(Item {
                id: "main".into(),
                name: rust_i18n::t!("profile.main").into_owned(),
                color: 0x367ad8,
                ..new_item()
            });
        }
        c.items.retain(|p| p.id != "guest");
        Ok(c)
    }

    fn require_startup_by_default() -> bool { true }

    fn new_item() -> Item {
        Item {
            color: 0x168268,
            lock_windows: true,
            require_startup: true,
            lock_switch: true,
            require_copy: true,
            require_export: true,
            require_delete: true,
            ..Item::default()
        }
    }

    pub(crate) enum Reply {
        Ready(Item, flume::Sender<Vec<u8>>),
        Invalid(String),
        Done(i32),
    }

    // Only public metadata is deserialized into Item. The existing helper owns
    // verification, saved credential material, profile locking and backups.
    // A switch must not start the target (including its authentication prompt)
    // until this profile's jobs have drained. Keep one pending intent per app.
    #[derive(Default)]
    struct Switching(bool);
    impl gpui::Global for Switching {}

    pub(crate) fn request(
        action: &'static str,
        id: String,
        display: i32,
        slot: &mut Option<gpui::Entity<super::SwitchPrompt>>,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> flume::Receiver<Reply> {
        if !matches!(action, "switch" | "guest") {
            return start_request(action, id, display);
        }
        let (tx, rx) = flume::unbounded();
        if cx.default_global::<Switching>().0 {
            let _ = tx.send(Reply::Done(2));
            return rx;
        }
        // Closing a profile process would also close its windows on other desktops.
        let origin = window.window_handle();
        cx.default_global::<Switching>().0 = true;
        let prompt = crate::finish_first::busy(cx).then(|| {
            let (view, choice) = super::SwitchPrompt::open(window, cx);
            let weak = view.downgrade();
            *slot = Some(view);
            (weak, choice)
        });
        cx.spawn(async move |cx| {
            let mut code = 2;
            let proceed = if let Some((view, choice)) = prompt {
                let proceed = wait_for_operations(choice, cx).await;
                let _ = view.update(cx, |prompt, cx| prompt.close(cx));
                proceed
            } else {
                true
            };
            if proceed {
                let result = cx.update(|cx| {
                    (crate::plugins::PROFILES.active(cx) && !crate::finish_first::busy(cx)).then(
                        || {
                            let multiple = cx
                                .windows()
                                .into_iter()
                                .filter_map(|w| w.downcast::<crate::workspace::Workspace>())
                                .filter(|w| !crate::workspace::picker::is_picker(w.window_id()))
                                .take(2)
                                .count()
                                > 1;
                            let action = if multiple && action == "switch" {
                                "switch-window"
                            } else {
                                action
                            };
                            start_request(action, id, display)
                        },
                    )
                });
                if let Some(result) = result {
                    code = match result.recv_async().await {
                        Ok(Reply::Done(3)) => {
                            // Only the initiating window, and only after a successful handoff.
                            let _ = origin.update(cx, |_, window, cx| {
                                if !crate::finish_first::busy(cx) {
                                    window.remove_window();
                                }
                            });
                            0
                        }
                        Ok(Reply::Done(code)) => code,
                        _ => 1,
                    };
                }
            }
            cx.update(|cx| cx.default_global::<Switching>().0 = false);
            let _ = tx.send(Reply::Done(code));
        })
        .detach();
        rx
    }

    async fn wait_for_operations(
        choice: flume::Receiver<super::prompt::Choice>,
        cx: &mut gpui::AsyncApp,
    ) -> bool {
        // Closing the prompt or its owner disconnects the channel, including
        // after choosing to wait. Never start the target on a stale intent.
        let Ok(answer) = choice.recv_async().await else {
            return false;
        };
        if choice.is_disconnected() || !cx.update(|cx| crate::plugins::PROFILES.active(cx)) {
            return false;
        }
        if matches!(answer, super::prompt::Choice::CancelJobs) {
            cx.update(|cx| {
                for job in crate::op_center::OpCenter::jobs(cx)
                    .iter()
                    .filter(|j| j.running())
                {
                    job.progress.request_cancel();
                }
            });
        }
        while cx.update(|cx| crate::plugins::PROFILES.active(cx) && crate::finish_first::busy(cx)) {
            if choice.is_disconnected() {
                return false;
            }
            cx.background_executor()
                .timer(crate::finish_first::POLL)
                .await;
        }
        !choice.is_disconnected()
    }

    fn start_request(action: &'static str, id: String, display: i32) -> flume::Receiver<Reply> {
        let (tx, rx) = flume::unbounded();
        std::thread::spawn(move || {
            let code = transact(action, &id, display, &tx).unwrap_or(1);
            refresh();
            let _ = tx.send(Reply::Done(code));
        });
        rx
    }

    fn transact(
        action: &str,
        id: &str,
        display: i32,
        tx: &flume::Sender<Reply>,
    ) -> std::io::Result<i32> {
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;
        let mut child = helper("ui")?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let message = if action == "import-file" {
            serde_json::json!({"Action":"import", "Archive":id})
        } else {
            serde_json::json!({"Action":action,"Id":id,"Display":display})
        };
        writeln!(input, "{message}")?;
        if !matches!(action, "edit" | "add") {
            drop(input);
            return Ok(child.wait()?.code().unwrap_or(1));
        }
        let (send, receive) = flume::bounded::<Vec<u8>>(1);
        let mut line = String::new();
        if output.read_line(&mut line)? > 0 {
            let line = line.trim_end().to_owned();
            let event = if line == "ready" {
                let item = if action == "add" {
                    new_item()
                } else {
                    let Some(item) = snapshot()
                        .ok()
                        .and_then(|list| list.items.into_iter().find(|p| p.id == id))
                    else {
                        return Err(std::io::Error::other("profile unavailable"));
                    };
                    item
                };
                Reply::Ready(item, send.clone())
            } else {
                Reply::Invalid(line)
            };
            let _ = tx.send(event);
            // Only the editor retains the sender while the worker is waiting.
            drop(send);
            while let Ok(data) = receive.recv() {
                input.write_all(&data)?;
                input.write_all(b"\n")?;
                let mut answer = String::new();
                if output.read_line(&mut answer)? == 0 || answer.trim_end() == "saved" {
                    break;
                }
                if tx
                    .send(Reply::Invalid(answer.trim_end().to_owned()))
                    .is_err()
                {
                    break;
                }
            }
        }
        drop(input);
        Ok(child.wait()?.code().unwrap_or(1))
    }

    fn refresh() {
        if let Ok(c) = catalog() {
            let count = c.items.iter().filter(|x| x.id != "guest").count();
            let id = paths::profile_id();
            let item = c.items.into_iter().find(|p| p.id == id);
            *VIEW.write().unwrap() = item.map(|p| {
                (
                    p,
                    if id == "guest" {
                        0
                    } else if count < 2 {
                        3
                    } else {
                        c.display
                    },
                )
            });
        }
    }
    pub(crate) fn view() -> Option<(Item, i32)> {
        VIEW.read().ok()?.clone()
    }
    const LAST_WINDOW: &str = "last-window-profile";

    // During an installer-wide quit Windows activates the windows behind the
    // one being closed. Keep those synthetic activations from replacing the
    // last actual selection. A profile-specific quit still allows switching.
    pub(crate) fn hold_taskbar_profile(args: &[String], quit: bool) -> Option<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        if !quit || args.get(1).is_some_and(|a| a.starts_with("--profile=")) {
            return None;
        }
        std::fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(root().join(LAST_WINDOW))
            .ok()
    }

    // Only a real explorer window becoming active counts. Background residents,
    // picker hosts and guest sessions must not displace the user's choice.
    pub(crate) fn window_activated(window: &gpui::Window, cx: &gpui::App) {
        #[cfg(test)]
        if TEST_PROFILE_ROOT.read().is_none() {
            return;
        }
        let id = paths::profile_id();
        if id == "guest" || paths::is_portable() || VIEW.read().is_ok_and(|v| v.is_none()) {
            return;
        }
        let enabled = super::super::PROFILES.active(cx);
        if enabled { desktop::mark(window, true); }
        let executor = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                let marker = root().join(LAST_WINDOW);
                if !enabled {
                    let _ = std::fs::remove_file(marker);
                    return;
                }
                if std::fs::read_to_string(&marker).as_deref().ok() == Some(id) {
                    return;
                }
                // Replace in one step so a concurrent launch cannot read half an ID.
                let tmp = marker.with_extension(format!(
                    "{}-{:?}",
                    std::process::id(),
                    std::thread::current().id()
                ));
                let Ok(mut file) = std::fs::File::create_new(&tmp) else {
                    return;
                };
                let result = file.write_all(id.as_bytes());
                drop(file);
                if let Err(e) = result {
                    let _ = std::fs::remove_file(tmp);
                    log::warn!("Cannot write the last window profile: {e}");
                    return;
                }
                // A short-lived reader can deny FILE_SHARE_DELETE. Retry off
                // the UI thread, but never let an old retry steal the profile
                // back after the user has already switched windows again.
                let mut result = std::fs::rename(&tmp, &marker);
                for delay in [16, 40, 80, 160] {
                    if !matches!(&result, Err(e) if busy_marker(e)) {
                        break;
                    }
                    executor.timer(std::time::Duration::from_millis(delay)).await;
                    if !owns_foreground_window() {
                        break;
                    }
                    result = std::fs::rename(&tmp, &marker);
                }
                if let Err(e) = result {
                    let _ = std::fs::remove_file(tmp);
                    if !busy_marker(&e) || owns_foreground_window() {
                        log::warn!("Cannot remember the last window profile: {e}");
                    }
                }
            })
            .detach();
    }

    fn busy_marker(error: &std::io::Error) -> bool {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
        // Replacing an existing destination can report ACCESS_DENIED even
        // when the only blocker is a reader that did not share deletion.
        matches!(
            error.raw_os_error().map(|code| code as u32),
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
        )
    }

    fn owns_foreground_window() -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let mut pid = 0;
        // SAFETY: Win32 returns a borrowed handle or a null handle.
        let foreground = unsafe { GetForegroundWindow() };
        // SAFETY: pid is writable. A missing or stale window leaves it zero.
        unsafe { GetWindowThreadProcessId(foreground, &raw mut pid) };
        pid == std::process::id()
    }

    fn taskbar_profile<'a>(catalog: &'a Catalog, saved: &str) -> Option<&'a str> {
        catalog
            .items
            .iter()
            .find(|item| !saved.is_empty() && saved != "guest" && item.id == saved)
            .map(|item| item.id.as_str())
    }

    #[test]
    fn taskbar_uses_only_existing_non_guest_profiles() {
        let mut catalog = Catalog::default();
        for id in ["main", "guest", "work"] {
            catalog.items.push(Item {
                id: id.into(),
                ..Item::default()
            });
        }
        assert_eq!(taskbar_profile(&catalog, "work"), Some("work"));
        assert_eq!(taskbar_profile(&catalog, "main"), Some("main"));
        for missing in ["guest", "", "removed"] {
            assert_eq!(taskbar_profile(&catalog, missing), None);
        }
    }

    pub(crate) fn prepare(args: &[String], quit: bool) -> bool {
        let explicit = args.get(1).and_then(|a| a.strip_prefix("--profile="));
        let Ok(c) = catalog() else {
            manage("error");
            return false;
        };
        if quit && explicit.is_none() {
            for item in &c.items {
                if item.id != "main"
                    && running(&item.id)
                    && let Ok(exe) = std::env::current_exe()
                {
                    let _ = Command::new(exe)
                        .arg(format!("--profile={}", item.id))
                        .arg("--quit")
                        .status();
                }
            }
        }
        // Resolve at click time. The jump list itself is shared by all profiles.
        // Keep the normal authentication and guest checks below for this ID too.
        let taskbar = args
            .iter()
            .skip(1)
            .any(|arg| arg == crate::instance::TASKBAR_WINDOW_ARG);
        let guest = !quit && explicit.is_none() && running("guest");
        let destination = if explicit.is_none() && !quit && !guest && desktop::launch(args) {
            desktop::destination(&c)
        } else {
            desktop::Destination::Empty
        };
        let id = if let Some(id) = explicit {
            id
        } else if quit {
            "main"
        } else if guest {
            "guest"
        } else if let desktop::Destination::Here(id, _) = destination {
            id
        } else if taskbar && matches!(destination, desktop::Destination::Empty)
            && !paths::is_portable()
            && let Ok(saved) = std::fs::read_to_string(root().join(LAST_WINDOW))
            && let Some(id) = taskbar_profile(&c, &saved)
        {
            id
        } else if c.default.is_empty() {
            "main"
        } else {
            &c.default
        };
        let Some(item) = c.items.iter().find(|p| p.id == id) else {
            return id == "main"
                && c.items.is_empty()
                && !root().join("settings.json.locked").exists();
        };
        if !paths::select_profile(id) {
            return false;
        }
        if quit {
            return true;
        }
        let owner_check = id != "guest" && running("guest");
        if owner_check
            && !helper("owner")
                .and_then(|mut c| c.status())
                .is_ok_and(|s| s.success())
        {
            return false;
        }
        if id == "guest"
            && !crate::instance::resident_exists()
            && !root().join("guest.start").exists()
        {
            return false;
        }
        if !(owner_check && id == "main")
            && (item.auth != 0
                || paths::settings_file().is_some_and(|p| p.with_extension("json.locked").exists()))
            && !helper("auth")
                .and_then(|mut c| {
                    // Only interactive launches may reuse an unlocked profile.
                    // The helper rechecks the live catalog and last visible profile.
                    if !item.require_startup && !owner_check && id != "guest"
                        && !args.iter().any(|a| a == "--api" || a == "--background")
                        && std::env::var_os("FLUTTO_PENDING_PICKER").is_none()
                        && std::env::var("FLUTTO_SWITCH_TARGET").as_deref() != Ok(id)
                    {
                        c.arg("resume");
                    }
                    c.status()
                })
                .is_ok_and(|s| s.success())
        {
            return false;
        }
        if !crate::instance::resident_exists()
            && id != "main"
            && id != "guest"
            && !helper("inherit")
                .and_then(|mut c| c.status())
                .is_ok_and(|s| s.success())
        {
            // Fail closed, even for a headless API request. Never wait for
            // acknowledgement of a storage error before returning to the caller.
            log::error!("Profile inheritance failed (see profile-errors.log)");
            return false;
        }
        refresh();
        true
    }
    fn needs_watch(id: &str, auth: i32) -> bool {
        id == "guest" || auth != 0
    }

    // Keep the PID available to profile switching and dialog routing even
    // when no helper is needed. The helper owns guest cleanup and sealing.
    pub(crate) fn resident() {
        if !root().join("profiles.json").exists() {
            return;
        }
        let id = paths::profile_id();
        if view().is_none_or(|(p, _)| needs_watch(id, p.auth)) {
            manage("watch");
        } else if let Err(e) = std::fs::write(
            root().join(format!("live-{id}")),
            std::process::id().to_string(),
        ) {
            log::error!("Profile registration: {e}");
            manage("watch");
        }
    }

    // The primary's switch controls all dialog hosts, including already open
    // secondary profiles. A process-scoped flag cannot survive a crash.
    fn routing_flag(pid: u32) -> PathBuf {
        root().join(format!("routing-off-{pid}"))
    }

    pub(crate) fn follow(store: &gpui::Entity<crate::settings::SettingsStore>, cx: &mut gpui::App) {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
        #[cfg(feature = "labs")]
        crate::platform::profile_desktop::restore_after_update(root().as_path(), cx);
        let mut flag = None;
        let mut previous = None;
        let mut refresh_task = None;
        let mut sync = move |entity: &gpui::Entity<crate::settings::SettingsStore>,
                             cx: &mut gpui::App| {
            let state = entity.read(cx);
            if !state.loaded {
                return;
            }
            let enabled = super::super::PROFILES.enabled(&state.settings);
            if previous == Some(enabled) {
                return;
            }
            previous = Some(enabled);
            if !enabled {
                refresh_task.take();
                match std::fs::File::options()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                    .open(routing_flag(std::process::id()))
                {
                    Ok(file) => flag = Some(file),
                    Err(e) => log::error!("Profile routing: {e}"),
                }
                return;
            }
            flag.take();
            if !root().join("profiles.json").exists() {
                return;
            }
            let executor = cx.background_executor().clone();
            // The catalog is shared across processes. Keep file I/O off the UI
            // thread and invalidate title bars only when the catalog changes.
            refresh_task = Some(cx.spawn(async move |cx| {
                let mut last = None;
                loop {
                    let modified = executor
                        .spawn(async move {
                            let stamp = root().join("profiles.json").metadata()?.modified()?;
                            if Some(stamp) != last {
                                refresh();
                            }
                            std::io::Result::Ok(stamp)
                        })
                        .await;
                    if let Ok(stamp) = modified
                        && Some(stamp) != last
                    {
                        cx.update(crate::follow_settings::refresh_profiles);
                        last = Some(stamp);
                        cx.update(|cx| cx.refresh_windows());
                    }
                    executor.timer(std::time::Duration::from_secs(2)).await;
                }
            }));
        };
        // Authenticated sessions keep live-* until the helper finishes sealing.
        cx.on_app_quit(|_| {
            let id = paths::profile_id();
            if let Ok(c) = catalog()
                && c.items
                    .iter()
                    .any(|p| p.id == id && !needs_watch(id, p.auth))
                && live_pid(id) == Some(std::process::id())
            {
                let _ = std::fs::remove_file(root().join(format!("live-{id}")));
            }
            async {}
        })
        .detach();
        sync(store, cx);
        cx.observe(store, move |s, cx| sync(&s, cx)).detach();
    }
    pub(crate) fn is_default() -> bool {
        let Ok(c) = catalog() else { return false };
        c.default.is_empty() || c.default == paths::profile_id()
    }
    // Called after prepare (including authentication) on explicit profile switches only.
    pub(crate) fn focus_switch_target() -> bool {
        let id = paths::profile_id();
        if std::env::var("FLUTTO_SWITCH_TARGET").as_deref() != Ok(id) || id == "guest" {
            return false;
        }
        let Some(pid) = live_pid(id) else {
            return false;
        };
        let Some(exe) = crate::platform::profile_desktop::process_exe(pid) else {
            return false;
        };
        if !std::env::current_exe().is_ok_and(|me| crate::instance::same_file(&me, &exe)) {
            return false;
        }
        let mut windows = crate::platform::profile_desktop::candidates();
        windows.retain(|w| w.pid == pid);
        let refs: Vec<_> = windows.iter().map(|w| w.window).collect();
        if let Some((w, _)) = windows
            .into_iter()
            .zip(crate::platform::sys::on_current_desktop(&refs))
            .filter(|(_, here)| *here)
            .max_by_key(|(w, _)| w.at)
        {
            crate::platform::sys::bring_to_front(w.window, None);
            return true;
        }
        false
    }

    fn running(s: &str) -> bool {
        live_pid(s).is_some()
    }
    fn live_pid(s: &str) -> Option<u32> {
        std::fs::read_to_string(root().join(format!("live-{s}")))
            .ok()
            .and_then(|p| p.parse().ok())
            .filter(|&pid| {
                use windows_sys::Win32::System::Threading::*;
                // SAFETY: acquire only a limited query handle for the recorded PID.
                let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if h.is_null() {
                    return false;
                }
                let mut code = 0;
                // SAFETY: h is open and code is a writable DWORD.
                let live = unsafe { GetExitCodeProcess(h, &raw mut code) } != 0 && code == 259;
                // SAFETY: this closes our own non-null handle once, after the last query.
                unsafe { windows_sys::Win32::Foundation::CloseHandle(h) };
                live
            })
    }
    #[test]
    fn only_guest_and_protected_sessions_need_a_watch() {
        assert!(!needs_watch("main", 0));
        assert!(!needs_watch("secondary", 0));
        assert!(needs_watch("guest", 0));
        for auth in 1..=3 {
            assert!(needs_watch("main", auth));
        }
    }

    pub(crate) fn accepts(caller: &str, hwnd: usize, pid: u32) -> bool {
        if caller.starts_with("flutto.profiles-") {
            return false;
        }
        let Ok(c) = catalog() else { return false };
        let id = std::env::args_os()
            .nth(2)
            .and_then(|s| s.into_string().ok())
            .unwrap_or_else(|| "main".into());
        if c.items.is_empty() {
            return id == "main";
        }
        if running("guest") {
            return id == "guest";
        }
        let (primary, owner) = if let Some(owner) = live_pid(&c.default) {
            (&c.default, Some(owner))
        } else {
            c.items
                .iter()
                .find_map(|p| live_pid(&p.id).map(|pid| (&p.id, Some(pid))))
                .unwrap_or((&c.default, None))
        };
        // All hosts must make the same choice, even when the destination is
        // still closed. Only the primary initiates app-based routing.
        if owner.is_some_and(|pid| routing_flag(pid).exists()) {
            return primary == &id;
        }
        if let Some(t) = c
            .items
            .iter()
            .find(|p| super::super::picker::excluded(caller, &p.apps))
        {
            if t.id == id {
                return true;
            }
            // A single host wakes a mapped profile. The original dialog remains usable
            // until the destination authenticates and proves the HWND still belongs to the caller.
            if primary == &id
                && !running(&t.id)
                && t.id != "guest"
                && let Ok(exe) = std::env::current_exe()
            {
                let _ = Command::new(exe)
                    .arg(format!("--profile={}", t.id))
                    .arg("--background")
                    .env("FLUTTO_PENDING_PICKER", format!("{hwnd}:{pid}"))
                    .spawn();
            }
            return false;
        }
        primary == &id
    }
}
#[cfg(windows)]
pub(crate) use win::*;
pub(crate) fn reserved(cx: &gpui::App) -> gpui::Pixels {
    profile_width(cx) + gpui::px(if crate::masking::active(cx){20.}else{0.})
}
fn profile_width(cx: &gpui::App) -> gpui::Pixels {
    #[cfg(windows)]
    if crate::plugins::PROFILES.active(cx)
        && let Some((_, mode)) = win::view()
    {
        if mode == 0 && crate::theme::sidebar_full_width() > gpui::px(194.) {
            return gpui::px(108.);
        }
        if mode < 2 {
            return gpui::px(17.);
        }
    }
    gpui::px(0.)
}
pub(crate) fn external_default() -> bool {
    #[cfg(windows)]
    {
        win::is_default()
    }
    #[cfg(not(windows))]
    {
        true
    }
}
/// The first slot replaces the draggable app mark. The second sits beside it.
/// Never put the integrated button inside a native caption drag region.
pub(crate) fn title_marks(
    ws: gpui::WeakEntity<crate::workspace::Workspace>,
    cx: &gpui::App,
) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
    use gpui::prelude::*;
    let shield=||gpui::div().flex_none().w(gpui::px(20.)).text_size(gpui::px(15.)).child("🛡");
    let masked=crate::masking::active(cx);
    #[cfg(windows)]
    if crate::plugins::PROFILES.active(cx)
        && let Some((p, mode)) = win::view()
        && mode != 3
    {
        use crate::{theme, workspace::TooltipBelowExt as _};
        use gpui::{div, prelude::*, px, rgb};
        let button = div()
            .id("profiles-menu")
            .flex()
            .flex_none()
            .items_center()
            .rounded(theme::r_4())
            .cursor_pointer()
            .hover(|d| d.bg(theme::wash()))
            .tooltip_below(p.name.clone())
            .on_click(move |event, window, cx| {
                let _ = ws.update(cx, |ws, cx| {
                    ws.open_profile_menu(event.position(), window, cx)
                });
            });
        let dot = div()
            .flex_none()
            .size(px(7.))
            .rounded(theme::R_FULL)
            .bg(rgb(p.color));
        if mode == 2 {
            let mark = button
                .relative()
                .child(crate::brand::sidebar_mark())
                .child(dot.absolute().right(theme::s_4()).bottom_0())
                .into_any_element();
            return (Some(mark), masked.then(||shield().into_any_element()));
        }
        let standard =
            mode == 0 && (theme::sidebar_gone() || theme::sidebar_full_width() > px(194.));
        let badge = button
            .gap(px(4.))
            .px(px(4.))
            .h(px(24.))
            .text_size(theme::scaled_px(11.))
            .text_color(theme::title_label(theme::text_muted()))
            .child(dot)
            .when(masked,|d|d.child(shield()))
            .when(standard, |d| {
                let label = if p.name.chars().count() > 8 && crate::masking::masked(&p.name,cx).is_none() {
                    format!("{}…", p.name.chars().take(7).collect::<String>())
                } else {
                    p.name
                };
                d.child(
                    div()
                        .max_w(px(86.))
                        .truncate()
                        .child(format!("{}{} ▾", p.icon, label)),
                )
            })
            .into_any_element();
        return (None, Some(badge));
    }
    (None, masked.then(||shield().into_any_element()))
}
