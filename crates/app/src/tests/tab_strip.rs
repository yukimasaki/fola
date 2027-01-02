// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tabs on top when there are many (#533, #541): titles stay readable, the strip scrolls with
//! buttons at its ends, and an inactive tab's hidden close button takes no room from its title
//! (`workspace/tabstrip.rs`).

use std::sync::Arc;

use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, px, size};

use super::*;
use crate::theme;

/// Every tab shows this folder name, the title measured in #533.
const NAME: &str = "Quarterly Reports 2026";

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn folder_named(name: &str, ix: usize) -> String {
    format!(r"C:\q{ix}\{name}")
}

fn folder(ix: usize) -> String {
    folder_named(NAME, ix)
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} drawn"))
}

/// `debug_bounds` takes static names.
fn tab_part(part: &str, ix: usize) -> &'static str {
    Box::leak(format!("{part}-{ix}").into_boxed_str())
}

/// Opens tabs on folders `from..to` after the ones already open, each waited on to list.
fn open_more(ws: &Entity<Workspace>, cx: &mut VisualTestContext, from: usize, to: usize) {
    open_more_named(ws, cx, NAME, from, to);
}

/// [`open_more`] on folders named `name`.
fn open_more_named(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    name: &str,
    from: usize,
    to: usize,
) {
    for ix in from..to {
        let path = folder_named(name, ix);
        ws.update_in(cx, |ws, window, cx| {
            let at = ws.tab_views().count();
            ws.open_tab(PathBuf::from(&path), at, true, window, cx);
        });
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        wait_until(cx, &view, "load", loaded(&path));
    }
}

/// Tabs on top with `tabs` tabs open (of `folders` folders named [`NAME`]) in a window `width`
/// wide; the first tab is active.
fn strip_with_tabs(
    cx: &mut TestAppContext,
    folders: usize,
    tabs: usize,
    width: f32,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    strip_with_names(cx, NAME, folders, tabs, width)
}

/// [`strip_with_tabs`] on folders named `name`.
fn strip_with_names<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    folders: usize,
    tabs: usize,
    width: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let fs = FakeFs::new();
    for ix in 0..folders {
        fs.insert_many(folder_named(name, ix), 1);
    }
    let (ws, cx) = setup_workspace_with(
        cx,
        fs,
        Arc::new(FakeShell::default()),
        &folder_named(name, 0),
    );
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(&folder_named(name, 0)));
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.tab_layout = crate::settings::TabLayout::Horizontal;
                    st.fit_tab_titles = false;
                },
                cx,
            );
        });
    });
    open_more_named(&ws, cx, name, 1, tabs);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    cx.simulate_resize(size(px(width), px(700.)));
    settle(cx);
    (ws, cx)
}

/// How wide `text` is in the UI font at the tabs' size.
fn text_width(cx: &mut VisualTestContext, text: &str) -> Pixels {
    text_width_at(cx, text, theme::fs_14())
}

/// How wide `text` is in the UI font at `size`.
fn text_width_at(cx: &mut VisualTestContext, text: &str, size: Pixels) -> Pixels {
    cx.update(|window, _| {
        let run = gpui::TextRun {
            len: text.len(),
            font: theme::ui_font_at(gpui::FontWeight::NORMAL),
            color: gpui::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(
                gpui::SharedString::from(text.to_owned()),
                size,
                &[run],
                None,
            )
            .width
    })
}

/// The first `chars` characters of the title and the ellipsis after them.
fn title_start(cx: &mut VisualTestContext, chars: usize) -> Pixels {
    let start: String = NAME.chars().take(chars).collect();
    text_width(cx, &format!("{start}\u{2026}"))
}

fn offset(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Pixels {
    ws.update(cx, |ws, _| ws.strip_offset_for_test())
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settle(cx);
}

fn set_wrap(cx: &mut VisualTestContext, enabled: bool) {
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.multi_row_tabs = enabled, cx);
        });
    });
    settle(cx);
}

#[gpui::test]
fn multi_row_wraps_selects_and_returns_to_one_row(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 12, 12, 1200.);
    set_wrap(cx, true);
    let first = bounds(cx, "tab-0");
    let last = bounds(cx, "tab-11");
    let strip = bounds(cx, "tab-strip-tabs");
    assert!(last.top() > first.bottom(), "{first:?} {last:?} {strip:?}");
    assert!(strip.contains(&last.center()), "{last:?} {strip:?}");
    assert!(cx.debug_bounds("strip-scroll-right").is_none());
    assert_eq!(
        ws.update(cx, |ws, _| ws.strip_max_offset_for_test()),
        px(0.)
    );
    cx.simulate_click(last.center(), Modifiers::none());
    settle(cx);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 11);
    cx.simulate_resize(size(px(850.), px(700.)));
    settle(cx);
    assert!(bounds(cx, "tab-strip-tabs").size.height > strip.size.height);
    set_wrap(cx, false);
    assert!(cx.debug_bounds("strip-scroll-right").is_some());
    assert_eq!(bounds(cx, "tab-0").top(), bounds(cx, "tab-11").top());
}

