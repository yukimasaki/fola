// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests for the files Arke keeps for the user (`json_store.rs`, `settings.rs`) while another
//! program holds them: nothing in them is lost.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt as _;

use super::*;
use crate::folder_views::{FolderView, FolderViewStore, Picked};
use crate::json_store;
use crate::saved_workspaces::WorkspaceStore;
use crate::search_history::SearchHistory;
use crate::settings::SettingsStore;
use crate::shelf::ShelfStore;

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

/// Opens the file at `path` as a program that shares it with no one does.
fn hold(path: &Path) -> File {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

/// Runs the app until `done`, which what happens on a thread of its own brings about.
fn run_until(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cx.update(&mut done) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn holds(path: &Path, text: &str) -> bool {
    std::fs::read_to_string(path).is_ok_and(|found| found.contains(text))
}

/// Adds something called `new` to the shelf and the folder views.
fn add_new(cx: &mut App) {
    ShelfStore::global(cx).update(cx, |s, cx| s.add([(p(r"C:\new.txt"), false)], cx));
    FolderViewStore::global(cx).update(cx, |s, cx| {
        let view = FolderView {
            view: crate::explorer::ViewMode::Icons,
            icons: crate::explorer::IconSize::default(),
            column: SortColumn::Name,
            ascending: true,
            then: std::array::from_fn(|_| None),
            picked: Picked::default(),
        };
        s.record(Path::new(r"C:\new"), view, cx);
    });
}

/// Every list another program holds at the start is read once it can be, and what changed
/// meanwhile is added to it.
#[gpui::test]
fn lists_held_at_the_start_keep_what_they_had(cx: &mut TestAppContext) {
    // The files are read on real threads.
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (
            "shelf.json",
            r#"{"version": 1, "items": [{"path": "C:\\old.txt"}]}"#,
        ),
        (
            "folder_views.json",
            r#"{"version": 1, "folders": [{"path": "C:\\old", "view": "icons", "sort_by": "name"}]}"#,
        ),
        (
            "workspaces.json",
            r#"{"version": 2, "workspaces": [{"name": "old", "tabs": [{"panes": ["C:\\a"]}]}]}"#,
        ),
        (
            "search_history.json",
            r#"{"version": 1, "items": [{"path": "C:\\old.txt", "weight": 1.0, "last": 4102444800}]}"#,
        ),
    ]
    .map(|(name, json)| {
        let path = dir.path().join(name);
        std::fs::write(&path, json).unwrap();
        (path, json)
    });
    let held = files.each_ref().map(|(path, _)| hold(path));
    let [shelf, views, workspaces, history] = files.each_ref().map(|(path, _)| Some(path.clone()));
    cx.update(|cx| {
        ShelfStore::init(shelf, cx);
        FolderViewStore::init(views, cx);
        add_new(cx);
        WorkspaceStore::init(workspaces, cx).update(cx, |s, cx| {
            let tabs = serde_json::json!([{"panes": ["C:\\a"]}]);
            let tabs = serde_json::from_value(tabs).unwrap();
            s.update(|w| w.save("new", tabs, 0), cx).unwrap();
        });
        SearchHistory::init(history, cx);
        SearchHistory::record(Path::new(r"C:\new.txt"), false, cx);
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    drop(held);
    for (path, before) in &files {
        assert_eq!(std::fs::read_to_string(path).unwrap(), *before);
    }
    for (path, _) in &files {
        run_until(cx, &format!("{} written", path.display()), |cx| {
            json_store::save_all(cx);
            holds(path, "new")
        });
        assert!(holds(path, "old"), "{} lost what it had", path.display());
    }
}

/// A change made right before Arke quits is in the files when it is gone.
#[gpui::test]
fn a_change_right_before_quitting_is_written(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let shelf = dir.path().join("shelf.json");
    let views = dir.path().join("folder_views.json");
    let written = shelf.clone();
    let shelf_store = cx.update(|cx| {
        FolderViewStore::init(Some(views.clone()), cx);
        ShelfStore::init(Some(shelf.clone()), cx)
    });
    // Written, so it was read.
    shelf_store.update(cx, |s, cx| s.add([(p(r"C:\first.txt"), false)], cx));
    run_until(cx, "both were read", |cx| {
        holds(&written, "first") && FolderViewStore::get(cx).is_some_and(FolderViewStore::loaded)
    });
    cx.update(add_new);
    cx.quit();
    // Quitting waits for the writing threads, but not under a test's clock.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(holds(&shelf, "new.txt") && holds(&views, "new")) {
        assert!(Instant::now() < deadline, "never written");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(holds(&shelf, "first.txt"));
}

/// A settings file another program holds at the start: the windows say that nothing is saved,
/// a change doesn't touch the file, not even one Arke makes by itself, and the user's settings are
/// used once it can be read.
#[gpui::test]
fn settings_held_at_the_start_are_used_later_and_never_lost(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let saved = r#"{"version": 4, "show_hidden": true, "pinned": ["C:\\mine"]}"#;
    std::fs::write(&path, saved).unwrap();
    let held = hold(&path);
    let store = cx.update(|cx| SettingsStore::init(Some(path.clone()), cx));
    run_until(cx, "the note", |cx| store.read(cx).unsaved_note);
    store.update(cx, |s, cx| {
        assert!(!s.loaded && !s.first_run && !s.settings.show_hidden);
        s.update(|st| st.whats_new_seen = Some("0.15.0".into()), cx);
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    drop(held);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    run_until(cx, "the settings were read", |cx| {
        crate::session_state::save_soon(cx);
        store.read(cx).loaded
    });
    store.update(cx, |s, cx| {
        assert!(!s.unsaved_note && !s.first_run && s.settings.show_hidden);
        s.update(|st| st.show_extensions = !st.show_extensions, cx);
    });
    run_until(cx, "the next change is written", |_| {
        holds(&path, "show_extensions")
    });
    assert!(holds(&path, r"C:\\mine"));
}

#[gpui::test]
fn independent_folder_saves_and_rapid_edits(cx: &mut TestAppContext) {
    use crate::folder_options::FolderOptions;
    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");
    let vp = tmp.path().join("folder_views.json");
    let initial = r#"{"version":4,"show_extensions":true,"remember_folder_views":false}"#;
    std::fs::write(&path, initial).unwrap();
    let entity =
        cx.update(|cx| SettingsStore::init_profile(Some(path.clone()), Some(vp.clone()), cx));
    run_until(cx, "paired reads", |cx| entity.read(cx).loaded);
    entity.update(cx, |store, cx| {
        for i in 0..101 {
            store.update(
                |s| {
                    s.set_folder_options(
                        r"c:\a".into(),
                        FolderOptions {
                            extensions: Some(i % 2 == 0),
                            descendants: true,
                            ..Default::default()
                        },
                    )
                },
                cx,
            );
        }
    });
    run_until(cx, "last choice written", |_| holds(&vp, "extensions"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    assert_eq!(
        crate::folder_views::peek_file(&vp)
            .options
            .get(r"c:\a")
            .extensions,
        Some(true)
    );
    let saved = std::fs::metadata(&vp).unwrap().modified().unwrap();
    entity.update(cx, |store, cx| {
        store.update(|s| s.show_extensions = false, cx)
    });
    run_until(cx, "global saved", |_| {
        holds(&path, r#""show_extensions": false"#)
    });
    assert_eq!(saved, std::fs::metadata(&vp).unwrap().modified().unwrap());
    assert!(!holds(&path, "folder_options"));
    cx.update(|cx| FolderViewStore::global(cx).update(cx, |store, cx| store.clear(cx)));
    entity.update(cx, |store, cx| {
        store.update(
            |s| {
                s.set_folder_options(
                    r"c:\b".into(),
                    FolderOptions {
                        markers: Some(0),
                        ..Default::default()
                    },
                )
            },
            cx,
        )
    });
    cx.quit();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !holds(&vp, "markers") {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let rules = crate::folder_views::peek_file(&vp).options;
    assert_eq!(rules.iter().count(), 2);
    assert_eq!(rules.get(r"c:\b").markers, Some(0));
}

#[gpui::test]
fn damaged_reference_preserves_all_30000_entries_on_change_and_quit(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("folder_views.json");
    let global = dir.path().join("settings.json");
    let names: Vec<_> = (0..30000).map(|i| format!("dir{i}")).collect();
    let mut ids = vec![0; names.len()];
    ids[214] = 1;
    let input = serde_json::to_vec(&serde_json::json!({
        "version":1, "folders":[], "options":{
            "format":2, "fields":["tree"], "rules":[[1]],
            "groups":[["\\\\offline\\share\\", names, ids]]
        }
    }))
    .unwrap();
    std::fs::write(&file, &input).unwrap();
    std::fs::write(&global, r#"{"version":4,"show_extensions":false}"#).unwrap();
    let settings =
        cx.update(|cx| SettingsStore::init_profile(Some(global.clone()), Some(file.clone()), cx));
    run_until(cx, "read", |cx| settings.read(cx).loaded);
    settings.update(cx, |store, cx| {
        assert!(store.save_notices.message().is_some());
        assert!(!store.import_blocked(), "a protected views file is independent");
        store.save_notices.dismiss();
        store.update(|s| s.show_extensions = true, cx);
    });
    cx.update(|cx| {
        FolderViewStore::global(cx).update(cx, |s, cx| s.clear(cx));
        json_store::save_all(cx);
    });
    run_until(cx, "independent settings save", |_| {
        holds(&global, r#""show_extensions": true"#)
    });
    cx.quit();
    assert_eq!(std::fs::read(&file).unwrap(), input);
}

#[gpui::test]
fn interrupted_migration_never_drops_source_on_later_save(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");
    let vp = tmp.path().join("folder_views.json");
    let source = br#"{"version":4,"folder_options":{"C:\\Old":{"hidden":true}}}"#;
    let dest = br#"{"version":9,"folders":[],"future":true}"#;
    std::fs::write(&path, source).unwrap();
    std::fs::write(&vp, dest).unwrap();
    let settings =
        cx.update(|cx| SettingsStore::init_profile(Some(path.clone()), Some(vp.clone()), cx));
    run_until(cx, "merge for display", |cx| settings.read(cx).loaded);
    settings.update(cx, |s, cx| {
        assert!(s.save_notices.message().is_some());
        assert_eq!(s.settings.local_options(r"c:\old").hidden, Some(true));
        s.update(|st| st.show_extensions = !st.show_extensions, cx);
    });
    cx.update(|cx| FolderViewStore::global(cx).update(cx, |s, cx| s.clear(cx)));
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.quit();
    assert_eq!(std::fs::read(path).unwrap(), source);
    assert_eq!(std::fs::read(vp).unwrap(), dest);
}

#[gpui::test]
fn folder_write_failure_clears_after_successful_retry(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("folder_views.json");
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"version":4}"#).unwrap();
    std::fs::write(&vp, r#"{"version":1,"folders":[]}"#).unwrap();
    let settings = cx.update(|cx| SettingsStore::init_profile(Some(path), Some(vp.clone()), cx));
    run_until(cx, "read", |cx| settings.read(cx).loaded);
    let lock = hold(&vp);
    cx.update(|cx| FolderViewStore::global(cx).update(cx, |s, cx| s.clear(cx)));
    run_until(cx, "save error", |cx| {
        settings.read(cx).save_notices.message().is_some()
    });
    drop(lock);
    cx.update(json_store::save_all);
    run_until(cx, "retry", |cx| {
        settings.read(cx).save_notices.message().is_none()
    });
    assert!(!json_store::take_failed_exit(&vp));
}

#[gpui::test]
fn headless_profile_keeps_both_failure_flags_until_shown(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    let views = dir.path().join("folder_views.json");
    for p in [&settings, &views] {
        json_store::mark_failed_exit(p);
    }
    let store = cx.update(|cx| SettingsStore::init_profile(
        Some(settings.clone()), Some(views.clone()), cx,
    ));
    run_until(cx, "headless load", |cx| store.read(cx).loaded);
    assert!(store.read_with(cx, |s, _| s.save_notices.awaiting_display()));
    cx.quit();
    for p in [&settings, &views] {
        assert!(json_store::has_failed_exit(p));
    }
}
