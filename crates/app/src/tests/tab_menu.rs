// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests for the tab menu's closing rows (#457, #440), naming a pinned tab, and the tabs
//! keeping their widths while several are closed with the mouse (#488): `workspace/tabs.rs`,
//! `workspace/tab_rename.rs`, `workspace/tabstrip.rs`.

use gpui::{Modifiers, MouseButton, point, px, size};

use super::*;
use crate::settings::{Session, SessionTab, SettingsStore, TabLayout};

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

fn folders(paths: &[&str]) -> Arc<FakeFs> {
    let fs = FakeFs::new();
    for path in paths {
        fs.insert_many(*path, 1);
    }
    fs
}

/// A window on `dirs[0]` with a tab on each of the other folders after it, the last one shown.
/// Folders may be spelled differently from each other (`C:\Work`, `c:\work`): each is its own
/// folder in the fake file system.
fn window<'a>(
    cx: &'a mut TestAppContext,
    dirs: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = setup_workspace(cx, folders(dirs), dirs[0]);
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "the first folder", loaded(dirs[0]));
    for path in &dirs[1..] {
        ws.update_in(cx, |ws, window, cx| {
            let at = ws.tab_views().count();
            ws.open_tab(p(path), at, true, window, cx);
        });
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        wait_until(cx, &view, path, loaded(path));
    }
    (ws, cx)
}

fn layout(cx: &mut VisualTestContext, layout: TabLayout) {
    cx.update(|_, cx| {
        SettingsStore::global(cx)
            .update(cx, |s, cx| s.update(move |st| st.tab_layout = layout, cx));
    });
    cx.run_until_parked();
}

/// The folder of each tab, as written.
fn shown(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.update(cx, |ws, cx| {
        tab_paths(ws, cx)
            .into_iter()
            .map(|path| path.expect("a folder").display().to_string())
            .collect()
    })
}

/// The name each tab was given, as the session saves it.
fn given_names(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    ws.update(cx, |ws, cx| {
        ws.session_snapshot(cx)
            .tabs
            .into_iter()
            .map(|t| t.name)
            .collect()
    })
}

/// Tab `ix`'s menu rows, read and closed again.
fn menu(cx: &mut VisualTestContext, ix: usize) -> Vec<String> {
    let labels = side_menus::tab_menu_labels(cx, ix);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    labels
}

fn more(cx: &mut VisualTestContext, ix: usize) -> Vec<String> {
    let rows = side_menus::tab_menu_labels(cx, ix);
    let i = rows
        .iter()
        .position(|s| s == &*t!("xt.more_close"))
        .unwrap();
    side_menus::hover_row(cx, i, std::time::Duration::from_millis(600));
    side_menus::labels(cx).unwrap()
}
fn dismiss(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}
fn pin(ws: &Entity<Workspace>, cx: &mut VisualTestContext, ix: usize) {
    ws.update(cx, |ws, cx| ws.toggle_pin(ix, cx));
    cx.run_until_parked();
}

/// "Close tabs to the right" says "below" in the vertical list, closes the tabs after the one
/// asked, and is not offered where there is nothing after it (#457).
#[gpui::test]
fn close_tabs_to_the_right_closes_what_follows(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c", r"C:\d"]);
    let right = format!("{} (2)", t!("sidebar.close_tabs_right"));
    let below = format!("{} (2)", t!("sidebar.close_tabs_below"));

    layout(cx, TabLayout::Horizontal);
    let labels = more(cx, 1);
    assert!(
        labels.contains(&right) && !labels.contains(&below),
        "{labels:?}"
    );
    dismiss(cx);
    assert!(
        !more(cx, 3).contains(&right),
        "nothing is after the last tab"
    );

    dismiss(cx);
    layout(cx, TabLayout::Vertical);
    let labels = more(cx, 1);
    assert!(
        labels.contains(&below) && !labels.contains(&right),
        "{labels:?}"
    );
    side_menus::pick(cx, &below);
    assert_eq!(shown(&ws, cx), [r"C:\a", r"C:\b"]);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 1, "the tab asked stays");
}

/// The tabs closed to the right are brought back by Ctrl+Shift+T, and the pinned ones after the
/// tab asked (it is pinned too) stay: "Close other tabs" spares pinned tabs and so do these.
#[gpui::test]
fn closing_to_the_right_spares_pinned_tabs(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c", r"C:\d"]);
    // c, then d: pinned tabs go first, so the order is c, d, a, b.
    pin(&ws, cx, 2);
    pin(&ws, cx, 3);
    assert_eq!(shown(&ws, cx), [r"C:\c", r"C:\d", r"C:\a", r"C:\b"]);

    layout(cx, TabLayout::Horizontal);
    more(cx, 0);
    side_menus::pick(cx, &format!("{} (2)", t!("sidebar.close_tabs_right")));
    assert_eq!(
        shown(&ws, cx),
        [r"C:\c", r"C:\d"],
        "the pinned tab after it stays"
    );
    assert_eq!(ws.update(cx, |ws, cx| pinned_tabs(ws, cx)), [true, true]);

    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    assert_eq!(shown(&ws, cx).len(), 4, "both tabs come back together");
}

