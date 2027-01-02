//! Folder popup media must follow the main list's preferences and never scan a whole share.
#![cfg(windows)]
use super::*;
use crate::tests::favorites::change;

fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let start = Instant::now();
    while !done(cx) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "popup media did not settle"
        );
        advance(cx, 20);
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[gpui::test]
fn sidebar_popup_reads_shortcut_icons_even_with_thumbnails_off(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\w", vec![]);
    fs.insert_dir(
        r"C:\Steam",
        vec![
            file("Steam.lnk", 50),
            file("Game.url", 100),
            file("NoIcon.url", 50),
            file("Play.exe", 100),
            file("cover.png", 100),
        ],
    );
    fs.set_content(r"C:\Steam\Game.url",
        b"[InternetShortcut]\r\nURL=steam://rungameid/1\r\nIconFile=C:\\Steam\\game.ico\r\nIconIndex=2\r\n".to_vec());
    fs.set_content(
        r"C:\Steam\NoIcon.url",
        b"[InternetShortcut]\r\nURL=https://example.org/\r\n".to_vec(),
    );
    fs.set_content(r"C:\Steam\cover.png", png_bytes(40, 30));
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs.clone(), shell.clone(), r"C:\w");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\w"));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    change(cx, |s| {
        s.favorites = Some(vec![PathBuf::from(r"C:\Steam")]);
        s.hover_sidebar = true;
        s.hover_delay_ms = 100;
        s.show_thumbnails = false;
        s.thumb_start = 0;
    });
    cx.update(|window, _| window.activate_window());
    over(cx, "tile Steam");
    center(cx, "cascade-0-4");
    until(cx, |_| {
        let icons = shell.icons.lock();
        icons.contains(&PathBuf::from(r"C:\Steam\Steam.lnk"))
            && icons.contains(&PathBuf::from(r"C:\Steam\Play.exe"))
            && !shell.resource_icons.lock().is_empty()
            && fs
                .read_paths()
                .contains(&PathBuf::from(r"C:\Steam\NoIcon.url"))
    });
    let resources = shell.resource_icons.lock();
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0].0, PathBuf::from(r"C:\Steam\game.ico"));
    assert_eq!(resources[0].1, 2);
    drop(resources);
    assert!(
        !fs.read_paths()
            .contains(&PathBuf::from(r"C:\Steam\cover.png"))
    );
    // A sidebar favorite is unrelated to the directory in the active pane.
    change(cx, |s| rule(s, r"C:\Steam", Some(true), false));
    let cover = Path::new(r"C:\Steam\cover.png");
    until(cx, |cx| wants(&view, cx, cover));
    change(cx, |s| {
        s.show_thumbnails = true;
        rule(s, r"C:\Steam", Some(false), false);
    });
    advance(cx, 30);
    assert!(!wants(&view, cx, cover));
    assert!(cx.debug_bounds("cascade-0-4").is_some());
}

#[gpui::test]
fn popup_honors_thumbnail_size_and_image_preference(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(
        r"C:\root\one",
        vec![file("pic.png", 100), file("program.exe", 100)],
    );
    let path = PathBuf::from(r"C:\root\one\pic.png");
    fs.set_content(&path, png_bytes(80, 80));
    let shell = Arc::new(FakeShell::default());
    let (v, cx) = setup(cx, fs.clone(), shell.clone(), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.hover_grid = 0;
        s.thumb_start = 3;
        s.thumb_images = true;
        s.thumb_folders = false;
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    until(cx, |_| !shell.icons.lock().is_empty());
    assert!(!fs.read_paths().contains(&path));
    change(cx, |s| {
        s.thumb_start = 0;
        s.thumb_images = false;
    });
    advance(cx, 300);
    assert!(!fs.read_paths().contains(&path));
    change(cx, |s| s.thumb_images = true);
    until(cx, |cx| {
        loaded_media(&v, cx).contains(&(path.clone(), MediaKind::Thumbnail))
    });
    assert!(cx.debug_bounds("cascade-0-0").is_some());
}

#[gpui::test]
fn share_popup_skips_transient_rows_and_disabled_network_icons(cx: &mut TestAppContext) {
    let root = r"\\server\popup";
    let fs = FakeFs::new();
    fs.insert_dir(root, vec![dir("apps")]);
    fs.insert_dir(
        r"\\server\popup\apps",
        (0..10000)
            .map(|i| file(&format!("{i:05}.exe"), 100))
            .collect(),
    );
    let shell = Arc::new(FakeShell::default());
    let (v, cx) = setup(cx, fs, shell.clone(), root);
    wait_until(cx, &v, "share", loaded(root));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.hover_grid = 3;
        s.network_thumbnails = false;
    });
    over(cx, "name-hover-0");
    let a = center(cx, "cascade-0-0");
    advance(cx, 500);
    assert!(shell.icons.lock().is_empty());
    change(cx, |s| s.network_thumbnails = true);
    cx.simulate_mouse_move(a, None, Modifiers::none());
    for y in [-300., -600., -800., -2000000.] {
        cx.simulate_event(gpui::ScrollEvent {
            position: a,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(y))),
            ..Default::default()
        });
        advance(cx, 25);
    }
    center(cx, "cascade-0-9999");
    assert!(shell.icons.lock().is_empty());
    until(cx, |_| {
        shell.icons.lock().iter().any(|p| p.ends_with("09999.exe"))
    });
    let icons = shell.icons.lock();
    assert!(!icons.is_empty() && icons.len() < 100);
    for path in icons.iter() {
        let ix = path
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(ix >= 9900, "off-screen icon {ix}");
    }
}

