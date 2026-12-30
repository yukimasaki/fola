// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Common dialog transport. Only the helper owns the foreign HWND. A lost
//! connection or failed workspace creation returns control to Windows.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[cfg(windows)]
pub(crate) mod native;
#[derive(Serialize, Deserialize, Debug)]
pub(crate) struct Dialog {
    pub caller: String,
    pub save: bool,
    pub folders: bool,
    pub button: String,
    pub types: Vec<String>,
    pub index: usize,
    pub folder: PathBuf,
    pub name: String,
}
impl Dialog {
    pub(crate) fn place_key(&self) -> String {
        if self.folders {
            format!("{}:folder", self.caller)
        } else {
            self.caller.clone()
        }
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) enum Command {
    Start(u32, String),
    Ready(u64),
    Native(u64),
    Cancel(u64),
    Choose(u64, String, usize),
    Folders(Vec<PathBuf>),
    Stop,
}
pub(crate) struct Request {
    pub dialog: Dialog,
    pub id: u64,
    pub tx: flume::Sender<Command>,
}
impl Request {
    // External dialogs are numbered from one by the dialog host. A local
    // request has its own channel, no native owner and no interception.
    pub(crate) fn profile_import() -> (Self, flume::Receiver<Command>) {
        let (tx, rx) = flume::unbounded();
        (
            Self {
                id: 0,
                tx,
                dialog: Dialog {
                    caller: "flutto:profile-import".into(),
                    save: false,
                    folders: false,
                    button: rust_i18n::t!("profile.open").into_owned(),
                    types: vec![format!(
                        "Flutto {} (*.fluttoprofile;*.isarkprofile)",
                        rust_i18n::t!("plugins.profiles")
                    )],
                    index: 0,
                    folder: PathBuf::new(),
                    name: String::new(),
                },
            },
            rx,
        )
    }

    #[cfg(windows)]
    pub(crate) fn local(
        pick: &crate::shell::PickRequest,
        multiple: bool,
    ) -> (Self, flume::Receiver<Command>) {
        let (mut request, rx) = Self::profile_import();
        let scope = if multiple { "many" } else { "single" };
        request.dialog.caller = format!("flutto:{scope}:{}", pick.title);
        request.dialog.folders = pick.folders;
        request.dialog.folder = pick.folder.clone().unwrap_or_default();
        request.dialog.types = if pick.folders {
            vec![]
        } else {
            vec![format!("{} ({})", pick.filter_name, pick.patterns)]
        };
        (request, rx)
    }

    pub(crate) fn is_profile_import(&self) -> bool {
        self.id == 0 && self.dialog.caller == "flutto:profile-import"
    }

