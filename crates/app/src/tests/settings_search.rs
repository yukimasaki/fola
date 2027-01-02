// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests for the Settings search box (#400, `workspace/settings_panel/search.rs`).

use super::*;

/// A window on `C:\s`, a little shorter than the Browsing page, with Settings open.
fn settings_window(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\s");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(700.)));
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    (ws, cx)
}

/// The search box as a screen reader finds it: whether it has the focus, and its text.
fn search_box(cx: &mut VisualTestContext) -> (bool, String) {
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let name = t!("settings.find_setting");
    let input = screen
        .with_role("TextInput")
        .find(|n| n.label() == name)
        .expect("Settings shows its search box");
    let focused = screen.focused().is_some_and(|f| f.id() == input.id());
    let text = input
        .children()
        .into_iter()
        .find(|n| n.role() == "TextRun")
        .map_or_default(|n| n.value().to_owned());
    (focused, text)
}

fn in_box(cx: &mut VisualTestContext) -> bool {
    search_box(cx).0
}

fn typed(cx: &mut VisualTestContext) -> String {
    search_box(cx).1
}

/// Draws a few frames (the lit row scrolls into view on the frame after it is first drawn).
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// Ctrl+F, then `query` typed into the box.
fn search(cx: &mut VisualTestContext, query: &str) -> Vec<(usize, String)> {
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    assert!(in_box(cx), "Ctrl+F puts the cursor in the search box");
    cx.simulate_input(query);
    settle(cx);
    hits(cx)
}

/// The hits as a screen reader reads the list, in order: each one's page (its index) and title.
/// Each is read as "title, page".
fn hits(cx: &mut VisualTestContext) -> Vec<(usize, String)> {
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let pages = page_names();
    let results = t!("a11y.results");
    let Some(list) = screen.nodes().find(|n| {
        n.label() == results && n.descendants().iter().any(|d| d.role() == "ListBoxOption")
    }) else {
        return Vec::new();
    };
    list.descendants()
        .into_iter()
        .filter(|n| n.role() == "ListBoxOption")
        .map(|n| {
            let label = n.label();
            pages
                .iter()
                .enumerate()
                .find_map(|(ix, page)| {
                    let title = label.strip_suffix(page.as_str())?.strip_suffix(", ")?;
                    Some((ix, title.to_owned()))
                })
                .unwrap_or_else(|| panic!("a hit names its page: {label:?}"))
        })
        .collect()
}

