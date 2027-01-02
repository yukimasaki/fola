// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
mod menu_drag;
mod options;
mod pictures;
use gpui::{Modifiers, MouseButton, px};
fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}
pub(super) fn center(cx: &mut VisualTestContext, id: &'static str) -> gpui::Point<gpui::Pixels> {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if let Some(b) = cx.debug_bounds(id) {
            return b.center();
        }
        assert!(start.elapsed() < Duration::from_secs(4), "missing {id}");
        std::thread::sleep(Duration::from_millis(3));
    }
}
fn over(cx: &mut VisualTestContext, id: &'static str) {
    let p = center(cx, id);
    cx.simulate_mouse_move(p, None, Modifiers::none());
    advance(cx, 650);
}
fn data() -> Arc<FakeFs> {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("one")]);
    fs.insert_dir(r"C:\root\one", vec![dir("two")]);
    fs.insert_dir(r"C:\root\one\two", vec![file("movie.mp4", 500000)]);
    fs
}
#[gpui::test]
#[cfg(windows)]
fn transfer_header_controls_source_and_target_without_tab_animation(cx: &mut TestAppContext) {
    use crate::op_center::OpCenter;
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|s| {
                s.tab_layout = crate::settings::TabLayout::Horizontal;
                s.tab_hover_delay_ms = 100;
                s.tab_progress = false;
            }, cx);
        });
    });
    ws.update_in(cx, |w, window, cx| {
        w.open_tab(PathBuf::from(r"C:\root\one"), 1, true, window, cx);
    });
    let other = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &other, "target", loaded(r"C:\root\one"));
    ws.update_in(cx, |w, window, cx| w.activate(0, window, cx));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    let (id, progress) = cx.update(|_, cx| {
        let (id, progress) = OpCenter::begin(cx, "op.paste", None);
        OpCenter::track_route(cx, Some(id), &crate::shell::FileOp::Move {
            sources: vec![PathBuf::from(r"C:\root\a.txt")],
            dest: PathBuf::from(r"C:\root\one"),
        });
        progress.set_work_total(100, true);
        progress.add_work_done(29);
        (id, progress)
    });
    over(cx, "tab-1");
    let header = center(cx, "cascade-transfer");
    assert!(header.y < center(cx, "cascade-0-0").y);
    let pause = center(cx, "cascade-transfer-pause");
    cx.simulate_click(pause, Modifiers::none());
    advance(cx, 50);
    assert!(progress.pause.is_on());
    cx.simulate_click(pause, Modifiers::none());
    advance(cx, 50);
    assert!(!progress.pause.is_on());
    cx.simulate_keystrokes("escape");
    advance(cx, 100);
    over(cx, "tab-0");
    let cancel = center(cx, "cascade-transfer-cancel");
    cx.simulate_click(cancel, Modifiers::none());
    advance(cx, 50);
    assert!(progress.cancel.load(std::sync::atomic::Ordering::Relaxed));
    assert!(cx.debug_bounds("cascade-transfer").is_none());
    cx.update(|_, cx| OpCenter::finish(cx, id, "op.move", &Err("test")));
}

#[gpui::test]
#[cfg(windows)]
fn tab_folder_active_and_over_home(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |s| {
                    s.tab_layout = crate::settings::TabLayout::Horizontal;
                    s.tab_hover_delay_ms = 100;
                    s.hover_folders = false;
                },
                cx,
            );
        });
    });
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    over(cx, "tab-0");
    center(cx, "cascade-0-0");
    cx.simulate_keystrokes("escape");
    advance(cx, 100);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    cx.simulate_mouse_move(gpui::point(px(4.), px(4.)), None, Modifiers::none());
    open_home(cx, true);
    advance(cx, 200);
    over(cx, "tab-0");
    center(cx, "cascade-0-0");
    assert_eq!(
        shown_page(cx),
        Some(rust_i18n::t!("home.title").into_owned())
    );
}

#[gpui::test]
#[cfg(windows)]
fn tab_folder_vertical_split(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |s| {
                    s.tab_layout = crate::settings::TabLayout::Vertical;
                    s.tab_hover_delay_ms = 0;
                },
                cx,
            );
        });
    });
    cx.simulate_resize(gpui::size(px(1600.), px(900.)));
    let _ = super::tabs::split_to(&ws, cx, r"C:\root\one\two");
    advance(cx, 300);
    let tab = cx.debug_bounds("tab-0").unwrap();
    let mut at = tab.center();
    at.x -= tab.size.width * 0.25;
    cx.simulate_mouse_move(at, None, Modifiers::none());
    advance(cx, 100);
    over(cx, "cascade-0-0");
    center(cx, "cascade-1-0");
    cx.simulate_mouse_move(gpui::point(px(4.), px(4.)), None, Modifiers::none());
    advance(cx, 500);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    at.x += tab.size.width * 0.5;
    cx.simulate_mouse_move(at, None, Modifiers::none());
    advance(cx, 100);
    over(cx, "cascade-0-0");
    center(cx, "hover-preview");
    assert!(cx.debug_bounds("cascade-menu-1").is_none());
}

#[gpui::test]
#[cfg(windows)]
fn tab_folder_preview(cx: &mut TestAppContext) {
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, data(), shell.clone(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |s| {
                    s.tab_layout = crate::settings::TabLayout::Horizontal;
                    s.tab_hover_delay_ms = 1000;
                    s.folder_close_delay_ms = 0;
                },
                cx,
            );
        });
    });
    ws.update_in(cx, |w, window, cx| {
        w.open_tab(PathBuf::from(r"C:\root\one"), 1, true, window, cx);
    });
    let other = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &other, "other", loaded(r"C:\root\one"));
    ws.update_in(cx, |w, window, cx| w.activate(0, window, cx));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    let tab = center(cx, "tab-1");
    cx.simulate_mouse_move(tab, None, Modifiers::none());
    advance(cx, 800);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    cx.simulate_mouse_move(gpui::point(px(4.), px(4.)), None, Modifiers::none());
    advance(cx, 1100);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    cx.simulate_mouse_move(tab, None, Modifiers::none());
    advance(cx, 1050);
    over(cx, "cascade-0-0");
    over(cx, "cascade-1-0");
    center(cx, "hover-preview");
    assert!(view.update(cx, |v, cx| {
        v.preview
            .read(cx)
            .shown()
            .is_some_and(|p| p.path == Path::new(r"C:\root\one\two\movie.mp4"))
    }));
    let p = center(cx, "cascade-1-0");
    cx.simulate_click(p, Modifiers::none());
    wait_until(cx, &view, "file opened", |_| shell.opened.lock().len() == 1);
    assert_eq!(
        ws.update(cx, |w, _| w.active_view().entity_id()),
        view.entity_id()
    );
    assert!(view.update(cx, |v, _| v.current_path() == Some(Path::new(r"C:\root"))));
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
}

#[gpui::test]
#[cfg(windows)]
fn nested_video_and_open(cx: &mut TestAppContext) {
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, data(), shell.clone(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    over(cx, "cascade-1-0");
    let p = center(cx, "cascade-1-0");
    let preview = center(cx, "hover-preview");
    assert!(!cx.debug_bounds("hover-preview").unwrap().contains(&p));
    assert!(view.update(cx, |v, cx| {
        v.preview
            .read(cx)
            .shown()
            .is_some_and(|p| p.path == Path::new(r"C:\root\one\two\movie.mp4"))
    }));
    assert!(shell.opened.lock().is_empty());
    cx.simulate_mouse_move(preview, None, Modifiers::none());
    advance(cx, 650);
    assert!(cx.debug_bounds("cascade-1-0").is_some());
    assert!(cx.debug_bounds("hover-preview").is_some());
    use crate::video_host::Command;
    wait_until(cx, &view, "playing", |_| {
        shell
            .videos
            .commands()
            .iter()
            .any(|(_, cmd)| matches!(cmd, Command::Play))
    });
    let seek = center(cx, "ql-seek-track");
    cx.simulate_mouse_move(seek, None, Modifiers::none());
    cx.simulate_click(seek, Modifiers::none());
    wait_until(cx, &view, "seek", |_| {
        shell
            .videos
            .commands()
            .iter()
            .any(|(_, cmd)| matches!(cmd, Command::Seek { .. }))
    });
    assert!(cx.debug_bounds("cascade-1-0").is_some());
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.simulate_click(p, Modifiers::none());
    wait_until(cx, &view, "file opened", |_| shell.opened.lock().len() == 1);
    assert!(view.update(cx, |v, _| v.current_path() == Some(Path::new(r"C:\root"))));
    assert!(cx.debug_bounds("cascade-menu-0").is_none());

    // Open the same nested item through the video's own controls.
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    over(cx, "cascade-1-0");
    let at = center(cx, "hover-open-default");
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    wait_until(cx, &view, "nested video launched", |_| shell.opened.lock().len() == 2);
    assert_eq!(shell.opened.lock()[1], PathBuf::from(r"C:\root\one\two\movie.mp4"));
    assert!(!view.update(cx, |v, _| v.quick_look.open));
}
#[gpui::test]
#[cfg(windows)]
fn close_and_navigate(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, data(), Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    cx.simulate_keystrokes("escape");
    advance(cx, 50);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    over(cx, "name-hover-0");
    let p = center(cx, "cascade-0-0");
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.simulate_click(p, Modifiers::none());
    wait_until(cx, &view, "two", loaded(r"C:\root\one\two"));
}
#[gpui::test]
#[cfg(windows)]
fn middle_opens_tab(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    let p = center(cx, "cascade-0-0");
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|s| s.middle_click_foreground = true, cx)
        })
    });
    cx.simulate_mouse_down(p, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Middle, Modifiers::none());
    cx.run_until_parked();
    let next = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &next, "new tab", loaded(r"C:\root\one\two"));
    assert!(view.update(cx, |v, _| v.current_path() == Some(Path::new(r"C:\root"))));
}

