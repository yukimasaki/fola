// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-process Labs controls. Reload only after writes/renames, including atomic editor saves.
use super::options::Options;
use gpui::{App, BorrowAppContext};
use notify::{EventKind, RecursiveMode, Watcher};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Tuning {
    pub(super) options: Options,
    pub(super) demo: Option<Instant>,
    pub(super) revision: u64,
    pub(crate) invalid: bool,
}
impl gpui::Global for Tuning {}

pub(crate) fn file() -> PathBuf {
    crate::labs::directory().join("transfer-animation.toml")
}

pub(crate) fn edit(cx: &mut App) {
    use std::io::Write;
    let path = file();
    let create = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = include_str!("transfer-animation.toml");
        match fs::File::create_new(&path) {
            Ok(mut f) => f.write_all(text.as_bytes()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e),
        }
    };
    if let Err(e) = create() {
        log::warn!("transfer-animation.toml: {e}");
        return;
    }
    #[cfg(windows)]
    if std::process::Command::new("notepad.exe")
        .arg(&path)
        .spawn()
        .is_ok()
    {
        return;
    }
    cx.reveal_path(&path);
}
pub(crate) fn toggle(on: bool, cx: &mut App) {
    cx.default_global::<Tuning>();
    cx.update_global::<Tuning, _>(|s, _| s.demo = on.then(Instant::now));
    cx.set_global(crate::labs::SettingsChanged);
}
pub(crate) fn enabled(cx: &App) -> bool {
    cx.try_global::<Tuning>().is_some_and(|s| s.demo.is_some())
}
fn parse(text: &str) -> Result<Options, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err("empty".into());
    }
    let cfg: Options = toml::from_str(text).map_err(|e| e.to_string())?;
    cfg.valid()
        .then_some(cfg)
        .ok_or_else(|| "out of range".to_owned())
}
fn load(path: &Path) -> Result<Options, String> {
    use std::io::Read;
    match fs::File::open(path) {
        Ok(f) => {
            let mut text = String::new();
            f.take(65537)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            if text.len() > 65536 {
                return Err("too large".into());
            }
            parse(&text)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Options::default()),
        Err(e) => Err(e.to_string()),
    }
}
pub(crate) fn init(cx: &mut App) {
    let path = file();
    let mut state = Tuning::default();
    if bench::prepare(&path) {
        state.demo = Some(Instant::now());
    }
    cx.set_global(state);
    cx.spawn(async move |cx| {
        let (tx, rx) = flume::bounded(1);
        let dir = path.parent().unwrap().to_owned();
        let watch = cx
            .background_executor()
            .spawn(async move {
                fs::create_dir_all(&dir)?;
                let mut w =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        if event.is_ok_and(|e| {
                            !matches!(e.kind, EventKind::Access(_))
                                && e.paths.iter().any(|p| {
                                    p.file_name().is_some_and(|n| {
                                        n.eq_ignore_ascii_case("transfer-animation.toml")
                                    })
                                })
                        }) {
                            let _ = tx.try_send(());
                        }
                    })?;
                w.watch(&dir, RecursiveMode::NonRecursive)?;
                Ok::<_, notify::Error>(w)
            })
            .await;
        if let Err(e) = &watch {
            log::warn!("transfer watcher: {e}");
        }
        loop {
            let p = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { load(&p) })
                .await;
            cx.update(|cx| {
                cx.update_global::<Tuning, _>(|s, _| {
                    s.invalid = result.is_err();
                    match result {
                        Ok(cfg) => {
                            s.options = cfg;
                            s.revision = s.revision.wrapping_add(1);
                        }
                        Err(e) => log::warn!("transfer-animation.toml: {e}"),
                    }
                });
                cx.set_global(crate::labs::SettingsChanged);
            });
            if watch.is_err() || rx.recv_async().await.is_err() {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(90))
                .await;
            while rx.try_recv().is_ok() {}
        }
    })
    .detach();
}

// Opt-in instrumentation for isolated portable runs. No disk writes in the sample interval.
pub(super) mod bench {
    use super::*;
    use std::cell::RefCell;
    struct Run {
        path: PathBuf,
        start: Instant,
        times: Vec<u64>,
    }
    thread_local! { static RUN:RefCell<Option<Run>>=const{RefCell::new(None)}; }
    pub(super) fn prepare(file: &Path) -> bool {
        if std::env::var_os("FLUTTO_TRANSFER_BENCH").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return false;
        }
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let Some(dir) = exe.parent() else {
            return false;
        };
        if !dir.join("portable.txt").is_file() || !file.starts_with(dir.join("data")) {
            return false;
        }
        RUN.with_borrow_mut(|v| {
            *v = Some(Run {
                path: dir.join("frames.csv"),
                start: Instant::now(),
                times: Vec::with_capacity(2000),
            })
        });
        true
    }
    pub(in crate::tab_transfer) fn sample(cx: &App) {
        RUN.with_borrow_mut(|v| {
            let Some(run) = v else {
                return;
            };
            let us = run.start.elapsed().as_micros() as u64;
            if us < 2_000_000 {
                return;
            }
            if us < 12_000_000 {
                run.times.push(us);
                return;
            }
            if let Some(done) = v.take() {
                cx.background_executor()
                    .spawn(async move {
                        let text = done
                            .times
                            .iter()
                            .map(u64::to_string)
                            .collect::<Vec<_>>()
                            .join("\n");
                        let _ = fs::write(done.path, text);
                    })
                    .detach();
            }
        });
    }
}

#[test]
fn file_roundtrip_and_bounds() {
    assert_eq!(
        parse(include_str!("transfer-animation.toml")).unwrap(),
        Options::default()
    );
    let cfg = Options::default();
    assert_eq!(parse(&toml::to_string_pretty(&cfg).unwrap()).unwrap(), cfg);
    assert_eq!(parse("[animation]\nfps=45").unwrap().animation.fps, 45);
    for invalid in [
        "",
        "[animation]\nfps=0",
        "[water]\nopacity=nan",
        "[rain]\ncount=300",
        "[steam]\nsegments=1",
        "[steam]\nsped=2",
    ] {
        assert!(parse(invalid).is_err());
    }
}