/// "Close duplicate tabs" closes the tabs on a folder an earlier tab shows, whatever the spelling
/// of its path, keeping the first of each (#440). It is only offered where it would close one.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows folder names ignore case")]
fn close_duplicate_tabs_keeps_the_first_of_each_folder(cx: &mut TestAppContext) {
    let (ws, cx) = window(
        cx,
        &[r"C:\Work", r"C:\Other", r"c:\work", r"C:\Solo", r"C:\WORK"],
    );
    let dups = format!("{} (2)", t!("sidebar.close_duplicate_tabs"));
    ws.update_in(cx, |ws, window, cx| ws.activate(1, window, cx));
    assert!(more(cx, 1).contains(&dups));
    side_menus::pick(cx, &dups);
    assert_eq!(shown(&ws, cx), [r"C:\Work", r"C:\Other", r"C:\Solo"]);
    assert!(
        !more(cx, 0).contains(&dups),
        "no duplicates left: no such row"
    );
}

/// The active tab stays even when an earlier tab shows the same folder; that one closes instead.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows folder names ignore case")]
fn close_duplicate_tabs_keeps_the_active_one(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\Work", r"C:\Other", r"c:\work"]);
    // The last tab (c:\work) is the active one.
    assert_eq!(ws.update(cx, |ws, _| ws.active), 2);
    ws.update_in(cx, Workspace::close_duplicate_tabs);
    cx.run_until_parked();
    assert_eq!(shown(&ws, cx), [r"C:\Other", r"c:\work"]);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 1, "still the active tab");
}

/// A pinned tab is never closed as a duplicate, and an unpinned tab on its folder is.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows folder names ignore case")]
fn close_duplicate_tabs_spares_pinned_tabs(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\Work", r"C:\Other", r"c:\work", r"C:\Work"]);
    // The third tab pinned: it goes first.
    pin(&ws, cx, 2);
    ws.update_in(cx, |ws, window, cx| ws.activate(2, window, cx));
    assert_eq!(
        shown(&ws, cx),
        [r"c:\work", r"C:\Work", r"C:\Other", r"C:\Work"]
    );
    ws.update_in(cx, Workspace::close_duplicate_tabs);
    cx.run_until_parked();
    assert_eq!(shown(&ws, cx), [r"c:\work", r"C:\Other"]);
    assert_eq!(ws.update(cx, |ws, cx| pinned_tabs(ws, cx)), [true, false]);
}

/// Only a pinned tab has "Rename"; the name replaces the folder's, is saved with the pin, and goes
/// when it is cleared (#roadmap: rename pinned tabs).
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pinned_tab_is_renamed_from_its_menu(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    layout(cx, TabLayout::Horizontal);
    let rename = t!("xt.rename").into_owned();
    assert!(
        menu(cx, 1).contains(&rename),
        "normal tabs can be named too"
    );

    // b pinned: it goes first.
    pin(&ws, cx, 1);
    assert!(menu(cx, 0).contains(&rename));
    side_menus::run_tab_menu(cx, 0, &rename);
    cx.simulate_input("Docs");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(tab_names(cx), ["Docs", "a"]);
    assert_eq!(
        given_names(&ws, cx),
        [Some("Docs".to_owned()), None],
        "saved with the pin"
    );

    // Escape leaves it as it was.
    side_menus::run_tab_menu(cx, 0, &rename);
    cx.simulate_input("Other");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(tab_names(cx), ["Docs", "a"]);

    // The box starts with the name; emptied, the folder's name is back.
    side_menus::run_tab_menu(cx, 0, &rename);
    cx.simulate_keystrokes("backspace enter");
    cx.run_until_parked();
    assert_eq!(tab_names(cx), ["b", "a"]);
    assert_eq!(given_names(&ws, cx), [None, None]);
}

/// A name goes with the pin: unpinning drops it, and a closed named tab comes back named.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_name_goes_with_the_pin(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    let rename = t!("xt.rename").into_owned();
    pin(&ws, cx, 1);
    side_menus::run_tab_menu(cx, 0, &rename);
    cx.simulate_input("Docs");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    ws.update_in(cx, |ws, window, cx| ws.close_tab(0, window, cx));
    cx.run_until_parked();
    assert_eq!(tab_names(cx), ["a"]);
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    assert_eq!(
        tab_names(cx),
        ["Docs", "a"],
        "named again when it comes back"
    );

    pin(&ws, cx, 0);
    assert_eq!(tab_names(cx), ["b", "a"], "unpinned: the folder's name");
    pin(&ws, cx, 0);
    assert_eq!(tab_names(cx), ["b", "a"], "pinned again: not named");
}