#[gpui::test]
#[cfg(windows)]
fn leave_disable_and_context(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, _| window.activate_window());
    let outside = gpui::point(px(5.), px(5.));
    over(cx, "name-hover-0");
    let p = center(cx, "cascade-0-0");
    cx.simulate_mouse_move(p, None, Modifiers::none());
    advance(cx, 80);
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    cx.run_until_parked(); // No clock advance: leaving closes in this event cycle.
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    let enabled = |cx: &mut VisualTestContext, value: bool| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .update(cx, |s, cx| s.update(|s| s.hover_folders = value, cx))
        });
        cx.run_until_parked();
    };
    enabled(cx, false);
    over(cx, "name-hover-0");
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    enabled(cx, true);
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    let p = center(cx, "cascade-1-0");
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    assert!(view.update(cx, |v, _| v.context_menu.open.is_some()));
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    assert!(cx.debug_bounds("cascade-menu-1").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(view.update(cx, |v, _| v.context_menu.open.is_none()));
    assert!(cx.debug_bounds("cascade-menu-1").is_some());
}

#[cfg(windows)]
fn rating_profile() -> (tempfile::TempDir, crate::labs::TestProfile) {
    let disk = tempfile::tempdir().unwrap();
    let plugin = disk.path().join("plugins/star-rating");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("main.rhai"),
        include_str!("../../../../labs/star-rating/main.rhai"),
    )
    .unwrap();
    let _guard = crate::labs::TestProfile;
    crate::labs::mount(disk.path());
    (disk, _guard)
}

#[cfg(windows)]
#[gpui::test]
fn hover_rating_on_tab_keeps_menu_until_pointer_leaves(cx: &mut TestAppContext) {
    let (_disk, _guard) = rating_profile();
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::labs::rating::change(cx, |o| o.kinds[3] = true);
    });
    wait_until(cx, &view, "enable folders", |_| !crate::labs::busy());
    ws.update_in(cx, |w, window, cx| {
        w.open_tab(PathBuf::from(r"C:\root\one"), 1, true, window, cx);
    });
    let other = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &other, "other", loaded(r"C:\root\one"));
    ws.update_in(cx, |w, window, cx| w.activate(0, window, cx));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    over(cx, "tab-1");
    advance(cx, 1500);
    center(cx, "folder-star-0-3");
    cx.simulate_keystrokes("2");
    wait_until(cx, &view, "rate tab", |_| !crate::labs::busy());
    advance(cx, 500);
    center(cx, "cascade-menu-0");
    crate::labs::view(|r| {
        assert_eq!(r.value(&r.columns[0], &PathBuf::from(r"C:\root\one")), 2);
        assert_eq!(r.value(&r.columns[0], &PathBuf::from(r"C:\root")), 0);
    });
    cx.simulate_mouse_move(gpui::point(px(4.), px(4.)), None, Modifiers::none());
    advance(cx, 1500);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
}

#[cfg(windows)]
#[gpui::test]
fn hover_rating_follows_deepest_folder_then_video(cx: &mut TestAppContext) {
    let (_disk, _guard) = rating_profile();
    let (view, cx) = setup(cx, data(), Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    center(cx, "cascade-menu-0");
    assert!(cx.debug_bounds("folder-star-0-3").is_none());
    let rating = |name: &str| crate::labs::view(|r| {
        r.value(&r.columns[0], &PathBuf::from(r"C:\root").join(name))
    });
    let saved = |cx: &mut VisualTestContext| {
        wait_until(cx, &view, "save rating", |_| !crate::labs::busy());
        cx.run_until_parked();
    };
    cx.update(|_, cx| crate::labs::rating::change(cx, |o| o.kinds[3] = true));
    saved(cx);
    center(cx, "folder-star-0-3");
    cx.simulate_keystrokes("3");
    saved(cx);
    assert_eq!(rating("one"), 3);
    assert!(cx.debug_bounds("cascade-menu-0").is_some(), "root lost");
    over(cx, "cascade-0-0");
    center(cx, "cascade-menu-1");
    for (key, n) in [("5", 5), ("0", 0)] {
        cx.simulate_keystrokes(key);
        saved(cx);
        assert_eq!(rating(r"one\two"), n);
        assert_eq!(rating("one"), 3);
        center(cx, "cascade-menu-1");
    }
    let star = center(cx, "folder-star-1-3");
    cx.simulate_click(star, Modifiers::none());
    saved(cx);
    assert_eq!(rating(r"one\two"), 3);
    center(cx, "cascade-menu-1");
    over(cx, "cascade-1-0");
    center(cx, "preview-star-0-3");
    center(cx, "folder-star-0-3");
    center(cx, "folder-star-1-3");
    cx.simulate_keystrokes("4");
    saved(cx);
    assert_eq!(rating(r"one\two\movie.mp4"), 4);
    assert_eq!(rating(r"one\\two"), 3);
    advance(cx, 500);
    center(cx, "hover-preview");
}

#[gpui::test]
#[cfg(windows)]
fn hover_rating_targets_the_visible_picture(cx: &mut TestAppContext) {
    let (_disk, _guard) = rating_profile();
    let fs = FakeFs::new();
    let a = png_bytes(800, 1200);
    let b = png_bytes(1200, 600);
    fs.insert_dir(
        r"C:\pics",
        vec![file("a.png", a.len() as u64), file("b.png", b.len() as u64)],
    );
    fs.set_content(PathBuf::from(r"C:\pics\a.png"), a);
    fs.set_content(PathBuf::from(r"C:\pics\b.png"), b);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\pics");
    wait_until(cx, &view, "pictures", loaded(r"C:\pics"));
    cx.simulate_resize(gpui::size(px(1250.), px(840.)));
    cx.update(|window, _| window.activate_window());
    over(cx,"name-hover-1");
    center(cx,"preview-star-0-3");
    let rating = |name:&str| crate::labs::view(|r|r.value(&r.columns[0], &PathBuf::from(r"C:\pics").join(name)));
    for (key,n) in [("4",4),("0",0)] {
        cx.simulate_keystrokes(key);
        wait_until(cx,&view,"hover rating",|_| !crate::labs::busy());
        assert_eq!(rating("b.png"),n);
        assert_eq!(rating("a.png"),0);
        center(cx,"hover-preview");
    }
}

#[gpui::test]
#[cfg(windows)]
fn hover_picture_fits_portrait_and_landscape(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let a = png_bytes(800, 1200);
    let b = png_bytes(1200, 600);
    fs.insert_dir(
        r"C:\pics",
        vec![file("a.png", a.len() as u64), file("b.png", b.len() as u64)],
    );
    fs.set_content(PathBuf::from(r"C:\pics\a.png"), a);
    fs.set_content(PathBuf::from(r"C:\pics\b.png"), b);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\pics");
    wait_until(cx, &view, "pictures", loaded(r"C:\pics"));
    cx.simulate_resize(gpui::size(px(1250.), px(840.)));
    cx.update(|window, _| window.activate_window());
    for (id, ratio) in [("name-hover-0", 2. / 3.), ("name-hover-1", 2.)] {
        over(cx, id);
        center(cx, "ql-fit-picture");
        let card = cx.debug_bounds("hover-preview").unwrap();
        let stage = cx.debug_bounds("ql-image").unwrap();
        let pic = cx.debug_bounds("ql-fit-picture").unwrap();
        assert_eq!(card.size.width < card.size.height, ratio < 1.);
        assert!(pic.size.width <= stage.size.width + px(1.) && pic.size.height <= stage.size.height + px(1.));
        assert!((pic.size.width / pic.size.height - ratio).abs() < 0.01);
        assert!(
            (stage.center().x - pic.center().x).abs() <= px(1.)
                && (stage.center().y - pic.center().y).abs() <= px(1.),
            "{stage:?} {pic:?}"
        );
        assert!(
            (stage.size.width - pic.size.width).abs() <= px(1.)
                || (stage.size.height - pic.size.height).abs() <= px(1.),
            "{stage:?} {pic:?}"
        );
        cx.simulate_mouse_move(gpui::point(px(3.), px(3.)), None, Modifiers::none());
        advance(cx, 600);
    }
}

#[gpui::test]
#[cfg(windows)]
fn portrait_beside_folder_menu(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let bytes = png_bytes(700, 1100);
    fs.insert_dir(r"C:\root", vec![dir("pages")]);
    fs.insert_dir(
        r"C:\root\pages",
        vec![file("p_189.png", bytes.len() as u64)],
    );
    fs.set_content(PathBuf::from(r"C:\root\pages\p_189.png"), bytes);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &view, "folder", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1000.), px(620.)));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    center(cx, "ql-fit-picture");
    let menu = cx.debug_bounds("cascade-menu-0").unwrap();
    let card = cx.debug_bounds("hover-preview").unwrap();
    let pic = cx.debug_bounds("ql-fit-picture").unwrap();
    let stage = cx.debug_bounds("ql-image").unwrap();
    assert!(card.left() >= menu.right() || card.right() <= menu.left());
    assert!(card.top() >= px(0.) && card.bottom() <= px(620.));
    assert!(card.size.height > card.size.width);
    assert!((pic.size.width / pic.size.height - 7. / 11.).abs() < 0.01);
    assert!(
        (stage.center().x - pic.center().x).abs() <= px(1.)
            && pic.size.width <= stage.size.width + px(1.)
            && (stage.top() - pic.top()).abs() <= px(1.)
            && (stage.bottom() - pic.bottom()).abs() <= px(1.),
        "{stage:?} {pic:?}"
    );
    cx.simulate_mouse_move(pic.center(), None, Modifiers::none());
    cx.simulate_click(pic.center(), Modifiers::none());
    advance(cx, 100);
    assert!(cx.debug_bounds("ql-fit-picture").is_none());
    cx.simulate_click(pic.center(), Modifiers::none());
    advance(cx, 100);
    assert_eq!(cx.debug_bounds("ql-fit-picture"), Some(pic));
}

