//! Check the same names and marker positions used by the rendered popup.
#![cfg(windows)]
use super::*;
use crate::folder_options::FolderOptions;
use crate::folder_views::folder_key;
use crate::tests::favorites::change;

const ONE: &str = r"C:\root\one";
const TWO: &str = r"C:\root\one\two";

fn snapshot(
    view: &Entity<Explorer>,
    cx: &mut VisualTestContext,
    depth: usize,
) -> (Vec<String>, Vec<bool>) {
    let start = Instant::now();
    loop {
        advance(cx, 10);
        if let Some(state) = view.update(cx, |v, _| v.popup_labels_for_test(depth)) {
            return state;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "popup {depth} did not settle"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let p = center(cx, id);
    cx.simulate_mouse_move(p, None, Modifiers::none());
    cx.simulate_click(p, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn hidden_extensions_shrink_the_popup_but_keep_the_real_path(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("one")]);
    let name = format!("文書.v2.{}", "w".repeat(70));
    fs.insert_dir(ONE, vec![file(&name, 123)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs.clone(), shell.clone(), r"C:\root");
    wait_until(cx, &view, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1600.), px(900.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.folder_menu_width = 184;
        s.folder_menu_fit = true;
        s.folder_menu_max_width = 456;
        s.show_thumbnails = false;
        s.show_extensions = true;
        s.set_folder_options(
            folder_key(Path::new(ONE)),
            FolderOptions {
                extensions: Some(false),
                ..Default::default()
            },
        );
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    let bounds = |cx: &mut VisualTestContext| cx.debug_bounds("cascade-menu-0").unwrap().size;
    let initial = bounds(cx);
    assert_eq!(snapshot(&view, cx, 0).0, ["文書.v2"]);
    assert_eq!(initial.width, px(184.));
    let reads = fs.listings_of(Path::new(ONE));
    change(cx, |s| {
        s.show_extensions = false;
        s.set_folder_options(
            folder_key(Path::new(ONE)),
            FolderOptions {
                extensions: Some(true),
                ..Default::default()
            },
        );
    });
    assert_eq!(snapshot(&view, cx, 0).0, [name.as_str()]);
    assert_eq!(bounds(cx).width, px(456.));
    assert_eq!(bounds(cx).height, initial.height);
    change(cx, |s| {
        s.set_folder_options(folder_key(Path::new(ONE)), Default::default())
    });
    assert_eq!(snapshot(&view, cx, 0).0, ["文書.v2"]);
    assert_eq!(bounds(cx), initial);
    assert_eq!(fs.listings_of(Path::new(ONE)), reads);
    click(cx, "cascade-0-0");
    wait_until(cx, &view, "full path", |_| !shell.opened.lock().is_empty());
    assert_eq!(shell.opened.lock()[0], Path::new(ONE).join(name));
}

#[gpui::test]
fn nested_grids_inherit_names_but_never_show_shortcut_extensions(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("one")]);
    fs.insert_dir(ONE, vec![dir("two"), file("first.txt", 1)]);
    fs.insert_dir(
        TWO,
        vec![
            dir("dir.v1"),
            file("Steam.lnk", 10),
            file("Game.URL", 10),
            file("note.v2.txt", 15),
            file(".env", 15),
        ],
    );
    let (v, cx) = setup(cx, fs, Arc::default(), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1600.), px(900.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.hover_grid = 3;
        s.hover_placement = 1;
        s.show_extensions = true;
        s.show_thumbnails = false;
        s.hide_dotfiles = false;
        s.show_hidden = true;
        s.set_folder_options(
            folder_key(Path::new(ONE)),
            FolderOptions {
                extensions: Some(false),
                descendants: true,
                ..Default::default()
            },
        );
    });
    over(cx, "name-hover-0");
    over(cx, "cascade-0-0");
    center(cx, "cascade-1-0");
    let names = |cx: &mut VisualTestContext| {
        let mut names = snapshot(&v, cx, 1).0;
        names.sort();
        names
    };
    assert_eq!(names(cx), [".env", "Game", "Steam", "dir.v1", "note.v2"]);
    change(cx, |s| {
        s.set_folder_options(
            folder_key(Path::new(TWO)),
            FolderOptions {
                extensions: Some(true),
                ..Default::default()
            },
        )
    });
    assert_eq!(
        names(cx),
        [".env", "Game", "Steam", "dir.v1", "note.v2.txt"]
    );
    assert_eq!(snapshot(&v, cx, 0).0, ["two", "first"]);
}

#[gpui::test]
fn marker_preference_survives_type_extension_and_name_order(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\root", vec![dir("one")]);
    fs.insert_dir(
        ONE,
        (0..40)
            .map(|i| dir(&format!("folder{i:02}")))
            .chain((0..120).map(|i| {
                file(
                    &format!("a{i:03}.{}", if i < 60 { "txt" } else { "png" }),
                    10,
                )
            }))
            .collect(),
    );
    let (v, cx) = setup(cx, fs.clone(), Arc::default(), r"C:\root");
    wait_until(cx, &v, "root", loaded(r"C:\root"));
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|w, _| w.activate_window());
    change(cx, |s| {
        s.hover_order = 3;
        s.hover_placement = 1;
        s.show_thumbnails = false;
        s.scroll_markers = 2;
        s.set_folder_options(
            folder_key(Path::new(r"C:\root")),
            FolderOptions {
                markers: Some(1),
                descendants: true,
                ..Default::default()
            },
        );
    });
    v.update(cx, |v, cx| {
        v.set_sort(SortSpec::by(SortColumn::Extension, true, false), cx)
    });
    over(cx, "name-hover-0");
    center(cx, "cascade-0-0");
    let marks = |cx: &mut VisualTestContext| snapshot(&v, cx, 0).1;
    assert_eq!(marks(cx), [true]);
    let reads = fs.listings_of(Path::new(ONE));
    for (pick, groups) in [
        (None, true),
        (Some("cascade-pick-0-0-0"), true),
        (Some("cascade-pick-0-0-1"), false),
        (Some("cascade-pick-0-0-3"), true),
    ] {
        if let Some(id) = pick {
            click(cx, "cascade-order-0");
            click(cx, id);
        }
        assert_eq!(marks(cx), [true]);
        for mode in [Some(0), Some(2), None] {
            change(cx, move |s| {
                s.set_folder_options(
                    folder_key(Path::new(ONE)),
                    FolderOptions {
                        markers: mode,
                        ..Default::default()
                    },
                )
            });
            let actual = marks(cx);
            match mode {
                Some(0) => assert!(actual.is_empty()),
                Some(2) if groups => assert_eq!(actual, [true, false], "order {pick:?}"),
                _ => assert_eq!(actual, [true], "order {pick:?}, markers {mode:?}"),
            }
        }
    }
    assert_eq!(fs.listings_of(Path::new(ONE)), reads);
}