/// A named pinned tab in a saved session comes back named, and a session saved before names
/// existed still loads.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_name_is_saved_and_loaded(cx: &mut TestAppContext) {
    let tab = |path: &str, pinned: bool, name: Option<&str>| SessionTab {
        panes: vec![p(path)],
        active_pane: 0,
        ratio: 0.5,
        pinned,
        name: name.map(str::to_owned),
        synced: false,
        home: false,
        page: None,
        expanded: Vec::new(),
        searches: Vec::new(),
        other: serde_json::Map::new(),
    };
    let session = Session {
        workspace: None,
        split: None,
        tabs: vec![tab(r"C:\p", true, Some("Docs")), tab(r"C:\q", false, None)],
        active: 0,
        other: serde_json::Map::new(),
    };
    // Written and read back as a file does.
    let text = serde_json::to_string(&session).expect("a session is written");
    let read: Session = serde_json::from_str(&text).expect("and read back");
    assert_eq!(read, session);
    assert!(text.contains(r#""name":"Docs""#), "{text}");
    let old: SessionTab =
        serde_json::from_str(r#"{"panes":["C:\\p"],"pinned":true}"#).expect("an old file loads");
    assert_eq!(old.name, None);

    let mut read = read;
    read.tabs[1].other.insert("isark_locked".into(), true.into());
    let services = Services {
        fs: folders(&[r"C:\p", r"C:\q"]),
        shell: Arc::new(FakeShell::default()),
        remotes: crate::remote_shell::test_remotes(),
    };
    arke_core::fs::mark_ui_thread();
    rust_i18n::set_locale("en");
    cx.executor().allow_parking();
    cx.update(|cx| {
        crate::text_input::bind_keys(cx);
        crate::explorer::bind_keys(cx);
        crate::workspace::bind_keys(cx);
    });
    let (ws, cx) = cx.add_window_view(move |window, cx| {
        Workspace::new(
            services,
            p(r"C:\p"),
            false,
            Some(read),
            None,
            Instant::now(),
            window,
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(tab_names(cx), ["Docs", "q"]);
    assert_eq!(given_names(&ws, cx), [Some("Docs".to_owned()), None]);
    let restored = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    assert!(restored.tabs[1].pinned);
    assert!(!restored.tabs[1].other.contains_key("isark_locked"));
}

fn tab_width(cx: &mut VisualTestContext, ix: usize) -> gpui::Pixels {
    let id: &'static str = format!("tab-{ix}").leak();
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("tab {ix} should be drawn"))
        .size
        .width
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// Closing tabs in a row with the mouse on the horizontal strip: the tabs left keep their widths
/// (so the next tab's close button is under the pointer), until the pointer leaves the strip
/// (#488). The vertical list is not affected.
#[gpui::test]
fn tabs_keep_their_widths_while_closing_with_the_mouse(cx: &mut TestAppContext) {
    let dirs = [
        r"C:\a", r"C:\b", r"C:\c", r"C:\d", r"C:\e", r"C:\f", r"C:\g",
    ];
    let (ws, cx) = window(cx, &dirs);
    // Seven tabs are squeezed here (the strip is the window less the sidebar); four aren't.
    cx.simulate_resize(size(px(1400.), px(700.)));
    layout(cx, TabLayout::Horizontal);
    settle(cx);

    // The pointer rests on the tab, which is closed as its close button or a middle click closes
    // it.
    let middle_click = |cx: &mut VisualTestContext, ix: usize| {
        let id: &'static str = format!("tab-{ix}").leak();
        let at = cx.debug_bounds(id).expect("the tab is drawn").center();
        cx.simulate_mouse_move(at, None, Modifiers::none());
        settle(cx);
        ws.update_in(cx, |ws, window, cx| ws.close_tab_with_mouse(ix, window, cx));
        settle(cx);
    };
    let before = tab_width(cx, 1);
    middle_click(cx, 1);
    assert_eq!(shown(&ws, cx).len(), 6);
    assert_eq!(
        tab_width(cx, 1),
        before,
        "the next tab has the width of the closed one"
    );
    middle_click(cx, 1);
    middle_click(cx, 1);
    assert_eq!(shown(&ws, cx).len(), 4);
    assert_eq!(tab_width(cx, 1), before, "still, after closing several");

    // The pointer leaves the strip: the tabs take their normal widths.
    cx.simulate_mouse_move(point(px(500.), px(650.)), None, Modifiers::none());
    settle(cx);
    let after = tab_width(cx, 1);
    assert!(
        after > before,
        "fewer tabs share the strip again: {before:?} then {after:?}"
    );
}

/// With the tabs in the sidebar's list nothing is held: the rows keep their size anyway, and no
/// width is left behind for the strip if the layout changes later.
#[gpui::test]
fn the_vertical_list_holds_nothing(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c", r"C:\d"]);
    layout(cx, TabLayout::Vertical);
    settle(cx);
    let id: &'static str = "tab-1";
    let at = cx.debug_bounds(id).expect("the tab is drawn").center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
    settle(cx);
    assert_eq!(shown(&ws, cx).len(), 3);
    layout(cx, TabLayout::Horizontal);
    settle(cx);
    let normal = tab_width(cx, 1);
    cx.simulate_mouse_move(point(px(500.), px(650.)), None, Modifiers::none());
    settle(cx);
    assert_eq!(
        tab_width(cx, 1),
        normal,
        "no held width came out of the vertical list"
    );
}

#[gpui::test]
fn extended_tabs_select_close_restore_and_protect(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c", r"C:\d"]);
    layout(cx, TabLayout::Horizontal);
    pin(&ws, cx, 1);
    assert!(ws.update(cx, |w, c| w.session_snapshot(c).tabs[0].pinned));
    let pt = cx.debug_bounds("tab-0").unwrap().center();
    let m = Modifiers {
        shift: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(pt, MouseButton::Left, m);
    cx.simulate_mouse_up(pt, MouseButton::Left, m);
    cx.run_until_parked();
    let labels = side_menus::tab_menu_labels(cx, 0);
    let close = format!("{} (3)", t!("sidebar.close_tab"));
    assert!(labels.contains(&close), "{labels:?}");
    side_menus::pick(cx, &close);
    assert_eq!(shown(&ws, cx), [r"C:\b"]);
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    assert_eq!(shown(&ws, cx), [r"C:\b", r"C:\a", r"C:\c", r"C:\d"]);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 3);
}

#[gpui::test]
fn extended_tabs_mru_and_forced_duplicate(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c", r"C:\d"]);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |st, cx| {
            st.update(
                |s| {
                    s.tab_mru = true;
                    s.one_tab_per_folder = true;
                    s.tab_insert = 2;
                    s.tab_after = 4;
                },
                cx,
            )
        })
    });
    ws.update_in(cx, |ws, w, cx| ws.activate(1, w, cx));
    cx.simulate_keystrokes("ctrl-tab");
    cx.run_until_parked();
    assert_eq!(ws.update(cx, |ws, _| ws.active), 3);
    ws.update_in(cx, |ws, w, cx| ws.activate(0, w, cx));
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |_, cx| {
        cx.emit(crate::explorer::ExplorerEvent::OpenInNewTab {
            path: p(r"C:\c"),
            force: true,
            activate: true,
        })
    });
    cx.run_until_parked();
    assert_eq!(
        shown(&ws, cx),
        [r"C:\a", r"C:\c", r"C:\b", r"C:\c", r"C:\d"]
    );
    ws.update_in(cx, |ws, w, cx| ws.close_tab(1, w, cx));
    assert_eq!(ws.update(cx, |ws, _| ws.active), 0);
}