#[gpui::test]
#[cfg(windows)]
fn hover_waits_for_image_dimensions_before_first_frame(cx: &mut TestAppContext) {
    use crate::explorer::PreviewBody;
    let fs = FakeFs::new();
    let a = png_bytes(800, 600);
    let b = png_bytes(640, 960);
    let dir = Path::new(r"C:\pics");
    let next = dir.join("b.png");
    fs.insert_dir(
        dir,
        vec![file("a.png", a.len() as u64), file("b.png", b.len() as u64)],
    );
    fs.set_content(dir.join("a.png"), a);
    fs.set_content(next.clone(), b);
    let (view, cx) = setup(cx, fs.clone(), Arc::default(), r"C:\pics");
    wait_until(cx, &view, "pictures", loaded(r"C:\pics"));
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx)
            .update(cx, |s, cx| s.update(|st| st.preview_pane = true, cx));
    });
    cx.simulate_keystrokes("down");
    wait_until_app(cx, &view, "first picture in pane", |v, cx| {
        v.preview.read(cx).shown().is_some_and(|p| {
            p.path == dir.join("a.png") && matches!(p.body, PreviewBody::Image { .. })
        })
    });
    fs.hang(&next);
    over(cx, "name-hover-1");
    let loading = view.update(cx, |v, cx| {
        v.preview
            .read(cx)
            .shown()
            .is_some_and(|p| p.path == next && matches!(p.body, PreviewBody::Loading(_)))
    });
    let stale = cx.debug_bounds("ql-image");
    let temporary = cx.debug_bounds("hover-preview");
    fs.release(&next);
    assert!(loading);
    assert!(stale.is_none(), "stale picture during read: {stale:?}");
    assert!(
        temporary.is_none(),
        "temporary card during read: {temporary:?}"
    );
    center(cx, "ql-fit-picture");
    let pic = cx.debug_bounds("ql-fit-picture").unwrap();
    let stage = cx.debug_bounds("ql-image").unwrap();
    assert!(
        (stage.center().x - pic.center().x).abs() <= px(1.)
            && pic.size.width <= stage.size.width + px(1.)
            && (stage.top() - pic.top()).abs() <= px(1.)
            && (stage.bottom() - pic.bottom()).abs() <= px(1.),
        "{stage:?} {pic:?}"
    );
    assert!(pic.size.height > pic.size.width);
}

#[gpui::test]
#[cfg(windows)]
fn hover_pdf_tracks_page_shape(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\pages", vec![file("a.pdf", 50), file("b.pdf", 60)]);
    let shell = Arc::new(FakeShell::default());
    *shell.pdf_test_size.lock() = Some((70, 99));
    let (view, cx) = setup(cx, fs, shell.clone(), r"C:\pages");
    wait_until(cx, &view, "pages", loaded(r"C:\pages"));
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    cx.update(|window, _| window.activate_window());
    for (row, width, height) in [("name-hover-0", 70, 99), ("name-hover-1", 99, 70)] {
        *shell.pdf_test_size.lock() = Some((width, height));
        over(cx, row);
        wait_until_app(cx, &view, "PDF page", |v, cx| {
            v.preview.read(cx).shown().is_some_and(|p|
            matches!(&p.body,crate::explorer::PreviewBody::Pdf(pdf) if pdf.render.width==width))
        });
        center(cx, "hover-preview");
        let card = cx.debug_bounds("hover-preview").unwrap();
        let stage = cx.debug_bounds("ql-stage").unwrap();
        assert_eq!(
            card.size.height > card.size.width,
            height > width,
            "{card:?}"
        );
        assert!(card.size.height <= px(641.));
        let w = stage.size.width - crate::theme::s_24() * 2.;
        let h = stage.size.height - px(2.) - crate::theme::s_24() - crate::theme::scaled_px(56.);
        assert!(
            (h - w * (height as f32 / width as f32)).abs() < px(3.),
            "{stage:?}"
        );
    }
    assert_eq!(shell.pdf_renders.lock().len(), 2);
    assert!(cx.debug_bounds("preview-editor").is_none());
    let open = center(cx, "hover-open-default");
    cx.simulate_click(open, Modifiers::none());
    wait_until(cx, &view, "PDF launched", |_| shell.opened.lock().len() == 1);
    assert_eq!(shell.opened.lock()[0], PathBuf::from(r"C:\pages\b.pdf"));
    assert!(!view.update(cx, |v, _| v.quick_look.open));
}

#[gpui::test]
#[cfg(windows)]
fn child_order_also_sorts_hover(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("book")]);
    fs.insert_dir(
        r"C:\root\book",
        vec![file("p_10.jpg", 20), file("p_2.jpg", 5)],
    );
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, shell.clone(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, _| window.activate_window());
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx)
            .update(cx, |st, cx| st.update(|s| s.hover_order = 0, cx))
    });
    view.update(cx, |v, cx| {
        v.set_sort(SortSpec::by(SortColumn::Name, false, false), cx)
    });
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let at = center(cx, id);
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    };
    click(cx, "sort-options");
    click(cx, "sort-submenu-children");
    click(cx, "child-name-asc");
    cx.simulate_keystrokes("escape escape");
    advance(cx, 400);
    cx.update(|_, cx| {
        let s = &crate::settings::SettingsStore::global(cx).read(cx).settings;
        let saved: crate::settings::Settings =
            serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
        assert_eq!(saved.child_sorts.len(), 1);
        assert_eq!(saved.child_sorts, s.child_sorts);
    });
    over(cx, "name-hover-0");
    click(cx, "cascade-0-0");
    wait_until(cx, &view, "open", |_| !shell.opened.lock().is_empty());
    assert_eq!(
        shell.opened.lock()[0],
        PathBuf::from(r"C:\root\book\p_2.jpg")
    );
}

#[gpui::test]
#[cfg(windows)]
fn pane_hover_keeps_listing_and_player(cx: &mut TestAppContext) {
    use crate::video_host::Command;
    let fs = FakeFs::new();
    let bytes = png_bytes(450, 800);
    fs.insert_dir(r"C:\p", vec![dir("sub")]);
    fs.insert_dir(
        r"C:\p\sub",
        vec![file("a.png", bytes.len() as u64), file("b.mp4", 500000)],
    );
    fs.set_content(PathBuf::from(r"C:\p\sub\a.png"), bytes);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, shell.clone(), r"C:\p");
    wait_until(cx, &view, "load", loaded(r"C:\p"));
    cx.simulate_resize(gpui::size(px(1400.), px(900.)));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.preview_pane = true;
                    st.hover_delay_ms = 450;
                    st.hover_media_width = 640;
                    st.hover_enabled = true;
                },
                cx,
            )
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    let row = center(cx, "preview-row-0");
    let folder = view.update(cx, |v, _| v.preview.clone());
    cx.simulate_mouse_move(row, None, Modifiers::none());
    advance(cx, 200);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    advance(cx, 300);
    center(cx, "ql-fit-picture");
    assert_eq!(center(cx, "preview-row-0"), row);
    assert!(
        cx.debug_bounds("hover-preview").unwrap().right()
            <= cx.debug_bounds("preview-row-0").unwrap().left()
    );
    // Leave a second row after the first card closed, before the new delay elapsed.
    let second = center(cx, "preview-row-1");
    cx.simulate_mouse_move(second, None, Modifiers::none());
    advance(cx, 200);
    cx.simulate_mouse_move(gpui::point(px(12.), px(12.)), None, Modifiers::none());
    advance(cx, 500);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    assert!(shell.videos.commands().is_empty());
    over(cx, "preview-row-1");
    let card = center(cx, "hover-preview");
    assert_eq!(
        cx.debug_bounds("hover-preview").unwrap().size.width,
        px(640.)
    );
    cx.simulate_mouse_move(card, None, Modifiers::none());
    advance(cx, 500);
    wait_until(cx, &view, "playing", |_| {
        shell
            .videos
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Play))
    });
    center(cx, "ql-video-controls");
    let seek = center(cx, "ql-seek-track");
    cx.simulate_mouse_move(seek, None, Modifiers::none());
    cx.simulate_click(seek, Modifiers::none());
    wait_until(cx, &view, "seek", |_| {
        shell
            .videos
            .commands()
            .iter()
            .any(|(_, cmd)| matches!(cmd, Command::Seek { .. }))
    });

    assert_eq!(row, center(cx, "preview-row-0"));
    assert!(shell.opened.lock().is_empty());
    cx.simulate_mouse_move(gpui::point(px(12.), px(12.)), None, Modifiers::none());
    advance(cx, 400);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    assert_eq!(folder, view.update(cx, |v, _| v.preview.clone()));
    over(cx, "preview-row-0");
    center(cx, "ql-fit-picture");
    cx.simulate_click(row, Modifiers::none());
    wait_until(cx, &view, "file opened", |_| shell.opened.lock().len() == 1);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    assert_eq!(shell.opened.lock()[0], PathBuf::from(r"C:\p\sub\a.png"));

    over(cx, "preview-row-1");
    let at = center(cx, "hover-open-default");
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    wait_until(cx, &view, "side video launched", |_| shell.opened.lock().len() == 2);
    assert_eq!(shell.opened.lock()[1], PathBuf::from(r"C:\p\sub\b.mp4"));
    assert_eq!(folder, view.update(cx, |v, _| v.preview.clone()));
    assert!(!view.update(cx, |v, _| v.quick_look.open));
}

