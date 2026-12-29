// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Windows AutoPlay. Only static handler metadata goes to HKLM. Per-user commands,
//! device preferences and their rollback journal stay in HKCU.
use crate::{
    platform::windows::run_elevated,
    settings::{Settings, SettingsStore},
};
use std::{io, path::PathBuf, process::ExitCode, time::Duration};
use winreg::{RegKey, enums::*};
const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers";
const JOURNAL: &str = r"Software\Flutto\DeviceAutoPlay";
const DRIVE: &str = "Flutto.DriveAutoPlay";
const PHONE: &str = "Flutto.PhoneAutoPlay";
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Handlers {
    drive: &'static str,
    phone: &'static str,
    provider: &'static str,
}
const CURRENT: Handlers = Handlers { drive: DRIVE, phone: PHONE, provider: arke_core::identity::NAME };
const LEGACY: Handlers = Handlers {
    drive: "Isark.DriveAutoPlay",
    phone: "Isark.PhoneAutoPlay",
    provider: "Isark",
};
const CLASS: &str = arke_core::identity::DEVICE_CLASS;
const REGISTER: &str = "--register-device-autoplay";
const SERVER: &str = "--wpd-autoplay-server";
const EVENTS: [&str; 2] = ["UserChosenExecuteHandlers", "EventHandlersDefaultSelection"];
type Modes = [bool; 2];

fn modes(s: &Settings) -> Modes {
    if super::AUTOPLAY.enabled(s) {
        [s.autoplay_drives, s.autoplay_phones]
    } else {
        [false; 2]
    }
}
fn read(k: &RegKey, name: &str) -> io::Result<Option<String>> {
    match k.get_value(name) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn write(root: &RegKey, path: &str, name: &str, value: &str) -> io::Result<()> {
    root.create_subkey(path)?.0.set_value(name, &value)
}
const UNREGISTER: &str = "--unregister-device-autoplay";
#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Check,
    Install,
    Remove,
}
fn machine(op: Operation) -> io::Result<Handlers> {
    let install = op != Operation::Check;
    let root = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(ROOT, KEY_READ | if install { KEY_WRITE } else { 0 })?;
    if op == Operation::Check {
        return registered(&root);
    }
    metadata(&root, op)?;
    Ok(CURRENT)
}

