// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
use super::*;
use crate::explorer::PreviewBody;
use gpui::{Modifiers, MouseButton, point, px, size};

fn pane(
    cx: &mut TestAppContext,
    grid: u8,
    count: usize,
    width: f32,
) -> (Entity<Explorer>, Arc<FakeShell>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\qa", vec![dir("source"), dir("target")]);
    let mut items = vec![dir("inside")];
    items.extend((1..count).map(|i| file(&format!("f{i:03}.txt"), 8)));
    fs.insert_dir(r"C:\qa\source", items);
    fs.insert_dir(r"C:\qa\source\inside", vec![file("leaf.txt", 2)]);
    fs.insert_dir(r"C:\qa\target", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\qa");
    let v = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &v, "root", loaded(r"C:\qa"));
    cx.simulate_resize(size(px(width), px(720.)));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |s| {
                    s.preview_pane = true;
                    s.pane_grid = grid;
                    s.hover_enabled = false;
                },
                cx,
            )
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    shown(cx, &v, r"C:\qa\source");
    (v, shell, cx)
}
#[test]
fn preview_sort_defaults_and_existing_preferences() {
    use crate::settings::Settings;
    let default = Settings::default();
    assert_eq!((default.hover_order, default.hover_placement), (0, 0));
    assert_eq!((default.pane_order, default.pane_placement), (0, 0));
    let saved: Settings = serde_json::from_str(
        r#"{"hover_order":2,"hover_reverse":true,"hover_placement":3,"pane_order":5,"pane_reverse":true}"#,
    ).unwrap();
    assert_eq!((saved.hover_order, saved.hover_placement), (2, 3));
    assert_eq!((saved.pane_order, saved.pane_placement), (5, 0));
    assert!(saved.hover_reverse && saved.pane_reverse);
}

#[gpui::test]
fn pane_sort_placement_and_direction_are_independent(cx: &mut TestAppContext) {
    let (v, _, cx) = pane(cx, 0, 4, 1024.);
    for (keys, expected) in [
        ("up up enter", "f001.txt"),
        ("down down enter", "f001.txt"),
        ("down down down down down enter", "f003.txt"),
        ("up up up up up enter", "inside"),
    ] {
        let at = cx.debug_bounds("pane-folder-sort").expect("sort button").center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        let first = v.update(cx, |v, cx| {
            let PreviewBody::Folder { entries, .. } = &v.preview.read(cx).shown().unwrap().body
                else { panic!("expected folder") };
            entries[0].name.to_string()
        });
        assert_eq!(first, expected);
    }
}

fn shown(cx: &mut VisualTestContext, v: &Entity<Explorer>, dir: &str) {
    wait_until_app(cx, v, "pane location", |v, cx| {
        v.preview.read(cx).shown().is_some_and(|p| {
            p.path == Path::new(dir) && matches!(&p.body, PreviewBody::Folder { .. })
        })
    });
    cx.run_until_parked();
    assert_eq!(v.update(cx, |v, _| selected_names(v)), ["source"]);
}
fn click(cx: &mut VisualTestContext, i: usize, mods: Modifiers) {
    let p = cx
        .debug_bounds(
            [
                "preview-row-0",
                "preview-row-1",
                "preview-row-2",
                "preview-row-3",
            ][i],
        )
        .expect("visible item")
        .center();
    cx.simulate_click(p, mods);
    cx.run_until_parked();
}
fn ctrl() -> Modifiers {
    Modifiers {
        control: true,
        ..Default::default()
    }
}