#[gpui::test]
#[cfg(windows)]
fn folder_close_delay_cancels_on_reentry(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, data(), Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|s| s.folder_close_delay_ms = 360, cx);
            let saved = serde_json::to_vec(&store.settings).unwrap();
            let restored: crate::settings::Settings = serde_json::from_slice(&saved).unwrap();
            assert_eq!(restored.folder_close_delay_ms, 360);
            assert_eq!(restored.hover_delay_ms, 500);
        });
    });
    let outside = gpui::point(px(5.), px(5.));
    over(cx, "name-hover-0");
    let item = center(cx, "cascade-0-0");
    cx.simulate_mouse_move(item, None, Modifiers::none());
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    advance(cx, 300);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    cx.simulate_mouse_move(item, None, Modifiers::none());
    advance(cx, 100);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    advance(cx, 350);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    advance(cx, 20);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
}

#[gpui::test]
#[cfg(windows)]
fn folder_width_by_level_and_setting(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("one")]);
    fs.insert_dir(r"C:\root\one", vec![dir("two")]);
    let long = "長い名前のテスト".repeat(22);
    fs.insert_dir(r"C:\root\one\two", vec![file(&long, 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &view, "load", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1600.), px(900.)));
    cx.update(|window, _| window.activate_window());
    let widths = |cx: &mut VisualTestContext| {
        over(cx, "name-hover-0");
        over(cx, "cascade-0-0");
        center(cx, "cascade-1-0");
        let a = cx.debug_bounds("cascade-menu-0").unwrap();
        let b = cx.debug_bounds("cascade-menu-1").unwrap();
        assert!(
            a.right() <= b.left() || b.right() <= a.left(),
            "{a:?} {b:?}"
        );
        cx.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
        advance(cx, 100);
        (a.size.width, b.size.width)
    };
    assert_eq!(widths(cx), (px(272.), px(480.)));
    let configure = |cx: &mut VisualTestContext, fit: bool, max: u16| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(
                    |s| {
                        s.folder_menu_width = 184;
                        s.folder_menu_fit = fit;
                        s.folder_menu_max_width = max;
                    },
                    cx,
                );
                let saved = serde_json::to_vec(&store.settings).unwrap();
                let restored: crate::settings::Settings = serde_json::from_slice(&saved).unwrap();
                assert_eq!(
                    (
                        restored.folder_menu_width,
                        restored.folder_menu_fit,
                        restored.folder_menu_max_width
                    ),
                    (184, fit, max)
                );
            })
        });
        cx.run_until_parked();
    };
    configure(cx, false, 480);
    assert_eq!(widths(cx), (px(184.), px(184.)));
    configure(cx, true, 360);
    assert_eq!(widths(cx), (px(184.), px(360.)));
    configure(cx, true, 1200);
    let (a, b) = widths(cx);
    assert_eq!(a, px(184.));
    assert!(b > px(360.) && b <= px(720.), "{b:?}");
}

#[gpui::test]
#[cfg(windows)]
fn stationary_pointer_clear_of_wide_name_preview(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let bytes = png_bytes(1200, 675);
    fs.insert_dir(r"C:\media", vec![file("a.png", bytes.len() as u64), file("b.mp4", 500000)]);
    fs.set_content(PathBuf::from(r"C:\media\a.png"), bytes);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\media");
    wait_until(cx, &view, "load", loaded(r"C:\media"));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|s| {
                s.column_widths.name = Some(430);
                s.hover_media_width = 600;
                s.hover_delay_ms = 240;
            }, cx);
        });
    });
    for width in [1100., 960., 800.] {
        cx.simulate_resize(gpui::size(px(width), px(760.)));
        for row in ["name-hover-0", "name-hover-1"] {
            let at = center(cx, row);
            cx.simulate_mouse_move(at, None, Modifiers::none());
            advance(cx, 300);
            center(cx, "hover-preview");
            for _ in 0..30 {
                advance(cx, 100);
                let card = cx.debug_bounds("hover-preview").expect("stationary preview disappeared");
                assert!(!card.contains(&at), "{width}: {card:?} covers {at:?}");
            }
            cx.simulate_mouse_move(gpui::point(px(2.), px(750.)), None, Modifiers::none());
            advance(cx, 1200);
            assert!(cx.debug_bounds("hover-preview").is_none());
        }
    }
}

#[gpui::test]
#[cfg(windows)]
fn hover_media_width_is_independent_and_fits(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let bytes = png_bytes(1800, 900);
    fs.insert_dir(
        r"C:\media",
        vec![file("a.png", bytes.len() as u64), file("b.mp4", 500000)],
    );
    fs.set_content(PathBuf::from(r"C:\media\a.png"), bytes);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\media");
    wait_until(cx, &view, "load", loaded(r"C:\media"));
    cx.simulate_resize(gpui::size(px(1800.), px(1000.)));
    cx.update(|window, _| window.activate_window());
    for max in [300u16, 740, 1200] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|s| s.hover_media_width = max, cx);
                let saved = serde_json::to_vec(&store.settings).unwrap();
                let restored: crate::settings::Settings = serde_json::from_slice(&saved).unwrap();
                assert_eq!(restored.hover_media_width, max);
                assert_eq!(restored.folder_menu_max_width, 480);
            })
        });
        for (row, body) in [("name-hover-0", "ql-fit-picture"), ("name-hover-1", "ql-video-controls")] {
            over(cx, row);
            center(cx, body);
            let card = cx.debug_bounds("hover-preview").unwrap();
            let open = center(cx, "hover-open-default");
            assert!(card.contains(&open));
            if row == "name-hover-1" {
                let sound = center(cx, "ql-video-mute");
                cx.simulate_mouse_move(sound, None, Modifiers::none());
                cx.run_until_parked();
                center(cx, "ql-video-volume");
                let open = cx.debug_bounds("hover-open-default").unwrap();
                let full = cx.debug_bounds("ql-video-fullscreen").unwrap();
                assert!(!open.intersects(&full) && full.right() <= card.right() && open.bottom() <= card.bottom(),
                    "{open:?} {full:?} {card:?}");
            }
            let width = px(f32::from(max));
            assert!(
                card.size.width <= width && card.left() >= px(0.) && card.right() <= px(1800.),
                "{card:?}"
            );
            if max < 1200 {
                assert!((card.size.width - width).abs() <= px(1.), "{card:?}");
            }
            if row == "name-hover-0" {
                let pic = cx.debug_bounds(body).unwrap();
                assert!((pic.size.width / pic.size.height - 2.).abs() < 0.01);
            }
            cx.simulate_mouse_move(gpui::point(px(3.), px(3.)), None, Modifiers::none());
            advance(cx, 600);
        }
    }
}

#[gpui::test]
#[cfg(windows)]
fn details_hover_scope(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    cx.update(|window, _| window.activate_window());
    let p = center(cx, "name-hover-0");
    let name = cx.debug_bounds("name-hover-0").unwrap();
    let other = gpui::point(name.right() + px(24.), p.y);
    assert!(cx.debug_bounds("row-0").unwrap().contains(&other));
    cx.simulate_mouse_move(other, None, Modifiers::none());
    advance(cx, 650);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    cx.simulate_mouse_move(
        gpui::point(name.right() - px(4.), p.y),
        None,
        Modifiers::none(),
    );
    advance(cx, 650);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    cx.simulate_mouse_move(gpui::point(px(5.), px(5.)), None, Modifiers::none());
    advance(cx, 650);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx)
            .update(cx, |s, cx| s.update(|s| s.hover_name_only = false, cx))
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(other, None, Modifiers::none());
    advance(cx, 650);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
}

#[gpui::test]
#[cfg(windows)]
fn hover_open_default_uses_preview_not_selection(cx: &mut TestAppContext) {
    use crate::video_host::Command;
    let fs = FakeFs::new();
    let bytes = png_bytes(90, 240);
    fs.insert_dir(
        r"C:\open",
        vec![file("a.png", bytes.len() as u64), file("b.mp4", 500000)],
    );
    fs.set_content(PathBuf::from(r"C:\open\a.png"), bytes);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, shell.clone(), r"C:\open");
    wait_until(cx, &view, "load", loaded(r"C:\open"));
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("down");
    over(cx, "name-hover-1");
    center(cx, "ql-video-controls");
    let at = center(cx, "hover-open-default");
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    wait_until(cx, &view, "video closed and launched", |_| {
        shell.opened.lock().len() == 1
            && shell.videos.commands().iter().any(|(_, c)| matches!(c, Command::Close))
    });
    assert_eq!(shell.opened.lock()[0], PathBuf::from(r"C:\open\b.mp4"));
    assert!(view.update(cx, |v, _| !v.quick_look.open && v.selection.contains("a.png")));
    over(cx, "name-hover-0");
    center(cx, "ql-fit-picture");
    let at = center(cx, "hover-open-default");
    assert!(cx.debug_bounds("hover-preview").unwrap().contains(&at));
    cx.simulate_click(at, Modifiers::none());
    wait_until(cx, &view, "image launched", |_| shell.opened.lock().len() == 2);
    assert_eq!(shell.opened.lock()[1], PathBuf::from(r"C:\open\a.png"));
    assert!(!view.update(cx, |v, _| v.quick_look.open));
}

