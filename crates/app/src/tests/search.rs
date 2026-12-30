// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests: searching: the live filter, subfolders, content and the whole computer.

use super::*;

/// Stands for a folder's name in a message, to find the text around it.
const HOLE: &str = "\u{1}";

/// Whether `name` is one the pane's search box goes by. A screen reader names the box by its
/// placeholder, which says where it searches: this folder, its subfolders, this PC.
fn is_search_box_name(name: &str) -> bool {
    let plain = [
        format!("{}{FIND_KEY}", t!("filter.placeholder")),
        t!("filter.search_placeholder").into_owned(),
        t!("filter.computer_placeholder").into_owned(),
    ];
    if plain.iter().any(|message| message == name) {
        return true;
    }
    [
        (t!("filter.placeholder_in", folder = HOLE), FIND_KEY),
        (t!("filter.search_in_placeholder", name = HOLE), ""),
    ]
    .iter()
    .filter_map(|(message, key)| {
        message
            .split_once(HOLE)
            .map(|(b, a)| (b, format!("{a}{key}")))
    })
    .any(|(before, after)| {
        name.len() > before.len() + after.len()
            && name.starts_with(before)
            && name.ends_with(&after)
    })
}

/// What the placeholders of a folder's box end with: the key "Find in this folder" has by default.
const FIND_KEY: &str = " (Ctrl+F)";

/// Whether `node` is the pane's search box: a text box named like it, and not the Recycle Bin's
/// own box, whose name "Search Recycle Bin (Ctrl+F)" reads like "Search %{folder} (Ctrl+F)".
fn is_search_box(node: &screen::Node<'_>) -> bool {
    node.role() == "TextInput"
        && is_search_box_name(node.label())
        && node.label() != format!("{}{FIND_KEY}", t!("recycle.search_placeholder"))
}

/// Whether the keyboard is in the pane's search box, as a screen reader finds it.
pub(super) fn in_search_box(cx: &mut VisualTestContext) -> bool {
    screen::connect(cx);
    screen::Screen::read(cx)
        .focused()
        .is_some_and(|n| is_search_box(&n))
}

/// The name a screen reader reads for the pane's search box: its placeholder.
pub(super) fn search_box_name(cx: &mut VisualTestContext) -> String {
    screen::connect(cx);
    let names: Vec<String> = screen::Screen::read(cx)
        .with_role("TextInput")
        .filter(is_search_box)
        .map(|n| n.label().to_owned())
        .collect();
    assert_eq!(names.len(), 1, "one search box: {names:?}");
    names[0].clone()
}

/// The condition tokens in the search box, as a screen reader finds them: by their × buttons,
/// each named after its token.
pub(super) fn search_tokens(cx: &mut VisualTestContext) -> Vec<String> {
    let message = t!("filter.remove_named", name = HOLE);
    let (before, after) = message
        .split_once(HOLE)
        .expect("the message names the token");
    screen::connect(cx);
    screen::Screen::read(cx)
        .in_order()
        .into_iter()
        .filter(|n| {
            n.role() == "Button"
                && n.json()["element_id"]
                    .as_str()
                    .is_some_and(|id| id.contains("filter-token-remove"))
        })
        .filter_map(|n| {
            let name = n.label().strip_prefix(before)?.strip_suffix(after)?;
            Some(name.to_owned())
        })
        .collect()
}

/// Whether the keyboard is in the search panel, the control it is on there, and the open filter's
/// menu with the row it is on.
pub(super) type PanelRead = (bool, Option<String>, Option<(String, Option<usize>)>);

/// The search panel as a screen reader finds it: whether the keyboard is in it, the name of the
/// control the keyboard is on there, and the open filter's menu with the row the keyboard is on
/// (counted from 0). All empty while the panel isn't shown.
pub(super) fn panel_read(cx: &mut VisualTestContext) -> PanelRead {
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let name = t!("search.panel");
    let Some(panel) = screen.with_role("Group").find(|n| n.label() == name) else {
        return (false, None, None);
    };
    let inside = panel.descendants();
    let focused = screen
        .focused()
        .filter(|f| f.id() == panel.id() || inside.iter().any(|n| n.id() == f.id()));
    let on = focused
        .filter(|f| f.role() != "ListBoxOption")
        .map(|f| f.label().to_owned());
    let menu = inside.iter().find(|n| n.role() == "ListBox").map(|list| {
        let rows: Vec<_> = list
            .descendants()
            .into_iter()
            .filter(|n| n.role() == "ListBoxOption")
            .collect();
        let at = focused.and_then(|f| rows.iter().position(|row| row.id() == f.id()));
        (list.label().to_owned(), at)
    });
    (focused.is_some(), on, menu)
}

/// Whether the search panel is shown.
pub(super) fn panel_shown(cx: &mut VisualTestContext) -> bool {
    screen::connect(cx);
    let name = t!("search.panel");
    screen::Screen::read(cx)
        .with_role("Group")
        .any(|n| n.label() == name)
}

/// The name a screen reader reads for `item` of the search panel.
pub(super) fn panel_name(item: crate::explorer::scope::PanelItem) -> String {
    use crate::explorer::scope::PanelItem;
    match item {
        PanelItem::Scope(scope) => scope.label().into_owned(),
        PanelItem::Target => t!("scope.target").into_owned(),
        PanelItem::Method(method) => method.label().into_owned(),
        PanelItem::Presets => t!("filter.presets").into_owned(),
        PanelItem::Save => t!("filter.save").into_owned(),
        PanelItem::Inherit => t!("filter.inherit").into_owned(),
        PanelItem::Filter(facet) => filter_name(facet),
        PanelItem::ClearFilters => t!("filter.clear_all").into_owned(),
        PanelItem::Contents => t!("filter.contents_tip").into_owned(),
        PanelItem::IndexService | PanelItem::IndexRebuild => {
            panic!("the index buttons aren't named here")
        }
    }
}

/// The name of `facet`'s filter: its dropdown's, and its menu's.
pub(super) fn filter_name(facet: arke_core::index_query::Facet) -> String {
    use arke_core::index_query::Facet;
    match facet {
        Facet::Type => t!("filter.type"),
        Facet::Size => t!("filter.size"),
        Facet::Date => t!("filter.date"),
        Facet::Content => t!("filter.contents"),
        Facet::Labs(_) => return crate::explorer::filters::facet_name(facet).into_owned(),
        Facet::Tag => t!("tag.word"),
    }
    .into_owned()
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn live_filter_small_and_large_directories(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\f",
        vec![
            dir("docs"),
            file("alpha.txt", 1),
            file("beta.txt", 1),
            file("bravo.txt", 1),
        ],
    );
    fs.insert_many(r"C:\big", 100_000);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\f");
    wait_until(cx, &view, "load", loaded(r"C:\f"));

    cx.dispatch_action(FocusFilter);
    cx.simulate_input("bra");
    assert_eq!(view.update(cx, |v, _| view_names(v)), ["bravo.txt"]);
    // Enter opens the first match.
    cx.simulate_keystrokes("enter");
    let deadline = Instant::now() + Duration::from_secs(20);
    while shell.opened.lock().is_empty() {
        assert!(Instant::now() < deadline, "file was not opened");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        shell.opened.lock().as_slice(),
        [PathBuf::from(r"C:\f\bravo.txt")]
    );
    // Esc clears the filter and restores the full list.
    cx.simulate_keystrokes("escape");
    assert_eq!(view.update(cx, |v, _| view_names(v)).len(), 4);

    // 100k items: filtering runs in the background and the UI returns immediately.
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\big"), NavKind::New, cx);
    });
    wait_until(cx, &view, "load 100k items", loaded(r"C:\big"));
    cx.dispatch_action(FocusFilter);
    let t = Instant::now();
    cx.simulate_input("099999");
    assert!(t.elapsed() < Duration::from_millis(500));
    wait_until(cx, &view, "background filter", |v| {
        view_names(v) == ["file_099999.txt"]
    });
    // Down moves focus to the list and selects a result.
    cx.simulate_keystrokes("down");
    assert_eq!(
        view.update(cx, |v, _| selected_name(v)).as_deref(),
        Some("file_099999.txt")
    );
}

