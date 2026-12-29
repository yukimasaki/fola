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
    click(cx, "vo-hidden-here");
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
    click(cx, "vo-hidden-all");
    wait_until(cx, &view, "inherit", |v| {
        names(v).iter().any(|n| n == "secret")
    });
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    assert!(s.folder_hidden.is_empty());
                    HIDDEN_SCOPE.set(s, false);
                },
                cx,
            )
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("vo-hidden-here").is_none());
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