#[gpui::test]
#[cfg(windows)]
fn hover_timed_player_and_diagonal_aim(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\timed",
        vec![file("a-tiny-hover.mp4", 500000), file("b.mp4", 500000)],
    );
    let shell = Arc::new(FakeShell::default());
    shell
        .timed_supported
        .store(true, std::sync::atomic::Ordering::Relaxed);
    // Exercise the production forwarding layer for detection and launch.
    let routed =
        crate::remote_shell::RemoteShell::new(shell.clone(), crate::remote_shell::test_remotes());
    let (view, cx) = setup_with_shell(cx, fs, Arc::new(routed), r"C:\timed");
    wait_until(cx, &view, "load", loaded(r"C:\timed"));
    cx.simulate_resize(gpui::size(px(1400.), px(850.)));
    cx.update(|window, _| window.activate_window());
    let mods = Modifiers::none();
    for (i, (width, fraction, expected)) in [(300, 0.05, 3000), (480, 0.5, 30000), (480, 0., 0)]
        .into_iter()
        .enumerate()
    {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|s| s.hover_media_width = width, cx)
            })
        });
        cx.simulate_mouse_move(gpui::point(px(5.), px(5.)), None, mods);
        advance(cx, 500);
        over(cx, "name-hover-0");
        center(cx, "ql-video-controls");
        wait_until_app(cx, &view, "small poster", |v, cx| {
            v.preview
                .read(cx)
                .shown()
                .is_some_and(|p| matches!(p.body, crate::explorer::PreviewBody::Image { width: 160, .. }))
        });
        advance(cx, 20);
        assert!(cx.debug_bounds("hover-launch-options").is_none());
        center(cx, "hover-open-default");
        let card = cx.debug_bounds("hover-preview").unwrap();
        assert_eq!(card.size.width, px(width as f32));
        let source = center(cx, "name-hover-0");
        let toward = gpui::point(source.x + px(4.), source.y + px(24.));
        assert!(!card.contains(&toward));
        cx.simulate_mouse_move(toward, None, mods);
        advance(cx, 220);
        assert!(view.update(cx, |v, _| v.quick_look.open));
        let bar = cx.debug_bounds("ql-seek-track").unwrap();
        let seek = |f: f32| gpui::point(bar.left() + bar.size.width * f, bar.center().y);
        let mute = center(cx, "ql-video-mute");
        cx.simulate_mouse_move(mute, None, mods);
        advance(cx, 30);
        let full = cx.debug_bounds("ql-video-fullscreen").unwrap();
        assert!(full.right() <= card.right(), "{full:?} {card:?} {bar:?}");
        cx.simulate_mouse_move(seek(fraction), None, mods);
        advance(cx, 350);
        let target = center(cx, "hover-seek-launch");
        let start = seek(fraction);
        for n in 1..=10 {
            cx.simulate_mouse_move(start + (target - start) * (n as f32 / 10.), None, mods);
            advance(cx, 10);
        }
        assert!(card.contains(&target));
        cx.simulate_mouse_move(target, None, mods);
        advance(cx, 100);
        cx.simulate_click(target, mods);
        wait_until(cx, &view, "launched at time", |_| {
            shell.timed.lock().len() == i + 1
        });
        assert_eq!(
            shell.timed.lock()[i],
            (PathBuf::from(r"C:\timed\a-tiny-hover.mp4"), expected)
        );
        assert!(shell.opened.lock().is_empty());
        assert!(!view.update(cx, |v, _| v.quick_look.open));
    }
}

#[gpui::test]
#[cfg(windows)]
fn hover_folder_diagonal_with_zero_delay(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, data(), Arc::default(), r"C:\root");
    wait_until(cx, &view, "load", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1400.), px(850.)));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|s| s.folder_close_delay_ms = 0, cx)
        });
    });
    over(cx, "name-hover-0");
    let item = center(cx, "cascade-0-0");
    let source = center(cx, "name-hover-0");
    let p = gpui::point(source.x + px(6.), source.y - px(23.));
    assert!(!cx.debug_bounds("name-hover-0").unwrap().contains(&p));
    assert!(!cx.debug_bounds("cascade-menu-0").unwrap().contains(&p));
    cx.simulate_mouse_move(p, None, Modifiers::none());
    advance(cx, 200);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    cx.simulate_mouse_move(item, None, Modifiers::none());
    advance(cx, 500);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
}

#[gpui::test]
#[cfg(windows)]
fn hover_aim_does_not_stick_when_pointer_stops(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\stop", vec![file("a.mp4", 500000)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\stop");
    wait_until(cx, &view, "load", loaded(r"C:\stop"));
    cx.simulate_resize(gpui::size(px(1400.), px(850.)));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    center(cx, "hover-open-default");
    assert!(cx.debug_bounds("hover-launch-options").is_none());
    let source = center(cx, "name-hover-0");
    cx.simulate_mouse_move(
        gpui::point(source.x + px(4.), source.y + px(24.)),
        None,
        Modifiers::none(),
    );
    advance(cx, 200);
    assert!(view.update(cx, |v, _| v.quick_look.open));
    advance(cx, 250);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
}

#[gpui::test]
#[cfg(windows)]
fn hover_diagonal_crossing_siblings_keeps_the_original_video(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("one")]);
    fs.insert_dir(
        r"C:\root\one",
        (0..9).map(|i| file(&format!("{i}.mp4"), 500000)).collect(),
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1700.), px(960.)));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    over(cx, "cascade-0-1");
    let from = center(cx, "cascade-0-1");
    center(cx, "hover-preview");
    let card = cx.debug_bounds("hover-preview").unwrap();
    let original = view.update(cx, |v, cx| v.preview.read(cx).shown().unwrap().path.clone());
    let dx = card.left() - from.x;
    assert!(dx > px(60.));
    // Cross several files over 600 ms. A real pointer reports x/y changes
    // separately and briefly reverses by a pixel while travelling diagonally.
    for n in 1..20 {
        let x = from.x + dx * (n as f32 / 20.);
        let y = from.y + px(n as f32 * 5.);
        cx.simulate_mouse_move(gpui::point(x, y), None, Modifiers::none());
        advance(cx, 10);
        cx.simulate_mouse_move(gpui::point(x - px(1.), y + px(1.)), None, Modifiers::none());
        advance(cx, 20);
        assert_eq!(
            view.update(cx, |v, cx| v
                .preview
                .read(cx)
                .shown()
                .map(|p| p.path.clone())),
            Some(original.clone()),
            "step {n}"
        );
    }
    cx.simulate_mouse_move(card.center(), None, Modifiers::none());
    advance(cx, 650);
    assert_eq!(
        view.update(cx, |v, cx| v.preview.read(cx).shown().unwrap().path.clone()),
        original
    );
}

#[gpui::test]
#[cfg(windows)]
fn hover_diagonal_below_short_nested_menu(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, data(), Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1800.), px(960.)));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    s.folder_close_delay_ms = 0;
                    s.hover_media_width = 480;
                },
                cx,
            )
        });
    });
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    let row = center(cx, "cascade-1-0");
    let source = gpui::point(
        cx.debug_bounds("cascade-menu-1").unwrap().right() - px(197.),
        row.y,
    );
    cx.simulate_mouse_move(source, None, Modifiers::none());
    advance(cx, 650);
    let card = center(cx, "hover-preview");
    assert!(card.x > source.x);
    for (x, y) in [
        (21., 29.),
        (45., 54.),
        (44., 56.),
        (77., 74.),
        (122., 111.),
        (180., 125.),
    ] {
        let p = source + gpui::point(px(x), px(y));
        cx.simulate_mouse_move(p, None, Modifiers::none());
        advance(cx, 165);
        assert!(
            cx.debug_bounds("cascade-menu-1").is_some(),
            "lost menu at {x}"
        );
        assert!(
            cx.debug_bounds("hover-preview").is_some(),
            "lost video at {x}"
        );
    }
    cx.simulate_mouse_move(card, None, Modifiers::none());
    advance(cx, 650);
    assert!(cx.debug_bounds("hover-preview").is_some());
    assert!(cx.debug_bounds("cascade-menu-1").is_some());
}

#[gpui::test]
#[cfg(windows)]
fn hover_unplayable_portrait_fits_stage_and_toggles_actual_size(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\posters", vec![file("nocodec-portrait.mp4", 500000)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\posters");
    wait_until(cx, &view, "load", loaded(r"C:\posters"));
    cx.simulate_resize(gpui::size(px(1400.), px(1260.)));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|s| s.hover_media_width = 480, cx)
        });
    });
    over(cx, "name-hover-0");
    center(cx, "ql-video-note");
    center(cx, "ql-fit-picture");
    let stage = cx.debug_bounds("ql-image").unwrap();
    let pic = cx.debug_bounds("ql-fit-picture").unwrap();
    assert!((pic.size.width - px(480.)).abs() <= px(1.), "{pic:?}");
    assert!((pic.size.height - stage.size.height).abs() <= px(2.));
    assert!((pic.size.width / pic.size.height - 9. / 16.).abs() < 0.001);
    let zoom = center(cx, "ql-zoom");
    assert!(
        cx.debug_bounds("ql-video-note").unwrap().bottom()
            <= cx.debug_bounds("ql-zoom").unwrap().top()
    );
    cx.simulate_mouse_move(zoom, None, Modifiers::none());
    cx.simulate_click(zoom, Modifiers::none());
    advance(cx, 30);
    assert!(cx.debug_bounds("ql-fit-picture").is_none());
    let zoom = center(cx, "ql-zoom");
    cx.simulate_click(zoom, Modifiers::none());
    advance(cx, 30);
    assert_eq!(cx.debug_bounds("ql-fit-picture"), Some(pic));
}
#[gpui::test]
#[cfg(windows)]
fn tab_menu_anchor_and_sort_button(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![file("a.txt", 10), file("b.txt", 4)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, shell.clone(), r"C:\root");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |st, cx| {
            st.update(
                |s| {
                    s.tab_layout = crate::settings::TabLayout::Horizontal;
                    s.tab_hover_delay_ms = 100;
                },
                cx,
            )
        });
    });
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    over(cx, "tab-0");
    center(cx, "cascade-0-0");
    let tab = cx.debug_bounds("tab-0").unwrap();
    let menu = cx.debug_bounds("cascade-menu-0").unwrap();
    assert!((menu.left() - tab.left()).abs() <= px(1.));
    assert!((menu.top() - tab.bottom()).abs() <= px(1.));
    // Inherit by default. Picking a column first exposes its direction controls.
    for id in ["cascade-order-0", "cascade-pick-0-0-1", "cascade-order-0", "cascade-pick-0-1-1", "cascade-0-0"] {
        assert_eq!(cx.debug_bounds("cascade-menu-0"), Some(menu));
        if id == "cascade-pick-0-1-1" {
            // Only two rows fit. Scroll Descending into the first visible row.
            let position = center(cx, "cascade-pick-0-0-0");
            let dy = position.y - center(cx, id).y;
            cx.simulate_mouse_move(position, None, Modifiers::none());
            cx.simulate_event(gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), dy)),
                ..Default::default()
            });
            cx.run_until_parked();
        }
        let at = center(cx, id);
        assert!(menu.contains(&at), "{id} is outside the visible menu");
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }
    wait_until(cx, &view, "open sorted item", |_| {
        !shell.opened.lock().is_empty()
    });
    assert_eq!(shell.opened.lock()[0], PathBuf::from(r"C:\root\b.txt"));
}