/// The folder's filter ignores case: "Heronite" finds `heronite#2.0.0#abc.zip` (a Scoop cache).
#[gpui::test]
fn live_filter_ignores_case(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\f",
        vec![file("heronite#2.0.0#abc.zip", 1), file("other.zip", 1)],
    );
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, shell, r"C:\f");
    wait_until(cx, &view, "load", loaded(r"C:\f"));

    cx.dispatch_action(FocusFilter);
    cx.simulate_input("Heronite");
    assert_eq!(
        view.update(cx, |v, _| view_names(v)),
        ["heronite#2.0.0#abc.zip"]
    );
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn search_subfolders_and_open_location(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\proj",
        vec![dir("docs"), dir("src"), file("notes.txt", 1)],
    );
    fs.insert_dir(r"C:\proj\docs", vec![file("inner_report.md", 1)]);
    fs.insert_dir(r"C:\proj\src", vec![file("main.rs", 1), dir("deep")]);
    fs.insert_dir(r"C:\proj\src\deep", vec![file("report_gen.rs", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\proj");
    wait_until(cx, &view, "load", loaded(r"C:\proj"));

    cx.dispatch_action(FocusSearch);
    cx.simulate_input("report");
    wait_until(cx, &view, "search results", |v| final_hits(v).len() == 2);
    let found = view.update(cx, |v, _| final_hits(v));
    assert!(
        found.contains(&r"docs\inner_report.md".to_string()),
        "{found:?}"
    );
    assert!(
        found.contains(&r"src\deep\report_gen.rs".to_string()),
        "{found:?}"
    );

    // Changing only the query doesn't rewalk.
    cx.simulate_input("_g");
    wait_until(cx, &view, "narrowed query", |v| {
        final_hits(v) == [r"src\deep\report_gen.rs"]
    });

    // Down into the list, then Shift+Enter: go to the containing folder and select the item.
    cx.simulate_keystrokes("down shift-enter");
    wait_until(
        cx,
        &view,
        "open containing folder",
        loaded(r"C:\proj\src\deep"),
    );
    view.update(cx, |v, _| {
        assert!(!v.search.mode, "changing folders should leave search");
        assert!(v.query.is_empty());
        assert_eq!(selected_name(v).as_deref(), Some("report_gen.rs"));
    });
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn flutto_edit_filters_and_keep_their_identity(cx: &mut TestAppContext) {
    use arke_core::index_query::Facet;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\m", vec![file("clip.mp4", 1), file("clip.png", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\m");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    cx.simulate_resize(gpui::size(gpui::px(1380.), gpui::px(920.)));
    let saved = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .search_filters
                .saved
                .clone()
        })
    };
    let pick = |cx: &mut VisualTestContext, keys: &str| {
        click_drawn(cx, "filter-presets");
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    };
    let condition = |cx: &mut VisualTestContext, facet, term| {
        cx.update(|w, cx| view.update(cx, |v, cx| v.set_facet(facet, Some(term), w, cx)))
    };
    cx.dispatch_action(FocusFilter);
    condition(cx, Facet::Type, "type:video");
    click_drawn(cx, "filter-save");
    cx.simulate_input("Video");
    cx.simulate_keystrokes("enter");
    pick(cx, "home down enter");
    cx.simulate_input("Clips");
    cx.simulate_keystrokes("enter");
    assert_eq!(saved(cx)[0].name, "Clips");
    condition(cx, Facet::Size, "size:>1mb");
    pick(cx, "home down down down enter");
    cx.simulate_input(" cLips ");
    cx.simulate_keystrokes("enter");
    assert_eq!(saved(cx).len(), 1);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Large");
    cx.simulate_keystrokes("enter");
    assert_eq!(saved(cx)[1].name, "Large");
    assert_eq!(saved(cx)[1].terms, ["type:video", "size:>1mb"]);
    pick(cx, "end up enter");
    assert_eq!(saved(cx)[0].name, "Large");
    cx.simulate_keystrokes("escape");
    // Editing a selection so it matches the other preset must not switch
    // the target of an overwrite or deletion.
    cx.update(|w, cx| view.update(cx, |v, cx| v.set_facet(Facet::Size, None, w, cx)));
    click_drawn(cx, "filter-save");
    let s = saved(cx);
    assert_eq!(s[0].terms, s[1].terms);
    pick(cx, "end enter escape");
    assert_eq!(saved(cx).len(), 2);
    pick(cx, "end enter enter");
    let s = saved(cx);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].name, "Clips");
    assert_eq!(view.update(cx, |v, _| view_names(v)), ["clip.mp4"]);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn flutto_search_restores_regex_without_parsing_text_as_commands(cx: &mut TestAppContext) {
    use crate::explorer::scope::{Scope, SearchMethod};
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\m",
        vec![file("MVG.mp4", 1), file("MVP.mov", 1), file("MVP.png", 1)],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\m");
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    let mut search = crate::settings::SessionSearch {
        scope: Scope::Here,
        within: None,
        method: SearchMethod::Regex,
        target: Default::default(),
        text: r"^MV[PG]\..*$".into(),
        regex_terms: vec!["type:video".into(), "content:invalid".into()],
    };
    view.update(cx, |v, cx| {
        v.keep_search(search.clone(), cx);
        v.run_kept_search(cx);
        search.regex_terms.pop();
        assert_eq!(v.stored_search().unwrap(), search);
        assert_eq!(view_names(v), ["MVG.mp4", "MVP.mov"]);
        assert!(!v.content_searching());
    });
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("[");
    assert!(view.update(cx, |v, _| view_names(v)).is_empty());
    cx.simulate_keystrokes("enter");
    assert!(view.update(cx, |v, _| view_names(v)).is_empty());
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.update(cx, |v, _| v.search.method),
        SearchMethod::Normal
    );
}
/// "Select an item when the pointer rests on it" works in the results of "Search subfolders" as it
/// does in a folder's list (#1275): resting on a hit selects only that hit.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn resting_the_pointer_selects_a_search_hit(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\proj", vec![dir("docs"), dir("src")]);
    fs.insert_dir(r"C:\proj\docs", vec![file("a_report.md", 1)]);
    fs.insert_dir(r"C:\proj\src", vec![file("b_report.rs", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\proj");
    wait_until(cx, &view, "load", loaded(r"C:\proj"));
    cx.dispatch_action(FocusSearch);
    cx.simulate_input("report");
    wait_until(cx, &view, "search results", |v| final_hits(v).len() == 2);
    view.update(cx, |v, _| assert!(v.search.mode, "a subfolder search"));
    cx.update(|_, cx| {
        crate::prefs::apply(
            &crate::settings::Settings {
                single_click: true,
                point_to_select: true,
                ..crate::settings::Settings::default()
            },
            cx,
        );
    });
    let hits = view.update(cx, |v, _| final_hits(v));
    for ix in [1, 0, 1] {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let row = format!("row-{ix}");
        let bounds = cx
            .debug_bounds(Box::leak(row.into_boxed_str()))
            .expect("the hit's row is drawn");
        cx.simulate_mouse_move(
            bounds.center(),
            None::<gpui::MouseButton>,
            gpui::Modifiers::none(),
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1000));
        cx.run_until_parked();
        let selected: Vec<String> = view.update(cx, |v, _| {
            v.selected_hits()
                .iter()
                .map(|(_, hit)| hit.rel.to_string())
                .collect()
        });
        assert_eq!(selected, [hits[ix].clone()], "resting on hit {ix}");
    }
    cx.update(|_, cx| crate::prefs::apply(&crate::settings::Settings::default(), cx));
}

/// With a permanently hung subfolder, search still streams the results found so far and the UI
/// stays responsive.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn search_with_hung_subfolder_streams_partial_results(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\h", vec![dir("mnt"), file("target_here.txt", 1)]);
    fs.insert_dir(r"C:\h\mnt", vec![file("target_never.txt", 1)]);
    fs.hang(r"C:\h\mnt");
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::default(), r"C:\h");
    wait_until(cx, &view, "load", loaded(r"C:\h"));
    cx.dispatch_action(FocusSearch);
    cx.simulate_input("target");
    wait_until(cx, &view, "partial results", |v| {
        v.search
            .results
            .as_ref()
            .is_some_and(|r| r.searching && r.hits.len() == 1)
    });
    // Can leave immediately while still searching.
    cx.simulate_keystrokes("escape");
    view.update(cx, |v, _| {
        assert!(!v.search.mode);
        assert_eq!(view_names(v).len(), 2);
    });
    fs.release_all();
}