    pub(crate) fn multiple_folders(&self) -> bool {
        self.id == 0 && self.dialog.folders && self.dialog.caller.starts_with("flutto:many:")
    }
    pub(crate) fn caption(&self) -> &str {
        if self.id != 0 {
            return &self.dialog.caller;
        }
        self.dialog.caller.splitn(3, ':').nth(2).unwrap_or("Flutto")
    }
    pub(crate) fn valid_import(&self, paths: &[PathBuf]) -> bool {
        if self.id != 0 {
            return true;
        }
        if paths.is_empty() || (!self.multiple_folders() && paths.len() != 1) {
            return false;
        }
        paths.iter().all(|path| {
            if !path.is_absolute()
                || path.to_str().is_none()
                || arke_core::archive_path::in_archive(path)
                || arke_core::site::off_disk(path)
            {
                return false;
            }
            self.dialog.folders
                || self
                    .dialog
                    .types
                    .first()
                    .and_then(|s| s.rsplit_once('('))
                    .is_some_and(|(_, patterns)| {
                        patterns.trim_end_matches(')').split(';').any(|pattern| {
                            matches!(pattern, "*" | "*.*")
                                || pattern.strip_prefix("*.").is_some_and(|ext| {
                                    path.extension()
                                        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
                                })
                        })
                    })
        })
    }
}

#[cfg(windows)]
#[test]
fn profile_picker_requires_one_backup_and_prefers_explicit_cancel() {
    let (req, rx) = Request::profile_import();
    let path = PathBuf::from(r"C:\Données\backup.FLUTTOPROFILE");
    assert!(req.valid_import(std::slice::from_ref(&path)));
    assert!(req.valid_import(&[path.with_extension("isarkprofile")]));
    assert!(!req.valid_import(&[path.clone(), path]));
    assert!(!req.valid_import(&[PathBuf::from(r"C:\Données\example.zip")]));
    assert!(!req.valid_import(&[PathBuf::from("relative.fluttoprofile")]));
    assert!(!req.valid_import(&[]));
    req.tx.send(Command::Cancel(req.id)).unwrap();
    drop(req);
    assert!(matches!(rx.recv().unwrap(), Command::Cancel(0)));
}

impl Drop for Request {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Native(self.id));
    }
}
pub(crate) fn excluded(name: &str, list: &str) -> bool {
    list.split([',', ';', '、', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|s| s.eq_ignore_ascii_case(name) || format!("{s}.exe").eq_ignore_ascii_case(name))
}
#[cfg(windows)]
pub(crate) fn follow(
    store: &gpui::Entity<crate::settings::SettingsStore>,
    services: crate::explorer::Services,
    cx: &mut gpui::App,
) {
    use std::{
        io::{BufRead, BufReader, Write},
        os::windows::process::CommandExt,
        process::{Command as Process, Stdio},
    };

    if cfg!(test) {
        return;
    }
    let mut active: Option<(String, flume::Sender<Command>)> = None;
    let mut sync = move |entity: &gpui::Entity<crate::settings::SettingsStore>,
                         cx: &mut gpui::App| {
        let store = entity.read(cx);
        if !store.loaded {
            return;
        }
        let enabled = super::PICKER.active_here(&store.settings);
        let list = &store.settings.picker_exclude;
        if active
            .as_ref()
            .is_some_and(|(old, tx)| enabled && old == list && !tx.is_disconnected())
        {
            return;
        }
        if let Some((_, tx)) = active.take() {
            let _ = tx.send(Command::Stop);
        }
        if !enabled {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Ok(mut child) = Process::new(exe)
            .arg("--flutto-dialog-host")
            .arg(crate::platform::paths::profile_id())
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
        else {
            return;
        };
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (tx, rx) = flume::unbounded();
        let (events, stream) = flume::unbounded();
        let _ = tx.send(Command::Start(std::process::id(), list.clone()));
        active = Some((list.clone(), tx.clone()));
        std::thread::spawn(move || {
            while let Ok(cmd) = rx.recv() {
                if serde_json::to_writer(&mut input, &cmd).is_err()
                    || input.write_all(b"\n").is_err()
                    || input.flush().is_err()
                    || matches!(cmd, Command::Stop)
                {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let Ok(msg) = serde_json::from_str::<(u64, Option<Dialog>)>(&line) else {
                    break;
                };
                if events.send(msg).is_err() {
                    break;
                }
            }
            drop(events);
            let _ = child.wait();
        });
        let services = services.clone();
        cx.spawn(async move |cx| {
            let mut current: Option<gpui::WindowHandle<crate::workspace::Workspace>> = None;
            while let Ok((id, dialog)) = stream.recv_async().await {
                cx.update(|cx| {
                    if let Some(handle) = current.take() {
                        let _ = handle.update(cx, |_, win, _| win.remove_window());
                    }
                    if let Some(dialog) = dialog {
                        let req = Request {
                            id,
                            dialog,
                            tx: tx.clone(),
                        };
                        current = crate::app_windows::open_picker(cx, &services, req);
                        if current.is_some() {
                            let _ = tx.send(Command::Ready(id));
                        }
                    }
                });
            }
            let _ = tx.send(Command::Stop);
            if let Some(handle) = current {
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, win, _| win.remove_window());
                });
            }
        })
        .detach();
    };
    sync(store, cx);
    cx.observe(store, move |s, cx| sync(&s, cx)).detach();
}
#[test]
fn exact_exclusions() {
    assert!(excluded("test.exe", " Abc.exe; TEST "));
    assert!(!excluded("newtest.exe", "test.exe"));
}

#[cfg(windows)]
#[test]
fn only_internal_multi_folder_requests_accept_several_directories() {
    let pick = crate::shell::PickRequest {
        folders: true,
        ..Default::default()
    };
    let paths = [
        PathBuf::from(r"C:\two words"),
        PathBuf::from(r"\\server\share\docs"),
    ];
    assert!(Request::local(&pick, true).0.valid_import(&paths));
    assert!(!Request::local(&pick, false).0.valid_import(&paths));
    assert!(
        !Request::local(&pick, true)
            .0
            .valid_import(&[PathBuf::from("relative")])
    );
}
#[cfg(windows)]
#[test]
fn favorite_icon_is_a_separate_single_file_request() {
    let (req, _rx) = Request::local(
        &crate::shell::PickRequest {
            folders: false,
            title: String::new(),
            filter_name: "Icons".into(),
            patterns: crate::media::chosen::PATTERNS.into(),
            folder: Some(PathBuf::from(r"C:\icons")),
        },
        false,
    );
    assert!(req.valid_import(&[PathBuf::from(r"C:\icons\app.EXE")]));
    assert!(!req.valid_import(&[PathBuf::from(r"C:\icons\bad.txt")]));
    let path = PathBuf::from(r"C:\icons\a.ico");
    assert!(req.valid_import(std::slice::from_ref(&path)));
    assert!(!req.valid_import(&[path.with_extension("isarkprofile")]));
    assert!(!req.valid_import(&[path.clone(), path]));
    assert!(!req.is_profile_import());
    assert_ne!(
        req.dialog.place_key(),
        Request::profile_import().0.dialog.place_key()
    );
}