#[gpui::test]
fn multi_row_limits_height_and_reveals_active_tab(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 25, 24, 820.);
    cx.simulate_resize(size(px(820.), px(440.)));
    set_wrap(cx, true);
    ws.update_in(cx, |ws, window, cx| ws.activate(23, window, cx));
    settle(cx);
    let strip = bounds(cx, "tab-strip-tabs");
    assert!(strip.size.height <= px(155.), "{strip:?}");
    assert!(strip.contains(&bounds(cx, "tab-23").center()), "{strip:?}");
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    assert!(bounds(cx, "tab-strip").contains(&bounds(cx, "tab-0").center()));
    assert!(bounds(cx, "tab-0").bottom() <= strip.top());
    open_more(&ws, cx, 24, 25);
    settle(cx);
    assert!(strip.contains(&bounds(cx, "tab-24").center()));
    ws.update_in(cx, |ws, window, cx| ws.close_tab(24, window, cx));
    settle(cx);
    let ix = ws.update(cx, |ws, _| ws.active);
    assert!(strip.contains(&bounds(cx, tab_part("tab", ix)).center()));
}

#[cfg(feature = "labs")]
#[gpui::test]
fn window_color_lab_is_independent_of_tab_design(cx: &mut TestAppContext) {
    use crate::labs::tabs;
    let (_ws, cx) = strip_with_tabs(cx, 4, 4, 1400.);
    cx.simulate_resize(gpui::size(px(1400.), px(1200.)));
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    settings_category(cx, &t!("labs.page"));
    settle(cx);
    let before = serde_json::to_value(settings(cx)).unwrap();
    click_drawn_with(cx, "lab-window-color", Modifiers::none());
    settle(cx);
    cx.update(|_, cx| {
        assert_eq!(tabs::current(cx).window.percent, 40);
        assert!(tabs::current(cx).window.enabled);
    });
    for id in ["lab-window-active", "lab-window-ratio"] {
        let bar = bounds(cx, id);
        cx.simulate_click(bar.center(), Modifiers::none());
        settle(cx);
    }
    cx.update(|_, cx| {
        let s = tabs::current(cx);
        assert_eq!((s.window.opacity, s.window.percent), (Some(50), 50));
        assert!(!s.enabled);
    });
    click_drawn_with(cx, "lab-window-reset", Modifiers::none());
    settle(cx);
    cx.update(|_, cx| assert_eq!(tabs::current(cx).window, tabs::WindowTint::default()));
    assert_eq!(serde_json::to_value(settings(cx)).unwrap(), before);
}

#[cfg(feature = "labs")]
#[gpui::test]
fn tab_lab_controls_preview_without_changing_shared_settings(cx: &mut TestAppContext) {
    use crate::labs::tabs;
    let (_ws, cx) = strip_with_tabs(cx, 4, 4, 1400.);
    cx.simulate_resize(gpui::size(px(1400.), px(2400.)));
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    settings_category(cx, &t!("settings.page_tabs_windows"));
    settle(cx);
    assert!(cx.debug_bounds("active-tab-strength-slider").is_none());
    assert!(cx.debug_bounds("reset active-tab-strength").is_none());
    settings_category(cx, &t!("labs.page"));
    settle(cx);
    let original = serde_json::to_value(settings(cx)).unwrap();
    click_drawn_with(cx,"lab-tabs",Modifiers::none());
    settle(cx);
    let bar = bounds(cx,"lab-tabs-active");
    // The knob travels between points 9 px inside either end of this control.
    let at = |fraction| {
        let x = bar.left() + px(9.) + (bar.size.width - px(18.)) * fraction;
        gpui::point(x, bar.center().y)
    };
    for (fraction, expected) in [(0., 0), (0.25, 100), (0.5, 200), (0.75, 300), (1., 400)] {
        cx.simulate_click(at(fraction), Modifiers::none());
        settle(cx);
        cx.update(|_, cx| assert_eq!(tabs::active(cx).unwrap().tone().active, expected));
    }
    click_drawn_with(cx, "lab-save-a", Modifiers::none());
    settle(cx);
    cx.simulate_click(at(0.125), Modifiers::none());
    settle(cx);
    click_drawn_with(cx, "lab-save-b", Modifiers::none());
    settle(cx);
    cx.update(|_, cx| {
        let state = tabs::current(cx);
        assert_eq!(state.slots[0].unwrap().tone().active, 400);
        assert_eq!(state.slots[1].unwrap().tone().active, 50);
    });
    let tab = bounds(cx, "tab-0");
    click_drawn_with(cx, "lab-tab-glass", Modifiers::none());
    settle(cx);
    cx.update(|_, cx| {
        let d = tabs::active(cx).unwrap();
        assert!(d.use_glass);
        assert_eq!(d.tone().active, 95);
        assert_eq!(d.tone().shadow, 0);
    });
    assert_eq!(bounds(cx, "tab-0"), tab);
    cx.simulate_click(at(0.75), Modifiers::none());
    settle(cx);
    cx.update(|_, cx| assert_eq!(tabs::active(cx).unwrap().tone().active, 300));
    click_drawn_with(cx, "lab-save-c", Modifiers::none());
    settle(cx);
    click_drawn_with(cx, "lab-tab-glass", Modifiers::none());
    settle(cx);
    cx.update(|_, cx| {
        assert_eq!(tabs::active(cx).unwrap().tone().active, 50);
        assert!(tabs::current(cx).slots[2].unwrap().use_glass);
    });
    click_drawn_with(cx, "lab-use-a", Modifiers::none());
    settle(cx);
    click_drawn_with(cx, "lab-copy", Modifiers::none());
    cx.update(|_, cx| {
        let text = cx.read_from_clipboard().unwrap().text().unwrap();
        let copy: tabs::Design = serde_json::from_str(&text).unwrap();
        assert_eq!(copy.tone().active, 400);
    });
    assert_eq!(serde_json::to_value(settings(cx)).unwrap(),original);
    click_drawn_with(cx,"lab-tabs",Modifiers::none());
    settle(cx);
    cx.update(|_,cx| {
        assert!(tabs::active(cx).is_none());
        assert_eq!(tabs::current(cx).draft.tone().active, 400);
    });
    click_drawn_with(cx, "lab-tabs", Modifiers::none());
    settle(cx);
    click_drawn_with(cx, "lab-restore", Modifiers::none());
    settle(cx);
    cx.update(|_, cx| {
        assert!(tabs::active(cx).is_none());
        assert_eq!(tabs::current(cx).draft, tabs::Design::default());
        assert_eq!(tabs::current(cx).slots[0].unwrap().tone().active, 400);
    });
}

