// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A separate workspace using the usual sidebar, tabs and preview panes.
use super::Workspace;
use crate::keynav::KeyStop as _;
use crate::{
    plugins::picker::{Command, Request},
    settings::SettingsStore,
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::{
    AnyElement, Context, Entity, Focusable, Subscription, Window, WindowId, div, prelude::*, px,
};
use rust_i18n::t;
use std::{cell::RefCell, collections::HashSet, path::PathBuf};
thread_local! {static WINDOWS: RefCell<HashSet<WindowId>>=RefCell::default();}
pub(crate) fn is_picker(id: WindowId) -> bool {
    WINDOWS.with(|s| s.borrow().contains(&id))
}
pub(crate) struct Picker {
    pub(super) req: Request,
    pub(super) files: flume::Sender<Vec<PathBuf>>,
    scope: gpui::FocusHandle,
    input: Entity<TextInput>,
    id: WindowId,
    _events: Subscription,
    _release: Subscription,
    place: Option<crate::settings::WindowPlace>,
    shown_folder: Option<PathBuf>,
    last: Vec<(PathBuf, bool)>,
    error: bool,
    expanded: bool,
    checking: bool,
    done: bool,
}
impl Drop for Picker {
    fn drop(&mut self) {
        WINDOWS.with(|s| s.borrow_mut().remove(&self.id));
        if !self.done {
            let _ = self.req.tx.send(Command::Cancel(self.req.id));
        }
    }
}
impl Picker {
    pub(super) fn remember_bounds(&mut self, window: &Window) {
        let place = super::session_save::window_place(window);
        if place.width > 0. && place.height > 0. && place.x > -30000. && place.y > -30000. {
            self.place = Some(place);
        }
    }

    pub(super) fn new(req: Request, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let id = window.window_handle().window_id();
        WINDOWS.with(|s| s.borrow_mut().insert(id));
        let input = cx.new(|cx| {
            let mut t = TextInput::new(
                if req.dialog.folders {
                    t!("plugins.picker_folder")
                } else {
                    t!("plugins.picker_name")
                }
                .to_string(),
                cx,
            )
            .key_stop();
            t.set_text(req.dialog.name.clone(), cx);
            t
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                |ws, _, event: &InputEvent, win, cx| match event {
                    InputEvent::Confirm => ws.submit_picker(None, win, cx),
                    InputEvent::Cancel => ws.end_picker(false, win),
                    InputEvent::Changed => {
                        if let Some(p) = ws.picker.as_mut() {
                            p.error = false;
                        }
                        cx.notify();
                    }
                },
            );
        let (files, rx) = flume::unbounded::<Vec<PathBuf>>();
        cx.spawn_in(window, async move |ws, cx| {
            while let Ok(paths) = rx.recv_async().await {
                if cx
                    .update(|win, cx| {
                        ws.update(cx, |ws, cx| {
                            if paths.is_empty() {
                                ws.end_picker(false, win)
                            } else {
                                ws.submit_picker(Some(paths), win, cx)
                            }
                        })
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            req,
            scope: cx.focus_handle(),
            files,
            input,
            id,
            _events: events,
            place: None,
            // Covers the title-bar close button and Alt+F4 as well as Cancel.
            // No settings writes during the drag; save the final bounds once.
            _release: cx.on_release(|ws, cx| {
                let Some(picker) = ws.picker.as_mut() else {
                    return;
                };
                let Some(place) = picker.place.take() else {
                    return;
                };
                let Some(store) = SettingsStore::try_global(cx) else {
                    return;
                };
                let caller = picker.req.dialog.place_key();
                store.update(cx, |store, cx| {
                    store.update(
                        |s| {
                            // An empty path means no selection has been confirmed yet.
                            let slot = s
                                .picker_places
                                .entry(caller)
                                .or_insert_with(|| (PathBuf::new(), place.clone()));
                            slot.1 = place;
                        },
                        cx,
                    );
                });
            }),
            shown_folder: None,
            last: vec![],
            error: false,
            expanded: false,
            checking: false,
            done: false,
        }
    }
}
impl Workspace {
    /// Give Enter a target when the caller already supplied a name or folder.
    /// Only do this on creation, never when the view refreshes after a click.
    pub(crate) fn focus_picker_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        let d = &p.req.dialog;
        if d.folders || d.save || !d.name.is_empty() {
            p.input.update(cx, TextInput::select_all_text);
            window.focus(&p.input.read(cx).focus_handle(cx), cx);
        }
    }

    fn end_picker(&mut self, native: bool, win: &mut Window) {
        if let Some(p) = self.picker.as_mut() {
            p.remember_bounds(win);
            p.done = true;
            let _ = p.req.tx.send(if native {
                Command::Native(p.req.id)
            } else {
                Command::Cancel(p.req.id)
            });
            // The helper acknowledges completion and closes the picker.
        }
    }
    fn submit_picker(
        &mut self,
        paths: Option<Vec<PathBuf>>,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.active_view().clone();
        let cwd = view.read(cx).current_path().map(PathBuf::from);
        let Some(p) = self.picker.as_mut() else {
            return;
        };
        if p.done || p.checking {
            return;
        }
        let mut text = p.input.read(cx).committed_text().trim().to_owned();
        let selected = if p.req.dialog.folders {
            // File activation can also come from Home, history, or a search result.
            // It must never be passed on to a folder picker.
            if paths.is_some()
                || (p.last.len() > 1
                    && (!p.req.multiple_folders() || text != folder_names(&p.last)))
                || p.last.iter().any(|(_, is_dir)| !is_dir)
            {
                p.error = true;
                cx.notify();
                return;
            }
            if p.last.len() > 1 {
                p.last
                    .iter()
                    .map(|(path, _)| path.clone())
                    .collect::<Vec<_>>()
            } else {
                folder_target(cwd.as_deref(), &text)
                    .into_iter()
                    .collect::<Vec<_>>()
            }
        } else {
            paths.unwrap_or_else(|| {
                if p.last.len() == 1 && p.last[0].1 && text.is_empty() {
                    view.update(cx, |e, cx| {
                        e.navigate(p.last[0].0.clone(), arke_core::NavKind::New, cx)
                    });
                    return vec![];
                }
                if text.is_empty() {
                    return vec![];
                }
                if p.last.len() > 1 && text == names(&p.last) {
                    return p
                        .last
                        .iter()
                        .filter(|(_, d)| !*d)
                        .map(|(f, _)| f.clone())
                        .collect();
                }
                text = text.trim_matches('"').to_owned();
                let name = PathBuf::from(&text);
                if name.is_absolute() {
                    vec![name]
                } else {
                    cwd.as_ref().map(|d| d.join(name)).into_iter().collect()
                }
            })
        };
        if selected.is_empty() {
            p.error = p.req.dialog.folders || !p.last.iter().any(|(_, d)| *d);
            cx.notify();
            return;
        }
        if !p.req.valid_import(&selected) {
            p.error = true;
            cx.notify();
            return;
        }
        if selected.iter().any(|x| {
            !x.is_absolute() || x.to_str().is_none() || arke_core::archive_path::in_archive(x)
        }) || selected.len() > 1 && p.req.dialog.save
        {
            self.end_picker(true, win);
            return;
        }
        if p.req.id == 0 {
            // Typed paths bypass the view filter. Check existence off the UI thread (NAS).
            let folders = p.req.dialog.folders;
            p.checking = true;
            let checked = cx.background_executor().spawn(async move {
                let valid = selected.iter().all(|path| {
                    if folders {
                        path.is_dir()
                    } else {
                        path.is_file()
                    }
                });
                valid.then_some(selected)
            });
            cx.spawn_in(win, async move |ws, cx| {
                let result = checked.await;
                let _ = cx.update(|win, cx| {
                    ws.update(cx, |ws, cx| {
                        let Some(p) = ws.picker.as_mut() else { return };
                        p.checking = false;
                        if p.done {
                            return;
                        }
                        if let Some(selected) = result {
                            ws.finish_picker(selected, win, cx);
                        } else {
                            p.error = true;
                            cx.notify();
                        }
                    })
                });
            })
            .detach();
            return;
        }
        self.finish_picker(selected, win, cx);
    }
    fn finish_picker(&mut self, selected: Vec<PathBuf>, win: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.as_mut() else {
            return;
        };
        let command = if p.req.multiple_folders() {
            Command::Folders(selected.clone())
        } else {
            let path = if selected.len() == 1 {
                selected[0].to_string_lossy().into_owned()
            } else {
                selected
                    .iter()
                    .map(|f| format!("\"{}\"", f.display()))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            Command::Choose(p.req.id, path, p.req.dialog.index)
        };
        let key = p.req.dialog.place_key();
        let place = super::session_save::window_place(win);
        p.place = None;
        p.done = true;
        let _ = p.req.tx.send(command);
        let remember = if p.req.dialog.folders {
            Some(selected[0].clone())
        } else {
            selected[0].parent().map(PathBuf::from)
        };
        if let Some(folder) = remember {
            SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(
                    |st| {
                        st.picker_places.insert(key, (folder, place));
                    },
                    cx,
                )
            });
        }
        // Let the native dialog return focus before removing this window.
    }
    pub(super) fn picker_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.picker.as_ref()?;
        let view = self.active_view().read(cx);
        let targets = view.menu_targets();
        let cwd = (!self.page_shown()).then(|| view.display_path()).flatten();
        let p = self.picker.as_mut()?;
        if p.req.dialog.folders {
            if p.last != targets || p.shown_folder.as_deref() != cwd {
                p.shown_folder = cwd.map(PathBuf::from);
                p.last = targets;
                let selected = match p.last.as_slice() {
                    [(path, true)] => Some(path.as_path()),
                    [] => cwd,
                    _ => None,
                };
                let many = p.req.multiple_folders()
                    && p.last.len() > 1
                    && p.last.iter().all(|(_, dir)| *dir);
                let name = if many {
                    folder_names(&p.last)
                } else {
                    selected
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default()
                };
                p.error = !many && selected.is_none() && !p.last.is_empty();
                p.input.update(cx, |i, cx| i.set_text(name, cx));
            }
        } else if p.last != targets {
            p.last = targets;
            let name = names(&p.last);
            if !name.is_empty() || !p.req.dialog.save {
                p.input.update(cx, |i, cx| i.set_text(name, cx));
            }
            p.error = false;
        }
        let d = &p.req.dialog;
        let button = |id: &'static str, label: String| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .key_stop()
                .flex_none()
                .cursor_pointer()
                .rounded(theme::r_8())
                .bg(theme::surface())
                .border_1()
                .border_color(theme::line_strong())
                .px(px(14.))
                .py(px(7.))
                .hover(|s| s.bg(theme::line()))
                .child(label)
        };
        let mut types = div().flex_1().min_w_0().relative();
        if p.expanded {
            let mut list = div()
                .id("picker-formats")
                .absolute()
                .bottom(px(38.))
                .left_0()
                .w_full()
                .max_h(px(260.))
                .overflow_y_scroll()
                .bg(theme::surface())
                .border_1()
                .border_color(theme::line_strong())
                .rounded(theme::r_12())
                .shadow(theme::elev_menu())
                .occlude();
            for (i, label) in d.types.iter().enumerate() {
                list = list.child(
                    div()
                        .id(("picker-format", i))
                        .key_stop()
                        .px(px(10.))
                        .py(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::line()))
                        .child(label.clone())
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            if let Some(p) = ws.picker.as_mut() {
                                p.req.dialog.index = i;
                                p.expanded = false;
                                let label = p.req.dialog.types[i].clone();
                                for v in ws.tab_views() {
                                    v.update(cx, |e, cx| e.set_picker_filter(&label, cx));
                                }
                                cx.notify();
                            }
                        })),
                );
            }
            types = types.child(list);
        }
        let format = d.types.get(d.index).cloned().unwrap_or_default();
        let row = || div().flex().items_center().gap(px(10.));
        let scope = p.scope.clone();
        Some(
            div()
                .track_focus(&p.scope)
                .capture_key_down(cx.listener(move |ws, e: &gpui::KeyDownEvent, win, cx| {
                    let k = &e.keystroke;
                    if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
                        return;
                    }
                    match k.key.as_str() {
                        "tab" => {
                            if k.modifiers.shift {
                                crate::keynav::prev_within(&scope, win, cx);
                            } else {
                                crate::keynav::next_within(&scope, win, cx);
                            }
                        }
                        "escape" => {
                            if let Some(p) = ws.picker.as_mut()
                                && p.expanded
                            {
                                p.expanded = false;
                                cx.notify();
                            } else {
                                ws.end_picker(false, win);
                            }
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .flex_none()
                .relative()
                .flex()
                .flex_col()
                .gap(px(8.))
                .bg(theme::frame_solid())
                .border_t_1()
                .border_color(theme::line())
                .px(px(16.))
                .py(px(10.))
                .child(
                    row()
                        .child(
                            div().w(px(118.)).child(
                                if d.folders {
                                    t!("plugins.picker_folder")
                                } else {
                                    t!("plugins.picker_name")
                                }
                                .to_string(),
                            ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .rounded(theme::r_8())
                                .bg(theme::surface())
                                .border_1()
                                .border_color(theme::line_strong())
                                .px(px(10.))
                                .py(px(7.))
                                .child(p.input.clone()),
                        )
                        .child(
                            div()
                                .text_color(theme::text_muted())
                                .max_w(px(210.))
                                .truncate()
                                .child(p.req.caption().to_string()),
                        ),
                )
                .child(
                    row()
                        .when(d.folders, |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme::text_muted())
                                    .child(t!("plugins.picker_folder_hint").to_string()),
                            )
                        })
                        .when(!d.folders, |row| {
                            row.child(
                                div()
                                    .w(px(118.))
                                    .child(t!("plugins.picker_type").to_string()),
                            )
                            .child(
                                types.child(
                                    div()
                                        .id("picker-type")
                                        .key_stop()
                                        .cursor_pointer()
                                        .rounded(theme::r_8())
                                        .bg(theme::surface())
                                        .px(px(10.))
                                        .py(px(7.))
                                        .flex()
                                        .justify_between()
                                        .child(div().truncate().child(format))
                                        .child("▾")
                                        .on_click(cx.listener(|ws, _, _, cx| {
                                            if let Some(p) = ws.picker.as_mut() {
                                                p.expanded = !p.expanded;
                                                cx.notify();
                                            }
                                        })),
                                ),
                            )
                        })
                        .child(
                            button("picker-native", t!("plugins.picker_native").to_string())
                                .on_click(cx.listener(|w, _, win, _| w.end_picker(true, win))),
                        )
                        .child(
                            button("picker-ok", d.button.clone())
                                .bg(theme::signal())
                                .text_color(theme::on_signal())
                                .on_click(
                                    cx.listener(|w, _, win, cx| w.submit_picker(None, win, cx)),
                                ),
                        )
                        .child(
                            button("picker-cancel", t!("plugins.picker_cancel").to_string())
                                .on_click(cx.listener(|w, _, win, _| w.end_picker(false, win))),
                        ),
                )
                .when(p.error, |b| {
                    b.child(
                        if p.req.is_profile_import() {
                            rust_i18n::t!("profile.invalid_archive")
                        } else if d.folders {
                            t!("plugins.picker_folder_invalid")
                        } else {
                            t!("plugins.picker_invalid")
                        }
                        .to_string(),
                    )
                })
                .into_any_element(),
        )
    }
}
fn folder_names(items: &[(PathBuf, bool)]) -> String {
    items
        .iter()
        .map(|(path, _)| format!("\"{}\"", path.display()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn names(items: &[(PathBuf, bool)]) -> String {
    let files: Vec<_> = items
        .iter()
        .filter(|(_, dir)| !*dir)
        .filter_map(|(f, _)| f.file_name())
        .map(|s| s.to_string_lossy())
        .collect();
    if files.len() == 1 {
        files[0].to_string()
    } else {
        files
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn folder_target(cwd: Option<&std::path::Path>, text: &str) -> Option<PathBuf> {
    let typed = text.trim().trim_matches('"');
    if typed.is_empty() {
        return cwd.map(PathBuf::from);
    }
    let path = PathBuf::from(typed);
    if path.is_absolute() {
        Some(path)
    } else {
        cwd.map(|dir| dir.join(path))
    }
}

#[test]
fn folder_target_resolves_only_in_picker_context() {
    let root = std::path::Path::new("parent");
    assert_eq!(folder_target(Some(root), ""), Some(root.to_path_buf()));
    assert_eq!(
        folder_target(Some(root), "子 フォルダ"),
        Some(root.join("子 フォルダ"))
    );
    assert_eq!(folder_target(None, "child"), None);
    let absolute = std::env::temp_dir();
    assert_eq!(
        folder_target(Some(root), &absolute.to_string_lossy()),
        Some(absolute)
    );
}