#[gpui::test]
#[cfg(windows)]
fn stationary_pointer_on_a_new_tab_and_reverse_exit(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    for path in [r"C:\a", r"C:\b"] {
        let a = png_bytes(400, 300);
        fs.insert_dir(path, vec![file("image.png", a.len() as u64)]);
        fs.set_content(PathBuf::from(path).join("image.png"), a);
    }
    let (ws, cx) = setup_workspace(cx, fs, r"C:\a");
    let a = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &a, "a", loaded(r"C:\a"));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |s| {
                    s.tab_layout = crate::settings::TabLayout::Horizontal;
                    s.hover_enabled = true;
                    s.hover_delay_ms = 500;
                    s.tab_hover_delay_ms = 750;
                    s.hover_tabs = true;
                    s.hover_name_only = true;
                    s.hover_icons = 0;
                },
                cx,
            )
        });
    });
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    ws.update_in(cx, |w, window, cx| {
        w.open_tab(PathBuf::from(r"C:\b"), 1, true, window, cx)
    });
    let b = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &b, "b", loaded(r"C:\b"));
    for v in [&a, &b] {
        v.update(cx, |v, cx| {
            v.pick_view_mode(crate::explorer::ViewMode::Icons, cx)
        });
    }
    advance(cx, 300);

    let p = center(cx, "tile-visual-0");
    over(cx, "tile-visual-0");
    center(cx, "hover-preview");
    ws.update_in(cx, |w, win, cx| w.activate(0, win, cx));
    advance(cx, 750);
    center(cx, "hover-preview");
    let card = cx.debug_bounds("hover-preview").unwrap();
    let tile = cx.debug_bounds("tile-visual-0").unwrap();
    assert!(card.top() >= tile.bottom() || card.bottom() <= tile.top());
    let dy = if card.top() > p.y { -15. } else { 15. };
    cx.simulate_mouse_move(p + gpui::point(px(0.), px(dy)), None, Modifiers::none());
    advance(cx, 5);
    assert!(cx.debug_bounds("hover-preview").is_none());
    advance(cx, 750);
    assert!(cx.debug_bounds("hover-preview").is_none());
    // Jitter at the dismissal point must not cause a popup loop.
    cx.simulate_mouse_move(p + gpui::point(px(1.), px(dy)), None, Modifiers::none());
    advance(cx, 750);
    assert!(cx.debug_bounds("hover-preview").is_none());
    // Returning to the centre of this same tile should rearm the normal timer.
    cx.simulate_mouse_move(p, None, Modifiers::none());
    advance(cx, 300);
    assert!(cx.debug_bounds("hover-preview").is_none());
    advance(cx, 450);
    center(cx, "hover-preview");
}

#[gpui::test]
#[cfg(windows)]
fn grid_popup_wraps_and_wheel_reaches_the_last_item(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(
        r"C:\root\one",
        (0..100).map(|i| file(&format!("{i:03}.txt"), 1)).collect(),
    );
    let (v, cx) = setup(cx, fs, Arc::new(FakeShell::default()), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1440.), px(840.)));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx)
            .update(cx, |st, cx| st.update(|s| s.hover_grid = 3, cx));
    });
    over(cx, "name-hover-0");
    let a = center(cx, "cascade-0-0");
    let b = center(cx, "cascade-0-1");
    assert!(b.x > a.x && a.y == b.y);
    cx.simulate_mouse_move(a, None, Modifiers::none());
    cx.simulate_event(gpui::ScrollEvent {
        position: a,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-20000.))),
        ..Default::default()
    });
    advance(cx, 30);
    center(cx, "cascade-0-99");
}

#[gpui::test]
#[cfg(windows)]
fn marker_jumps_to_first_file_without_selecting(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\markers",
        (0..100)
            .map(|i| dir(&format!("a{i:03}")))
            .chain((0..100).map(|i| file(&format!("b{i:03}.txt"), 1)))
            .collect(),
    );
    let (v, cx) = setup(cx, fs, Arc::default(), r"C:\markers");
    wait_until(cx, &v, "load", loaded(r"C:\markers"));
    cx.simulate_resize(gpui::size(px(1200.), px(680.)));
    advance(cx, 100);
    let bounds = v.update(cx, |v, _| v.list_bounds_for_test());
    let p = gpui::point(bounds.right() - px(4.), bounds.center().y - px(3.));
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.simulate_click(p, Modifiers::none());
    advance(cx, 50);
    let offset = v.update(cx, |v, _| v.list_scroll_for_test().y);
    assert!(
        offset < -bounds.size.height * 2.,
        "expected jump, got {offset:?} at {p:?} in {bounds:?}"
    );
    assert!(v.update(cx, |v, _| v.selection.is_empty()));
    let track = cx.debug_bounds("list-track-host").unwrap();
    for y in [track.bottom() - px(6.), track.top() + px(6.)] {
        let pos = gpui::point(track.right() - px(4.), y);
        cx.simulate_mouse_move(pos, None, Modifiers::none());
        cx.simulate_click(pos, Modifiers::none());
        advance(cx, 50);
        let y_offset = v.update(cx, |v, _| v.list_scroll_for_test().y);
        if y > bounds.center().y { assert!(y_offset < offset, "{y_offset:?} {offset:?} {track:?} {bounds:?}"); }
        else { assert_eq!(y_offset, px(0.)); }
    }
}

#[gpui::test]
#[cfg(windows)]
fn office_hover_uses_available_space(cx: &mut TestAppContext) {
    use arke_core::office::fixtures;
    let fs = FakeFs::new();
    let deck = fixtures::pptx(&[("One", &["a"]), ("Two", &[]), ("Three", &["b"])], None);
    let book = fixtures::xlsx(
        &[
            ("Data", r#"<row r="1"><c r="A1"><v>1</v></c></row>"#),
            ("More", r#"<row r="2"><c r="B2"><v>2</v></c></row>"#),
        ],
        &[],
        "",
    );
    let doc = fixtures::docx(
        r#"<w:p><w:pPr><w:pStyle w:val="h1"/></w:pPr><w:r><w:t>Hi</w:t></w:r></w:p>"#,
    );
    let mut locked = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    locked.resize(1024, 0);
    let files = [
        ("a.pptx", deck),
        ("b.xlsx", book),
        ("c.docx", doc),
        ("d.docx", locked),
        ("e.doc", b"old".to_vec()),
    ];
    fs.insert_dir(
        r"C:\o",
        files
            .iter()
            .map(|(name, bytes)| file(name, bytes.len() as u64))
            .collect(),
    );
    for (name, bytes) in files {
        fs.set_content(Path::new(r"C:\o").join(name), bytes);
    }
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, shell, r"C:\o");
    wait_until(cx, &view, "load", loaded(r"C:\o"));

    cx.simulate_resize(gpui::size(px(1600.), px(960.)));
    cx.update(|window, _| window.activate_window());
    for id in ["name-hover-0", "name-hover-1", "name-hover-2"] {
        over(cx, id);
        center(cx, "hover-preview");
        let b = cx.debug_bounds("hover-preview").unwrap();
        assert!(
            b.size.width > px(480.)
                && b.size.height > px(336.)
                && b.right() <= px(1601.)
                && b.left() >= px(0.),
            "{id}: {b:?}"
        );
        cx.simulate_mouse_move(gpui::point(px(3.), px(3.)), None, Modifiers::none());
        advance(cx, 600);
    }
}

#[gpui::test]
#[cfg(windows)]
fn status_hover_types(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root\one");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "nested", loaded(r"C:\root\one"));
    cx.update(|w, _| w.activate_window());
    advance(cx, 100);
    over(cx, "status-hover-preview");
    let item = center(cx, "hover-kind-0");
    cx.simulate_mouse_move(item, None, Modifiers::none());
    cx.simulate_click(item, Modifiers::none());
    advance(cx, 300);
    let bits = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .hover_disabled_types
        })
    };
    assert_eq!(bits(cx), 1);
    center(cx, "hover-kind-1");
    cx.simulate_mouse_move(gpui::point(px(10.), px(4.)), None, Modifiers::none());
    advance(cx, 400);
    assert!(cx.debug_bounds("hover-kind-0").is_none());
    cx.simulate_keystrokes("ctrl-f shift-tab");
    cx.simulate_keystrokes("down down space");
    assert_eq!(bits(cx), 3);
    cx.simulate_keystrokes("escape enter");
    cx.update(|_, cx| {
        assert!(
            !crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .hover_enabled
        )
    });
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| {
        assert!(
            crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .hover_enabled
        )
    });
    assert_eq!(bits(cx), 3);
    advance(cx, 100);
    assert!(cx.debug_bounds("hover-kind-0").is_none());
}