#[gpui::test]
fn extended_tabs_select_pair_and_split(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c"]);
    layout(cx, TabLayout::Horizontal);
    let pt = cx.debug_bounds("tab-0").unwrap().center();
    let m = Modifiers {
        control: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(pt, MouseButton::Left, m);
    cx.simulate_mouse_up(pt, MouseButton::Left, m);
    cx.run_until_parked();
    side_menus::run_tab_menu(cx, 0, &format!("{} (2)", t!("menu.open_in_split")));
    let snap = ws.update(cx, |w, c| w.session_snapshot(c));
    assert_eq!(snap.tabs.len(), 3);
    let split = snap.split.expect("top tabs use one strip per side");
    assert_eq!(snap.tabs[split.shown[0]].panes, [p(r"C:\a")]);
    assert_eq!(snap.tabs[split.shown[1]].panes, [p(r"C:\c")]);
    side_menus::run_tab_menu(cx, 0, &t!("sidebar.unsplit"));
    assert_eq!(shown(&ws, cx).len(), 3);
}

#[gpui::test]
fn extended_tabs_close_hover_excludes_restore(cx: &mut TestAppContext) {
    let (_ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    layout(cx, TabLayout::Horizontal);
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    let pt = cx.debug_bounds("tab-close-zone-1").unwrap().center();
    cx.simulate_mouse_move(pt, None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert!(side_menus::labels(cx).is_none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    let rows = side_menus::labels(cx).unwrap();
    assert!(rows.contains(&t!("sidebar.close_tab").into_owned()));
    assert!(!rows.contains(&t!("sidebar.reopen_closed_tab").into_owned()));
    let away = point(px(500.), px(650.));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    cx.run_until_parked();
    let delay = std::time::Duration::from_millis(250);
    side_menus::hover_row(cx, 0, delay);
    assert!(side_menus::labels(cx).is_some());
    side_menus::leave_panel(cx);
    cx.executor().advance_clock(delay);
    cx.run_until_parked();
    assert!(side_menus::labels(cx).is_none());
    side_menus::tab_menu_labels(cx, 1);
    cx.simulate_mouse_move(away, None, Modifiers::none());
    cx.executor().advance_clock(delay);
    cx.run_until_parked();
    assert!(side_menus::labels(cx).is_some(), "right-click menus stay open");
}

fn group_click(cx: &mut VisualTestContext, selector: &str) {
    cx.run_until_parked();
    let at = cx
        .debug_bounds(selector.to_owned().leak())
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

pub(super) fn make_group(ws: &Entity<Workspace>, cx: &mut VisualTestContext, ix: usize) -> u64 {
    cx.simulate_resize(size(px(1400.), px(800.)));
    cx.update(|w, cx| {
        w.activate_window();
        crate::text_input::bind_keys(cx);
    });
    layout(cx, TabLayout::Horizontal);
    side_menus::run_tab_menu(cx, ix, &t!("tg.create"));
    cx.run_until_parked();
    assert!(cx.debug_bounds("group-color-3").is_some());
    group_click(cx, "group-color-3");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    ws.update(cx, |ws, cx| {
        let tab = &ws.session_snapshot(cx).tabs[ix];
        let group = &tab.other["isark_group"];
        assert_eq!(group["color"], 3);
        group["id"].as_u64().unwrap()
    })
}

#[gpui::test]
fn group_tabs_workspace_reloads_metadata_preserving_live_pins(cx: &mut TestAppContext) {
    use crate::saved_workspaces::WorkspaceStore;
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c"]);
    let id = make_group(&ws, cx, 0);
    let mut snapshot = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    let other = snapshot.tabs.pop().unwrap();
    snapshot.tabs[0].other.insert("isark_tab_color".into(), "purple".into());
    let mut group = snapshot.tabs[0].other["isark_group"].clone();
    group["name"] = "Saved".into();
    group["color"] = 5.into();
    group["folded"] = true.into();
    for tab in &mut snapshot.tabs {
        tab.other.insert("isark_group".into(), group.clone());
    }
    cx.update(|_, cx| {
        WorkspaceStore::global(cx).update(cx, |store, cx| {
            store.update(|list| {
                list.save("pair", snapshot.tabs, 1).unwrap();
                list.change("pair", |w| w.auto = false); // restore fixed snapshot, like pre-0.15
                list.save("other", vec![other], 0).unwrap();
            }, cx);
        });
    });
    let open = |name: &str, cx: &mut VisualTestContext| {
        ws.update_in(cx, |ws, w, cx| ws.open_saved_workspace(name, w, cx));
        cx.run_until_parked();
        ws.update(cx, |ws, cx| ws.session_snapshot(cx))
    };
    let pair = open("pair", cx);
    assert_eq!(pair.active, 1);
    assert_eq!(pair.tabs[0].other["isark_group"], group);
    group_click(cx, &format!("group-name-{id}"));
    group_click(cx, &format!("group-icon-{id}"));
    group_click(cx, "group-action-3");
    let other = open("other", cx);
    assert_eq!(other.tabs.len(), 3);
    assert_eq!(other.tabs[other.active].panes, [p(r"C:\c")]);
    group["pinned"] = true.into();
    for _ in 0..2 {
        let pair = open("pair", cx);
        assert_eq!(pair.tabs.len(), 2);
        assert_eq!(pair.tabs[0].other["isark_tab_color"], "purple");
        assert_eq!(pair.active, 1);
        assert!(pair.tabs.iter().all(|t| t.other["isark_group"] == group));
    }
}

#[gpui::test]
fn group_tabs_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    let _ = make_group(&ws, cx, 1);
    cx.dispatch_action(crate::workspace::GroupTabs);
    cx.run_until_parked();
    assert!(cx.debug_bounds("group-tab-1").is_some());
    cx.simulate_keystrokes("end enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("tab-group-panel").is_none());
    assert_eq!(ws.update(cx, |w, cx| w.session_snapshot(cx).active), 1);
}

#[cfg(feature = "labs")]
#[gpui::test]
fn transfer_demo_is_transient_and_does_not_start_jobs(cx: &mut TestAppContext) {
    use crate::{op_center::OpCenter, tab_transfer::tuning};
    let (_ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    layout(cx, TabLayout::Horizontal);
    cx.update(|_, cx| tuning::toggle(true, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("transfer-source").is_some());
    assert!(cx.debug_bounds("transfer-target").is_some());
    cx.update(|_, cx| {
        assert!(OpCenter::jobs(cx).is_empty());
        tuning::toggle(false, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("transfer-source").is_none());
    assert!(cx.debug_bounds("transfer-target").is_none());
}

#[gpui::test]
fn transfer_tracks_both_layouts_and_folded_group(cx: &mut TestAppContext) {
    use crate::op_center::OpCenter;
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    layout(cx, TabLayout::Horizontal);
    let group = make_group(&ws, cx, 1);
    let (id, progress) = cx.update(|_, cx| {
        let (id, progress) = OpCenter::begin(cx, "op.copy", None);
        OpCenter::track_route(cx, Some(id), &crate::shell::FileOp::Copy {
            sources: vec![p(r"C:\a\file")],
            dest: p(r"C:\b"),
        });
        progress.set_work_total(100, true);
        progress.add_work_done(35);
        (id, progress)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("transfer-source").is_none());
    cx.update(|_, cx| OpCenter::age_transfer(cx, id));
    cx.run_until_parked();
    for side in [false, true] {
        if side {
            group_click(cx, &format!("group-name-{group}"));
            layout(cx, TabLayout::Vertical);
        }
        for name in ["transfer-source", "transfer-target"] {
            let bounds = cx.debug_bounds(name).expect(name);
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
        }
    }
    cx.update(|_, cx| OpCenter::set_paused(cx, &progress, true));
    cx.run_until_parked();
    assert!(cx.debug_bounds("transfer-target").is_some());
    cx.update(|_, cx| OpCenter::finish(cx, id, "op.copy", &Err("test error")));
    cx.run_until_parked();
    assert!(cx.debug_bounds("transfer-source").is_none());
    assert!(cx.debug_bounds("transfer-target").is_none());
}

#[gpui::test]
fn group_tabs_fold_hover_and_manage(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    let id = make_group(&ws, cx, 1);
    let name = format!("group-name-{id}");
    group_click(cx, &name);
    assert!(cx.debug_bounds("tab-1").is_none());
    layout(cx, TabLayout::Vertical);
    assert!(cx.debug_bounds("tab-1").is_none());
    let at = cx.debug_bounds(name.clone().leak()).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(3200));
    cx.run_until_parked();
    group_click(cx, "group-tab-1");
    group_click(cx, &format!("group-icon-{id}"));
    assert!(cx.debug_bounds("group-color-3").is_none());
    group_click(cx, "group-color");
    group_click(cx, "group-color-2");
    group_click(cx, "group-action-6");
    assert!(cx.debug_bounds(name.leak()).is_none());
    assert_eq!(shown(&ws, cx), [r"C:\a", r"C:\b"]);
}

#[gpui::test]
fn group_tabs_pin_survives_empty_and_bulk_close(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    let id = make_group(&ws, cx, 1);
    let icon = format!("group-icon-{id}");
    group_click(cx, &icon);
    group_click(cx, "group-action-3");
    ws.update_in(cx, |ws, w, cx| ws.close_all_tabs(w, cx));
    cx.run_until_parked();
    assert_eq!(shown(&ws, cx), [r"C:\b"]);
    ws.update_in(cx, |ws, w, cx| ws.open_tab(p(r"C:\a"), 1, true, w, cx));
    ws.update_in(cx, |ws, w, cx| ws.close_tab(0, w, cx));
    cx.run_until_parked();
    group_click(cx, &icon);
    group_click(cx, "group-action-0");
    ws.update(cx, |ws, cx| {
        let s = ws.session_snapshot(cx);
        assert_eq!(
            s.tabs
                .iter()
                .filter(|t| t.other.contains_key("isark_group"))
                .count(),
            1
        );
    });
}

#[gpui::test]
fn group_tabs_child_duplicate_scope_and_reopen(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    let id = make_group(&ws, cx, 0);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.one_tab_per_folder = true;
                    st.group_duplicates = true;
                    st.group_children = true;
                },
                cx,
            )
        });
    });
    ws.update_in(cx, |ws, w, cx| {
        ws.open_child_tab(0, p(r"C:\b"), false, w, cx)
    });
    cx.run_until_parked();
    let check = |ws: &Workspace, cx: &gpui::App| {
        let s = ws.session_snapshot(cx);
        assert_eq!(s.tabs.len(), 3);
        assert_eq!(
            s.tabs
                .iter()
                .filter(|t| t.other.get("isark_group").is_some_and(|g| g["id"] == id))
                .count(),
            2
        );
    };
    ws.update(cx, |ws, cx| check(ws, cx));
    ws.update_in(cx, |ws, w, cx| {
        ws.open_child_tab(0, p(r"C:\b"), false, w, cx)
    });
    cx.run_until_parked();
    ws.update(cx, |ws, cx| check(ws, cx));
    group_click(cx, &format!("group-icon-{id}"));
    group_click(cx, "group-action-7");
    assert_eq!(shown(&ws, cx), [r"C:\b"]);
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    ws.update(cx, |ws, cx| check(ws, cx));
}

#[gpui::test]
fn group_tabs_drag_into_header_move_and_duplicate(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c"]);
    let id = make_group(&ws, cx, 0);
    let name = format!("group-name-{id}").leak();
    let drag = |cx: &mut VisualTestContext, from: &'static str, to: &'static str| {
        let at = cx.debug_bounds(from).unwrap().center();
        let dest = cx.debug_bounds(to).unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        tab_drag::move_to(cx, at + point(px(12.), px(1.)));
        cx.update(|_, cx| assert!(cx.has_active_drag()));
        tab_drag::release_at(cx, dest, Modifiers::none());
    };
    drag(cx, "tab-2", name);
    assert_eq!(shown(&ws, cx), [r"C:\a", r"C:\c", r"C:\b"]);
    let members = |cx: &mut VisualTestContext| {
        ws.update(cx, |ws, cx| {
            ws.session_snapshot(cx)
                .tabs
                .into_iter()
                .filter(|t| t.other.contains_key("isark_group"))
                .count()
        })
    };
    assert_eq!(members(cx), 2);
    drag(cx, name, "tab-2");
    assert_eq!(shown(&ws, cx), [r"C:\b", r"C:\a", r"C:\c"]);
    group_click(cx, &format!("group-icon-{id}"));
    group_click(cx, "group-action-1");
    assert_eq!(members(cx), 4);
    ws.update(cx, |ws, cx| {
        let s = ws.session_snapshot(cx);
        assert_ne!(
            s.tabs[1].other["isark_group"]["id"],
            s.tabs[3].other["isark_group"]["id"]
        );
    });
}

#[gpui::test]
fn grouped_tab_width_and_folded_header(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\LongFolderName_012345678901234567890123456789"]);
    let id = make_group(&ws, cx, 1);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| {
            st.multi_row_tabs = true;
            st.tab_minimum = 170;
            st.top_tab_width = Some(235);
            st.fit_tab_titles = false;
        }, cx));
    });
    settle(cx);
    assert_eq!(tab_width(cx, 1), px(235.));
    let head: &'static str = format!("group-head-{id}").leak();
    assert_eq!(cx.debug_bounds(head).unwrap().size.width, px(235.));
    group_click(cx, &format!("group-name-{id}"));
    settle(cx);
    assert_eq!(cx.debug_bounds(head).unwrap().size.width, px(235.));
    group_click(cx, &format!("group-name-{id}"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| {
            st.top_tab_width = Some(120);
            st.tab_minimum = 85;
            st.fit_tab_titles = true;
        }, cx));
    });
    settle(cx);
    assert!((px(120.)..=px(320.)).contains(&cx.debug_bounds(head).unwrap().size.width));
    assert!(tab_width(cx, 1) >= px(120.));
    group_click(cx, &format!("group-name-{id}"));
    settle(cx);
    assert_eq!(cx.debug_bounds(head).unwrap().size.width, px(320.));
}