#[gpui::test]
fn cut_and_delete_are_limited_to_selected_children(cx: &mut TestAppContext) {
    let (_v, s, cx) = pane(cx, 0, 8, 1366.);
    click(cx, 1, ctrl());
    click(
        cx,
        3,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    cx.simulate_keystrokes("ctrl-x");
    wait_shell_in(cx, "cut", || s.clipboard().is_some());
    let clip = s.clipboard().unwrap();
    let paths: Vec<_> = (1..=3)
        .map(|i| PathBuf::from(format!(r"C:\qa\source\f{i:03}.txt")))
        .collect();
    assert_eq!(clip.paths, paths);
    assert!(clip.cut);
    cx.simulate_keystrokes("delete");
    wait_shell_in(cx, "recycle", || !s.ops().is_empty());
    assert_eq!(
        s.ops(),
        [FileOp::Delete {
            paths,
            recycle: true
        }]
    );
}
#[gpui::test]
fn paste_into_nested_preview_and_ascend(cx: &mut TestAppContext) {
    let (v, s, cx) = pane(cx, 0, 6, 1280.);
    click(cx, 1, ctrl());
    cx.simulate_keystrokes("ctrl-c");
    wait_shell_in(cx, "copy", || s.clipboard().is_some());
    click(cx, 0, Modifiers::none());
    shown(cx, &v, r"C:\qa\source\inside");
    cx.simulate_keystrokes("ctrl-v");
    wait_shell_in(cx, "paste", || !s.ops().is_empty());
    assert_eq!(
        s.ops(),
        [FileOp::Copy {
            sources: vec![PathBuf::from(r"C:\qa\source\f001.txt")],
            dest: PathBuf::from(r"C:\qa\source\inside")
        }]
    );
    cx.simulate_keystrokes("backspace");
    shown(cx, &v, r"C:\qa\source");
}
#[gpui::test]
fn cap_and_empty_delete(cx: &mut TestAppContext) {
    let (_v, s, cx) = pane(cx, 0, 510, 1024.);
    let p = cx.debug_bounds("pane-select-all").unwrap().center();
    cx.simulate_click(p, Modifiers::none());
    cx.simulate_keystrokes("ctrl-c");
    wait_shell_in(cx, "copy 500", || s.clipboard().is_some());
    let clip = s.clipboard().unwrap();
    assert_eq!(clip.paths.len(), 500);
    assert!(
        clip.paths
            .iter()
            .all(|p| p.parent() == Some(Path::new(r"C:\qa\source")))
    );
    cx.simulate_click(p, Modifiers::none());
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert!(s.ops().is_empty());
}
#[gpui::test]
fn small_grid_sweep_and_escape(cx: &mut TestAppContext) {
    let (_v, s, cx) = pane(cx, 1, 80, 1280.);
    let b = cx.debug_bounds("preview-row-0").unwrap();
    let b1 = cx.debug_bounds("preview-row-1").unwrap();
    assert_eq!(b.top(), b1.top());
    let start = point(b.left() - px(6.), b.top() + px(3.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(b.center(), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(b.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("ctrl-c");
    wait_shell_in(cx, "sweep", || s.clipboard().is_some());
    assert_eq!(
        s.clipboard().unwrap().paths,
        [PathBuf::from(r"C:\qa\source\inside")]
    );
    cx.simulate_keystrokes("escape delete");
    cx.run_until_parked();
    assert!(s.ops().is_empty());
}
#[gpui::test]
fn drag_selected_children_to_preview_subfolder(cx: &mut TestAppContext) {
    let (_v, s, cx) = pane(cx, 0, 6, 1366.);
    click(cx, 1, ctrl());
    click(cx, 2, ctrl());
    let a = cx.debug_bounds("preview-row-1").unwrap().center();
    let b = cx.debug_bounds("preview-row-0").unwrap().center();
    cx.simulate_mouse_down(a, MouseButton::Left, ctrl());
    cx.simulate_mouse_move(a + point(px(20.), px(0.)), Some(MouseButton::Left), ctrl());
    cx.run_until_parked();
    assert!(cx.update(|_, cx| cx.has_active_drag()));
    cx.simulate_mouse_move(b, Some(MouseButton::Left), ctrl());
    cx.simulate_mouse_up(b, MouseButton::Left, ctrl());
    wait_shell_in(cx, "drop", || !s.ops().is_empty());
    assert_eq!(
        s.ops(),
        [FileOp::Copy {
            sources: vec![
                PathBuf::from(r"C:\qa\source\f001.txt"),
                PathBuf::from(r"C:\qa\source\f002.txt")
            ],
            dest: PathBuf::from(r"C:\qa\source\inside")
        }]
    );
}