#[gpui::test]
fn closing_a_share_popup_cancels_the_pending_read(cx: &mut TestAppContext) {
    let root = r"\\server\closing";
    let fs = FakeFs::new();
    fs.insert_dir(root, vec![dir("apps")]);
    fs.insert_dir(r"\\server\closing\apps", vec![file("game.exe", 80)]);
    let shell = Arc::new(FakeShell::default());
    let (v, cx) = setup(cx, fs, shell.clone(), root);
    wait_until(cx, &v, "share", loaded(root));
    cx.update(|w, _| w.activate_window());
    // over() advances the clock by 650 ms; leave less than a request delay
    // between opening the popup and pressing Escape, even on a fast fake FS.
    change(cx, |s| {
        s.network_thumbnails = true;
        s.hover_delay_ms = 640;
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    assert!(shell.icons.lock().is_empty(), "read started before Escape");
    cx.simulate_keystrokes("escape");
    advance(cx, 500);
    assert!(cx.debug_bounds("cascade-0-0").is_none());
    assert!(shell.icons.lock().is_empty());
}

#[gpui::test]
fn a_stalled_thumbnail_does_not_block_scrolling_or_closing_the_share_popup(
    cx: &mut TestAppContext,
) {
    let root = r"\\server\stalled";
    let photos = Path::new(r"\\server\stalled\photos");
    let fs = FakeFs::new();
    let bytes = png_bytes(32, 32);
    fs.insert_dir(root, vec![dir("photos")]);
    let entries = (0..500)
        .map(|i| {
            let name = format!("{i:03}.png");
            let path = photos.join(&name);
            fs.set_content(&path, bytes.clone());
            fs.hang(&path);
            file(&name, bytes.len() as u64)
        })
        .collect();
    fs.insert_dir(photos, entries);
    let (v, cx) = setup(cx, fs.clone(), Arc::default(), root);
    wait_until(cx, &v, "share", loaded(root));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.network_thumbnails = true;
        s.hover_grid = 0;
        s.thumb_start = 0;
        s.thumb_images = true;
    });
    over(cx, "name-hover-0");
    let a = center(cx, "cascade-0-0");
    until(cx, |_| {
        fs.read_paths().iter().any(|p| p.starts_with(photos))
    });
    cx.simulate_mouse_move(a, None, Modifiers::none());
    cx.simulate_event(gpui::ScrollEvent {
        position: a,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100000.))),
        ..Default::default()
    });
    advance(cx, 200);
    center(cx, "cascade-0-499");
    cx.simulate_keystrokes("escape");
    advance(cx, 200);
    let closed = cx.debug_bounds("cascade-menu-0").is_none();
    let simultaneous = fs.most_reads_at_once();
    fs.release_all();
    assert!(closed);
    assert_eq!(simultaneous, 1);
}

fn rule(s: &mut crate::settings::Settings, dir: &str, thumbnails: Option<bool>, descendants: bool) {
    s.set_folder_options(
        crate::folder_views::folder_key(Path::new(dir)),
        crate::folder_options::FolderOptions {
            thumbnails,
            descendants,
            ..Default::default()
        },
    );
}

fn wants(v: &Entity<Explorer>, cx: &mut VisualTestContext, path: &Path) -> bool {
    v.update(cx, |v, cx| v.media.read(cx).wants_thumbnail(path))
}