#[cfg(feature = "labs")]
#[gpui::test]
fn tab_lab_reverses_lines_and_reveals_selection(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 25, 24, 920.);
    set_wrap(cx, true);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| { st.tab_rows = 3; st.top_ui.end_plus = false; },cx)
        });
    });
    settle(cx);
    let original = bounds(cx, "tab-0");
    cx.update(|_, cx| crate::labs::tabs::edit(cx, |d| {
        d.shape(crate::labs::tabs::Shape::Hanging);
        d.reverse = true;
        d.height = 38;
        d.gap = 6;
        d.row_gap = 7;
    }));
    settle(cx);
    let first = bounds(cx, "tab-0");
    assert_eq!(first.size.height, theme::scaled_px(38.));
    assert_eq!(bounds(cx, "tab-1").top(), first.top());
    assert_eq!(bounds(cx, "tab-1").left() - first.right(), theme::scaled_px(6.));
    assert!(first.top() > bounds(cx, "tab-23").top());
    for ix in [23, 8, 22, 0] {
        ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
        settle(cx);
        let tab = bounds(cx, tab_part("tab", ix));
        let area = bounds(cx, if ix == 0 { "tab-strip" } else { "tab-strip-tabs" });
        assert!(area.contains(&tab.center()), "{ix} {tab:?} {area:?}");
        let plus = bounds(cx, "strip-new-tab");
        assert!(bounds(cx, "tab-strip-tabs").contains(&plus.center()));
        assert!(plus.right() < bounds(cx, "tab-strip-scrollbar").left());
    }
    open_more(&ws, cx, 24, 25);
    settle(cx);
    assert!(bounds(cx, "tab-strip-tabs").contains(&bounds(cx, "tab-24").center()));
    ws.update_in(cx, |ws, window, cx| ws.close_tab(24, window, cx));
    cx.update(|_, cx| crate::labs::tabs::change(cx, |s| s.enabled = false));
    settle(cx);
    assert_eq!(bounds(cx, "tab-0"), original);
}

#[gpui::test]
fn multi_row_plus_stays_with_last_tab_across_resizes(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_names(cx, "night", 14, 14, 1400.);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| {
                st.multi_row_tabs = true;
                st.top_tab_width = Some(95);
                st.tab_minimum = 85;
                st.tab_rows = 3;
                st.fit_tab_titles = true;
                st.top_ui.end_plus = false;
            }, cx);
        });
    });
    ws.update_in(cx, |ws, window, cx| ws.activate(13, window, cx));
    let mut levels = Vec::new();
    let widths = (650..=1980).step_by(19)
        .chain([2200, 2560, 3200, 3840, 5120])
        .chain((650..=1980).rev().step_by(23))
        .chain(1000..=1040);
    for width in widths {
        cx.simulate_resize(size(px(width as f32), px(700.)));
        settle(cx);
        let last = bounds(cx, "tab-13");
        if width == 5120 {
            assert!(cx.debug_bounds("tab-strip-scrollbar").is_none());
        }
        let plus = bounds(cx, "strip-new-tab");
        let strip = bounds(cx, "tab-strip");
        assert!((plus.center().y - last.center().y).abs() <= px(1.)
            && (plus.left() - last.right() - theme::s_8()).abs() <= px(1.)
            && strip.contains(&plus.center()) && plus.right() <= strip.right(),
            "width={width} last={last:?} plus={plus:?} strip={strip:?}");
        if !levels.contains(&last.top()) {
            levels.push(last.top());
        }
    }
    eprintln!("Last tab positions: {levels:?}");
    assert!(levels.len() >= 3, "{levels:?}");
}

