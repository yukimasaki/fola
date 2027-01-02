// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::plugins::HIDDEN_SCOPE;
use crate::settings::{Settings, SettingsStore};
use gpui::Modifiers;
#[gpui::test]
#[cfg(windows)]
fn scope_click_and_shortcut(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    for p in [r"C:\a", r"C:\a\b"] {
        fs.insert_dir(
            p,
            vec![
                file("visible", 1),
                Entry::new("secret", EntryKind::Dir, 0, None, 2),
            ],
        );
    }
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\a");
    wait_until(cx, &view, "initial", loaded(r"C:\a"));
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
    };
    click(cx, "view-options");
    click(cx, "vo-folder");
    click(cx, "vo-local-hidden");
    click(cx, "vo-local-hidden-2");
    click(cx, "vo-folder-back");
    let pinned = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            SettingsStore::global(cx)
                .read(cx)
                .settings
                .hidden_override(Some(Path::new(r"C:\a")))
        })
    };
    assert_eq!(pinned(cx), Some(false));
    click(cx, "vo-show-hidden");
    assert_eq!(pinned(cx), Some(true));
    wait_until(cx, &view, "visible", |v| {
        names(v).iter().any(|n| n == "secret")
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let go = |cx: &mut VisualTestContext, p: &str| {
        view.update(cx, |v, cx| v.navigate(PathBuf::from(p), NavKind::New, cx));
        wait_until(cx, &view, "navigate", loaded(p));
    };
    go(cx, r"C:\a\b");
    assert!(!view.update(cx, |v, _| names(v).iter().any(|n| n == "secret")));
    go(cx, r"C:\a");
    assert!(view.update(cx, |v, _| names(v).iter().any(|n| n == "secret")));
    cx.simulate_keystrokes("ctrl-h");
    wait_until(cx, &view, "local hidden", |v| {
        !names(v).iter().any(|n| n == "secret")
    });
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| store.update(|s| s.show_hidden = true, cx))
    });
    cx.run_until_parked();
    assert!(!view.update(cx, |v, _| names(v).iter().any(|n| n == "secret")));
    click(cx, "view-options");
    click(cx, "vo-folder");
    click(cx, "vo-local-hidden");
    click(cx, "vo-local-hidden-0");
    wait_until(cx, &view, "inherit", |v| {
        names(v).iter().any(|n| n == "secret")
    });
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    assert!(!s.folder_options.has_hidden());
                    HIDDEN_SCOPE.set(s, false);
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("vo-local-hidden").is_none());
}
#[test]
#[cfg(windows)]
fn local_persistence() {
    let mut s = Settings::default();
    let p = Path::new(r"C:\Work");
    s.pin_hidden(p, true);
    s.flip_hidden_for(Some(p));
    let mut s: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(s.hidden_override(Some(Path::new(r"c:\work\"))), Some(true));
    assert!(!s.show_hidden);
    HIDDEN_SCOPE.set(&mut s, false);
    assert!(!s.hidden_for(Some(p)));
    HIDDEN_SCOPE.set(&mut s, true);
    assert!(s.hidden_for(Some(p)));
    assert!(
        !String::from_utf8(crate::settings::export_json(&s).unwrap())
            .unwrap()
            .contains("folder_hidden")
    );
}

#[test]
fn preview_uses_the_rules_of_the_folder_it_started_reading() {
    let dir = Path::new("preview");
    let mut settings = Settings {
        hide_dotfiles: true,
        show_hidden: true,
        show_protected: false,
        ..Settings::default()
    };
    settings.pin_hidden(dir, true);
    settings.flip_hidden_for(Some(dir));
    let first = crate::folder_hidden::Visibility::of(&settings).for_preview(dir);
    settings.flip_hidden_for(Some(dir));
    let second = crate::folder_hidden::Visibility::of(&settings).for_preview(dir);
    settings.show_protected = true;
    let third = crate::folder_hidden::Visibility::of(&settings).for_preview(dir);
    let dot = file(".env", 1);
    let hidden = Entry::new("hidden.txt", EntryKind::File, 1, None, 2);
    let protected = Entry::new("system.ini", EntryKind::File, 1, None, 6);
    assert!(first.conceals(&dot) && first.conceals(&hidden));
    assert!(!second.conceals(&dot) && !second.conceals(&hidden));
    assert!(first.conceals(&protected) && second.conceals(&protected));
    assert!(!third.conceals(&protected));
}

#[gpui::test]
#[cfg(windows)]
fn scoped_view_menu(cx: &mut TestAppContext) {
    use crate::settings::Density;
    let fs = FakeFs::new();
    for p in [r"C:\art", r"C:\art\raw", r"C:\artwork"] {
        fs.insert_dir(p, vec![file("sample.jpg", 1)]);
    }
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\art");
    wait_until(cx, &view, "initial", loaded(r"C:\art"));
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
    };
    click(cx, "view-options");
    click(cx, "vo-folder");
    for (id, val) in [
        ("vo-local-extensions", "vo-local-extensions-2"),
        ("vo-local-density", "vo-local-density-1"),
        ("vo-local-tree", "vo-local-tree-1"),
        ("vo-local-thumbnails", "vo-local-thumbnails-2"),
        ("vo-local-sizes", "vo-local-sizes-2"),
        ("vo-local-markers", "vo-local-markers-3"),
    ] {
        click(cx, id);
        click(cx, val);
    }
    click(cx, "vo-local-share");
    click(cx, "vo-folder-back");
    let check = |cx: &mut VisualTestContext, local: bool| {
        view.update(cx, |v, cx| {
            let s = &SettingsStore::global(cx).read(cx).settings;
            assert!(s.show_extensions && s.show_thumbnails && s.folder_sizes && !s.details_tree);
            assert_eq!(v.display.show_extensions, !local);
            assert_eq!(v.display.show_thumbnails, !local);
            assert_eq!(v.display.compute_sizes, !local);
            assert_eq!(
                v.display.density,
                if local { Density::Compact } else { s.density }
            );
            assert_eq!(v.tree_active(), local);
            assert_eq!(
                s.jumps_for(v.display_path()),
                if local { 2 } else { s.scroll_markers }
            );
        });
    };
    check(cx, true);
    click(cx, "vo-show-extensions");
    assert!(view.update(cx, |v, _| v.display.show_extensions));
    click(cx, "vo-show-extensions");
    check(cx, true);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let go = |cx: &mut VisualTestContext, p: &str| {
        view.update(cx, |v, cx| v.navigate(PathBuf::from(p), NavKind::New, cx));
        wait_until(cx, &view, "navigate", loaded(p));
    };
    go(cx, r"C:\art\raw");
    check(cx, true);
    click(cx, "view-options");
    click(cx, "vo-folder");
    // There is no explicit rule in the child. Neither reset nor share can
    // create a new record here or change the parent's rule.
    click(cx, "vo-local-reset");
    click(cx, "vo-local-share");
    check(cx, true);
    assert_eq!(
        cx.update(|_, cx| SettingsStore::global(cx)
            .read(cx)
            .settings
            .folder_options
            .iter()
            .count()),
        1
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    go(cx, r"C:\artwork");
    check(cx, false);
    go(cx, r"C:\art");
    check(cx, true);
    click(cx, "view-options");
    click(cx, "vo-folder");
    click(cx, "vo-local-reset");
    check(cx, false);
    cx.update(|_, cx| {
        let s = &SettingsStore::global(cx).read(cx).settings;
        assert!(s.folder_options.is_empty());
    });
}

#[gpui::test]
#[cfg(windows)]
fn manage_offline_paths_and_split_density(cx: &mut TestAppContext) {
    use crate::folder_options::FolderOptions;
    use crate::settings::Density;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\photos", vec![file("a.jpg", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\photos");
    wait_until(cx, &view, "initial", loaded(r"C:\photos"));
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
    };
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    for i in 0..11 {
                        s.set_folder_options(
                            format!(r"\\offline\share\{i:02}"),
                            FolderOptions {
                                markers: Some(0),
                                ..Default::default()
                            },
                        );
                    }
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    click(cx, "view-options");
    click(cx, "vo-folder");
    click(cx, "vo-local-manage");
    click(cx, "vo-local-page-10");
    click(cx, "vo-local-inspect-10");
    click(cx, "vo-local-remove");
    cx.update(|_, cx| {
        let s = &SettingsStore::global(cx).read(cx).settings;
        assert_eq!(s.folder_options.iter().count(), 10);
        assert!(s.local_options(r"\\offline\share\09").specified());
        assert!(!s.local_options(r"\\offline\share\10").specified());
    });
    view.update(cx, |v, _| {
        let density = v.display.density;
        for split in [false, true, false] {
            v.pane.split = split;
            let heights = [Density::Compact, Density::Standard, Density::Comfortable].map(|d| {
                v.display.density = d;
                v.row_height()
            });
            assert!(
                heights[0] < heights[1] && heights[1] < heights[2],
                "{heights:?}"
            );
        }
        v.display.density = density;
    });
}