#[test]
fn double_click_settings_keep_old_profiles_compatible() {
    use crate::settings::{Settings, TabDoubleClick};
    for (value, action) in [
        (serde_json::json!(false), TabDoubleClick::None),
        (serde_json::json!(true), TabDoubleClick::Close),
        (serde_json::json!("pin"), TabDoubleClick::Pin),
    ] {
        let s: Settings = serde_json::from_value(serde_json::json!({"double_click_closes_tab":value})).unwrap();
        assert_eq!(s.double_click_closes_tab, action);
        assert_eq!(serde_json::to_value(action).unwrap(), value);
    }
}

#[gpui::test]
fn group_tabs_cross_member_to_reach_folder(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c"]);
    let id = make_group(&ws, cx, 0);
    let name: &'static str = format!("group-name-{id}").leak();
    let at = cx.debug_bounds("tab-2").unwrap().center();
    let dest = cx.debug_bounds(name).unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    tab_drag::move_to(cx, at + point(px(12.), px(1.)));
    tab_drag::release_at(cx, dest, Modifiers::none());
    group_click(cx, name);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| {
            st.tab_hover_delay_ms = 300;
            st.folder_close_delay_ms = 0;
        }, cx));
    });
    let step = |cx: &mut VisualTestContext, pos, ms| {
        cx.simulate_mouse_move(pos, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(ms));
        cx.run_until_parked();
    };
    cx.simulate_resize(size(px(854.), px(480.)));
    cx.run_until_parked();
    let header = cx.debug_bounds(name).unwrap().center();
    step(cx, header, 3200);
    let first = cx.debug_bounds("group-tab-0").unwrap().center();
    step(cx, first, 1200);
    let second = cx.debug_bounds("group-tab-1").unwrap();
    let menu = cx.debug_bounds("cascade-menu-0").expect("first folder");
    let dx = (menu.left() - first.x) / 6.;
    for i in 1..=5 {
        step(cx, point(first.x + dx * i as f32, second.top() + px(2.)), 80);
        assert_eq!(cx.debug_bounds("cascade-menu-0"), Some(menu), "step {i}");
    }
    step(cx, menu.center(), 700);
    assert_eq!(cx.debug_bounds("cascade-menu-0"), Some(menu));
}