#[gpui::test]
fn multi_row_plus_tracks_visible_row_while_scrolling(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_names(cx, "night", 32, 32, 1400.);
    super::tab_menu::make_group(&ws, cx, 1);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| {
                st.multi_row_tabs = true;
                st.top_tab_width = Some(95);
                st.tab_minimum = 85;
                st.tab_rows = 3;
                st.fit_tab_titles = true;
                st.top_ui.end_plus = false;
                st.new_tab = crate::settings::NewTabAction::Home;
            }, cx);
        });
    });
    let ids: Vec<_> = (0..32).map(|i| tab_part("tab", i)).collect();
    for (width, active) in [(1138., 12), (920., 16), (1100., 7), (1139., 10), (760., 14)] {
        cx.simulate_resize(size(px(width), px(700.)));
        ws.update_in(cx, |ws, w, cx| ws.activate(active, w, cx));
        settle(cx);
        let mut ends = Vec::new();
        for dy in [0., 2000., -16., -19., -37., -2000., 2000.] {
            let area = bounds(cx, "tab-strip-tabs");
            assert_eq!(area.left(), bounds(cx, "tab-strip").left());
            if dy != 0. {
                cx.simulate_event(gpui::ScrollEvent {
                    position: area.center(),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                    ..Default::default()
                });
                settle(cx);
            }
            let plus = bounds(cx, "strip-new-tab");
            let bar = bounds(cx, "tab-strip-scrollbar");
            assert_eq!(bar.top(), area.top());
            assert_eq!(bar.bottom(), area.bottom());
            assert!(plus.right() + px(2.) <= bar.left());
            let visible = ids.iter().enumerate().filter_map(|(i, id)| {
                let b = cx.debug_bounds(id)?;
                (area.contains(&b.center()) && b.center().y + plus.size.height * 0.5 <= area.bottom() + px(0.5)).then_some((i, b))
            }).next_back().unwrap();
            let (ix, last) = visible;
            ends.push(ix);
            assert!(area.contains(&plus.center()) && plus.right() <= area.right() + px(1.)
                && (plus.center().y - last.center().y).abs() <= px(1.)
                && (plus.left() - last.right() - theme::s_8()).abs() <= px(1.),
                "{width} {active} dy={dy} {ix} last={last:?} plus={plus:?} area={area:?}");
        }
        eprintln!("width={width} active={active} row ends={ends:?}");
        assert!(ends[1] < 31 && ends[5] == 31 && ends[6] == ends[1]);
        let bar = bounds(cx, "tab-strip-scrollbar");
        let plus = bounds(cx, "strip-new-tab");
        let pinned = bounds(cx, "tab-0");
        let grab = gpui::point(bar.center().x, bar.top() + px(6.));
        let bottom = gpui::point(grab.x, bar.bottom() - px(1.));
        cx.simulate_mouse_move(grab, None, Modifiers::none());
        settle(cx);
        assert_eq!(bounds(cx, "strip-new-tab"), plus);
        cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(bottom, Some(MouseButton::Left), Modifiers::none());
        settle(cx);
        assert!(bounds(cx, "tab-strip-tabs").contains(&bounds(cx, "tab-31").center()));
        assert!(bounds(cx, "strip-new-tab").right() < bar.left());
        assert_eq!(bounds(cx, "tab-0"), pinned);
        cx.simulate_mouse_move(grab, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(grab, MouseButton::Left, Modifiers::none());
        settle(cx);
        assert_eq!(bounds(cx, "strip-new-tab"), plus);
    }
    let plus = bounds(cx, "strip-new-tab");
    press(cx, plus.center());
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), 33);
}

#[gpui::test]
fn top_navigation_and_inline_plus_follow_the_layout(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_tabs(cx, 6, 6, 1390.);
    set_wrap(cx, true);
    let nav = bounds(cx, "top-nav");
    let first = bounds(cx, "tab-0");
    let last = bounds(cx, "tab-5");
    let plus = bounds(cx, "strip-new-tab");
    assert!(nav.right() <= first.left() && (nav.center().y-first.center().y).abs()<=px(1.),"{nav:?} {first:?}");
    assert!(
        plus.left() >= last.right()
            && plus.left() - last.right() <= px(8.)
            && (plus.center().y - last.center().y).abs() <= px(1.),
        "{plus:?} {last:?}"
    );
    for mode in [2, 3, 1, 0] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .update(cx, |s, cx| s.update(move |st| st.top_ui.nav = mode, cx))
        });
        settle(cx);
        let nav = bounds(cx, if mode == 2 { "pane-nav" } else { "top-nav" });
        match mode {
            2 => assert!(nav.top() >= bounds(cx, "tab-strip").bottom()),
            3 => assert!(nav.right() <= bounds(cx, "tab-strip").left()),
            1 => assert!(nav.bottom() <= bounds(cx, "tab-strip").top()),
            _ => assert!(nav.right() <= bounds(cx, "tab-0").left()),
        }
    }
}

#[gpui::test]
fn multi_row_drag_between_rows_and_open_settings(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 12, 12, 1200.);
    set_wrap(cx, true);
    let start = bounds(cx, "tab-0").center();
    let target = bounds(cx, "tab-8").center() + gpui::point(px(20.), px(0.));
    assert!(target.y > start.y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for at in [start + gpui::point(px(12.), px(1.)), target] {
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 8);
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    assert!(bounds(cx, "tab-strip").size.height > theme::h_bar());
}

