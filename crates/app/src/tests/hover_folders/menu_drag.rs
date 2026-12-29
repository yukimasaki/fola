// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
use super::*;
#[gpui::test]
fn menu_drag_activate_other_tab_and_drop(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(r"C:\target", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\root");
    crate::tests::favorites::change(cx, |s| s.hover_tabs = false);
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    v.update(cx, |_, cx| {
        cx.emit(ExplorerEvent::OpenInNewTab {
            force: false,
            path: PathBuf::from(r"C:\target"),
            activate: false,
        });
    });
    advance(cx, 60);
    over(cx, "name-hover-0");
    drag_from_menu(cx, "cascade-0-0");
    drag_rest(cx, "tab-1");
    let tab = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &tab, "target tab", loaded(r"C:\target"));
    let p = tab.update(cx, |v, _| v.list_bounds_for_test().center());
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    wait_shell_in(cx, "move", || !shell.ops().is_empty());
    assert_eq!(
        shell.ops(),
        [FileOp::Move {
            sources: vec![PathBuf::from(r"C:\root\one\two")],
            dest: PathBuf::from(r"C:\target")
        }]
    );
}

#[gpui::test]
fn menu_drag_browses_other_tab_and_drops_without_activating_it(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(r"C:\target", vec![dir("child")]);
    fs.insert_dir(r"C:\target\child", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    crate::tests::favorites::change(cx, |s| {
        s.hover_tabs = true;
        s.tab_hover_delay_ms = 200;
    });
    v.update(cx, |_, cx| {
        cx.emit(ExplorerEvent::OpenInNewTab {
            force: false,
            path: PathBuf::from(r"C:\target"),
            activate: false,
        });
    });
    advance(cx, 60);
    over(cx, "name-hover-0");
    drag_from_menu(cx, "cascade-0-0");
    let tab = cx.debug_bounds("tab-1").unwrap();
    let pos = gpui::point(tab.left() + px(12.), tab.center().y);
    cx.simulate_mouse_move(pos, Some(MouseButton::Left), Modifiers::none());
    advance(cx, 900);
    let row = center(cx, "cascade-0-0");
    cx.simulate_mouse_move(row, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(row, MouseButton::Left, Modifiers::none());
    wait_shell_in(cx, "move", || !shell.ops().is_empty());
    assert_eq!(
        shell.ops(),
        [FileOp::Move {
            sources: vec![PathBuf::from(r"C:\root\one\two")],
            dest: PathBuf::from(r"C:\target\child"),
        }]
    );
    assert_eq!(ws.update(cx, |w, _| w.active_view().clone()), v);
}

fn drag_from_menu(cx: &mut VisualTestContext, id: &'static str) {
    let p = center(cx, id);
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.simulate_mouse_down(p, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        p + gpui::point(px(19.), px(1.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    advance(cx, 35);
    assert!(cx.update(|_, cx| cx.has_active_drag()));
}

fn drag_rest(cx: &mut VisualTestContext, id: &'static str) {
    let p = center(cx, id);
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    assert!(
        cx.update(|_, cx| crate::spring::pending_key(cx).is_some()),
        "no countdown on {id}"
    );
    advance(cx, 900);
}

#[gpui::test]
fn menu_drag_to_favorite_edge_registers_file(cx: &mut TestAppContext) {
    use crate::tests::favorites::{change, current, refresh};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root\one", vec![file("test.txt", 11)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1300.), px(800.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| s.favorites = Some(vec![PathBuf::from(r"C:\root")]));
    refresh(cx);
    over(cx, "name-hover-0");
    drag_from_menu(cx, "cascade-0-0");
    let b = cx.debug_bounds("tile-slot-0").unwrap();
    let p = gpui::point(b.left() + px(2.), b.center().y);
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    advance(cx, 80);
    cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    advance(cx, 80);
    assert_eq!(
        current(cx).favorites.unwrap()[0],
        PathBuf::from(r"C:\root\one\test.txt")
    );
    assert!(shell.ops().is_empty());
}

#[gpui::test]
fn menu_drag_list_via_favorite_into_nested_folder(cx: &mut TestAppContext) {
    use crate::tests::favorites::{change, refresh};
    let fs = data();
    fs.insert_dir(r"C:\root", vec![file("src.txt", 2)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1280.), px(720.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.favorites = Some(vec![PathBuf::from(r"C:\root\one")]);
    });
    refresh(cx);
    drag_from_menu(cx, "name:src.txt");
    drag_rest(cx, "tile-slot-0");
    let p = center(cx, "cascade-0-0");
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    wait_shell_in(cx, "move", || !shell.ops().is_empty());
    assert_eq!(
        shell.ops(),
        [FileOp::Move {
            sources: vec![PathBuf::from(r"C:\root\src.txt")],
            dest: PathBuf::from(r"C:\root\one\two")
        }]
    );
}

#[gpui::test]
fn menu_drag_tile_actions_keep_the_center_and_edges_free(cx: &mut TestAppContext) {
    tile_copy(cx, None);
}

#[gpui::test]
fn menu_drag_tile_copy_survives_a_missing_last_move(cx: &mut TestAppContext) {
    tile_copy(cx, Some(Modifiers::none()));
}

#[gpui::test]
fn menu_drag_tile_shift_on_release_still_overrides_copy(cx: &mut TestAppContext) {
    tile_copy(
        cx,
        Some(Modifiers {
            shift: true,
            ..Modifiers::none()
        }),
    );
}

fn tile_copy(cx: &mut TestAppContext, coalesced: Option<Modifiers>) {
    use crate::tests::favorites::{change, refresh};
    let fs = data();
    fs.insert_dir(r"C:\root", vec![file("src.txt", 2)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1280.), px(720.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.favorites = Some(vec![PathBuf::from(r"C:\root\one")]);
    });
    refresh(cx);
    drag_from_menu(cx, "name:src.txt");
    let b = cx.debug_bounds("tile-slot-0").unwrap();
    cx.simulate_mouse_move(b.center(), Some(MouseButton::Left), Modifiers::none());
    advance(cx, 50);
    let copy = center(cx, "drop-copy");
    let mv = center(cx, "drop-move");
    assert!(mv.x < copy.x && mv.y > b.center().y && copy.y > b.center().y);
    assert!(b.contains(&copy) && b.contains(&mv));
    if coalesced.is_none() {
        cx.simulate_mouse_move(copy, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_move(copy, Some(MouseButton::Left), Modifiers::none());
    }
    // Windows can report a newer position on button-up. The Copy button
    // was already visible while the pointer was at the center of the tile.
    let keys = coalesced.unwrap_or_else(Modifiers::none);
    cx.simulate_mouse_up(copy, MouseButton::Left, keys);
    wait_shell_in(cx, "tile transfer", || !shell.ops().is_empty());
    let sources = vec![PathBuf::from(r"C:\root\src.txt")];
    let dest = PathBuf::from(r"C:\root\one");
    let expected = if keys.shift {
        FileOp::Move { sources, dest }
    } else {
        FileOp::Copy { sources, dest }
    };
    assert_eq!(shell.ops(), [expected]);
}

#[gpui::test]
fn menu_drag_through_folders_copies_exact_item(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(r"C:\root\src", vec![file("memo.txt", 10)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1600.), px(870.)));
    cx.update(|w, _| w.activate_window());
    over(cx, "name-hover-1");
    drag_from_menu(cx, "cascade-0-0");
    drag_rest(cx, "name-hover-0");
    drag_rest(cx, "cascade-0-0");
    let p = center(cx, "cascade-title-1");
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    cx.simulate_mouse_move(p, Some(MouseButton::Left), ctrl);
    cx.simulate_mouse_up(p, MouseButton::Left, ctrl);
    wait_shell_in(cx, "copy", || !shell.ops().is_empty());
    assert_eq!(
        shell.ops(),
        [FileOp::Copy {
            sources: vec![PathBuf::from(r"C:\root\src\memo.txt")],
            dest: PathBuf::from(r"C:\root\one\two")
        }]
    );
    advance(cx, 150);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    assert!(v.update(cx, |v, _| v.display_path()
        == Some(std::path::Path::new(r"C:\root"))));
}

#[gpui::test]
fn menu_drag_folder_to_sibling_and_cancel(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root\one", vec![dir("a"), dir("b")]);
    fs.insert_dir(r"C:\root\one\a", vec![]);
    fs.insert_dir(r"C:\root\one\b", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    over(cx, "name-hover-0");
    drag_from_menu(cx, "cascade-0-0");
    drag_rest(cx, "cascade-0-1");
    center(cx, "cascade-title-1");
    cx.simulate_keystrokes("escape");
    advance(cx, 100);
    assert!(!cx.update(|_, cx| cx.has_active_drag()));
    assert!(shell.ops().is_empty());
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    over(cx, "name-hover-0");
    drag_from_menu(cx, "cascade-0-0");
    let p = center(cx, "cascade-0-1");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    cx.simulate_mouse_move(p, Some(MouseButton::Left), shift);
    cx.simulate_mouse_up(p, MouseButton::Left, shift);
    wait_shell_in(cx, "move", || !shell.ops().is_empty());
    assert_eq!(
        shell.ops(),
        [FileOp::Move {
            sources: vec![PathBuf::from(r"C:\root\one\a")],
            dest: PathBuf::from(r"C:\root\one\b")
        }]
    );
}

#[gpui::test]
fn menu_drag_out_passes_real_path_to_shell(cx: &mut TestAppContext) {
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, data(), shell.clone(), r"C:\root");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    drag_from_menu(cx, "cascade-1-0");
    wait_for_drag_image(cx);
    cx.simulate_mouse_move(
        gpui::point(px(-22.), px(150.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    advance(cx, 150);
    assert_eq!(
        *shell.dragged_out.lock(),
        [vec![PathBuf::from(r"C:\root\one\two\movie.mp4")]]
    );
}
