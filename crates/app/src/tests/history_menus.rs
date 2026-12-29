// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! History menus use native Arke state even when the Windows Recent list is empty.
use super::*;
use crate::settings::{SettingsStore, TabLayout};
use gpui::{Modifiers, px};
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}
#[gpui::test]
#[cfg(windows)]
fn menus_and_hover(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![file("unchanged.txt", 50)]);
    fs.insert_dir(r"C:\b", vec![file("video.mp4", 500000)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\a");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a"));
    cx.update(|window, cx| {
        window.activate_window();
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.state.remember(Path::new(r"C:\b"),true);
            store.update(
                |s| {
                    s.tab_layout = TabLayout::Horizontal;
                    s.search_history = false;

                },
                cx,
            )
        });
    });
    cx.simulate_resize(gpui::size(px(1350.), px(750.)));
    let movie = PathBuf::from(r"C:\b\video.mp4");
    view.update(cx, |v, cx| v.open_file_elsewhere(movie.clone(), cx));
    wait_until(cx, &view, "open", |_| shell.opened.lock().len() == 1);
    cx.dispatch_action(crate::workspace::FileHistory);
    cx.run_until_parked();
    assert!(cx.debug_bounds("history-entry-0").is_some());
    cx.simulate_keystrokes("home escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("history-panel").is_none());
    click(cx, "history-files");
    let row = cx
        .debug_bounds("history-entry-0")
        .expect("recent file")
        .center();
    cx.simulate_mouse_move(row, None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(700));
    wait_until(cx, &view, "hover", |v| v.quick_look.open);
    super::hover_folders::center(cx, "hover-preview");
    let popup = cx.debug_bounds("hover-preview").unwrap();
    assert!(!popup.contains(&row), "popup {popup:?} conceals {row:?}");

    assert!(view.update(cx, |v, cx| {
        v.preview.read(cx).shown().is_some_and(|p| p.path == movie)
    }));
    click(cx, "history-entry-0");
    assert!(
        cx.debug_bounds("history-panel").is_none(),
        "click did not dismiss"
    );
    wait_until(cx, &view, "open from history", |_| {
        shell.opened.lock().len() == 2
    });
    cx.update(|_, cx| {
        let s = &SettingsStore::global(cx).read(cx).settings;
        assert_eq!(s.history_files, vec![movie]);
    });
    cx.dispatch_action(crate::workspace::FolderHistory);
    cx.run_until_parked();
    cx.simulate_keystrokes("home enter");
    wait_until(cx, &view, "history folder", loaded(r"C:\b"));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.duplicate_tab(0, window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.close_tab(1, window, cx)));
    cx.run_until_parked();
    click(cx, "history-tabs");
    click(cx, "history-entry-0");
    assert_eq!(ws.update(cx, |w, cx| tab_paths(w, cx).len()), 2);
    click(cx, "history-files");
    click(cx, "history-remove-0");
    assert!(cx.update(|_, cx| {
        SettingsStore::global(cx)
            .read(cx)
            .settings
            .history_files
            .is_empty()
    }));
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("history-panel").is_none());
}