#[gpui::test]
fn top_tab_width_reflows_and_reveals_the_selection(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 18, 18, 1100.);
    set_wrap(cx, true);
    ws.update_in(cx, |ws, window, cx| ws.activate(17, window, cx));
    for (input, expected) in [
        (Some(1), 80.),
        (Some(125), 125.),
        (Some(400), 320.),
        (None, 160.),
    ] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(|st| st.top_tab_width = input, cx);
            });
        });
        settle(cx);
        let tab = bounds(cx, "tab-17");
        assert_eq!(tab.size.width, theme::scaled_px(expected));
        assert!(bounds(cx, "tab-strip-tabs").contains(&tab.center()));
        assert_eq!(
            ws.update(cx, |ws, _| ws.strip_max_offset_for_test()),
            px(0.)
        );
    }
}

#[gpui::test]
fn tab_design_preserves_rows_and_resets(cx: &mut TestAppContext) {
    use crate::settings::TabDesign as D;
    let (_ws, cx) = strip_with_tabs(cx, 12, 12, 1100.);
    set_wrap(cx, true);
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    settings_category(cx, &t!("settings.page_tabs_windows"));
    settle(cx);
    let before = bounds(cx, "tab-11");
    assert!(before.top() > bounds(cx, "tab-0").top());
    assert!(cx.debug_bounds("tab-design").is_some());
    for design in [D::Classic, D::Outline, D::Card] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(|st| st.tab_design = design, cx);
            });
        });
        settle(cx);
        assert_eq!(bounds(cx, "tab-11"), before);
        let saved = serde_json::to_vec(&settings(cx)).unwrap();
        assert_eq!(
            serde_json::from_slice::<crate::settings::Settings>(&saved)
                .unwrap()
                .tab_design,
            design
        );
    }
    click_drawn_with(cx, "reset tab-design", Modifiers::none());
    settle(cx);
    assert_eq!(settings(cx).tab_design, D::Outline);
}

#[gpui::test]
fn parent_labels_follow_duplicates_without_reflow(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_names(cx, "Notes", 2, 1, 1200.);
    set_wrap(cx, true);
    settle(cx);
    let before = bounds(cx, "tab-0").size.width;
    assert_eq!(tab_names(cx), ["Notes"]);
    open_more_named(&ws, cx, "Notes", 1, 2);
    settle(cx);
    assert_eq!(tab_names(cx), ["q0 › Notes", "q1 › Notes"]);
    assert_eq!(bounds(cx, "tab-0").size.width, before);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    settle(cx);
    assert_eq!(tab_names(cx), ["Notes"]);
}

#[gpui::test]
fn parent_width_respects_auto_fit(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_names(cx, NAME, 2, 2, 1200.);
    set_wrap(cx, true);
    let mut widths = Vec::new();
    for grow in [false, true, false] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(
                    |st| {
                        st.top_tab_width = Some(120);
                        st.fit_tab_titles = true;
                        st.tab_parent_grow = grow;
                    },
                    cx,
                );
            });
        });
        settle(cx);
        widths.push(bounds(cx, "tab-0").size.width);
    }
    assert!(widths[1] > widths[0]);
    assert_eq!(widths[0], widths[2]);
}

#[gpui::test]
fn fit_long_titles_without_moving_on_selection(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 3, 3, 1200.);
    set_wrap(cx, true);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.top_tab_width = Some(120);
                    st.fit_tab_titles = true;
                },
                cx,
            );
        });
    });
    settle(cx);
    let first = bounds(cx, "tab-0");
    assert!(first.size.width > theme::scaled_px(120.));
    assert!(bounds(cx, "tab-title-0").size.width >= text_width(cx, NAME));
    ws.update_in(cx, |ws, window, cx| ws.activate(1, window, cx));
    settle(cx);
    assert_eq!(first, bounds(cx, "tab-0"));
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    settings_category(cx, &t!("settings.page_tabs_windows"));
    settle(cx);
    assert_eq!(bounds(cx, "tab-3").size.width, theme::scaled_px(120.));
    click_drawn_with(cx, "fit-tab-titles", Modifiers::none());
    settle(cx);
    assert!(!settings(cx).fit_tab_titles);
    assert_eq!(bounds(cx, "tab-0").size.width, theme::scaled_px(120.));
    click_drawn_with(cx, "reset fit-tab-titles", Modifiers::none());
    settle(cx);
    assert_eq!(bounds(cx, "tab-0").size.width, first.size.width);
}

#[gpui::test]
fn fitted_tab_width_caps_long_names(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_names(cx, &"広いフォルダー名".repeat(10), 1, 1, 1300.);
    set_wrap(cx, true);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.fit_tab_titles = true, cx);
        });
    });
    settle(cx);
    assert_eq!(bounds(cx, "tab-0").size.width, theme::scaled_px(320.));
}

#[gpui::test]
fn top_tab_width_slider_and_reset(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_tabs(cx, 12, 12, 1300.);
    set_wrap(cx, true);
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    settings_category(cx, &t!("settings.page_tabs_windows"));
    settle(cx);
    for (fraction, expected) in [(0., 80), (0.5, 200), (1., 320)] {
        let bar = bounds(cx, "top-tab-width-slider");
        let x = bar.left() + px(2.) + (bar.size.width - px(4.)) * fraction;
        cx.simulate_click(gpui::point(x, bar.center().y), Modifiers::none());
        settle(cx);
        assert_eq!(settings(cx).top_tab_width, Some(expected));
        assert_eq!(
            bounds(cx, "tab-0").size.width,
            theme::scaled_px(f32::from(expected))
        );
    }
    // At 320 px the wrapped tabs take another row. Scroll the settings pane so the
    // width control and its reset button are both visible in this 700 px window.
    let position = bounds(cx, "tab-design").center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-180.))),
        ..Default::default()
    });
    settle(cx);
    assert!(bounds(cx, "reset top-tab-width").bottom() <= px(700.));
    click_drawn_with(cx, "reset top-tab-width", Modifiers::none());
    settle(cx);
    assert_eq!(settings(cx).top_tab_width, None);
    assert_eq!(bounds(cx, "tab-0").size.width, theme::scaled_px(160.));
}