#[gpui::test]
fn popup_uses_target_rules_even_while_open_and_after_cache_hits(cx: &mut TestAppContext) {
    let fs = data();
    let pic = Path::new(r"C:\root\one\sample.png");
    fs.insert_dir(
        r"C:\root\one",
        vec![file("sample.png", 200), file("app.exe", 100)],
    );
    fs.set_content(pic, png_bytes(40, 40));
    let shell = Arc::new(FakeShell::default());
    let (v, cx) = setup(cx, fs.clone(), shell.clone(), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.show_thumbnails = true;
        s.thumb_start = 0;
        s.thumb_images = true;
        s.thumb_folders = false;
        rule(s, r"C:\root\one", Some(false), false);
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    until(cx, |_| !shell.icons.lock().is_empty());
    assert!(!wants(&v, cx, pic));
    assert!(!fs.read_paths().iter().any(|p| p == pic));
    change(cx, |s| {
        s.show_thumbnails = false;
        rule(s, r"C:\root\one", Some(true), false);
    });
    until(cx, |cx| {
        loaded_media(&v, cx).contains(&(pic.to_owned(), MediaKind::Thumbnail))
    });
    // A loaded picture must disappear again without reopening the popup or clearing the cache.
    for global in [false, true] {
        for (parent, inherit) in [
            (None, false),
            (Some(false), false),
            (Some(true), false),
            (Some(false), true),
            (Some(true), true),
        ] {
            for target in [None, Some(false), Some(true)] {
                change(cx, move |s| {
                    s.show_thumbnails = global;
                    rule(s, r"C:\root", parent, inherit);
                    rule(s, r"C:\root\one", target, false);
                });
                advance(cx, 30);
                assert!(cx.debug_bounds("cascade-0-0").is_some());
                let expected = target.unwrap_or(if inherit { parent.unwrap() } else { global });
                assert_eq!(
                    wants(&v, cx, pic),
                    expected,
                    "global={global}, parent={parent:?}, inherit={inherit}, target={target:?}"
                );
                assert_eq!(
                    v.update(cx, |v, _| v.display.show_thumbnails),
                    parent.unwrap_or(global)
                );
            }
        }
    }
}

#[gpui::test]
fn nested_popups_resolve_each_level_and_the_nearest_parent(cx: &mut TestAppContext) {
    let fs = data();
    let first = Path::new(r"C:\root\one\a.png");
    let second = Path::new(r"C:\root\one\two\b.png");
    fs.insert_dir(r"C:\root\one", vec![dir("two"), file("a.png", 300)]);
    fs.insert_dir(r"C:\root\one\two", vec![file("b.png", 300)]);
    for path in [first, second] {
        fs.set_content(path, png_bytes(48, 48));
    }
    let (v, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1600.), px(900.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.hover_grid = 3;
        s.show_thumbnails = false;
        s.thumb_start = 4;
        s.thumb_images = true;
        s.thumb_folders = false;
        rule(s, r"C:\root", Some(true), true);
        rule(s, r"C:\root\one", Some(false), false);
    });
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    center(cx, "cascade-1-0");
    until(cx, |cx| wants(&v, cx, second));
    assert!(!wants(&v, cx, first));
    change(cx, |s| rule(s, r"C:\root\one", Some(false), true));
    advance(cx, 30);
    assert!(!wants(&v, cx, first) && !wants(&v, cx, second));
    change(cx, |s| {
        rule(s, r"C:\root\one", Some(true), true);
        rule(s, r"C:\root\one\two", Some(false), false);
    });
    advance(cx, 30);
    assert!(wants(&v, cx, first) && !wants(&v, cx, second));
    assert!(cx.debug_bounds("cascade-1-0").is_some());
}

#[gpui::test]
fn shared_folder_override_respects_network_and_type_settings(cx: &mut TestAppContext) {
    let root = r"\\nas\thumbs";
    let pic = Path::new(r"\\nas\thumbs\photos\art.png");
    let fs = FakeFs::new();
    fs.insert_dir(root, vec![dir("photos")]);
    fs.insert_dir(r"\\nas\thumbs\photos", vec![file("art.png", 300)]);
    fs.set_content(pic, png_bytes(42, 42));
    let (v, cx) = setup(cx, fs.clone(), Arc::default(), root);
    wait_until(cx, &v, "share", loaded(root));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.show_thumbnails = false;
        s.thumb_images = true;
        s.thumb_start = 0;
        s.network_thumbnails = false;
        rule(s, r"\\nas\thumbs\photos", Some(true), false);
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    advance(cx, 300);
    assert!(!wants(&v, cx, pic));
    change(cx, |s| {
        s.network_thumbnails = true;
        s.thumb_images = false;
    });
    advance(cx, 300);
    assert!(!wants(&v, cx, pic));
    assert!(!fs.read_paths().iter().any(|p| p == pic));
    change(cx, |s| s.thumb_images = true);
    until(cx, |cx| {
        loaded_media(&v, cx).contains(&(pic.to_owned(), MediaKind::Thumbnail))
    });
    change(cx, |s| {
        s.show_thumbnails = true;
        rule(s, r"\\nas\thumbs\photos", Some(false), false);
    });
    advance(cx, 300);
    assert!(!wants(&v, cx, pic));
    assert!(cx.debug_bounds("cascade-0-0").is_some());
}