#[gpui::test]
#[cfg(windows)]
fn history_saved_locally_and_available_from_home(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![file("item.txt", 50)]);
    fs.insert_dir(r"C:\b", vec![file("second.mp4", 500000)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\a");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a"));
    cx.update(|window, cx| {
        window.activate_window();
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |s| {
                    s.tab_layout = TabLayout::Horizontal;
                    s.multi_row_tabs = true;
                },
                cx,
            )
        });
        ws.update(cx, |w, cx| w.duplicate_tab(0, window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.close_tab(1, window, cx)));
    let movie = PathBuf::from(r"C:\b\second.mp4");
    cx.update(|_, cx| {
        use crate::search_history::SearchHistory;
        use crate::settings::Settings;
        SearchHistory::record(&movie, false, cx);
        SearchHistory::record(&movie, false, cx);
        let store = SettingsStore::global(cx);
        let s = &store.read(cx).settings;
        let saved: Settings = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
        assert_eq!(saved.history_files, vec![movie.clone()]);
        assert!(saved.history_file_times[&movie] > 0);
        assert_eq!(saved.history_file_times.len(), 1);
        assert_eq!(saved.history_tabs.len(), 1);
        let exported = String::from_utf8(crate::settings::export_json(s).unwrap()).unwrap();
        assert!(!exported.contains("history_file_times"));
        assert!(!exported.contains("history_files") && !exported.contains("history_tabs"));
    });
    cx.simulate_resize(gpui::size(px(1080.), px(750.)));
    open_home(cx, false);
    cx.run_until_parked();
    click(cx, "history-files");
    let row = cx.debug_bounds("history-entry-0").unwrap().center();
    cx.simulate_mouse_move(row, None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(700));
    wait_until(cx, &view, "hover on home", |v| v.quick_look.open);
    super::hover_folders::center(cx, "hover-preview");
    assert!(!cx.debug_bounds("hover-preview").unwrap().contains(&row));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("hover-preview").is_none());
    cx.update(|_, cx| {
        let store = SettingsStore::global(cx);
        store.update(cx, |s, cx| {
            s.update(|s| crate::plugins::HISTORY.set(s, false), cx)
        });
        crate::search_history::SearchHistory::record(Path::new(r"C:\a\item.txt"), false, cx);
        assert_eq!(store.read(cx).settings.history_files, vec![movie]);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("history-files").is_none());
}

#[gpui::test]
#[cfg(windows)]
fn folder_history_cascades_and_save_dialog(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![file("test.txt", 20)]);
    fs.insert_dir(r"C:\b", vec![file("child.txt", 42)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\a");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a"));
    cx.update(|window, cx| {
        window.activate_window();
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.state.remember(Path::new(r"C:\b"),true);
            store.update(
                |s| {
                    s.hover_folders = true;
                    s.hover_enabled = true;
                    s.hover_delay_ms = 100;

                },
                cx,
            )
        });
    });
    cx.simulate_resize(gpui::size(px(1350.), px(750.)));
    click(cx, "history-folders");
    let row = cx.debug_bounds("history-entry-0").unwrap().center();
    cx.simulate_mouse_move(row, None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    let start = std::time::Instant::now();
    while cx.debug_bounds("cascade-menu-0").is_none() {
        cx.run_until_parked();
        assert!(start.elapsed() < std::time::Duration::from_secs(4));
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    cx.run_until_parked();
    assert!(!cx.debug_bounds("cascade-menu-0").unwrap().contains(&row));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.path = Some(temp.path().join("settings.json"));
            s.mark_loaded(cx);
        });
        crate::text_input::bind_keys(cx);
    });
    cx.run_until_parked();
    cx.dispatch_action(crate::workspace::SaveTabState);
    cx.run_until_parked();
    assert!(cx.debug_bounds("book-dialog").is_some());
    cx.simulate_keystrokes("enter");
    let start = std::time::Instant::now();
    while !temp.path().join("tab-history.json").is_file() {
        cx.run_until_parked();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(4),
            "manual save"
        );
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.dispatch_action(crate::workspace::RestoreTabState);
    cx.run_until_parked();
    assert!(cx.debug_bounds("book-dialog").is_some());

    let start = std::time::Instant::now();
    while cx.debug_bounds("book-open-0").is_none() {
        cx.run_until_parked();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(4),
            "manual restore list"
        );
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    let item = cx.debug_bounds("book-open-0").unwrap().center();
    cx.simulate_mouse_move(item, None, Modifiers::none());
    cx.run_until_parked();
    click(cx, "book-tab-1");
    assert_eq!(
        ws.update(cx, |ws, cx| ws.session_snapshot(cx).tabs.len()),
        2
    );
    cx.dispatch_action(crate::workspace::RestoreTabState);
    let start = std::time::Instant::now();
    while cx.debug_bounds("clear-manual").is_none() {
        cx.run_until_parked();
        assert!(start.elapsed() < std::time::Duration::from_secs(4), "clear manual saves");
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    click(cx, "clear-manual");
    click(cx, "close-book");
    assert!(cx.debug_bounds("book-open-0").is_some());
    click(cx, "clear-manual");
    click(cx, "confirm-clear-manual");
    while cx.debug_bounds("book-open-0").is_some() {
        cx.run_until_parked();
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "save removed");
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    assert_eq!(ws.update(cx, |ws, cx| ws.session_snapshot(cx).tabs.len()), 2);
}