/// Filter chips write the box text (and read it back); "Contents" searches this folder's files in
/// the background and in subfolders through the search service, with the matching line.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn filter_chips_and_content_search(cx: &mut TestAppContext) {
    use arke_core::index_query::Facet;
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\c",
        vec![
            dir("sub"),
            file("a.jpg", 1),
            file("memo.txt", 1),
            file("todo.txt", 1),
        ],
    );
    fs.insert_dir(r"C:\c\sub", vec![file("deep.md", 1)]);
    fs.set_content(r"C:\c\memo.txt", b"pay the Invoice\n".to_vec());
    fs.set_content(r"C:\c\todo.txt", b"nothing\n".to_vec());
    fs.set_content(r"C:\c\sub\deep.md", b"# notes\nold invoice 7\n".to_vec());
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\c");
    wait_until(cx, &view, "load", loaded(r"C:\c"));
    cx.dispatch_action(FocusFilter);
    let chip = |cx: &mut VisualTestContext, facet: Facet, term: Option<&str>| {
        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.set_facet(facet, term, window, cx));
        });
    };
    chip(cx, Facet::Type, Some("type:image"));
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "type:image");
    wait_until(cx, &view, "type filter", |v| view_names(v) == ["a.jpg"]);
    chip(cx, Facet::Type, None);
    assert!(
        view.update(cx, |v, _| v.query.is_empty()),
        "removing the chip removes the term"
    );

    cx.simulate_input("invoice");
    cx.update(|window, cx| view.update(cx, |v, cx| v.toggle_contents(window, cx)));
    assert_eq!(
        view.update(cx, |v, _| v.query.clone()),
        r#"content:"invoice""#
    );
    wait_until_ticking(cx, &view, "content matches in this folder", |v| {
        view_names(v) == ["memo.txt"] && !v.content_searching()
    });

    // Subfolders: the service reads the files and keeps the line.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_scope(crate::explorer::scope::Scope::Subfolders, cx);
            v.keep_filter_focus(window, cx);
        });
    });
    wait_until_ticking(cx, &view, "content matches in subfolders", |v| {
        final_hits(v).len() == 2
    });
    let lines: Vec<String> = view.update(cx, |v, _| {
        let mut lines: Vec<String> = v.search.results.as_ref().map_or_default(|r| {
            r.hits
                .iter()
                .filter_map(|h| h.snippet.as_deref().map(str::to_string))
                .collect()
        });
        lines.sort();
        lines
    });
    assert_eq!(lines, ["old invoice 7", "pay the Invoice"]);
}

/// In a network folder the content search reads several files at once: one slow file doesn't hold
/// up the others, and matches still show in the folder's order.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "UNC paths")]
fn network_content_search_reads_files_at_once(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let names = ["a.txt", "b.txt", "c.txt", "d.txt"];
    fs.insert_dir(
        r"\\nas\share",
        names.iter().map(|n| file(n, 1)).collect::<Vec<_>>(),
    );
    for name in names {
        fs.set_content(format!(r"\\nas\share\{name}"), b"the invoice\n".to_vec());
    }
    fs.hang(r"\\nas\share\a.txt");
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::default(), r"\\nas\share");
    wait_until(cx, &view, "load", loaded(r"\\nas\share"));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("invoice");
    cx.update(|window, cx| view.update(cx, |v, cx| v.toggle_contents(window, cx)));
    wait_until_ticking(cx, &view, "the others are read past the slow one", |v| {
        view_names(v) == ["b.txt", "c.txt", "d.txt"]
    });
    assert!(view.update(cx, |v, _| v.content_searching()));
    fs.release_all();
    wait_until_ticking(cx, &view, "the slow one lands in its place", |v| {
        view_names(v) == names && !v.content_searching()
    });
}

/// Content search reads the text inside Word documents and PDFs, in this folder and subfolders.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn content_search_finds_text_inside_documents(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\c",
        vec![
            dir("sub"),
            file("letter.docx", 1),
            file("other.docx", 1),
            file("notes.txt", 1),
        ],
    );
    fs.insert_dir(r"C:\c\sub", vec![file("scan.pdf", 1)]);
    let docx = |text: &str| {
        arke_core::office::fixtures::docx(&format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"))
    };
    fs.set_content(r"C:\c\letter.docx", docx("Please pay Invoice 12"));
    fs.set_content(r"C:\c\other.docx", docx("nothing to see"));
    fs.set_content(r"C:\c\notes.txt", b"nothing".to_vec());
    fs.set_content(
        r"C:\c\sub\scan.pdf",
        arke_core::pdf_text::fixtures::pdf(&[&["cover page"], &["發票 invoice 13"]], true),
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\c");
    wait_until(cx, &view, "load", loaded(r"C:\c"));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("invoice");
    cx.update(|window, cx| view.update(cx, |v, cx| v.toggle_contents(window, cx)));
    wait_until_ticking(cx, &view, "document matches in this folder", |v| {
        view_names(v) == ["letter.docx"] && !v.content_searching()
    });
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_scope(crate::explorer::scope::Scope::Subfolders, cx);
            v.keep_filter_focus(window, cx);
        });
    });
    wait_until_ticking(cx, &view, "document matches in subfolders", |v| {
        final_hits(v).len() == 2
    });
    let mut found: Vec<(String, String)> = view.update(cx, |v, _| {
        v.search.results.as_ref().map_or_default(|r| {
            r.hits
                .iter()
                .map(|h| {
                    (
                        h.rel.to_string(),
                        h.snippet.as_deref().unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
    });
    found.sort();
    assert_eq!(
        found,
        [
            (
                "letter.docx".to_string(),
                "Please pay Invoice 12".to_string()
            ),
            (r"sub\scan.pdf".to_string(), "發票 invoice 13".to_string()),
        ]
    );
}

/// The search panel shows the keys that choose each scope under its segments (#1033).
#[gpui::test]
fn the_search_panel_shows_the_scope_keys(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\"));
    cx.dispatch_action(FocusFilter);
    cx.simulate_keystrokes("alt-down");
    cx.run_until_parked();
    let group = cx
        .debug_bounds("scope-group")
        .expect("the scopes are drawn");
    let keys = cx.debug_bounds("scope-keys").expect("their keys are drawn");
    assert!(keys.top() >= group.bottom(), "under the segments");
    assert!(keys.size.width > gpui::px(0.), "{keys:?}");
}

/// Ctrl+K goes straight to whole-computer search from anywhere, the cursor in the search box and
/// the typed text kept (#44); Ctrl+Shift+F goes back to subfolders.
#[gpui::test]
fn ctrl_k_searches_the_whole_computer(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:	", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:	");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:	"));
    let in_box = in_search_box;
    assert!(!in_box(cx));
    cx.simulate_keystrokes("ctrl-k");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Computer));
    assert!(in_box(cx), "the cursor is in the search box");
    cx.simulate_input("report");
    view.update(cx, |v, _| assert_eq!(v.query, "report"));
    cx.simulate_keystrokes("ctrl-shift-f");
    view.update(cx, |v, _| {
        assert_eq!(v.scope(), Scope::Subfolders);
        assert_eq!(v.query, "report", "the text stays");
    });
    cx.simulate_keystrokes("ctrl-k");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Computer));
    // Ctrl+F with the cursor already in the box goes back to this folder (#388).
    cx.simulate_keystrokes("ctrl-f");
    view.update(cx, |v, _| {
        assert_eq!(v.scope(), Scope::Here);
        assert_eq!(v.query, "report", "the text stays");
    });
    assert!(in_box(cx));
}

/// #388: Ctrl+F from this PC or subfolders with the cursor in the box (and the scope strip open)
/// returns to this folder; from the list it only focuses the box and the scope stays.
#[gpui::test]
fn ctrl_f_in_the_box_returns_to_this_folder(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\t");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\t"));
    let in_box = in_search_box;
    cx.simulate_keystrokes("ctrl-f");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Here));
    cx.simulate_keystrokes("ctrl-k");
    cx.run_until_parked();
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Computer));
    assert!(in_box(cx));
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Here));
    assert!(in_box(cx));
    // Pressed again in this folder: only selects the box's text, the scope stays.
    cx.simulate_keystrokes("ctrl-f");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Here));
    // Subfolders too.
    cx.simulate_keystrokes("ctrl-shift-f");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Subfolders));
    cx.simulate_keystrokes("ctrl-f");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Here));
    // From the list: focus the box, scope unchanged.
    cx.simulate_keystrokes("ctrl-k down");
    cx.run_until_parked();
    assert!(!in_box(cx), "Down moved the cursor to the list");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Computer));
    cx.simulate_keystrokes("ctrl-f");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Computer));
    assert!(in_box(cx));
}