// Switching targets must work before the old directory responds, and a late result
// from it must not replace the new two-row menu with its own one-row menu.
#[gpui::test]
fn switching_share_targets_ignores_a_late_listing(cx: &mut TestAppContext) {
    let root = r"\\server\switch";
    let slow = Path::new(r"\\server\switch\a-slow");
    let fast = Path::new(r"\\server\switch\b-fast");
    let fs = FakeFs::new();
    fs.insert_dir(root, vec![dir("a-slow"), dir("b-fast")]);
    fs.insert_dir(slow, vec![file("old.txt", 1)]);
    fs.insert_dir(fast, vec![file("first.txt", 1), file("second.txt", 1)]);
    let (view, cx) = setup(cx, fs.clone(), Arc::default(), root);
    wait_until(cx, &view, "share listing", loaded(root));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.folder_sizes = false;
        s.hover_grid = 0;
        s.hover_name_only = true;
        s.hover_enabled = true;
        s.hover_folders = true;
    });
    let prior = fs.listings_of(slow);
    fs.hang(slow);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        over(cx, "name-hover-0");
        until(cx, |_| fs.listings_of(slow) > prior);
        over(cx, "name-hover-1");
        center(cx, "cascade-0-1");
    }));
    fs.release_all();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(5));
        advance(cx, 50);
    }
    assert!(
        cx.debug_bounds("cascade-0-1").is_some(),
        "late listing replaced the popup"
    );
    cx.simulate_keystrokes("escape");
    advance(cx, 200);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
}

// A real directory under the test process's temporary root. A dedicated SMB TEMP
// lets the same test exercise native UNC enumeration without storing credentials.
#[gpui::test]
fn switching_real_folders_keeps_the_last_popup(cx: &mut TestAppContext) {
    let temp = tempfile::Builder::new()
        .prefix("flutto-hover-")
        .tempdir()
        .unwrap();
    let root = temp.path();
    let first = root.join("a-many");
    let last = root.join("b-last");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&last).unwrap();
    for i in 0..32 {
        std::fs::write(first.join(format!("item-{i}.txt")), b"sample").unwrap();
    }
    std::fs::write(last.join("last.txt"), b"sample").unwrap();
    let start = root.to_str().unwrap();
    let (view, cx) = setup_with_shell(
        cx,
        Arc::new(arke_core::RealFs),
        Arc::new(FakeShell::default()),
        start,
    );
    wait_until(cx, &view, "native folder", loaded(start));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.folder_sizes = false;
        s.hover_grid = 0;
        s.hover_name_only = true;
        s.hover_enabled = true;
        s.hover_folders = true;
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-1");
    over(cx, "name-hover-1");
    until(cx, |cx| {
        cx.debug_bounds("cascade-0-0").is_some() && cx.debug_bounds("cascade-0-1").is_none()
    });
    for _ in 0..5 {
        over(cx, "name-hover-0");
        over(cx, "name-hover-1");
    }
    until(cx, |cx| {
        cx.debug_bounds("cascade-0-0").is_some() && cx.debug_bounds("cascade-0-1").is_none()
    });
    cx.simulate_keystrokes("escape");
    advance(cx, 200);
    assert!(cx.debug_bounds("cascade-menu-0").is_none());
}

#[gpui::test]
fn popup_draws_the_folder_even_when_the_insert_is_empty(cx: &mut TestAppContext) {
    let fs = data();
    fs.insert_dir(r"C:\root\one", vec![dir("empty")]);
    fs.insert_dir(r"C:\root\one\empty", Vec::new());
    let (v, cx) = setup(cx, fs.clone(), Arc::default(), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.hover_grid = 0;
        s.show_thumbnails = false;
        s.thumb_start = 0;
        s.thumb_folders = true;
        rule(s, r"C:\root\one", Some(true), false);
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    until(cx, |cx| cx.debug_bounds("folder-pictures").is_some());
    change(cx, |s| rule(s, r"C:\root\one", Some(false), false));
    advance(cx, 320);
    assert!(cx.debug_bounds("cascade-0-0").is_some());
    assert!(cx.debug_bounds("folder-pictures").is_none());
}