/// #533: twelve tabs in a 1200 px window used to shrink to "Qu…". They now stop at the minimum
/// width and the strip scrolls, so each title keeps a dozen characters on an inactive tab and
/// most of that with the close button showing.
#[gpui::test]
fn many_tabs_keep_readable_titles(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 12, 12, 1200.);
    assert!(
        ws.update(cx, |ws, _| ws.strip_max_offset_for_test()) > px(0.),
        "twelve tabs overflow the strip"
    );
    let inactive_room = title_start(cx, 12);
    let active_room = title_start(cx, 10);
    for ix in 0..12 {
        let tab = bounds(cx, tab_part("tab", ix));
        assert!(
            tab.size.width >= theme::scaled_px(160.) - px(0.5),
            "tab {ix} stops at the minimum width: {tab:?}"
        );
        let title = bounds(cx, tab_part("tab-title", ix)).size.width;
        let room = if ix == 0 { active_room } else { inactive_room };
        assert!(
            title >= room,
            "tab {ix}'s title has {title:?}, wanted at least {room:?}"
        );
    }
}

/// An inactive tab's close button is hidden and leaves the title its room; it takes it only
/// while the pointer rests on the tab (#533).
#[gpui::test]
fn an_inactive_tab_keeps_the_close_buttons_room(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_tabs(cx, 3, 3, 1200.);
    let active = bounds(cx, "tab-title-0").size.width;
    let inactive = bounds(cx, "tab-title-1").size.width;
    let tab_active = bounds(cx, "tab-0").size.width;
    let tab_inactive = bounds(cx, "tab-1").size.width;
    assert!(
        (tab_active - tab_inactive).abs() < px(0.5),
        "the tabs are as wide: {tab_active:?} and {tab_inactive:?}"
    );
    assert!(
        inactive >= active + theme::s_20(),
        "the inactive title ({inactive:?}) has the close button's room the active one ({active:?}) gives up"
    );

    // The pointer on the inactive tab: its close button shows and the title gives way.
    let tab = bounds(cx, "tab-1");
    let at = Point::new(tab.left() + px(20.), tab.center().y);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    settle(cx);
    let hovered = bounds(cx, "tab-title-1").size.width;
    assert!(
        (hovered - active).abs() < px(0.5),
        "under the pointer the title is as wide as the active one's: {hovered:?}, {active:?}"
    );

    // And back once the pointer leaves the strip.
    cx.simulate_mouse_move(Point::new(px(600.), px(500.)), None, Modifiers::none());
    settle(cx);
    let left = bounds(cx, "tab-title-1").size.width;
    assert!(
        (left - inactive).abs() < px(0.5),
        "the room comes back: {left:?}, {inactive:?}"
    );
}

/// Whether the strip can scroll back and forward, as its buttons show it.
fn edges(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (bool, bool) {
    ws.update(cx, |ws, _| ws.strip_edges_for_test())
}

/// #541: the scroll buttons show only while the tabs overflow, sit at both ends of the tabs, are
/// dimmed at the ends, and step the strip about a tab at a time.
#[gpui::test]
fn scroll_buttons_show_when_the_tabs_overflow(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 14, 3, 1200.);
    assert!(
        cx.debug_bounds("strip-scroll-left").is_none()
            && cx.debug_bounds("strip-scroll-right").is_none(),
        "three tabs fit: no buttons"
    );

    open_more(&ws, cx, 3, 14);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let tabs = bounds(cx, "tab-strip-tabs");
    let left = bounds(cx, "strip-scroll-left");
    let right = bounds(cx, "strip-scroll-right");
    assert!(
        left.right() <= tabs.left() + px(0.5) && right.left() >= tabs.right() - px(0.5),
        "the buttons at both ends of the tabs: {left:?} {tabs:?} {right:?}"
    );
    assert_eq!(offset(&ws, cx), px(0.), "the first tab, active, is in view");
    assert_eq!(edges(&ws, cx), (false, true), "only forward at the start");
    // "All tabs" right after them, before "+", as in the title bar (#318).
    let all = bounds(cx, "all-tabs");
    let new_tab = bounds(cx, "strip-new-tab");
    assert!(
        all.left() >= right.right() - px(0.5) && all.right() <= new_tab.left() + px(0.5),
        "between the forward button and +: {right:?} {all:?} {new_tab:?}"
    );

    // Back at the start does nothing.
    press(cx, left.center());
    assert_eq!(offset(&ws, cx), px(0.));

    // Forward: about one tab.
    let step = bounds(cx, "tab-1").size.width + theme::s_4();
    press(cx, right.center());
    let moved = -offset(&ws, cx);
    assert!(
        moved > px(0.) && moved <= step + px(1.),
        "one press moves about a tab: {moved:?} of {step:?}"
    );
    assert_eq!(edges(&ws, cx), (true, true));

    // On to the end, where forward stops.
    let max = ws.update(cx, |ws, _| ws.strip_max_offset_for_test());
    for _ in 0..20 {
        if offset(&ws, cx) <= -max + px(0.5) {
            break;
        }
        let at = bounds(cx, "strip-scroll-right").center();
        press(cx, at);
    }
    assert!(offset(&ws, cx) <= -max + px(0.5), "the end is reached");
    assert_eq!(edges(&ws, cx), (true, false), "only back at the end");
    let end = offset(&ws, cx);
    let at = bounds(cx, "strip-scroll-right").center();
    press(cx, at);
    assert_eq!(offset(&ws, cx), end, "forward at the end does nothing");
    let last = tab_part("tab", 13);
    let last_tab = bounds(cx, last);
    assert!(
        last_tab.right() <= tabs.right() + px(1.),
        "the last tab shows: {last_tab:?} in {tabs:?}"
    );

    // Back steps toward the start again.
    let at = bounds(cx, "strip-scroll-left").center();
    press(cx, at);
    assert!(offset(&ws, cx) > end, "back moves toward the start");

    // Switching tabs still brings the active one into view.
    for ix in [5, 0] {
        ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
        settle(cx);
    }
    let first = bounds(cx, "tab-0");
    assert!(
        first.left() >= tabs.left() - px(1.),
        "the active tab is scrolled into view: {first:?} in {tabs:?}"
    );

    // Fewer tabs again: the buttons go.
    for _ in 0..11 {
        ws.update_in(cx, |ws, window, cx| {
            let last = ws.tab_views().count() - 1;
            ws.close_tab(last, window, cx);
        });
    }
    settle(cx);
    assert!(
        cx.debug_bounds("strip-scroll-left").is_none()
            && cx.debug_bounds("strip-scroll-right").is_none(),
        "three tabs fit again: no buttons"
    );
    assert!(cx.debug_bounds("all-tabs").is_none(), "nor the list");
}