/// Whole-PC search: network locations added by the user have their own index, and their results
/// merge with local ones. Removing a location drops its results.
/// Searching file contents below a network location that "this PC" search indexes takes the files
/// from its index: the share isn't walked again, only the files that qualify are read.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "UNC paths")]
fn content_search_on_an_indexed_share_uses_the_index(cx: &mut TestAppContext) {
    use crate::global_search::{GlobalSearch, Roots};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\", vec![]);
    fs.insert_dir(r"\\nas\share", vec![dir("team")]);
    fs.insert_dir(
        r"\\nas\share\team",
        vec![file("memo.txt", 1), file("todo.txt", 1)],
    );
    fs.set_content(r"\\nas\share\team\memo.txt", b"pay the invoice\n".to_vec());
    fs.set_content(r"\\nas\share\team\todo.txt", b"nothing\n".to_vec());
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"\\nas\share");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"\\nas\share"));
    let global = cx.update(|_, cx| {
        GlobalSearch::init(
            Arc::clone(&fs) as Arc<dyn arke_core::Fs>,
            Arc::clone(&shell) as Arc<dyn crate::shell::Shell>,
            Roots::Fixed(vec![PathBuf::from(r"C:\")]),
            None,
            cx,
        )
    });
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.global_search = true;
                    st.search_network = vec![PathBuf::from(r"\\nas\share")];
                    // The list's own folder sizes read the share's folders in the background
                    // whenever they get to it; only what the search reads is counted below.
                    st.folder_sizes = false;
                },
                cx,
            );
        });
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !global.update(cx, |g, _| {
        g.net
            .iter()
            .any(|n| n.status.count == Some(4) && n.status.scanning.is_none())
    }) {
        assert!(Instant::now() < deadline, "network index not built");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    // A walk of the share lists its subfolder; the list showing the share itself may list the
    // share again whenever it refreshes, which says nothing about the search.
    let team = Path::new(r"\\nas\share\team");
    let listed = fs.listings_of(team);
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("invoice");
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.toggle_contents(window, cx);
            v.set_scope(crate::explorer::scope::Scope::Subfolders, cx);
            v.keep_filter_focus(window, cx);
        });
    });
    wait_until_ticking(cx, &view, "content match from the index", |v| {
        final_hits(v) == [r"team\memo.txt"]
    });
    assert_eq!(
        fs.listings_of(team),
        listed,
        "the share wasn't walked again"
    );
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn whole_computer_search_includes_chosen_network_locations(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    use crate::global_search::{GlobalSearch, Roots};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![]);
    fs.insert_dir(r"C:\docs", vec![file("report-local.txt", 1)]);
    fs.insert_dir(r"\nas\share", vec![dir("team")]);
    fs.insert_dir(r"\nas\share\team", vec![file("report-nas.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\t");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\t"));
    let global = cx.update(|_, cx| {
        GlobalSearch::init(
            Arc::clone(&fs) as Arc<dyn arke_core::Fs>,
            Arc::clone(&shell) as Arc<dyn crate::shell::Shell>,
            Roots::Fixed(vec![PathBuf::from(r"C:\")]),
            None,
            cx,
        )
    });
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.global_search = true;
                    st.search_network = vec![PathBuf::from(r"\nas\share")];
                },
                cx,
            );
        });
    });
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("report");
    // Into the search panel, End: the last scope (this PC).
    cx.simulate_keystrokes("alt-down");
    cx.simulate_keystrokes("end");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Computer));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let mut hits = view.update(cx, |v, _| final_hits(v));
        hits.sort();
        if hits
            == [
                r"C:\docs\report-local.txt",
                r"\nas\share\team\report-nas.txt",
            ]
        {
            break;
        }
        let count = global.update(cx, |g, _| g.status.count);
        assert!(Instant::now() < deadline, "not found: {hits:?} {count:?}");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Switching targets narrows the query only and leaves the registered locations intact.
    use crate::explorer::scope::{PcTarget, SearchMethod};
    for (target, path) in [
        (PcTarget::Network, r"\nas\share\team\report-nas.txt"),
        (PcTarget::Local, r"C:\docs\report-local.txt"),
    ] {
        view.update(cx, |v, cx| v.set_pc_target(target, cx));
        wait_until(cx, &view, "one target", |v| final_hits(v) == [path]);
        assert_eq!(global.update(cx, |g, _| g.net.len()), 1);
    }
    view.update(cx, |v, cx| {
        v.set_search_method(SearchMethod::Regex, cx);
        v.set_pc_target(PcTarget::All, cx);
    });
    wait_until(cx, &view, "both targets with a regular expression", |v| {
        final_hits(v).len() == 2
    });
    view.update(cx, |v, cx| v.set_search_method(SearchMethod::Normal, cx));
    // Removed in settings: network results no longer appear.
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx)
            .update(cx, |s, cx| s.update(|st| st.search_network.clear(), cx));
    });
    assert!(global.update(cx, |g, _| g.net.is_empty()));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let hits = view.update(cx, |v, _| final_hits(v));
        if hits == [r"C:\docs\report-local.txt"] {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "network results still shown: {hits:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Search box scope: this folder, subfolders, whole PC (index) from the search panel, keeping the
/// query.
/// Whole-PC results open with Enter in the default app; Shift+Enter opens the containing folder
/// and selects the item. Ctrl+T lists only locations, not files.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn search_box_scopes_reach_the_whole_computer(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    use crate::global_search::{GlobalSearch, Roots};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![Entry::new("one", EntryKind::Dir, 0, None, 0)]);
    fs.insert_dir(r"C:\t\one", vec![]);
    fs.insert_dir(
        r"C:\deep\reports",
        vec![
            Entry::new("quarterly-report-2026.pdf", EntryKind::File, 1, None, 0),
            Entry::new("other.txt", EntryKind::File, 1, None, 0),
        ],
    );
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\t");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\t"));
    let global = cx.update(|_, cx| {
        GlobalSearch::init(
            Arc::clone(&fs) as Arc<dyn arke_core::Fs>,
            Arc::clone(&shell) as Arc<dyn crate::shell::Shell>,
            Roots::Fixed(vec![PathBuf::from(r"C:\")]),
            None,
            cx,
        )
    });
    assert!(!global.update(cx, |g, _| g.enabled()), "off by default");

    // This folder, subfolders, whole PC; the query stays.
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("quarterly");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Here));
    // Alt+Down goes into the search panel, onto the selected scope; Right selects the next one.
    cx.simulate_keystrokes("alt-down");
    cx.simulate_keystrokes("right");
    wait_until(cx, &view, "nothing found in subfolders", |v| {
        v.scope() == Scope::Subfolders && v.search.results.as_ref().is_some_and(|r| !r.searching)
    });
    view.update(cx, |v, _| assert!(final_hits(v).is_empty()));
    cx.simulate_keystrokes("right");
    view.update(cx, |v, _| {
        assert_eq!(v.scope(), Scope::Computer);
        assert_eq!(v.query, "quarterly");
        assert!(v.search.results.is_none(), "index not enabled yet");
    });
    // Left goes back, Right forward again; typing goes on into the box, Esc closes the panel.
    cx.simulate_keystrokes("left");
    view.update(cx, |v, _| assert_eq!(v.scope(), Scope::Subfolders));
    cx.simulate_keystrokes("right");
    cx.simulate_keystrokes("escape");

    // Enabled: results appear on their own once the index is built (full paths).
    cx.update(|_, cx| GlobalSearch::enable(cx));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let hits = view.update(cx, |v, _| final_hits(v));
        if hits == [r"C:\deep\reports\quarterly-report-2026.pdf"] {
            break;
        }
        let status = global.update(cx, |g, _| g.status);
        assert!(Instant::now() < deadline, "not found: {hits:?} {status:?}");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Enter opens with the default app.
    cx.simulate_keystrokes("enter");
    let file = PathBuf::from(r"C:\deep\reports\quarterly-report-2026.pdf");
    wait_shell("open file", || shell.opened.lock().contains(&file));

    // Down into the list, Shift+Enter: open the containing folder and select the item.
    cx.simulate_keystrokes("down shift-enter");
    wait_until(cx, &view, "file selected", |v| {
        loaded(r"C:\deep\reports")(v) && selected_names(v) == ["quarterly-report-2026.pdf"]
    });
    view.update(cx, |v, _| {
        assert_eq!(
            v.scope(),
            Scope::Here,
            "scope should reset to this folder after changing folders"
        );
        assert!(v.query.is_empty());
    });

    // Ctrl+T doesn't list files.
    cx.simulate_keystrokes("ctrl-t");
    cx.run_until_parked();
    cx.simulate_input("quarterly");
    cx.run_until_parked();
    let labels = ws.update(cx, |ws, cx| {
        ws.palette.open.as_ref().unwrap().0.read(cx).row_labels()
    });
    assert!(
        !labels.iter().any(|l| l.contains("quarterly-report-2026")),
        "{labels:?}"
    );
}