#[gpui::test]
fn compact_crumb_hover_and_status_toggle(cx: &mut TestAppContext) {
    let (ws, cx) = setup_workspace(cx, data(), r"C:\root\one");
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "nested", loaded(r"C:\root\one"));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |st, cx| {
            st.update(|s| { s.hover_folders = true; s.hover_enabled = true; }, cx);
        });
    });
    for (width, height, scale) in [(1280.,720.,1.),(1366.,768.,1.25),(1280.,720.,1.5)] {
        cx.simulate_resize(gpui::size(px(width/scale), px(height/scale)));
        advance(cx, 50);
        over(cx, "crumb-target-1");
        center(cx, "cascade-0-0");
        let b = cx.debug_bounds("cascade-menu-0").unwrap();
        assert!(b.right() <= px(width/scale + 1.) && b.bottom() <= px(height/scale + 1.));
        let toggle = center(cx, "status-hover-preview");
        for expected in [false, true] {
            cx.simulate_mouse_move(toggle, None, Modifiers::none());
            cx.simulate_click(toggle, Modifiers::none());
            advance(cx, 350);
            cx.update(|_, cx| assert_eq!(crate::settings::SettingsStore::global(cx).read(cx).settings.hover_enabled, expected));
        }
    }
}

#[gpui::test]
#[cfg(windows)]
fn cascade_drag_outside_keeps_popup_until_release(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(r"C:\root\one", (0..150).map(|i| file(&format!("{i:03}.txt"), 1)).collect());
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1024.), px(576.)));
    cx.update(|window, cx| {
        window.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |st, cx| {
            st.update(|s| { s.folder_close_delay_ms = 0; s.scroll_ends = true; }, cx);
        });
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    let b = cx.debug_bounds("cascade-menu-0").unwrap();
    let first = cx.debug_bounds("cascade-0-0").unwrap();
    let start = gpui::point(b.right() - px(9.), first.top() + px(26.));
    let outside = gpui::point(b.right() + px(50.), b.bottom() + px(12.));
    cx.simulate_mouse_move(start, None, Modifiers::none());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    advance(cx, 650);
    assert!(cx.debug_bounds("cascade-menu-0").is_some());
    center(cx, "cascade-0-149");
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    advance(cx, 700);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
}

#[gpui::test]
fn cascade_wheel_previews_row_under_stationary_pointer(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let path = r"C:\root\one";
    let image = png_bytes(160, 100);
    let mut entries = Vec::new();
    for ix in 0..80 {
        let name = format!("{ix:03}.png");
        entries.push(file(&name, image.len() as u64));
        fs.set_content(Path::new(path).join(name), image.clone());
    }
    fs.insert_dir(path, entries);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1024.), px(576.)));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.hover_delay_ms = 500, cx);
        });
    });
    over(cx, "name-hover-0");
    let position = center(cx, "cascade-0-2");
    let pitch = cx.debug_bounds("cascade-0-2").unwrap().size.height;
    cx.simulate_mouse_move(position, None, Modifiers::none());
    for (rows, target, id) in [(16., 18, "cascade-0-18"), (-3., 15, "cascade-0-15")] {
        advance(cx, 250);
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), -pitch * rows)),
            ..Default::default()
        });
        advance(cx, 300);
        assert!(cx.debug_bounds(id).unwrap().contains(&position));
        assert!(cx.debug_bounds("hover-preview").is_none());
        advance(cx, 250);
        center(cx, "ql-fit-picture");
        let expected = Path::new(path).join(format!("{target:03}.png"));
        assert_eq!(view.update(cx, |v, cx| {
            v.preview.read(cx).shown().map(|p| p.path.clone())
        }), Some(expected));
    }
}

#[gpui::test]
fn pin_cascade_move_and_toggle(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let image = png_bytes(300, 200);
    fs.insert_dir(r"C:\root\one", vec![file("a.png", image.len() as u64)]);
    fs.set_content(PathBuf::from(r"C:\root\one\a.png"), image);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1024.), px(576.)));
    cx.update(|window, _| window.activate_window());
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    center(cx, "ql-fit-picture");
    let pin = center(cx, "hover-pin-button");
    cx.simulate_mouse_move(pin, None, Modifiers::none());
    cx.simulate_click(pin, Modifiers::none());
    advance(cx, 650);
    assert!(view.update(cx, |v, _| v.hover_pinned()));
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    let title = center(cx, "hover-drag-title");
    let to = title + gpui::point(px(-70.), px(24.));
    cx.simulate_mouse_down(title, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    advance(cx, 100);
    assert!(center(cx, "hover-drag-title").x < title.x);
    over(cx, "name-hover-0");
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
    assert!(cx.debug_bounds("ql-fit-picture").is_some());
    cx.dispatch_action(crate::explorer::ToggleHoverPreview);
    advance(cx, 400);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    cx.update(|_, cx| assert!(!crate::settings::SettingsStore::global(cx).read(cx).settings.hover_enabled));
}

#[gpui::test]
fn icon_hover_zones_and_pin_selection(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let path = r"C:\grid";
    let image = png_bytes(160, 100);
    fs.insert_dir(path, vec![file("a.png", 100), file("b.png", 100)]);
    for name in ["a.png", "b.png"] {
        fs.set_content(Path::new(path).join(name), image.clone());
    }
    let (view, cx) = setup(cx, fs, Arc::default(), path);
    wait_until(cx, &view, "grid", loaded(path));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.hover_icons = 1, cx);
        });
    });
    view.update(cx, |v, cx| v.pick_view_mode(crate::explorer::ViewMode::Icons, cx));
    advance(cx, 300);
    over(cx, "tile-visual-0");
    assert!(cx.debug_bounds("hover-preview").is_none());
    over(cx, "hover-part-0");
    center(cx, "ql-fit-picture");
    over(cx, "tile-visual-0");
    assert!(cx.debug_bounds("hover-preview").is_some(), "keep across the same tile");
    cx.dispatch_action(crate::explorer::PinHoverPreview);
    advance(cx, 100);
    assert!(view.update(cx, |v, _| v.hover_pinned()));
    let other = center(cx, "hover-part-1");
    cx.simulate_mouse_move(other, None, Modifiers::none());
    cx.simulate_click(other, Modifiers::none());
    advance(cx, 750);
    assert!(view.update(cx, |v, cx| v.preview.read(cx).shown().is_some_and(|p| p.path.ends_with("a.png"))));
    cx.simulate_keystrokes("escape");
    advance(cx, 300);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    cx.update(|_, cx| crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
        s.update(|st| st.hover_icons = 2, cx);
    }));
    advance(cx, 600);
    assert!(cx.debug_bounds("hover-preview").is_none());
    over(cx, "hover-part-0");
    center(cx, "ql-fit-picture");
}

#[gpui::test]
fn list_and_photos_hover_scope(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let path = r"C:\photos";
    let image = png_bytes(160, 100);
    fs.insert_dir(path, vec![file("photo.png", image.len() as u64)]);
    fs.set_content(Path::new(path).join("photo.png"), image);
    let (view, cx) = setup(cx, fs, Arc::default(), path);
    wait_until(cx, &view, "photos", loaded(path));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| { st.hover_list = 1; st.hover_photos = 1; }, cx);
        });
    });
    view.update(cx, |v, cx| v.pick_view_mode(crate::explorer::ViewMode::List, cx));
    advance(cx, 300);
    over(cx, "hover-part-0");
    center(cx, "ql-fit-picture");
    cx.simulate_mouse_move(gpui::point(px(2.),px(2.)), None, Modifiers::none());
    advance(cx, 600);
    view.update(cx, |v, cx| v.pick_view_mode(crate::explorer::ViewMode::Photos, cx));
    advance(cx, 300);
    over(cx, "photo-0");
    assert!(cx.debug_bounds("hover-preview").is_none());
    cx.update(|_, cx| crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
        s.update(|st| st.hover_photos = 0, cx);
    }));
    advance(cx, 300);
    over(cx, "photo-0");
    center(cx, "ql-fit-picture");
}

// The side pane has no selection. Each redraw used to discard the outstanding
// hover request even when the pointer had already stopped on an image.
#[gpui::test]
#[cfg(windows)]
fn unselected_grid_hover_survives_side_pane_redraws(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let path = r"C:\grid";
    let mut entries = Vec::new();
    for ix in 0..40 {
        let name = format!("{ix:03}.png");
        let image = png_bytes(160 + ix, 100);
        entries.push(file(&name, image.len() as u64));
        fs.set_content(PathBuf::from(path).join(name), image);
    }
    fs.insert_dir(path, entries);
    let (ws, cx) = setup_workspace(cx, fs, path);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "grid", loaded(path));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| {
                st.preview_pane = true;
                st.hover_icons = 0;
                st.hover_enabled = true;
                st.hover_delay_ms = 500;
            }, cx);
        });
    });
    cx.simulate_resize(gpui::size(px(1544.), px(1148.)));
    view.update(cx, |v, cx| v.pick_view_mode(crate::explorer::ViewMode::Icons, cx));
    advance(cx, 300);
    let tiles = [
        "tile-visual-7", "tile-visual-8", "tile-visual-9", "tile-visual-10",
        "tile-visual-11", "tile-visual-12", "tile-visual-13", "tile-visual-14",
    ];
    for ix in [7, 8, 9, 10, 11, 14, 13, 12, 13] {
        let at = center(cx, tiles[ix - 7]);
        cx.simulate_mouse_move(at, None, Modifiers::none());
        for _ in 0..6 {
            advance(cx, 75);
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        let expected = Path::new(path).join(format!("{ix:03}.png"));
        assert!(!view.update(cx, |v, cx| {
            v.preview.read(cx).shown().is_some_and(|p| p.path == expected)
        }), "early preview on {ix}");
        advance(cx, 100);
        assert!(view.update(cx, |v, _| v.quick_look.open), "timer lost on {ix}");
        wait_until_app(cx, &view, "hovered image", |v, cx| {
            v.preview.read(cx).shown().is_some_and(|p| {
                p.path == expected && matches!(p.body, crate::explorer::PreviewBody::Image { .. })
            })
        });
        center(cx, "hover-preview");
        assert!(view.update(cx, |v, _| v.selection.is_empty()));
    }

    // Leaving before the delay must still cancel the pending hover.
    let away = gpui::point(px(5.), px(5.));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    advance(cx, 900);
    let at = center(cx, "tile-visual-7");
    cx.simulate_mouse_move(at, None, Modifiers::none());
    advance(cx, 250);
    cx.simulate_mouse_move(away, None, Modifiers::none());
    advance(cx, 650);
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    assert!(cx.debug_bounds("hover-preview").is_none());
}