/// #2376: once enough tabs are closed, the scroll buttons and "All tabs" go by themselves, with
/// nothing else to draw the window again, and then the window comes to rest.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_buttons_go_by_themselves_once_the_tabs_fit(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 14, 14, 1100.);
    settle(cx);
    assert!(cx.debug_bounds("all-tabs").is_some(), "too many to fit");

    ws.update_in(cx, |ws, window, cx| {
        while ws.tab_views().count() > 3 {
            let last = ws.tab_views().count() - 1;
            ws.close_tab(last, window, cx);
        }
    });
    cx.run_until_parked();
    // Only the frames Arke asks for itself.
    let mut frames = 0;
    while cx.update(gpui::Window::simulate_next_frame) > 0 {
        cx.run_until_parked();
        frames += 1;
        assert!(frames < 30, "the window comes to rest");
    }
    assert!(cx.debug_bounds("all-tabs").is_none(), "the list goes");
    assert!(
        cx.debug_bounds("strip-scroll-left").is_none()
            && cx.debug_bounds("strip-scroll-right").is_none(),
        "and the scroll buttons"
    );
}

/// A tab on the strip shows its folder's full path on hover, as a tab in the sidebar does; the
/// tabs keep their width and the strip its scroll buttons.
#[gpui::test]
fn a_tab_on_the_strip_shows_its_path_on_hover(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 14, 14, 1200.);
    // When tab previews are disabled the original full-path tooltip remains.
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|s| s.hover_tabs = false, cx);
        });
    });
    settle(cx);
    let tab = bounds(cx, "tab-1");
    assert!(
        tab.size.width >= theme::scaled_px(160.) - px(0.5),
        "{tab:?}"
    );
    assert!(cx.debug_bounds("strip-scroll-right").is_some());
    assert_eq!(
        ws.update(cx, |ws, cx| ws.tab_tip(1, cx)),
        Some(folder(1)),
        "the full path"
    );
    // Over the title, clear of the close button at the tab's end.
    let at = Point {
        x: tab.left() + px(24.),
        y: tab.center().y,
    };
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    settle(cx);
    assert!(
        cx.debug_bounds("tooltip-card").is_some(),
        "the path, on hover"
    );
    let away = Point {
        x: px(1100.),
        y: px(650.),
    };
    cx.simulate_mouse_move(away, None, Modifiers::none());
    settle(cx);
    assert!(
        cx.debug_bounds("tooltip-card").is_none(),
        "gone with the pointer"
    );
}

/// #1513: a pinned tab on top is as wide as its title needs, up to a normal tab's width, so
/// there is room for the whole name while the strip has room, and no more. It was a fixed
/// 132 px, which cut a name of ten characters whatever the window's width.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pinned_tab_on_top_shows_its_whole_title_while_there_is_room(cx: &mut TestAppContext) {
    const TITLE: &str = "Reports 2026";
    let (ws, cx) = strip_with_names(cx, TITLE, 2, 2, 1400.);
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    settle(cx);
    // Pinned tabs are drawn smaller than the others.
    let wanted = text_width_at(cx, TITLE, theme::fs_13());
    let title = bounds(cx, tab_part("tab-title", 0)).size.width;
    assert!(
        title >= wanted - px(0.5),
        "the pinned tab's title has {title:?}, the whole name takes {wanted:?}"
    );
    assert!(
        title <= wanted + px(4.),
        "and no more than it needs: {title:?} for {wanted:?}"
    );
}