/// The search panel works from the keyboard: Tab from the box onto the scopes, arrows between
/// rows, Enter opens a filter's menu and picks, Delete removes the filter, Space switches
/// Contents (the box takes focus to type), letters go on into the box, Esc closes the panel.
#[gpui::test]
fn search_panel_keyboard(cx: &mut TestAppContext) {
    use crate::explorer::scope::{PanelItem, Scope};
    use arke_core::index_query::Facet;
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\k",
        vec![dir("old"), file("a.jpg", 1), file("memo.txt", 1)],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\k");
    wait_until(cx, &view, "load", loaded(r"C:\k"));
    cx.dispatch_action(FocusFilter);
    cx.run_until_parked();
    let state = panel_read;
    let on = |item| (true, Some(panel_name(item)), None);
    let menu = |facet, row| Some((filter_name(facet), Some(row)));

    cx.simulate_keystrokes("alt-down");
    cx.run_until_parked();
    assert_eq!(state(cx), on(PanelItem::Scope(Scope::Here)));
    cx.simulate_keystrokes("down");
    assert_eq!(
        state(cx),
        on(PanelItem::Method(
            crate::explorer::scope::SearchMethod::Normal
        ))
    );
    cx.simulate_keystrokes("down");
    assert_eq!(state(cx), on(PanelItem::Contents));
    cx.simulate_keystrokes("down");
    assert_eq!(state(cx), on(PanelItem::Filter(Facet::Type)));
    // Enter opens the menu on "Any type"; Images is three rows down.
    cx.simulate_keystrokes("enter");
    assert_eq!(state(cx).2, menu(Facet::Type, 0));
    cx.simulate_keystrokes("down down down");
    assert_eq!(state(cx).2, menu(Facet::Type, 3));
    cx.simulate_keystrokes("enter");
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "type:image");
    assert_eq!(
        state(cx),
        on(PanelItem::Filter(Facet::Type)),
        "the menu closes, focus stays on its button"
    );
    wait_until(cx, &view, "type filter", |v| view_names(v) == ["a.jpg"]);
    // Clear filters is in the heading above the filters.
    cx.simulate_keystrokes("up");
    assert_eq!(state(cx).1, Some(panel_name(PanelItem::ClearFilters)));
    cx.simulate_keystrokes("down delete");
    assert!(view.update(cx, |v, _| v.query.is_empty()));

    // Up to Contents, Space puts the caret inside the empty quotes.
    cx.simulate_keystrokes("up");
    assert_eq!(state(cx).1, Some(panel_name(PanelItem::Contents)));
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert_eq!(view.update(cx, |v, _| v.query.clone()), r#"content:"""#);
    assert!(!state(cx).0, "focus is back in the box");
    // Nothing to look for yet: the list stays as it was, folders too (#2353).
    wait_until(cx, &view, "the whole folder", |v| {
        view_names(v) == ["old", "a.jpg", "memo.txt"]
    });
    cx.simulate_input("memo");
    assert_eq!(view.update(cx, |v, _| v.query.clone()), r#"content:"memo""#);

    // Letters typed in the panel go on into the box; Esc in the panel closes it.
    cx.simulate_keystrokes("alt-down");
    assert!(state(cx).0);
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    assert_eq!(
        view.update(cx, |v, _| v.query.clone()),
        r#"content:"memo"x"#
    );
    assert!(!state(cx).0);
    cx.simulate_keystrokes("alt-down escape");
    cx.run_until_parked();
    assert!(!state(cx).0);
    assert!(!panel_shown(cx), "Esc closes the panel");
}

/// "This PC" puts the copy the user opens first among same-name results, until the history is
/// cleared or turned off.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn whole_pc_results_put_what_you_open_first(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    use crate::global_search::{GlobalSearch, Roots};
    use crate::search_history::SearchHistory;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![]);
    for dir in [r"C:\a", r"C:\b", r"C:\c\deep\er"] {
        fs.insert_dir(dir, vec![file("README.md", 1)]);
    }
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\t");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\t"));
    cx.update(|_, cx| {
        GlobalSearch::init(
            Arc::clone(&fs) as Arc<dyn arke_core::Fs>,
            Arc::clone(&shell) as Arc<dyn crate::shell::Shell>,
            Roots::Fixed(vec![PathBuf::from(r"C:\")]),
            None,
            cx,
        );
        GlobalSearch::enable(cx);
    });
    let deep = r"C:\c\deep\er\README.md";
    let search = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.set_scope(Scope::Computer, cx);
                v.keep_filter_focus(window, cx);
                v.run_global(cx);
            });
        });
    };
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("readme");
    search(cx);
    wait_until(cx, &view, "all three found", |v| final_hits(v).len() == 3);
    assert_ne!(view.update(cx, |v, _| final_hits(v))[0], deep);

    // Opened once: first.
    cx.update(|_, cx| SearchHistory::record(Path::new(deep), false, cx));
    search(cx);
    wait_until(cx, &view, "the opened one first", |v| {
        final_hits(v).first().map(String::as_str) == Some(deep)
    });

    // Off in settings: ignored (and nothing new is recorded).
    let set_history = |cx: &mut VisualTestContext, on: bool| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .update(cx, |s, cx| s.update(|st| st.search_history = on, cx));
        });
    };
    set_history(cx, false);
    search(cx);
    wait_until(cx, &view, "history off", |v| {
        final_hits(v).len() == 3 && final_hits(v)[0] != deep
    });
    set_history(cx, true);
    search(cx);
    wait_until(cx, &view, "history back on", |v| {
        final_hits(v).first().map(String::as_str) == Some(deep)
    });

    // Cleared: back to the plain order.
    cx.update(|_, cx| SearchHistory::global(cx).update(cx, SearchHistory::clear));
    search(cx);
    wait_until(cx, &view, "history cleared", |v| {
        final_hits(v).len() == 3 && final_hits(v)[0] != deep
    });
    assert_eq!(
        cx.update(|_, cx| SearchHistory::global(cx).read(cx).len()),
        0
    );
}