#[gpui::test]
fn group_tabs_lower_member_hover_stays_open(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b", r"C:\c"]);
    let id = make_group(&ws, cx, 0);
    let name: &'static str = format!("group-name-{id}").leak();
    let at = cx.debug_bounds("tab-2").unwrap().center();
    let dest = cx.debug_bounds(name).unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    tab_drag::move_to(cx, at + point(px(12.), px(1.)));
    tab_drag::release_at(cx, dest, Modifiers::none());
    group_click(cx, name);
    cx.simulate_resize(size(px(854.), px(480.)));
    cx.run_until_parked();
    let hover = |cx: &mut VisualTestContext, selector: &'static str| {
        let pos = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector}")).center();
        cx.simulate_mouse_move(pos, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(3200));
        cx.run_until_parked();
    };
    hover(cx, name);
    hover(cx, "group-tab-0");
    hover(cx, "group-tab-1");
    assert!(cx.debug_bounds("tab-group-panel").is_some());
    group_click(cx, "group-tab-1");
    assert_eq!(ws.update(cx, |ws, cx| ws.session_snapshot(cx).active), 1);
}

#[gpui::test]
fn window_color_menu_is_independent_of_tabs_and_clears(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    cx.simulate_resize(size(px(1400.), px(800.)));
    layout(cx, TabLayout::Horizontal);
    side_menus::run_tab_menu(cx, 1, &t!("tg.tab_color"));
    side_menus::pick(cx, &t!("accent.blue"));
    let pick = |cx: &mut VisualTestContext, label: &str| {
        ws.update_in(cx, |ws, w, cx| ws.open_window_menu(point(px(380.), px(8.)), w, cx));
        cx.run_until_parked();
        side_menus::pick(cx, &t!("window.color"));
        assert_eq!(side_menus::labels(cx).unwrap().len(), 9);
        side_menus::pick(cx, label);
        ws.update(cx, |ws, cx| ws.session_snapshot(cx))
    };
    let search = ws.update(cx, |ws, cx| ws.active_view().read(cx).filter_input_for_test());
    let strong_hint = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|_, cx| search.read(cx).strong_placeholder())
    };
    // A tab color alone must leave the title search unchanged.
    assert!(!strong_hint(cx));
    let saved = pick(cx, &t!("accent.red"));
    assert!(strong_hint(cx));
    assert_eq!(saved.other["flutto_window_color"], "red");
    assert_eq!(saved.tabs[1].other["isark_tab_color"], "blue");
    let saved = pick(cx, &t!("window.inherit_color"));
    assert!(!strong_hint(cx));
    assert!(!saved.other.contains_key("flutto_window_color"));
    assert_eq!(saved.tabs[1].other["isark_tab_color"], "blue");
}