fn target(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (usize, Option<String>) {
    read_settings(ws, cx, |p, _| p.search_target_for_test()).expect("Settings is open")
}

/// The pages' locale keys, in order.
const PAGES: &[&str] = &[
    "settings.page_general",
    "settings.appearance",
    "pref5.files",
    "settings.page_tabs_windows",
    "settings.page_sidebar_home",
    "pref5.preview",
    "settings.page_file_ops",
    "settings.context_menu",
    "settings.search",
    "pref5.history",
    "plugins.profiles",
    "settings.shortcuts",
    "pref5.windows",
    #[cfg(feature = "labs")]
    "labs.page",
    "pref5.about",
];

/// The names of the pages, in order.
fn page_names() -> Vec<String> {
    PAGES.iter().map(|key| t!(*key).into_owned()).collect()
}

/// The same setting is found by its name in Traditional Chinese and by its English name, so an
/// English "search X in Settings" works in a Chinese UI.
#[gpui::test]
fn chinese_and_english_find_the_same_setting(cx: &mut TestAppContext) {
    if super::ran_in_locale_process() {
        return;
    }
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\s");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    rust_i18n::set_locale("zh-TW");
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    let shown = t!("settings.show_hidden").into_owned();
    assert_eq!(shown, "顯示隱藏的項目", "the UI is in Traditional Chinese");
    let want = (2, shown.clone());

    // Part of the Chinese name: the words after "show".
    let part: String = shown.chars().skip(2).collect();
    let chinese = search(cx, &part);
    assert!(chinese.contains(&want), "found in Chinese: {chinese:?}");

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(typed(cx), "");
    cx.simulate_input("hidden ITEMS");
    settle(cx);
    let english = hits(cx);
    assert!(english.contains(&want), "found in English: {english:?}");
    assert_eq!(
        english.first(),
        chinese.first(),
        "both put the same setting first"
    );
    rust_i18n::set_locale("en");
}

/// Someone whose pictures don't show on a NAS (#1387, #1317) looks for the setting by what they
/// have: a NAS, a share, a mapped network drive.
#[gpui::test]
fn the_network_thumbnails_setting_is_found_by_nas_and_network_drive(cx: &mut TestAppContext) {
    let (_ws, cx) = settings_window(cx);
    let want = (2, t!("settings.network_thumbnails").into_owned());
    for query in ["nas", "network drive", "smb", "share"] {
        let found = search(cx, query);
        assert!(found.contains(&want), "{query:?} finds it: {found:?}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[cfg(windows)]
#[gpui::test]
fn profile_editor_uses_native_settings(cx: &mut TestAppContext) {
    fn wait_for(cx: &mut VisualTestContext, selector: &'static str, shown: bool) {
        let start = std::time::Instant::now();
        loop {
            cx.run_until_parked();
            if cx.debug_bounds(selector).is_some() == shown {
                return;
            }
            assert!(
                start.elapsed().as_secs() < 8,
                "{selector} visibility should be {shown}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let sandbox = tempfile::tempdir().unwrap();
    let _catalog = crate::plugins::profiles::use_test_catalog(sandbox.path());
    let db = sandbox.path().join("profiles.json");
    std::fs::write(&db,r#"{"Default":"main","Display":2,"Items":[{"Id":"main","Name":"メイン"},{"Id":"guest","Name":"ゲスト"}]}"#).unwrap();
    let (ws, cx) = settings_window(cx);
    settings_category(cx, &t!("plugins.profiles"));
    wait_for(cx, "profile-card-0", true);
    let card = cx.debug_bounds("profile-card-0").unwrap();
    click_drawn(cx, "profile-add-0");
    wait_for(cx, "profile-save", true);
    assert_eq!(cx.debug_bounds("profile-card-0"), Some(card));
    cx.simulate_input("作業用");
    click_drawn(cx, "profile-locks");
    click_drawn(cx, "profile-pin");
    assert_eq!(cx.debug_bounds("profile-card-0"), Some(card));
    click_drawn(cx, "profile-none");
    click_drawn(cx, "profile-general");
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1400.)));
    cx.run_until_parked();
    click_drawn(cx, "profile-inherit");
    click_drawn(cx, "profile-details");
    click_drawn(cx, "profile-details");
    click_drawn(cx, "profile-app-list");
    click_drawn(cx, "profile-app-list");
    click_drawn(cx, "profile-save");
    wait_for(cx, "profile-card-1", true);
    assert!(cx.debug_bounds("profile-save").is_none());
    let saved = std::fs::read(&db).unwrap();
    let state: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(state["Items"][1]["Name"], "作業用");
    assert_eq!(state["Items"][1]["Independent"], true);
    // Staying or withdrawing a pending switch must leave the copy alone.
    // Only the explicit stop choice may cancel it.
    let (_, progress) = cx.update(|_, cx| crate::op_center::OpCenter::begin(cx, "op.copy", None));
    click_drawn(cx, "profile-switch-1");
    wait_for(cx, "switch-wait", true);
    assert!(cx.debug_bounds("switch-stop").is_some());
    click_drawn(cx, "switch-stay");
    wait_for(cx, "switch-wait", false);
    click_drawn(cx, "profile-switch-1");
    wait_for(cx, "switch-wait", true);
    click_drawn(cx, "switch-wait");
    wait_for(cx, "switch-wait", false);
    click_drawn(cx, "switch-stay");
    wait_for(cx, "switch-stay", false);
    cx.executor().advance_clock(crate::finish_first::POLL);
    cx.run_until_parked();
    assert!(!progress.cancel.load(std::sync::atomic::Ordering::Relaxed));
    click_drawn(cx, "profile-switch-1");
    wait_for(cx, "switch-stop", true);
    click_drawn(cx, "switch-stop");
    cx.run_until_parked();
    assert!(progress.cancel.load(std::sync::atomic::Ordering::Relaxed));
    click_drawn(cx, "switch-stay");
    cx.executor().advance_clock(crate::finish_first::POLL);
    cx.run_until_parked();

    click_drawn(cx, "profile-edit-1");
    wait_for(cx, "profile-save", true);
    cx.simulate_input("変更");
    cx.simulate_keystrokes("escape");
    wait_for(cx, "profile-save", false);
    assert_eq!(saved, std::fs::read(&db).unwrap());

    // The profile badge uses the same owner-bound popup as the sidebar.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    // Hit the logo itself, away from the small color dot in its lower right.
    assert_eq!(crate::plugins::profiles::view().unwrap().1, 2);
    let at = gpui::point(
        crate::theme::s_12() + crate::theme::s_4() + crate::theme::icon() / 2.,
        crate::theme::h_bar() / 2.,
    );
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(ws.update(cx, |ws, _| ws.menu_row_for_test(1).is_some()));
    assert_eq!(cx.update(|_, cx| crate::popup::open_popups(cx).len()), 1);
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(ws.update(cx, |ws, _| ws.menu_row_for_test(0).is_none()));
    assert!(cx.update(|_, cx| crate::popup::open_popups(cx).is_empty()));
}

#[cfg(windows)]
#[gpui::test]
fn profile_presentation_template(cx: &mut TestAppContext) {
    fn wait_for(cx: &mut VisualTestContext, selector: &'static str, shown: bool) {
        let start = std::time::Instant::now();
        loop {
            cx.run_until_parked();
            if cx.debug_bounds(selector).is_some() == shown {
                return;
            }
            assert!(
                start.elapsed().as_secs() < 8,
                "{selector} visibility should be {shown}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let sandbox = tempfile::tempdir().unwrap();
    let _catalog = crate::plugins::profiles::use_test_catalog(sandbox.path());
    let db = sandbox.path().join("profiles.json");
    std::fs::write(&db,r#"{"Default":"main","Display":2,"Items":[{"Id":"main","Name":"メイン"},{"Id":"guest","Name":"ゲスト"}]}"#).unwrap();
    let (_ws, cx) = settings_window(cx);
    settings_category(cx, &t!("plugins.profiles"));
    wait_for(cx, "profile-card-0", true);
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    click_drawn(cx,"profile-add-0");
    wait_for(cx,"profile-presentation",true);
    click_drawn(cx,"profile-presentation");
    wait_for(cx,"profile-user-mask",true);
    click_drawn(cx,"profile-save");
    wait_for(cx,"profile-card-1",true);
    let catalog:serde_json::Value=serde_json::from_slice(&std::fs::read(&db).unwrap()).unwrap();
    let p=&catalog["Items"][1];
    assert_eq!(p["Independent"],true);
    let path=sandbox.path().join("Profiles").join(p["Id"].as_str().unwrap()).join("settings.json");
    let settings=crate::settings::load(&path).unwrap();
    assert!(settings.masking.enabled && settings.masking.username);
    assert!(!settings.history_policy.tabs && !settings.history_policy.files && !settings.remember_folders);
    assert_eq!(settings.favorites,Some(Vec::new()));
}

/// The categories are listed in their order.
#[gpui::test]
fn the_pages_are_listed_in_order(cx: &mut TestAppContext) {
    let (_ws, cx) = settings_window(cx);
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let list = screen
        .with_role("TabList")
        .find(|n| n.label() == t!("settings.title"))
        .expect("the categories are a list of tabs");
    let tabs: Vec<String> = list
        .descendants()
        .into_iter()
        .filter(|n| n.role() == "Tab")
        .map(|n| n.label().to_owned())
        .collect();
    assert_eq!(tabs, page_names());
}

/// The names of the start at login and application menu rows, in each system's words (as
/// `settings_panel/startup.rs` picks them).
const AUTOSTART: &str = if cfg!(windows) {
    "settings.autostart"
} else {
    "settings.autostart_linux"
};
const START_MENU: &str = if cfg!(windows) {
    "settings.start_menu"
} else {
    "settings.start_menu_linux"
};

/// The rows that change only what Windows does: other systems don't show them, so their search
/// doesn't find them either.
const WINDOWS_ONLY: &[&str] = &[
    "settings.fast_copy",
    "settings.fast_recycle",
    "settings.win_e",
];

/// Every row the pages had before they were rearranged is found by its name, on the page it
/// moved to (each page notes its rows under its own index).
#[gpui::test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with the rows of every page"
)]
fn every_page_is_searched(cx: &mut TestAppContext) {
    let (_ws, cx) = settings_window(cx);
    let cases: &[(usize, &[&str])] = &[
        (
            0,
            &[
                "settings.language",
                AUTOSTART,
                "settings.tray",
                "settings.keep_running",
                "backup.title",
                "settings.reset_all",
            ],
        ),
        (
            1,
            &[
                "settings.theme",
                "settings.dark_style",
                "settings.accent",
                "settings.tint",
                "settings.background",
                "settings.font",
                "settings.ui_scale",
                "settings.scrollbar_opacity",
                "settings.layout",
            ],
        ),
        (
            2,
            &[
                "settings.show_hidden",
                "settings.hide_dotfiles",
                "settings.show_protected",
                "settings.show_extensions",
                "settings.show_thumbnails",
                "settings.network_thumbnails",
                "settings.zip_cover",
                "settings.folder_sizes",
                "settings.checkboxes",
                "settings.status_chip",
                "settings.default_view",
                "settings.sort_by",
                "settings.sort_direction",
                "settings.folders",
                "settings.folder_views",
                "settings.columns",
                "settings.dates",
                "settings.size_units",
                "settings.group_rows",
                "settings.details_tree",
            ],
        ),
        (
            3,
            &[
                "settings.tabs",
                "settings.double_click_closes_tab",
                "settings.tab_design",
                "settings.multi_row_tabs",
                "settings.top_tab_width",
                "settings.fit_tab_titles",
                "settings.tab_parents",
                "settings.tab_parent_width",
                "settings.middle_click_foreground",
                "settings.one_tab_per_folder",
                "settings.new_tab",
                "settings.last_tab",
                "settings.start",
                "settings.single_window",
            ],
        ),
        (
            4,
            &[
                "settings.sidebar_peek",
                "settings.sidebar_follow",
                "settings.recycle_pinned",
                "home.title",
                "home.drives",
                "home.recent",
            ],
        ),
        (
            6,
            &[
                "settings.drag_default",
                "settings.fast_copy",
                "settings.queue_same_drive",
                "settings.verify_copies",
                "settings.fast_recycle",
                "settings.confirm_recycle",
                "settings.warn_extension",
            ],
        ),
        (
            8,
            &[
                "settings.global_search",
                "settings.search_default",
                "settings.skip_build_dirs",
                "settings.service",
                "settings.search_network_auto",
                "settings.search_history",
            ],
        ),
        (7, &["openwith.title"]),
        (11, &["settings.shortcuts"]),
        (12, &["settings.takeover", "settings.win_e", START_MENU]),
        (5, &["pref5.preview", "pref5.hover"]),
        (9, &["hist.files", "book.exclude"]),
        (10, &["profile.manage", "profile.backup"]),
        (
            page_names().len() - 1,
            &[
                "settings.settings_file",
                "whats_new.link",
                "pref5.diagcopy",
                "onboarding.settings_title",
                "report.title",
            ],
        ),
        (1, &["pref5.fallback"]),
        (2, &["settings.list_density"]),
        (3, &["settings.title_highlight", "pref5.scope"]),
        (5, &["settings.preview", "settings.external_preview"]),
        (
            6,
            &[
                "settings.single_click",
                "settings.double_click_up",
                "pref5.swipe",
                "settings.external_copy",
            ],
        ),
    ];
    cx.simulate_keystrokes("ctrl-f");
    for (page, keys) in cases {
        for key in *keys {
            let title = t!(*key).into_owned();
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(&title);
            settle(cx);
            let found = hits(cx);
            if cfg!(windows) || !WINDOWS_ONLY.contains(key) {
                assert!(
                    found.contains(&(*page, title.clone())),
                    "{title} on page {page}: {found:?}"
                );
            } else {
                assert!(
                    !found.iter().any(|(_, hit)| *hit == title),
                    "{title} is Windows' own: {found:?}"
                );
            }
        }
    }
}

/// The words a row is also found by: "quicklook" finds the program Space hands items to, under
/// Integration.
#[gpui::test]
fn a_row_is_found_by_its_extra_words(cx: &mut TestAppContext) {
    let (_ws, cx) = settings_window(cx);
    let found = search(cx, "quicklook");
    assert_eq!(
        found,
        [(5, t!("settings.external_preview").into_owned())],
        "{found:?}"
    );
}

/// Enter goes to the hit: its page shows, the box empties, and the row is lit and scrolled into
/// view.
#[gpui::test]
fn enter_shows_the_page_and_lights_the_setting(cx: &mut TestAppContext) {
    let (ws, cx) = settings_window(cx);
    assert_eq!(target(&ws, cx), (0, None), "General first");
    // The last row of the longest page.
    let title = t!("settings.details_tree").into_owned();
    let found = search(cx, &title.to_lowercase());
    assert_eq!(found.first(), Some(&(2, title.clone())), "{found:?}");
    assert!(cx.debug_bounds("settings-search-results").is_some());
    assert!(cx.debug_bounds("settings-search-target").is_none());

    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        target(&ws, cx),
        (2, Some(title)),
        "Browsing, with the row lit"
    );
    assert_eq!(typed(cx), "", "the box empties");
    assert!(cx.debug_bounds("settings-search-results").is_none());
    let lit = cx
        .debug_bounds("settings-search-target")
        .expect("the row is lit");
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(
        lit.top() >= gpui::px(0.) && lit.bottom() <= viewport.height,
        "the row is scrolled into view: {lit:?} in {viewport:?}"
    );
    let (scrolled, _) = read_settings(&ws, cx, |p, _| p.scroll_for_test()).unwrap();
    assert!(scrolled < gpui::px(0.), "the page scrolled down to it");

    // Another page from the categories: nothing is lit there.
    settings_category(cx, &t!("settings.page_file_ops"));
    settle(cx);
    assert!(cx.debug_bounds("settings-search-target").is_none());
}

/// Up and Down move through the hits; Enter goes to the one picked. Clicking a hit goes there too.
#[gpui::test]
fn arrows_pick_a_hit_and_a_click_goes_there(cx: &mut TestAppContext) {
    let (ws, cx) = settings_window(cx);
    let found = search(cx, "sort");
    assert!(found.len() >= 2, "{found:?}");
    cx.simulate_keystrokes("down down up");
    cx.run_until_parked();
    assert!(in_box(cx), "the arrows leave the cursor in the box");
    cx.simulate_keystrokes("enter");
    settle(cx);
    let (page, title) = found[1].clone();
    let lit = (!page_names().contains(&title)).then_some(title);
    assert_eq!(target(&ws, cx), (page, lit));

    let found = search(cx, &t!(AUTOSTART).to_lowercase());
    assert_eq!(found.first().map(|h| h.0), Some(0), "{found:?}");
    let bounds = cx
        .debug_bounds("settings-search-hit 0")
        .expect("the first hit is drawn");
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    settle(cx);
    assert_eq!(target(&ws, cx), (0, Some(t!(AUTOSTART).into_owned())));
}

/// Esc empties the box and the page shows again; Esc in the empty box gives the focus back to the
/// page, and the next Esc closes Settings as before.
#[gpui::test]
fn escape_clears_then_leaves(cx: &mut TestAppContext) {
    let (_ws, cx) = settings_window(cx);
    let found = search(cx, "theme");
    assert!(!found.is_empty());
    assert!(cx.debug_bounds("settings-search-results").is_some());

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(typed(cx), "");
    assert!(cx.debug_bounds("settings-search-results").is_none());
    assert!(in_box(cx), "the cursor stays in the box");
    assert!(shown_page(cx).is_some());

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!in_box(cx));
    assert!(shown_page(cx).is_some(), "Settings stays open");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(shown_page(cx), None);
}

/// Picking a category while searching shows that page (the box empties); nothing matching shows
/// a line saying so.
#[gpui::test]
fn a_category_ends_the_search(cx: &mut TestAppContext) {
    let (ws, cx) = settings_window(cx);
    assert!(search(cx, "zzzz no such setting").is_empty());
    assert!(cx.debug_bounds("settings-search-results").is_some());
    settings_category(cx, &t!("pref5.files"));
    settle(cx);
    assert_eq!(typed(cx), "");
    assert!(cx.debug_bounds("settings-search-results").is_none());
    assert_eq!(target(&ws, cx), (2, None), "the Browsing page is shown");
}

/// What a drag with no key does is found by its name, on the File operations page.
#[gpui::test]
fn the_drag_default_setting_is_found(cx: &mut TestAppContext) {
    let (ws, cx) = settings_window(cx);
    let title = t!("settings.drag_default").into_owned();
    let found = search(cx, &title.to_lowercase());
    assert_eq!(found.first(), Some(&(6, title.clone())), "{found:?}");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        target(&ws, cx),
        (6, Some(title)),
        "File operations, with the row lit"
    );
}

#[cfg(windows)]
#[gpui::test]
fn native_rating_switch_and_configuration(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Metadata");
    std::fs::create_dir_all(root.join("plugins")).unwrap();
    let _guard = crate::labs::TestProfile;
    crate::labs::mount(&root);
    let (_ws, cx) = settings_window(cx);
    cx.update(|_, cx| {
        // The settings test harness has an in-memory store, with no startup load.
        crate::settings::SettingsStore::global(cx).update(cx, |s, _| s.loaded = true);
        crate::plugins::ratings::follow(cx);
    });
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(3600.)));
    settings_category(cx, &t!("pref5.files"));
    click_drawn(cx, "settings-section-2");
    assert!(crate::labs::rating::options().is_none());
    assert!(!root.join("ratings.sqlite3").exists());
    for on in [true, false, true] {
        click_drawn(cx, "ratings-active");
        cx.run_until_parked();
        assert_eq!(crate::labs::rating::options().is_some(), on);
        assert!(root.join("ratings.sqlite3").is_file());
    }
}

#[gpui::test]
fn preview_and_help_navigation(cx: &mut TestAppContext) {
    let (_, cx) = settings_window(cx);
    settings_category(cx, &t!("pref5.preview"));
    click_drawn(cx, "settings-section-1");
    assert!(cx.debug_bounds("hover-enabled").is_some());
    cx.simulate_keystrokes("f1");
    cx.run_until_parked();
    assert!(cx.debug_bounds("diagnostic-summary").is_some());
    assert!(cx.debug_bounds("show-logs").is_some());
    assert!(cx.debug_bounds("usage-body").is_none());
    click_drawn(cx, "usage-guide");
    cx.run_until_parked();
    assert!(cx.debug_bounds("usage-body").is_some());
    click_drawn(cx, "usage-guide");
    cx.run_until_parked();
    assert!(cx.debug_bounds("usage-body").is_none());
}