/// While the whole-PC index is built with no finished one (first run, or after an update changed
/// its format), results found so far say they may be incomplete, and a search that finds
/// nothing yet shows the indexing state rather than "no matches". Both go once it is built.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn whole_pc_results_say_when_the_index_is_still_being_built(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    use crate::global_search::{GlobalSearch, Roots};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![]);
    fs.insert_dir(r"C:\a", vec![file("found.txt", 1)]);
    // The walk hands searches a copy of what it has after a folder is listed, at most every 2 s
    // (outside arke-core's own tests): C:\b, listed after 2.5 s, publishes C:\a's file. Listed in
    // this order (even with one walker thread), the hung C:\slow comes last.
    fs.insert_dir(r"C:\b", vec![file("other.txt", 1)]);
    fs.set_delay(r"C:\b", Duration::from_millis(2500));
    fs.insert_dir(r"C:\slow", vec![file("late.txt", 1)]);
    fs.hang(r"C:\slow");
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\t");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\t"));
    cx.update(|_, cx| {
        GlobalSearch::init(
            Arc::clone(&fs) as Arc<dyn arke_core::Fs>,
            Arc::clone(&shell) as Arc<dyn crate::shell::Shell>,
            Roots::Fixed(vec![PathBuf::from(r"C:\")]),
            None,
            cx,
        );
        GlobalSearch::enable(cx);
    });
    let incomplete = t!("scope.results_incomplete").into_owned();
    let search = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.set_scope(Scope::Computer, cx);
                v.keep_filter_focus(window, cx);
                v.run_global(cx);
            });
        });
    };
    let state = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.update(cx, |v, cx| (v.info_parts(cx), v.shows_building_state(cx))))
    };
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("found");

    // Found so far: listed, marked as possibly incomplete.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        search(cx);
        cx.run_until_parked();
        if view.update(cx, |v, _| final_hits(v)) == [r"C:\a\found.txt"] {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for partial results"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let (parts, building) = state(cx);
    assert!(parts.contains(&incomplete), "{parts:?}");
    assert!(!building, "results are listed");

    // Not walked yet: the indexing state, not "no matches".
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
    cx.simulate_input("late");
    search(cx);
    wait_until(cx, &view, "searched", |v| {
        v.search.results.as_ref().is_some_and(|r| !r.searching)
    });
    let (parts, building) = state(cx);
    assert!(building);
    assert!(
        !parts.contains(&incomplete),
        "nothing listed to mark: {parts:?}"
    );

    // Built: plain results again.
    fs.release_all();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        search(cx);
        cx.run_until_parked();
        if view.update(cx, |v, _| final_hits(v)) == [r"C:\slow\late.txt"]
            && !state(cx).1
            && !state(cx).0.contains(&incomplete)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the built index"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// When nothing in this folder matches, the empty state offers wider scopes; the query is kept.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn no_filter_match_offers_wider_scopes(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\w", vec![dir("sub"), file("a.txt", 1)]);
    fs.insert_dir(r"C:\w\sub", vec![file("needle.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\w");
    wait_until(cx, &view, "load", loaded(r"C:\w"));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("needle");
    wait_until(cx, &view, "no filter match", |v| view_names(v).is_empty());
    // This folder: offers "search subfolders" and "search whole PC"; pressing one switches scope.
    view.update(cx, |v, cx| {
        assert!(v.widen_buttons(cx).is_some());
        v.set_scope(Scope::Subfolders, cx);
    });
    wait_until(cx, &view, "found in subfolders", |v| {
        v.scope() == Scope::Subfolders && final_hits(v) == [r"sub\needle.txt"]
    });
    view.update(cx, |v, _| assert_eq!(v.query, "needle"));
}

/// A filter's menu closes on a press anywhere outside it, like any menu: blank space in the
/// panel, another filter (whose menu opens instead) or its own button.
#[gpui::test]
fn filter_menu_closes_on_a_press_outside(cx: &mut TestAppContext) {
    use arke_core::index_query::Facet;
    use gpui::{Modifiers, point, px};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\k", vec![file("a.jpg", 1), file("memo.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\k");
    wait_until(cx, &view, "load", loaded(r"C:\k"));
    cx.dispatch_action(FocusFilter);
    cx.run_until_parked();
    let menu = |cx: &mut VisualTestContext| panel_read(cx).2.map(|(name, _)| name);
    let geometry = |cx: &mut VisualTestContext, facet| {
        let (panel, button) = view.update(cx, |v, _| v.panel_geometry_for_test(facet));
        (panel.expect("panel drawn"), button.expect("button drawn"))
    };
    let (panel, type_button) = geometry(cx, Facet::Type);
    let (_, size_button) = geometry(cx, Facet::Size);
    let click = |cx: &mut VisualTestContext, at| {
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    };

    click(cx, type_button.center());
    assert_eq!(menu(cx), Some(filter_name(Facet::Type)));
    // Blank space at the panel's top right corner, in its padding.
    click(cx, point(panel.right() - px(24.), panel.top() + px(8.)));
    assert_eq!(menu(cx), None, "blank space in the panel");
    assert!(panel_shown(cx), "the panel stays");
    assert!(panel_read(cx).0, "it keeps the keyboard");

    click(cx, type_button.center());
    click(cx, size_button.center());
    assert_eq!(
        menu(cx),
        Some(filter_name(Facet::Size)),
        "another filter opens its menu"
    );
    click(cx, size_button.center());
    assert_eq!(menu(cx), None, "its own button closes it");
    // Also at the button's right end: the measured button is the button itself, not shifted by
    // its padding (a press there left the menu open).
    click(cx, type_button.center());
    click(
        cx,
        point(type_button.right() - px(2.), type_button.center().y),
    );
    assert_eq!(menu(cx), None, "its own button's right end closes it");
}

/// Tab passes the search panel by, as File Explorer's search box does (#795): a screen reader
/// user tabbing round reaches the files. Enter in the empty box, or
/// Alt+Down, moves into the panel instead, and Esc closes it.
#[gpui::test]
fn tab_passes_the_search_panel_by(cx: &mut TestAppContext) {
    use crate::explorer::scope::{PanelItem, Scope};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\k", vec![file("a.txt", 1), file("b.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\k");
    wait_until(cx, &view, "load", loaded(r"C:\k"));
    let on = (true, Some(panel_name(PanelItem::Scope(Scope::Here))), None);

    cx.dispatch_action(FocusFilter);
    cx.run_until_parked();
    assert!(panel_shown(cx), "the panel shows under the focused box");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    // On to the list is the workspace's part (`sidebar_keys.rs`); this view has none.
    assert!(!panel_read(cx).0, "Tab doesn't stop in the panel");

    cx.dispatch_action(FocusFilter);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        panel_read(cx),
        on,
        "Enter in the empty box goes into the panel"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!panel_shown(cx), "Esc closes the panel");
    cx.simulate_keystrokes("alt-down");
    cx.run_until_parked();
    assert_eq!(panel_read(cx), on, "Alt+Down goes into the panel");
}

#[cfg(all(feature = "labs", windows))]
#[gpui::test]
fn labs_media_below_folder_without_columns(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\media-scope38", vec![dir("nested"), file("a.txt", 4)]);
    fs.insert_dir(r"C:\media-scope38\nested", vec![file("labs38.mp4", 40)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\media-scope38");
    wait_until(cx, &view, "loaded", loaded(r"C:\media-scope38"));
    cx.dispatch_action(FocusSearch);
    cx.simulate_input("codec:AVC");
    wait_until(cx, &view, "media in nested folder", |v| {
        final_hits(v) == [r"nested\labs38.mp4"]
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("a.txt");
    wait_until(cx, &view, "ordinary search restored", |v| {
        final_hits(v) == ["a.txt"]
    });
}

#[cfg(all(windows, feature = "labs"))]
#[gpui::test]
fn labs_filter_panel(cx: &mut TestAppContext) {
    use arke_core::index_query::{Facet, LabFacet::*};
    use gpui::{Modifiers, px};
    let tmp = tempfile::tempdir().unwrap();
    let _guard = crate::labs::TestProfile;
    let path = tmp.path();
    for (id, script) in [
        (
            "star-rating",
            include_str!("../../../../labs/star-rating/main.rhai"),
        ),
        ("tags", include_str!("../../../../labs/tags/main.rhai")),
    ] {
        let dir = path.join("plugins").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rhai"), script).unwrap();
    }
    crate::labs::mount(path);
    assert_eq!(crate::explorer::filters::facets().count(), 5);
    std::fs::write(path.join("data.json"),r#"{"enabled":["star-rating","tags","media-resolution","media-duration","media-ratio","media-codec"],"labels":["Project A"],"values":{}}"#).unwrap();
    crate::labs::mount(path);
    assert_eq!(crate::explorer::filters::facets().count(), 9);
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\k", vec![file("readme.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\k");
    wait_until(cx, &view, "load", loaded(r"C:\k"));
    cx.simulate_resize(gpui::size(px(1250.), px(840.)));
    cx.dispatch_action(FocusFilter);
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-down");
    cx.run_until_parked();
    for (filter, term) in [
        (Rating, "rating:>=4"),
        (Tags, r#"labtag:"Project A""#),
        (Resolution, "resolution:1920x1080"),
        (Duration, "duration:>=30m"),
        (Ratio, "ratio:9:16"),
        (Codec, "codec:H.265"),
    ] {
        let facet = Facet::Labs(filter);
        let (_, b) = view.update(cx, |v, _| v.panel_geometry_for_test(facet));
        cx.simulate_click(b.expect("filter button").center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(panel_read(cx).2.map(|x| x.0), Some(filter_name(facet)));
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                let ix = v
                    .menu_choices(facet, cx)
                    .iter()
                    .position(|c| c.term.as_deref() == Some(term))
                    .unwrap();
                v.pick_menu_choice(facet, ix, w, cx);
                assert!(v.query.contains(term));
                assert!(v.facet_value(Facet::Labs(Rating)).is_some());
                assert!(v.facet_value(facet).is_some());
                assert!(v.menu_choices(facet, cx)[ix].selected);
            })
        });
        cx.run_until_parked();
    }
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.clear_filters(w, cx);
            assert!(v.query.is_empty());
        })
    });
}