#[gpui::test]
#[cfg(windows)]
fn cascade_parent_changes_only_the_popup(cx: &mut TestAppContext) {
    let (view,cx)=setup(cx,data(),Arc::default(),r"C:\root\one");
    wait_until(cx,&view,"root",loaded(r"C:\root\one"));
    cx.update(|w,_|w.activate_window());
    over(cx,"name-hover-0");
    center(cx,"cascade-0-0");
    let up=center(cx,"cascade-up-0");
    cx.simulate_click(up,Modifiers::none());
    advance(cx,100);
    center(cx,"cascade-0-0");
    let more=center(cx,"cascade-trail-0");
    cx.simulate_click(more,Modifiers::none());
    advance(cx,50);
    let parent=center(cx,"cascade-ancestor-0-10001");
    cx.simulate_click(parent,Modifiers::none());
    advance(cx,100);
    center(cx,"cascade-0-0");
    assert_eq!(view.update(cx,|v,_|v.display_path().map(Path::to_path_buf)),Some(PathBuf::from(r"C:\root\one")));
}

#[gpui::test]
#[cfg(windows)]
fn hover_gallery_turn_keeps_selection(cx:&mut TestAppContext){
    let fs=FakeFs::new();
    let image=png_bytes(240,360);
    fs.insert_dir(r"C:\pics",vec![file("a.png",image.len() as u64),file("b.txt",1),file("c.png",image.len() as u64)]);
    for name in ["a.png","c.png"]{
        fs.set_content(PathBuf::from(r"C:\pics").join(name),image.clone());
    }
    let (view,cx)=setup(cx,fs,Arc::default(),r"C:\pics");
    wait_until(cx,&view,"pictures",loaded(r"C:\pics"));
    cx.update(|w,_|w.activate_window());
    over(cx,"name-hover-0");
    let pic=center(cx,"ql-image");
    let before=view.update(cx,|v,_|selected_names(v));
    cx.simulate_mouse_move(pic,None,Modifiers::none());
    advance(cx,50);
    cx.simulate_keystrokes("right");
    advance(cx,360);
    wait_until_app(cx,&view,"next picture",|v,cx|v.preview.read(cx).shown().is_some_and(|p|&*p.entry.name=="c.png"));
    advance(cx,100);
    let position=center(cx,"ql-image");
    cx.simulate_event(gpui::ScrollEvent{
        position,delta:gpui::ScrollDelta::Lines(gpui::point(0.,3.)),..Default::default()
    });
    advance(cx,360);
    wait_until_app(cx,&view,"wheel back",|v,cx|v.preview.read(cx).shown().is_some_and(|p|&*p.entry.name=="a.png"));
    let position=center(cx,"ql-image");
    cx.simulate_event(gpui::ScrollEvent{
        position,delta:gpui::ScrollDelta::Lines(gpui::point(0.,-3.)),..Default::default()
    });
    advance(cx,360);
    wait_until_app(cx,&view,"wheel forward",|v,cx|v.preview.read(cx).shown().is_some_and(|p|&*p.entry.name=="c.png"));
    cx.simulate_keystrokes("left");
    advance(cx,360);
    wait_until_app(cx,&view,"left to previous",|v,cx|v.preview.read(cx).shown().is_some_and(|p|&*p.entry.name=="a.png"));
    advance(cx,150);
    center(cx,"ql-image");
    let initial=cx.debug_bounds("hover-preview").unwrap().size.width;
    for big in [true,false]{
        cx.simulate_keystrokes("f11");
        advance(cx,100);
        assert_eq!(cx.debug_bounds("hover-preview").unwrap().size.width>initial,big);
    }
    for big in [true,false]{
        let position=center(cx,"ql-image");
        cx.simulate_click(position,Modifiers::none());
        cx.simulate_event(gpui::MouseDownEvent{position,button:MouseButton::Left,click_count:2,first_mouse:false,modifiers:Modifiers::none()});
        cx.simulate_event(gpui::MouseUpEvent{position,button:MouseButton::Left,click_count:2,modifiers:Modifiers::none()});
        advance(cx,150);
        assert_eq!(cx.debug_bounds("hover-preview").unwrap_or_else(||panic!("lost card after enlarge={big}")).size.width>initial,big);
    }
    assert_eq!(view.update(cx,|v,_|selected_names(v)),before);
}

#[gpui::test]
#[cfg(windows)]
fn hover_failed_media_keeps_one_launch_action(cx: &mut TestAppContext) {
    use crate::explorer::{PreviewBody, VideoShown};

    let fs = FakeFs::new();
    let names = ["broken.mp4", "broken.wav", "nocodec.mp4", "nocodec.wav"];
    fs.insert_dir(
        r"C:\clips",
        names.iter().map(|name| file(name, 4000)).collect(),
    );
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\clips");
    wait_until(cx, &view, "load", loaded(r"C:\clips"));
    cx.update(|w, cx| {
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|s| s.hover_disabled_types |= 64, cx);
        });
    });

    for (i, name) in names.into_iter().enumerate() {
        let poster = name.starts_with("nocodec");
        over(
            cx,
            [
                "name-hover-0",
                "name-hover-1",
                "name-hover-2",
                "name-hover-3",
            ][i],
        );
        wait_until_app(cx, &view, "failed media with settled poster", |v, cx| {
            let pane = v.preview.read(cx);
            pane.video_shown_for_test() == Some(VideoShown::Failed)
                && pane.shown().is_some_and(|p| {
                    p.path.ends_with(name)
                        && if poster {
                            matches!(p.body, PreviewBody::Image { .. })
                        } else {
                            matches!(p.body, PreviewBody::Nothing)
                        }
                })
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("ql-video-note").is_some(), poster, "{name}");
        assert!(cx.debug_bounds("ql-empty-open").is_none(), "{name}");
        assert!(cx.debug_bounds("ql-video-open").is_none(), "{name}");
        let at = center(cx, "hover-open-default");
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        wait_until(cx, &view, "launch fallback", |_| {
            shell.opened.lock().len() == i + 1
        });
        assert!(shell.opened.lock()[i].ends_with(name));
    }
}

#[gpui::test]
fn hover_audio_is_opt_in(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\clips", vec![file("a.mp3", 4000), file("b.mp3", 4000)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\clips");
    wait_until(cx, &view, "load", loaded(r"C:\clips"));
    cx.update(|w, _| w.activate_window());
    over(cx, "name-hover-0");
    assert!(!view.update(cx, |v, _| v.quick_look.open));
    cx.update(|_, cx| crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
        s.update(|s| s.hover_disabled_types |= 64, cx);
    }));
    over(cx, "name-hover-1");
    assert!(view.update(cx, |v, _| v.quick_look.open));
    cx.simulate_keystrokes("escape");
    assert!(!view.update(cx, |v, _| v.quick_look.open));
}

#[gpui::test]
fn editor_targets_hovered_file_and_keeps_media_preferences_separate(cx: &mut TestAppContext) {
    use crate::video_host::Command;
    let fs = FakeFs::new();
    let bytes=png_bytes(300,200);
    fs.insert_dir(r"C:\edit",vec![file("a.png",bytes.len() as u64),file("b.mp4",500000)]);
    fs.set_content(PathBuf::from(r"C:\edit\a.png"),bytes);
    let shell=Arc::new(FakeShell::default());
    let (view,cx)=setup(cx,fs,shell.clone(),r"C:\edit");
    wait_until(cx,&view,"load",loaded(r"C:\edit"));
    cx.simulate_resize(gpui::size(px(1024.),px(768.)));
    cx.update(|w,cx|{
        w.activate_window();
        crate::settings::SettingsStore::global(cx).update(cx,|s,cx|s.update(|s|{
            s.video_editor=Some(PathBuf::from(r"C:\Apps\Video.exe"));
        },cx));
    });
    cx.simulate_keystrokes("down");
    over(cx,"name-hover-1");
    center(cx,"ql-video-controls");
    wait_until(cx,&view,"movie playing before edit",|_|shell.videos.commands().iter()
        .any(|(_,cmd)|matches!(cmd,Command::Play)));
    let at=center(cx,"preview-editor");
    cx.simulate_click(at,Modifiers::none());
    wait_until(cx,&view,"edit movie",|_|shell.programs_run.lock().len()==1 &&
        shell.videos.commands().iter().any(|(_,cmd)|matches!(cmd,Command::Close)));
    assert_eq!(shell.programs_run.lock()[0],(PathBuf::from(r"C:\Apps\Video.exe"),vec![PathBuf::from(r"C:\edit\b.mp4")]));
    shell.picks.lock().push(Some(PathBuf::from(r"C:\Program Files\Image.exe")));
    over(cx,"name-hover-0");
    center(cx,"ql-fit-picture");
    let at=center(cx,"preview-editor");
    cx.simulate_click(at,Modifiers::none());
    wait_until(cx,&view,"edit photo",|_|shell.programs_run.lock().len()==2);
    assert_eq!(shell.programs_run.lock()[1],(PathBuf::from(r"C:\Program Files\Image.exe"),vec![PathBuf::from(r"C:\edit\a.png")]));
    assert_eq!(shell.pick_requests.lock().len(),1);
    assert!(shell.opened.lock().is_empty());
    cx.update(|_,cx|{
        let s=&crate::settings::SettingsStore::global(cx).read(cx).settings;
        assert_ne!(s.image_editor,s.video_editor);
        assert_eq!(s.image_editor,shell.programs_run.lock().get(1).map(|x|x.0.clone()));
    });
}
