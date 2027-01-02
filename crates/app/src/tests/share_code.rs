// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::settings::share::{Plan, Scope};

#[gpui::test]
fn share_code_generation_review_apply_and_undo(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\share", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\share");
    let v = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &v, "load", loaded(r"C:\share"));
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(1350.)));
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    settings_category(cx, &t!("settings.page_general"));
    expand_card(cx, &t!("sharecode.title"));
    let before = settings(cx);
    let copy = |cx: &mut VisualTestContext| {
        press_as(cx, "Button", &t!("sharecode.generate"));
        cx.update(|_, app| app.read_from_clipboard().and_then(|item| item.text()))
            .unwrap()
    };
    let full = copy(cx);
    assert_eq!(Plan::review(&full, &before).unwrap().scope, Scope::All);
    click_drawn(cx, "share-scope");
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();
    let code = copy(cx);
    assert_eq!(Plan::review(&code, &before).unwrap().scope, Scope::Tabs);
    let paste = |cx: &mut VisualTestContext, s: &str| {
        click_drawn(cx, "share-input");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(s);
        cx.run_until_parked();
        press_as(cx, "Button", &t!("sharecode.review"));
    };
    paste(cx, "not-valid!");
    assert!(settings(cx) == before);
    assert!(
        screen::Screen::read(cx)
            .with_role("Alert")
            .any(|n| n.label() == t!("sharecode.invalid"))
    );
    paste(cx, "tanDE4lXXp");
    assert!(settings(cx) == before);
    press_as(cx, "Button", &t!("confirm.cancel"));
    assert!(settings(cx) == before);
    press_as(cx, "Button", &t!("sharecode.review"));
    press_as(cx, "Button", &t!("sharecode.apply"));
    let mut expected = before.clone();
    expected.hover_grid = 2;
    expected.hover_delay_ms = 350;
    assert!(settings(cx) == expected);
    press_as(cx, "Button", &t!("backup.undo"));
    assert!(settings(cx) == before);
    assert_eq!(
        Plan::review(&copy(cx), &before).unwrap().scope,
        Scope::Preview
    );

    // A readable plan may be inspected, but must not commit to a protected profile.
    paste(cx, "tanDE4lXXp");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    std::fs::write(&file, br#"{"version":4,"ui_scale":"bad"}"#).unwrap();
    cx.update(|_, cx| crate::settings::SettingsStore::global(cx)
        .update(cx, |s, cx| s.finish_reading(&file, cx)));
    let before = settings(cx);
    press_as(cx, "Button", &t!("sharecode.apply"));
    assert!(settings(cx) == before);
    assert!(screen::Screen::read(cx).with_role("Alert")
        .any(|n| n.label() == t!("settings.import_blocked")));
}