#[gpui::test]
fn title_highlight_follows_activation_and_stops_before_tabs(cx: &mut TestAppContext) {
    use crate::settings::TitleStyle;
    let (_ws, cx) = strip_with_tabs(cx, 12, 12, 1200.);
    set_wrap(cx, true);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let tabs = bounds(cx, "tab-0");
    let bar = bounds(cx, "title-highlight-fill");
    assert!(bar.bottom() <= tabs.top());
    assert_eq!(bar.size.height, theme::h_bar());
    assert_eq!(
        bounds(cx, "title-highlight-line").size.height,
        theme::scaled_px(2.)
    );
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(cx.debug_bounds("title-highlight-fill").is_none());
    assert!(cx.debug_bounds("title-highlight-line").is_none());
    assert_eq!(tabs, bounds(cx, "tab-0"));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(bar, bounds(cx, "title-highlight-fill"));
    for (style, fill, line) in [
        (TitleStyle::Fill, true, false),
        (TitleStyle::Line, false, true),
        (TitleStyle::Off, false, false),
        (TitleStyle::Both, true, true),
    ] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(
                    |st| {
                        st.title_highlight.style = style;
                        st.title_highlight.thickness = 5;
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("title-highlight-fill").is_some(), fill);
        assert_eq!(cx.debug_bounds("title-highlight-line").is_some(), line);
        if line {
            assert_eq!(
                bounds(cx, "title-highlight-line").size.height,
                theme::scaled_px(5.)
            );
        }
        assert_eq!(tabs, bounds(cx, "tab-0"));
    }
}

#[gpui::test]
fn plugin_layout_switch_reflows_existing_tabs(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_tabs(cx, 12, 12, 1200.);
    set_wrap(cx, true);
    for on in [false, true] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|s| crate::plugins::TAB_LAYOUT.set(s, on), cx)
            })
        });
        settle(cx);
        assert_eq!(bounds(cx, "tab-0").top() != bounds(cx, "tab-11").top(), on);
    }
}

#[gpui::test]
fn explicit_minimum_compacts_wrapped_tabs_without_changing_base(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_tabs(cx, 18, 18, 1100.);
    set_wrap(cx, true);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    s.top_tab_width = Some(200);
                    s.tab_rows = 3;
                    s.tab_minimum = 120;
                    s.fit_tab_titles = false;
                },
                cx,
            )
        })
    });
    settle(cx);
    let width = bounds(cx, "tab-0").size.width;
    assert!(
        width >= theme::scaled_px(120.) && width < theme::scaled_px(200.),
        "{width:?}"
    );
}
/// Splitting and unsplitting a tab, at any window width, never moves the tabs off the top: only
/// a click on a tab layout control writes the layout (#2105).
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn splitting_a_tab_never_moves_the_tabs_to_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 2, 2, 1400.);
    let layout = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = &crate::settings::SettingsStore::global(cx).read(cx).settings;
            (s.tab_layout, s.tab_strip_place)
        })
    };
    let before = layout(cx);
    assert_eq!(before.0, crate::settings::TabLayout::Horizontal);
    for width in [1400., 700., 420.] {
        cx.simulate_resize(size(px(width), px(700.)));
        settle(cx);
        for _ in 0..3 {
            let view = ws.update(cx, |ws, _| ws.active_view().clone());
            view.update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit));
            settle(cx);
            assert_eq!(layout(cx), before, "split at {width} px wide");
            let view = ws.update(cx, |ws, _| ws.active_view().clone());
            view.update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit));
            settle(cx);
            assert_eq!(layout(cx), before, "unsplit at {width} px wide");
        }
    }
}

#[gpui::test]
fn long_titles_wrap_before_compacting_and_respect_minimum(cx: &mut TestAppContext) {
    let name = "長いフォルダ名のテスト資料と写真".repeat(5);
    let (ws, cx) = strip_with_names(cx, &name, 45, 11, 1233.6);
    set_wrap(cx, true);
    for width in [120, 235, 320] {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(
                    |st| {
                        st.tab_rows = 3;
                        st.tab_minimum = 85;
                        st.top_tab_width = Some(width);
                        st.fit_tab_titles = false;
                    },
                    cx,
                )
            })
        });
        settle(cx);
        let w = bounds(cx, "tab-0").size.width;
        if width == 120 {
            assert_eq!(w, px(f32::from(width)), "11 tabs at {width}");
        } else if width == 235 {
            // The last tab and + now wrap together. At 1233.6 the last row
            // needs 3 px per tab for the button. Widening restores full width.
            assert_eq!(w, px(232.));
            cx.simulate_resize(size(px(1290.), px(700.)));
            settle(cx);
            assert_eq!(bounds(cx, "tab-0").size.width, px(235.));
            cx.simulate_resize(size(px(1233.6), px(700.)));
            settle(cx);
            assert_eq!(bounds(cx, "tab-0").size.width, w);
        } else {
            assert!(w >= px(85.) && w < px(320.), "11 tabs at {width}: {w:?}");
        }
    }
    open_more_named(&ws, cx, &name, 11, 45);
    settle(cx);
    assert_eq!(bounds(cx, "tab-0").size.width, px(85.));
}