#[cfg(all(windows, feature = "labs"))]
#[gpui::test]
fn labs_combined_filters(cx: &mut TestAppContext) {
    use arke_core::index_query::{Facet, LabFacet::*};
    let tmp = tempfile::tempdir().unwrap();
    let _guard = crate::labs::TestProfile;
    for (id, script) in [
        (
            "star-rating",
            include_str!("../../../../labs/star-rating/main.rhai"),
        ),
        ("tags", include_str!("../../../../labs/tags/main.rhai")),
    ] {
        let dir = tmp.path().join("plugins").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rhai"), script).unwrap();
    }
    let root = Path::new(r"C:\mixed52");
    let fs = FakeFs::new();
    let mut ratings = std::collections::BTreeMap::new();
    let mut tags = std::collections::BTreeMap::new();
    let mut entries = Vec::new();
    for (name, n, extra, w) in [
        ("trip1.png", 5, true, 64),
        ("trip2.png", 3, true, 64),
        ("trip3.png", 4, false, 64),
        ("trip4.png", 5, true, 48),
        ("other.png", 5, true, 64),
    ] {
        let path = root.join(name);
        let bytes = png_bytes(w, 32);
        entries.push(file(name, bytes.len() as u64));
        fs.set_content(&path, bytes);
        ratings.insert(path.clone(), n);
        tags.insert(
            path,
            if extra {
                vec!["Project A", "旅行"]
            } else {
                vec!["Project A"]
            },
        );
    }
    fs.insert_dir(root.to_str().unwrap(), entries);
    let data = serde_json::json!({"enabled":["star-rating","tags","media-resolution","media-ratio"],"labels":["Project A","旅行"],"values":{"star-rating":ratings},"tags":tags});
    std::fs::write(
        tmp.path().join("data.json"),
        serde_json::to_vec(&data).unwrap(),
    )
    .unwrap();
    crate::labs::mount(tmp.path());
    let (view, cx) = setup(cx, fs, Arc::default(), root.to_str().unwrap());
    wait_until(cx, &view, "load", loaded(root.to_str().unwrap()));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("trip");
    let chip = |cx: &mut VisualTestContext, f, term: Option<&str>| {
        cx.update(|w, cx| view.update(cx, |v, cx| v.set_facet(f, term, w, cx)))
    };
    chip(cx, Facet::Type, Some("type:image"));
    chip(cx, Facet::Labs(Rating), Some("rating:>=4"));
    chip(cx, Facet::Labs(Tags), Some("labtag:\"Project A\""));
    chip(cx, Facet::Labs(Tags), Some("labtag:\"旅行\""));
    wait_until(cx, &view, "tags, name and rating", |v| {
        view_names(v) == ["trip1.png", "trip4.png"]
    });
    chip(cx, Facet::Labs(Resolution), Some("resolution:64x32"));
    chip(cx, Facet::Labs(Ratio), Some("ratio:2:1"));
    wait_until(cx, &view, "two media criteria", |v| {
        view_names(v) == ["trip1.png"]
    });
    chip(cx, Facet::Labs(Rating), Some("rating:3"));
    wait_until(cx, &view, "change rating only", |v| {
        view_names(v) == ["trip2.png"]
    });
    chip(cx, Facet::Labs(Rating), None);
    wait_until(cx, &view, "remove rating only", |v| {
        view_names(v) == ["trip1.png", "trip2.png"]
    });
    chip(cx, Facet::Labs(Tags), Some("labtag:\"旅行\""));
    wait_until(cx, &view, "remove one tag", |v| {
        view_names(v) == ["trip1.png", "trip2.png", "trip3.png"]
    });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.toggle_contents(w, cx);
            assert!(v.query.contains("labtag:\"Project A\""));
            assert!(v.query.contains("content:\"trip\""));
            v.clear_filters(w, cx);
            assert_eq!(v.query, "trip");
        })
    });
}

#[cfg(all(windows, feature = "labs"))]
#[gpui::test]
fn labs_combined_search_scopes(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let tmp = tempfile::tempdir().unwrap();
    let _guard = crate::labs::TestProfile;
    let root = tmp.path();
    for (id, script) in [
        (
            "star-rating",
            include_str!("../../../../labs/star-rating/main.rhai"),
        ),
        ("tags", include_str!("../../../../labs/tags/main.rhai")),
    ] {
        let dir = root.join("plugins").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rhai"), script).unwrap();
    }
    let here = root.join("here");
    let sub = here.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let mut ratings = std::collections::BTreeMap::new();
    let mut tags = std::collections::BTreeMap::new();
    for (dir, name, n, label) in [
        (sub.as_path(), "travelA.jpg", 4, "Project A"),
        (&sub, "travelB.jpg", 3, "Project A"),
        (&sub, "travelC.jpg", 5, "Other"),
        (&sub, "travelD.png", 5, "Project A"),
        (&sub, "extra.jpg", 5, "Project A"),
        (root, "travelE.jpg", 5, "Project A"),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, b"placeholder").unwrap();
        ratings.insert(path.clone(), n);
        tags.insert(path, vec![label]);
    }
    let data = serde_json::json!({"enabled":["star-rating","tags"],"labels":["Project A","Other"],"values":{"star-rating":ratings},"tags":tags});
    std::fs::write(root.join("data.json"), serde_json::to_vec(&data).unwrap()).unwrap();
    crate::labs::mount(root);
    let fs = FakeFs::new();
    fs.insert_dir(&here, vec![dir("sub")]);
    let folder = here.to_str().unwrap();
    let (view, cx) = setup(cx, fs, Arc::default(), folder);
    wait_until(cx, &view, "load", loaded(folder));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input(r#"travel ext:jpg rating:>=4 labtag:"Project A""#);
    view.update(cx, |v, cx| v.set_scope(Scope::Subfolders, cx));
    wait_until_ticking(cx, &view, "mixed subfolder query", |v| {
        if let Some(r) = &v.search.results
            && !r.searching
        {
            assert_eq!(
                final_hits(v).len(),
                1,
                "query {:?} root {:?} scanned {} errors {} hits {:?}",
                v.query,
                r.root,
                r.scanned,
                r.errors,
                final_hits(v)
            );
            return true;
        }
        false
    });
    assert_eq!(
        view.update(cx, |v, _| v.search.results.as_ref().unwrap().hits[0]
            .entry
            .name
            .to_string()),
        "travelA.jpg"
    );
    view.update(cx, |v, cx| v.set_scope(Scope::Computer, cx));
    wait_until_ticking(cx, &view, "mixed PC query", |v| final_hits(v).len() == 2);
}