// An existing PC can keep its machine-wide AutoPlay IDs until an administrator
// replaces them. Never register new handlers under the former product name.
fn registered(root: &RegKey) -> io::Result<Handlers> {
    match metadata(root, Operation::Check) {
        Ok(()) => Ok(CURRENT),
        Err(_) => {
            handler_metadata(root, Operation::Check, LEGACY)?;
            Ok(LEGACY)
        }
    }
}
fn metadata(root: &RegKey, op: Operation) -> io::Result<()> {
    handler_metadata(root, op, CURRENT)
}
fn handler_metadata(root: &RegKey, op: Operation, ids: Handlers) -> io::Result<()> {
    let Handlers { drive, phone, provider } = ids;
    let ensure = |path: &str, name: &str, value: &str| -> io::Result<()> {
        if op == Operation::Remove {
            if let Ok(key) = root.open_subkey_with_flags(path, KEY_READ | KEY_WRITE)
                && read(&key, name)?.as_deref() == Some(value)
            {
                key.delete_value(name)?;
            }
            Ok(())
        } else if op == Operation::Install {
            write(root, path, name, value)
        } else if read(&root.open_subkey(path)?, name)?.as_deref() == Some(value) {
            Ok(())
        } else {
            Err(io::Error::other("AutoPlay handler not registered"))
        }
    };
    // HKLM is shared by users with different display languages. Recognize labels
    // from earlier builds too, without removing unrelated registry values.
    for (handler, key, legacy) in [
        (drive, "settings.autoplay_drives", "Open drive in Flutto"),
        (
            phone,
            "settings.autoplay_phones",
            "Open portable device in Flutto",
        ),
    ] {
        let path = format!(r"Handlers\{handler}");
        let mut action = rust_i18n::t!(key).replace("Flutto", provider);
        if op != Operation::Install
            && let Ok(entry) = root.open_subkey(&path)
            && let Some(saved) = read(&entry, "Action")?
            && (saved == legacy.replace("Flutto", provider)
                || arke_lang::codes().any(|lang| rust_i18n::t!(key, locale = lang).replace("Flutto", provider) == saved))
        {
            action = saved;
        }
        ensure(&path, "Action", &action)?;
        ensure(&path, "Provider", provider)?;
        ensure(&path, "DefaultIcon", r"%SystemRoot%\system32\shell32.dll,4")?;
        if handler == drive {
            ensure(&path, "InvokeProgID", drive)?;
            ensure(&path, "InvokeVerb", "open")?;
        } else {
            ensure(&path, "CLSID", CLASS)?;
            ensure(&path, "ProgID", phone)?;
            ensure(&path, "InitCmdLine", SERVER)?;
        }
    }
    for event in [
        "StorageOnArrival",
        "UnknownContentOnArrival",
        "MixedContentOnArrival",
        "ShowPicturesOnArrival",
    ] {
        ensure(&format!(r"EventHandlers\{event}"), drive, "")?;
    }
    for event in [
        "MTPMediaPlayerArrival",
        r"WPD\Source\{80E170D2-1055-4A3E-B952-82CC4F8A8689}",
        r"WPD\Sink\{80E170D2-1055-4A3E-B952-82CC4F8A8689}",
    ] {
        ensure(&format!(r"EventHandlers\{event}"), phone, "")?;
    }
    Ok(())
}
fn register() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let ids = if let Ok(ids) = machine(Operation::Check) {
        ids
    } else {
        if !matches!(run_elevated(&exe, REGISTER), Ok(0)) {
            return Err(io::Error::other("AutoPlay registration declined or failed"));
        }
        machine(Operation::Check)?
    };
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let Handlers { drive, phone, .. } = ids;
    // A drive root ends in a backslash. Append a dot so it cannot escape the closing quote.
    write(
        &user,
        &format!(r"Software\Classes\{drive}\shell\open\command"),
        "",
        &format!(r#""{}" --autoplay-drive "%1.""#, exe.display()),
    )?;
    write(
        &user,
        &format!(r"Software\Classes\{phone}\CLSID"),
        "",
        CLASS,
    )?;
    write(
        &user,
        &format!(r"Software\Classes\CLSID\{CLASS}\LocalServer32"),
        "",
        &format!(r#""{}" {SERVER}"#, exe.display()),
    )
}

fn eligible(event: &str, phone: bool) -> bool {
    if phone {
        event.starts_with("WpdDeviceHandler_") || event == "MTPMediaPlayerArrival"
    } else {
        event == "StorageOnArrival" || event == r"CameraAlternate\ShowPicturesOnArrival"
    }
}
fn choices(user: &RegKey, phone: bool, on: bool, ids: Handlers) -> io::Result<()> {
    let handler = if phone { ids.phone } else { ids.drive };
    let mut events = std::collections::BTreeSet::new();
    if !phone {
        events.insert("StorageOnArrival".to_owned());
    }
    for group in EVENTS {
        if let Ok(k) = user.open_subkey(format!(r"{ROOT}\{group}")) {
            for name in k.enum_keys() {
                let name = name?;
                if eligible(&name, phone) {
                    events.insert(name);
                }
            }
            if !phone
                && k.open_subkey(r"CameraAlternate\ShowPicturesOnArrival")
                    .is_ok()
            {
                events.insert(r"CameraAlternate\ShowPicturesOnArrival".into());
            }
        }
    }
    for event in events {
        for group in EVENTS {
            let path = format!(r"{ROOT}\{group}\{event}");
            let journal = format!(r"{JOURNAL}\{group}\{event}");
            let current = match user.open_subkey(&path) {
                Ok(key) => read(&key, "")?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            if on {
                if current.as_deref() == Some(handler) {
                    continue;
                }
                // Keep imports and other explicitly chosen applications for individual devices.
                if event != "StorageOnArrival"
                    && !matches!(
                        current.as_deref(),
                        Some("MSOpenFolder" | "MSWPDShellNamespaceHandler")
                    )
                {
                    continue;
                }
                write(
                    user,
                    &journal,
                    "previous",
                    &serde_json::to_string(&current)?,
                )?;
                write(user, &path, "", handler)?;
            } else {
                let saved = user
                    .open_subkey_with_flags(&journal, KEY_READ | KEY_WRITE)
                    .ok();
                let previous = saved
                    .as_ref()
                    .map(|k| read(k, "previous"))
                    .transpose()?
                    .flatten();
                if current.as_deref() == Some(handler) {
                    let old: Option<String> = match previous.as_ref() {
                        Some(json) => serde_json::from_str(json)?,
                        None => None, // manually selected in Windows after registration
                    };
                    if let Some(old) = old {
                        write(user, &path, "", &old)?;
                    } else {
                        user.open_subkey_with_flags(&path, KEY_WRITE)?
                            .delete_value("")?;
                    }
                }
                if previous.is_some() {
                    saved.unwrap().delete_value("previous")?;
                }
            }
        }
    }
    Ok(())
}
// The same executable may be started as Flutto.exe or flutto.exe. Match
// the quoted path case-insensitively, but keep argument matching exact.
fn same_command(saved: &str, expected: &str) -> bool {
    fn split(s: &str) -> Option<(&str, &str)> {
        s.strip_prefix('"')?.split_once('"')
    }
    match (split(saved), split(expected)) {
        (Some((path, args)), Some((exe, wanted))) => {
            path.eq_ignore_ascii_case(exe) && args == wanted
        }
        _ => false,
    }
}

pub(crate) fn restore() -> io::Result<()> {
    if crate::paths::is_portable() {
        return Ok(());
    }
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let ids = machine(Operation::Check).unwrap_or(CURRENT);
    choices(&user, false, false, ids)?;
    choices(&user, true, false, ids)?;
    let Handlers { drive, phone, .. } = ids;
    // Uninstall only our own commands. Never remove an unrelated installation's keys.
    let exe = std::env::current_exe()?;
    let server = format!(r"Software\Classes\CLSID\{CLASS}\LocalServer32");
    let drive = format!(r"Software\Classes\{drive}\shell\open\command");
    let mut ours = false;
    for (path, expected) in [
        (server, format!(r#""{}" {SERVER}"#, exe.display())),
        (
            drive,
            format!(r#""{}" --autoplay-drive "%1.""#, exe.display()),
        ),
    ] {
        if let Ok(key) = user.open_subkey_with_flags(path, KEY_READ | KEY_WRITE)
            && read(&key, "")?.is_some_and(|saved| same_command(&saved, &expected))
        {
            key.delete_value("")?;
            ours = true;
        }
    }
    if ours {
        if let Ok(key) = user.open_subkey_with_flags(
            format!(r"Software\Classes\{phone}\CLSID"),
            KEY_READ | KEY_WRITE,
        ) && read(&key, "")?.as_deref() == Some(CLASS)
        {
            key.delete_value("")?;
        }
        if ids == CURRENT && machine(Operation::Check).is_ok() {
            let _ = run_elevated(&exe, UNREGISTER);
        }
    }
    Ok(())
}

pub(crate) fn follow(store: &gpui::Entity<SettingsStore>, cx: &mut gpui::App) {
    if crate::paths::is_portable() || cfg!(test) {
        return;
    }
    let (tx, rx) = flume::unbounded::<Modes>();
    let mut previous = None;
    let mut apply = move |s: &SettingsStore| {
        if !s.loaded {
            return;
        }
        let next = modes(&s.settings);
        if previous.replace(next) != Some(next) {
            let _ = tx.send(next);
        }
    };
    apply(store.read(cx));
    cx.observe(store, move |store, cx| apply(store.read(cx)))
        .detach();
    let store = store.downgrade();
    cx.spawn(async move |cx| {
        let mut last = None;
        while let Ok(next) = rx.recv_async().await {
            let before = last.unwrap_or([false; 2]);
            let initial = last.is_none();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let user = RegKey::predef(HKEY_CURRENT_USER);
                    if initial {
                        // Never prompt for elevation or override changes made in Windows at sign-in.
                        if next.contains(&true) {
                            machine(Operation::Check)?;
                        }
                        return Ok::<_, io::Error>(());
                    }
                    if next.contains(&true) && !before.contains(&true) {
                        register()?;
                    }
                    let ids = machine(Operation::Check).unwrap_or(CURRENT);
                    for i in 0..2 {
                        if before[i] != next[i]
                            && let Err(e) = choices(&user, i == 1, next[i], ids)
                        {
                            for j in 0..=i {
                                if before[j] != next[j] {
                                    let _ = choices(&user, j == 1, before[j], ids);
                                }
                            }
                            return Err(e);
                        }
                    }
                    Ok(())
                })
                .await;
            if let Err(e) = result {
                log::warn!("AutoPlay: {e}");
                let _ = store.update(cx, |store, cx| {
                    if modes(&store.settings) == next {
                        store.update(
                            |s| {
                                [s.autoplay_drives, s.autoplay_phones] = before;
                            },
                            cx,
                        );
                    }
                });
                last = Some(before);
            } else {
                last = Some(next);
            }
        }
    })
    .detach();
}
fn root(arg: &str) -> Option<PathBuf> {
    let arg = arg.strip_suffix('.').unwrap_or(arg);
    let bytes = arg.as_bytes();
    if matches!(bytes,[b'a'..=b'z'|b'A'..=b'Z',b':',b'\\']|[b'a'..=b'z'|b'A'..=b'Z',b':']) {
        Some(format!("{}:\\", bytes[0] as char).into())
    } else {
        None
    }
}
pub(crate) fn launch(args: &[String]) -> Result<Option<(PathBuf, bool)>, ()> {
    let path = match args.get(1).map(String::as_str) {
        Some("--autoplay-drive") => root(args.get(2).ok_or(())?).ok_or(())?,
        Some("--autoplay-phone") => {
            let key = args.get(2).ok_or(())?;
            if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return Err(());
            }
            format!("mtp://{key}/").into()
        }
        _ => return Ok(None),
    };
    if args.len() != 3 {
        return Err(());
    }
    let s = crate::settings::default_path()
        .and_then(|p| crate::settings::load(&p))
        .ok_or(())?;
    if crate::paths::is_portable() || !super::AUTOPLAY.enabled(&s) {
        return Err(());
    }
    Ok(Some((path, s.autoplay_tabs)))
}

// Only launch() constructs a trusted MTP root from a validated device key.
// External URI arguments still follow the shell policy, even in new-tab mode.
pub(crate) fn route(target: &str, from_autoplay: bool) -> arke_core::takeover::Route {
    use arke_core::takeover::{Route, Target, route_argument};
    if from_autoplay && target.starts_with("mtp://") {
        Route::Arke(Target::Folder(target.into()))
    } else {
        route_argument(target)
    }
}

pub(crate) fn helper(args: &[String]) -> Option<ExitCode> {
    let ok = match args.get(1)?.as_str() {
        UNREGISTER if args.len() == 2 => machine(Operation::Remove).is_ok(),
        REGISTER if args.len() == 2 => machine(Operation::Install).is_ok(),
        SERVER => server().is_ok(),
        _ => return None,
    };
    Some(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

use windows::Win32::{
    Foundation::{CLASS_E_NOAGGREGATION, E_FAIL},
    System::Com::{
        CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoRegisterClassObject,
        CoRevokeClassObject, IClassFactory, IClassFactory_Impl, IDataObject, REGCLS_MULTIPLEUSE,
    },
    UI::Shell::{IHWEventHandler, IHWEventHandler_Impl},
};
use windows::core::{BOOL, GUID, IUnknown, Interface, PCWSTR, Ref, Result as ComResult, implement};
type Queue = flume::Sender<Vec<String>>;
#[implement(IHWEventHandler)]
struct Arrival(Queue);
impl IHWEventHandler_Impl for Arrival_Impl {
    fn Initialize(&self, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }
    fn HandleEvent(&self, id: &PCWSTR, alt: &PCWSTR, _: &PCWSTR) -> ComResult<()> {
        let mut ids = Vec::new();
        for p in [id, alt] {
            if !p.is_null()
                // SAFETY: COM supplies terminated strings valid for this callback.
                && let Ok(s) = unsafe { p.to_string() }
                && !s.is_empty()
            {
                ids.push(s);
            }
        }
        if ids.is_empty() {
            return Err(E_FAIL.into());
        }
        self.0.send(ids).map_err(|_| E_FAIL.into())
    }
    fn HandleEventWithContent(
        &self,
        id: &PCWSTR,
        alt: &PCWSTR,
        event: &PCWSTR,
        _: &PCWSTR,
        _: Ref<IDataObject>,
    ) -> ComResult<()> {
        self.HandleEvent(id, alt, event)
    }
}
#[implement(IClassFactory)]
struct Factory(Queue);
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        riid: *const GUID,
        object: *mut *mut core::ffi::c_void,
    ) -> ComResult<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let handler: IUnknown = Arrival(self.0.clone()).into();
        // SAFETY: both pointers are supplied by COM for QueryInterface.
        unsafe { handler.query(riid, object) }.ok()
    }
    fn LockServer(&self, _: BOOL) -> ComResult<()> {
        Ok(())
    }
}
// A short-lived COM server started by Windows even when no Arke window is running.
fn server() -> ComResult<()> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: paired with the successful initialization on this thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
    // SAFETY: first COM use on the helper's main thread.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    let _apartment = Apartment;
    let (tx, rx) = flume::unbounded();
    let factory: IClassFactory = Factory(tx).into();
    let clsid = GUID::from_u128(arke_core::identity::class_value(CLASS));
    // SAFETY: the apartment and factory outlive this registration.
    let cookie = unsafe {
        CoRegisterClassObject(&clsid, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE)?
    };
    let wpd = arke_remote::wpd::Wpd::new();
    let mut wait = Duration::from_secs(25);
    let mut opened = std::collections::HashSet::new();
    while let Ok(ids) = rx.recv_timeout(wait) {
        wait = Duration::from_secs(2);
        for ms in [0, 300, 700, 1500, 2500] {
            std::thread::sleep(Duration::from_millis(ms));
            if let Ok(Some(key)) = wpd.autoplay_key(ids.clone()) {
                if opened.insert(key.clone())
                    && let Ok(exe) = std::env::current_exe()
                {
                    let _ = std::process::Command::new(exe)
                        .args(["--autoplay-phone", &key])
                        .spawn();
                }
                break;
            }
        }
    }
    // SAFETY: cookie was returned above and is revoked exactly once.
    unsafe { CoRevokeClassObject(cookie) }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleanup_matches_path_case_but_not_other_commands() {
        let expected = r#""C:\Apps\Flutto\flutto.exe" --autoplay-drive "%1.""#;
        assert!(same_command(
            r#""c:\apps\Flutto\Flutto.exe" --autoplay-drive "%1.""#,
            expected
        ));
        assert!(!same_command(
            r#""D:\Apps\Flutto\flutto.exe" --autoplay-drive "%1.""#,
            expected
        ));
        assert!(!same_command(
            r#""C:\Apps\Flutto\flutto.exe" --other"#,
            expected
        ));
        assert!(!same_command("flutto.exe", expected));
    }

    #[test]
    fn autoplay_phone_root_stays_in_flutto() {
        use arke_core::takeover::{Route, Target, route_argument};
        let phone = "mtp://s25-ultra-123456/";
        assert_eq!(route(phone, true), Route::Arke(Target::Folder(phone.into())));
        assert_eq!(route(phone, false), route_argument(phone));
        for arg in [r"I:\", "https://example.org", "ms-settings:"] {
            assert_eq!(route(arg, true), route_argument(arg));
        }
    }

    #[test]
    fn autoplay_targets_only() {
        assert_eq!(root(r"E:\."), Some(PathBuf::from(r"E:\")));
        assert_eq!(root("F:."), Some(PathBuf::from(r"F:\")));
        for bad in ["", r"E:\a", r"\\nas\share", "--quit", "mtp://a", "E:.."] {
            assert_eq!(root(bad), None);
        }
        let mut s = Settings::default();
        assert!(s.autoplay_tabs);
        assert_eq!(modes(&s), [false, false]);
        s.autoplay_drives = true;
        s.autoplay_tabs = false;
        let copy: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(copy.autoplay_drives && !copy.autoplay_phones && !copy.autoplay_tabs);
        super::super::AUTOPLAY.set(&mut s, false);
        assert_eq!(modes(&s), [false, false]);
        super::super::AUTOPLAY.set(&mut s, true);
        assert_eq!(modes(&s), [true, false]);
    }
    #[test]
    fn autoplay_restore_is_scoped() -> io::Result<()> {
        let base = RegKey::predef(HKEY_CURRENT_USER);
        let temp = format!(r"Software\FluttoTest-AutoPlay-{}", std::process::id());
        let (sandbox, _) = base.create_subkey(&temp)?;
        let test_machine = sandbox.create_subkey("machine")?.0;
        assert!(metadata(&test_machine, Operation::Check).is_err());
        metadata(&test_machine, Operation::Install)?;
        metadata(&test_machine, Operation::Check)?;
        let drive_label = format!(r"Handlers\{DRIVE}");
        write(&test_machine, &drive_label, "Action", "Open drive in Flutto")?;
        metadata(&test_machine, Operation::Check)?;
        let foreign = rust_i18n::t!("settings.autoplay_drives", locale = "fr");
        write(&test_machine, &drive_label, "Action", &foreign)?;
        metadata(&test_machine, Operation::Check)?;
        metadata(&test_machine, Operation::Remove)?;
        assert!(read(&test_machine.open_subkey(&drive_label)?, "Action")?.is_none());
        assert!(metadata(&test_machine, Operation::Check).is_err());
        handler_metadata(&test_machine, Operation::Install, LEGACY)?;
        assert_eq!(registered(&test_machine)?, LEGACY);
        metadata(&test_machine, Operation::Install)?;
        assert_eq!(registered(&test_machine)?, CURRENT);
        drop(test_machine);
        let drive = format!(r"{ROOT}\{}\StorageOnArrival", EVENTS[0]);
        let phone = format!(r"{ROOT}\{}\WpdDeviceHandler_Test", EVENTS[0]);
        let other = format!(r"{ROOT}\{}\WpdDeviceHandler_Importer", EVENTS[1]);
        let empty = format!(r"{ROOT}\{}\StorageOnArrival", EVENTS[1]);
        write(&sandbox, &drive, "", "MSOpenFolder")?;
        write(&sandbox, &phone, "", "MSWPDShellNamespaceHandler")?;
        write(&sandbox, &other, "", "Importer")?;
        let get = |path: &str| read(&sandbox.open_subkey(path)?, "");
        choices(&sandbox, false, true, CURRENT)?;
        choices(&sandbox, false, true, CURRENT)?;
        assert_eq!(get(&drive)?.as_deref(), Some(DRIVE));
        assert_eq!(get(&phone)?.as_deref(), Some("MSWPDShellNamespaceHandler"));
        choices(&sandbox, true, true, CURRENT)?;
        assert_eq!(get(&phone)?.as_deref(), Some(PHONE));
        assert_eq!(get(&other)?.as_deref(), Some("Importer"));
        write(&sandbox, &phone, "", "NewChoice")?;
        choices(&sandbox, false, false, CURRENT)?;
        choices(&sandbox, true, false, CURRENT)?;
        assert_eq!(get(&drive)?.as_deref(), Some("MSOpenFolder"));
        assert_eq!(get(&empty)?, None);
        assert_eq!(get(&phone)?.as_deref(), Some("NewChoice"));
        drop(sandbox);
        base.delete_subkey_all(temp)
    }
}