#[gpui::test]
fn tab_color_menu_survives_reopen_and_clears(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, &[r"C:\a", r"C:\b"]);
    cx.simulate_resize(size(px(1400.), px(800.)));
    layout(cx, TabLayout::Horizontal);
    let pick = |cx: &mut VisualTestContext, label: &str| {
        side_menus::run_tab_menu(cx, 1, &t!("tg.tab_color"));
        side_menus::pick(cx, label);
    };
    pick(cx, &t!("accent.blue"));
    assert!(cx.debug_bounds("tab-color-1").is_some());
    assert!(cx.debug_bounds("tab-color-0").is_none());
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert_eq!(shown(&ws, cx).len(), 1);
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    let saved = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    assert_eq!(saved.tabs[1].other["isark_tab_color"], "blue");
    layout(cx, TabLayout::Vertical);
    assert!(cx.debug_bounds("tab-color-1").is_some());
    pick(cx, &t!("tg.no_color"));
    let saved = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    assert!(!saved.tabs[1].other.contains_key("isark_tab_color"));
    assert!(cx.debug_bounds("tab-color-1").is_none());
}

#[gpui::test]
fn folded_updates_follow_watcher_until_member_is_seen(cx: &mut TestAppContext) {
    let a = r"C:\a";
    let b = r"C:\b";
    let fs = folders(&[a, b]);
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), a);
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "first", loaded(a));
    ws.update_in(cx, |ws, w, cx| ws.open_tab(p(b), 1, true, w, cx));
    let second = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &second, "second", loaded(b));
    let id = make_group(&ws, cx, 0);
    let name = format!("group-name-{id}");
    let mark: &'static str = format!("group-updated-{id}").leak();
    ws.update_in(cx, |ws, w, cx| ws.activate(1, w, cx));
    group_click(cx, &name);
    assert!(cx.debug_bounds(mark).is_none());
    for (dir, view) in [(b, &second), (a, &first)] {
        let dir = Path::new(dir);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while fs.watcher_count(dir) == 0 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        fs.add_file(dir, "new.txt", 5);
        fs.emit_changed(dir, &["new.txt"]);
        wait_until(cx, view, "watch", |v| names(v).iter().any(|n| n == "new.txt"));
        cx.run_until_parked();
        assert!(cx.debug_bounds("tab-updated-1").is_none());
    }
    assert!(cx.debug_bounds(mark).is_some());
    group_click(cx, &name);
    assert!(cx.debug_bounds(mark).is_none());
    assert!(cx.debug_bounds("tab-updated-0").is_some());
    layout(cx, TabLayout::Vertical);
    assert!(cx.debug_bounds("tab-updated-0").is_some());
    group_click(cx, "tab-0");
    assert!(cx.debug_bounds("tab-updated-0").is_none());
    group_click(cx, &name);
    assert!(cx.debug_bounds(mark).is_none());
}