#[cfg(windows)]
#[gpui::test]
fn native_rating_search_without_scripts(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let tmp=tempfile::tempdir().unwrap();
    let _guard=crate::labs::TestProfile;
    let root=tmp.path();
    std::fs::create_dir(root.join("plugins")).unwrap();
    let sub=root.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let mut ratings=std::collections::BTreeMap::new();
    for (name,n) in [("travelA.jpg",4),("travelB.jpg",3),("travelC.png",5),("other.jpg",5)] {
        let path=sub.join(name);
        std::fs::write(&path,b"sample").unwrap();
        ratings.insert(path,n);
    }
    let data=serde_json::json!({"enabled":["star-rating","tags","media-codec"],"values":{"star-rating":ratings}});
    std::fs::write(root.join("data.json"),serde_json::to_vec(&data).unwrap()).unwrap();
    crate::labs::mount(root);
    assert!(crate::labs::query("labtag:private").is_none());
    #[cfg(not(feature="labs"))]
    assert_eq!(crate::explorer::filters::facets().filter(|f|matches!(f,arke_core::index_query::Facet::Labs(_))).count(),1);
    let fs=FakeFs::new();
    fs.insert_dir(root,vec![dir("sub")]);
    let folder=root.to_str().unwrap();
    let (view,cx)=setup(cx,fs,Arc::default(),folder);
    wait_until(cx,&view,"load",loaded(folder));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("travel ext:jpg rating:>=4");
    view.update(cx,|v,cx|v.set_scope(Scope::Subfolders,cx));
    wait_until_ticking(cx,&view,"rated subfolder",|v|final_hits(v).len()==1);
    assert_eq!(view.update(cx,|v,_|v.search.results.as_ref().unwrap().hits[0].entry.name.to_string()),"travelA.jpg");
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn flutto_search_modes_keep_names_filters_and_the_active_scope(cx: &mut TestAppContext) {
    use crate::explorer::scope::{Scope, SearchMethod};
    use arke_core::index_query::Facet;
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\m",
        vec![
            file("MVG.mp4", 1),
            file("MV-P.mp4", 1),
            file("MVP.mkv", 1),
            file("MVP.png", 1),
        ],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\m");
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    cx.simulate_resize(gpui::size(gpui::px(1350.), gpui::px(920.)));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("MVP");
    view.update(cx, |v, _| {
        assert_eq!(v.search.method, SearchMethod::Normal);
        assert_eq!(view_names(v), ["MVP.mkv", "MVP.png"]);
        assert!(v.similar_row().is_none());
    });
    cx.simulate_keystrokes("alt-down");
    click_drawn(cx, "method-similar");
    view.update(cx, |v, cx| {
        assert_eq!(v.search.method, SearchMethod::Similar);
        assert!(v.similar_row().is_some());
        v.toggle_similar(cx);
        assert_eq!(view_names(v), ["MVP.mkv", "MVP.png", "MV-P.mp4"]);
    });
    click_drawn(cx, "method-regex");
    assert!(!view.update(cx, |v, _| v.contents_usable()));
    cx.simulate_keystrokes("escape");
    cx.dispatch_action(FocusFilter);
    cx.simulate_input(r"^mv[gp]\.(mp4|mkv)$");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_facet(Facet::Type, Some("type:video"), w, cx)
        })
    });
    assert_eq!(
        view.update(cx, |v, _| view_names(v)),
        ["MVG.mp4", "MVP.mkv"]
    );
    view.update(cx, |v, cx| v.set_scope(Scope::Subfolders, cx));
    wait_until(cx, &view, "expression in subfolders", |v| {
        final_hits(v).len() == 2
    });
    view.update(cx, |v, cx| {
        let stored = v.stored_search().unwrap();
        assert_eq!(stored.method, SearchMethod::Regex);
        assert_eq!(stored.regex_terms, ["type:video"]);
        assert_eq!(stored.text, r"^mv[gp]\.(mp4|mkv)$");
        assert!(v.search_matches(Some(&stored)));
        v.set_scope(Scope::Here, cx);
    });
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("type:image .* content:foo [");
    view.update(cx, |v, _| {
        assert_eq!(v.stored_search().unwrap().regex_terms, ["type:video"]);
        assert!(view_names(v).is_empty());
        assert!(!v.content_searching());
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.update(cx, |v, _| v.search.method),
        SearchMethod::Normal
    );
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn flutto_search_filter_save_recall_and_inheritance(cx: &mut TestAppContext) {
    use crate::explorer::scope::SearchMethod;
    use arke_core::index_query::Facet;
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\m", vec![file("clip.mp4", 1), file("clip.png", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\m");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    cx.simulate_resize(gpui::size(gpui::px(1380.), gpui::px(920.)));
    let settings = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .search_filters
                .clone()
        })
    };
    let chip = |cx: &mut VisualTestContext, term| {
        cx.update(|w, cx| view.update(cx, |v, cx| v.set_facet(Facet::Type, term, w, cx)))
    };
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("clip");
    chip(cx, Some("type:video"));
    click_drawn(cx, "filter-save");
    cx.simulate_input("My videos");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let s = settings(cx);
    assert!(s.inherit);
    assert_eq!(s.last, ["type:video"]);
    assert_eq!(s.saved[0].name, "My videos");
    assert_eq!(s.saved[0].terms, ["type:video"]);
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "type:video clip");
    cx.simulate_keystrokes("escape escape");
    cx.dispatch_action(FocusFilter);
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "type:video");
    assert_eq!(view.update(cx, |v, _| view_names(v)), ["clip.mp4"]);
    cx.update(|w, cx| view.update(cx, |v, cx| v.clear_filters(w, cx)));
    assert!(settings(cx).last.is_empty());
    assert_eq!(settings(cx).saved.len(), 1);
    click_drawn(cx, "filter-presets");
    click_drawn(cx, "preset-menu-0");
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "type:video");
    click_drawn(cx, "filter-inherit");
    assert!(!settings(cx).inherit);
    cx.simulate_keystrokes("escape escape");
    cx.dispatch_action(FocusFilter);
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "");
    assert_eq!(settings(cx).saved.len(), 1);
    assert_eq!(
        view.update(cx, |v, _| v.search.method),
        SearchMethod::Normal
    );
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn flutto_imported_filters_never_inject_search_words_or_contents(cx: &mut TestAppContext) {
    use crate::settings::{SavedFilter, SettingsStore};

    let fs = FakeFs::new();
    fs.insert_dir(r"C:\m", vec![file("clip.mp4", 1), file("clip.png", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\m");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    cx.simulate_resize(gpui::size(gpui::px(1380.), gpui::px(920.)));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    let filters = &mut s.search_filters;
                    filters.last = vec!["type:video".to_owned(), "content:unexpected".to_owned()];
                    filters.saved = vec![
                        SavedFilter {
                            name: "Other PC".to_owned(),
                            terms: filters.last.clone(),
                        },
                        SavedFilter {
                            name: "Unknown".to_owned(),
                            terms: vec!["not-a-condition".to_owned()],
                        },
                    ];
                },
                cx,
            );
        });
    });
    cx.dispatch_action(FocusFilter);
    cx.run_until_parked();
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "");
    cx.simulate_input("clip");
    cx.simulate_keystrokes("alt-down");
    for selector in ["preset-menu-0", "preset-menu-1"] {
        click_drawn(cx, "filter-presets");
        click_drawn(cx, selector);
        assert_eq!(view.update(cx, |v, _| v.query.clone()), "clip");
    }
    // They can still be removed without running them or clearing the active search.
    click_drawn(cx, "filter-presets");
    cx.simulate_keystrokes("end enter enter");
    cx.run_until_parked();
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "clip");
    cx.update(|_, cx| {
        let store = SettingsStore::global(cx);
        let settings = &store.read(cx).settings;
        assert_eq!(settings.search_filters.saved.len(), 1);
        assert_eq!(settings.search_filters.saved[0].name, "Other PC");
    });
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn flutto_pc_selector_and_outside_click_preserve_the_search(cx: &mut TestAppContext) {
    use crate::explorer::scope::{PcTarget, Scope, SearchMethod};
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\m", vec![file("MVP.mp4", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\m");
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    cx.simulate_resize(gpui::size(gpui::px(1350.), gpui::px(920.)));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("MVP");
    cx.simulate_keystrokes("alt-down");
    click_drawn(cx, "method-similar");
    click_drawn(cx, "pc-target");
    click_drawn(cx, "pc-target-menu-2");
    assert!(panel_shown(cx));
    cx.simulate_click(
        gpui::point(gpui::px(1100.), gpui::px(18.)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(!panel_shown(cx));
    view.update(cx, |v, _| {
        assert_eq!(v.scope(), Scope::Computer);
        assert_eq!(v.search.target, PcTarget::Network);
        assert_eq!(v.search.method, SearchMethod::Similar);
        assert_eq!(v.query, "MVP");
    });
    cx.dispatch_action(crate::explorer::FocusComputerSearch);
    cx.simulate_keystrokes("escape");
    view.update(cx, |v, _| {
        assert_eq!(v.search.target, PcTarget::All);
        assert_eq!(v.search.method, SearchMethod::Normal);
    });
}
