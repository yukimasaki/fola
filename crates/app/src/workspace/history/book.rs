// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use crate::{
    components::{Button, IconButton, Switch},
    settings::{SessionTab, SessionWindow},
    tab_book::{self, Book, Record, Rule},
    text_input::{InputEvent, TextInput},
};
use gpui::Focusable;

#[derive(Default)]
pub(super) struct State {
    read: Option<gpui::Task<()>>,
    book: Book,
    failed: bool,
    busy: bool,
    library: bool,
    confirm_clear: bool,
    preview: Option<Record>,
    edit: Option<Edit>,
    exclude: Option<Rule>,
    purge: bool,
}
struct Edit {
    field: Entity<TextInput>,
    windows: Vec<SessionWindow>,
    warning: bool,
    check: bool,
    _events: gpui::Subscription,
}

fn label(t: &SessionTab) -> String {
    if t.home {
        return t!("hist.home").into_owned();
    }
    if let Some(page) = t.page {
        return match page {
            crate::settings::SessionPage::Settings => t!("settings.title"),
            _ => t!("hist.bin"),
        }
        .into_owned();
    }
    t.name.clone().unwrap_or_else(|| {
        t.panes
            .iter()
            .map(|p| basename(p))
            .collect::<Vec<_>>()
            .join(" | ")
    })
}
fn summary(w: &[SessionWindow]) -> String {
    format!(
        "{} × {}   ·   {} × {}",
        t!("book.window"),
        w.len(),
        t!("book.tab"),
        w.iter().map(|v| v.session.tabs.len()).sum::<usize>()
    )
}
impl State {
    pub(super) fn dialog_open(&self)->bool {
        self.edit.is_some() || self.exclude.is_some() || self.library || self.confirm_clear || self.busy || self.purge
    }
}
impl Workspace {
    pub(super) fn clock(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dismiss_history(cx);
        self.history_menu = Some(Menu {
            cursor: None, scroll: Default::default(),
            kind: Kind::Tabs,
            at: point(window.viewport_size().width - theme::s_16(), theme::h_bar()),
            view: self.active_view().clone(),
            rows: Kind::Tabs.rows(SettingsStore::global(cx).read(cx)),
            confirm: false,
            hover: None,
            book: State::default(),
            _watch: cx.observe(self.active_view(), |_, _, cx| cx.notify()),
        });
        cx.notify();
    }
    pub(in crate::workspace) fn exclude_history(
        &mut self,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.clock(window, cx);
        let state = &mut self.history_menu.as_mut().unwrap().book;
        state.exclude = Some(Rule {
            path,
            include: false,
            recursive: true,
        });
        state.purge = SettingsStore::global(cx)
            .read(cx)
            .settings
            .history_policy
            .purge_old;
    }
    pub(in crate::workspace) fn open_book(
        &mut self,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !HISTORY.active(cx) || crate::platform::paths::profile_id() == "guest" {
            return;
        }
        self.clock(window, cx);
        if save {
            let mut windows = crate::session::snapshot(cx);
            if windows.is_empty() {
                let session = self.session_snapshot(cx);
                if !session.tabs.is_empty() {
                    windows.push(SessionWindow {
                        session,
                        ..Default::default()
                    });
                }
            }
            let mut clean = windows.clone();
            SettingsStore::global(cx)
                .read(cx)
                .settings
                .history_policy
                .filter(&mut clean);
            let name = self
                .services
                .shell
                .format_time(std::time::SystemTime::now());
            let field = cx.new(|cx| {
                let mut f = TextInput::new("", cx);
                f.set_text(name, cx);
                f
            });
            let events =
                cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                    InputEvent::Confirm => this.save_book(window, cx),
                    InputEvent::Cancel => this.close_book(window, cx),
                    _ => {}
                });
            window.focus(&field.focus_handle(cx), cx);
            self.history_menu.as_mut().unwrap().book.edit = Some(Edit {
                field,
                warning: windows != clean,
                windows,
                check: false,
                _events: events,
            });
        } else {
            self.history_menu.as_mut().unwrap().book.library = true;
            self.query_book(|_| false, cx);
        }
    }
    pub(in crate::workspace) fn close_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .history_menu
            .as_ref()
            .is_some_and(|m| m.book.edit.is_some())
        {
            self.focus_active(window, cx);
        }
        self.dismiss_history(cx);
    }
    fn save_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.history_menu.as_mut().map(|m| &mut m.book) else {
            return;
        };
        if state.busy {
            return;
        }
        let Some(e) = state.edit.as_mut() else { return };
        if e.warning && !e.check {
            e.check = true;
            cx.notify();
            return;
        }
        let name = e.field.read(cx).text().trim().to_owned();
        let record = Record::new(
            if name.is_empty() {
                self.services
                    .shell
                    .format_time(std::time::SystemTime::now())
            } else {
                name
            },
            e.windows.clone(),
        );
        if record.windows.is_empty() {
            return;
        }
        self.focus_active(window, cx);
        self.query_book(
            move |b| {
                b.manual.insert(0, record);
                true
            },
            cx,
        );
    }
    pub(super) fn query_book(
        &mut self,
        job: impl FnOnce(&mut Book) -> bool + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(m) = self.history_menu.as_mut() {
            m.book.busy = true;
            let (tx, rx) = flume::bounded(1);
            tab_book::run(cx, job, Some(tx));
            m.book.read = Some(cx.spawn(async move |this, cx| {
                let data = rx.recv_async().await.ok().flatten();
                let _ = this.update(cx, |this, cx| {
                    if let Some(m) = this.history_menu.as_mut() {
                        m.book.busy = false;
                        m.book.failed = data.is_none();
                        if let Some(book) = data {
                            m.book.book = book;
                            if m.book.edit.take().is_some() {
                                m.book.library = true;
                            }
                        }
                        cx.notify();
                    }
                });
            }));
        }
    }
    fn restore_windows(&mut self, w: Vec<SessionWindow>, cx: &mut Context<Self>) {
        self.dismiss_history(cx);
        let before = crate::session::snapshot(cx);
        tab_book::capture(cx, before, None);
        crate::app_windows::restore_book(cx, &self.services, w);
    }
    pub(super) fn book_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(theme::s_4())
            .p(theme::s_4())
            .child(
                Button::new("save-tab-state", t!("cmd.save_tab_state").into_owned())
                    .in_row()
                    .on_click(cx.listener(|this, _, w, cx| this.open_book(true, w, cx))),
            )
            .child(
                Button::new(
                    "restore-tab-state",
                    t!("cmd.restore_tab_state").into_owned(),
                )
                .in_row()
                .on_click(cx.listener(|this, _, w, cx| this.open_book(false, w, cx))),
            )
            .into_any_element()
    }
    pub(super) fn book_rows(
        &self,
        compact: bool,
        _: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state = &self.history_menu.as_ref().unwrap().book;
        let b = &state.book;
        let mut rows = vec![];
        if state.failed {
            rows.push(
                div()
                    .child(t!("book.error").into_owned())
                    .into_any_element(),
            )
        }
        for (kind, (title, records)) in [
            (t!("book.manual"), &b.manual),
            (t!("book.auto"), &b.auto),
            (t!("book.closed"), &b.closed),
        ]
        .into_iter()
        .enumerate()
        {
            if compact && (kind != 2 || records.is_empty()) {
                continue;
            }
            rows.push(
                div()
                    .flex_none()
                    .p(theme::s_8())
                    .text_color(theme::text_muted())
                    .flex()
                .items_center()
                .justify_between()
                .child(format!("{title}  {}", records.len()))
                .when(kind == 0 && !records.is_empty() && !state.busy, |d| {
                    d.child(Button::new("clear-manual", t!("book.clear_manual").into_owned())
                        .in_row()
                        .on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(m) = ws.history_menu.as_mut() {
                                m.book.preview = None;
                                m.book.confirm_clear = true;
                                cx.notify();
                            }
                        })))
                })
                    .into_any_element(),
            );
            for (ix, r) in records.iter().enumerate() {
                let name = if r.name.is_empty() {
                    self.services.shell.format_time(r.at)
                } else {
                    r.name.clone()
                };
                let at = r.at;
                let item = r.clone();
                let w = r.windows.clone();
                let first = w
                    .first()
                    .and_then(|v| v.session.tabs.get(v.session.active))
                    .map(label)
                    .unwrap_or_default();
                rows.push(
                    div()
                        .id(("book-row", ix * 3 + kind))
                        .flex()
                        .items_center()
                        .flex_none()
                        .cursor_pointer()
                        .rounded(theme::r_8())
                        .hover(|s| s.bg(theme::wash_strong()))
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            if *over && let Some(m) = this.history_menu.as_mut() {
                                m.view.update(cx, |v, cx| v.end_history_hover(cx));
                                m.book.preview = Some(item.clone());
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .id(("book-open", ix * 3 + kind))
                                .debug_selector(move || format!("book-open-{}", ix * 3 + kind))
                                .flex_1()
                                .min_w_0()
                                .p(theme::s_8())
                                .child(div().truncate().child(name))
                                .child(
                                    div()
                                        .text_color(theme::text_muted())
                                        .text_size(theme::fs_12())
                                        .truncate()
                                        .child(format!("{}   {}", summary(&w), first)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.restore_windows(w.clone(), cx)
                                })),
                        )
                        .child(
                            IconButton::new(
                                ("book-delete", ix * 3 + kind),
                                Icon::Close,
                                t!("hist.remove"),
                            )
                            .into_div()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(m) = this.history_menu.as_mut() {
                                        m.book.preview = None;
                                    }
                                    this.query_book(
                                        move |b| {
                                            let rows = match kind {
                                                0 => &mut b.manual,
                                                1 => &mut b.auto,
                                                _ => &mut b.closed,
                                            };
                                            rows.retain(|r| r.at != at);
                                            true
                                        },
                                        cx,
                                    );
                                },
                            )),
                        )
                        .into_any_element(),
                );
            }
        }
        if compact && !b.closed.is_empty() {
            rows.push(
                div()
                    .flex_none()
                    .p(theme::s_8())
                    .child(t!("hist.tabs").into_owned())
                    .into_any_element(),
            );
        }
        rows
    }
    pub(super) fn book_preview(
        &self,
        x: Pixels,
        y: Pixels,
        width: Pixels,
        h: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let record = self.history_menu.as_ref()?.book.preview.as_ref()?;
        let side = theme::scaled_px(330.).min(window.viewport_size().width * 0.48);
        let left = if x >= side {
            x - side
        } else {
            (x + width).min(window.viewport_size().width - side)
        };
        let mut d = div()
            .id("book-preview")
            .absolute()
            .left(left)
            .top(y)
            .w(side)
            .max_h(h)
            .overflow_y_scroll()
            .occlude()
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .p(theme::s_8())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut id = 0;
        for (i, w) in record.windows.iter().enumerate() {
            let saved = w.clone();
            d =
                d.child(
                    Button::new(
                        ("restore-window", i),
                        format!("{} {}", t!("book.window"), i + 1),
                    )
                    .in_row()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.restore_windows(vec![saved.clone()], cx)
                    })),
                );
            for t in &w.session.tabs {
                id += 1usize;
                let a = t.clone();
                let b = t.clone();
                let path = t.panes.get(t.active_pane).cloned();
                let tip = t
                    .panes
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(" | ");
                d = d.child(
                    div()
                        .id(("restore-tab", id))
                        .debug_selector(move || format!("book-tab-{id}"))
                        .p(theme::s_8())
                        .rounded(theme::r_8())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .child(div().truncate().child(label(t)))
                        .child(
                            div()
                                .text_size(theme::fs_12())
                                .text_color(theme::text_muted())
                                .truncate()
                                .child(tip),
                        )
                        .on_hover(cx.listener(move |this, over: &bool, w, cx| {
                            if let Some(m) = this.history_menu.as_ref()
                                && let Some(p) = path.clone()
                            {
                                m.view.update(cx, |v, cx| {
                                    if *over {
                                        v.history_hover(
                                            p,
                                            point(left, w.mouse_position().y),
                                            false,
                                            w,
                                            cx,
                                        )
                                    } else {
                                        v.leave_history_row(cx)
                                    }
                                });
                            }
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.dismiss_history(cx);
                            this.restore_entry(a.clone(), false, w, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _: &MouseDownEvent, w, cx| {
                                this.dismiss_history(cx);
                                this.restore_entry(b.clone(), true, w, cx);
                            }),
                        ),
                );
            }
        }
        Some(d.into_any_element())
    }
    pub(super) fn book_dialog(&self, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.history_menu.as_ref()?;
        let state = &m.book;
        let size = w.viewport_size();
        let width = theme::scaled_px(440.).min(size.width * 0.92);
        let x = size.width - width - theme::s_8();
        let y = theme::h_bar();
        let h = (size.height - y - theme::s_16()).max(px(0.));
        let mut panel = div()
            .debug_selector(|| "book-dialog".to_owned())
            .absolute()
            .left(x)
            .top(y)
            .w(width)
            .max_h(h)
            .occlude()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .p(theme::s_12())
            .bg(theme::overlay())
            .rounded(theme::r_12())
            .shadow(theme::elev_3())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some(r) = &state.exclude {
            panel = panel
                .child(t!("book.action").into_owned())
                .child(div().truncate().child(r.path.display().to_string()));
            for (i, (l, on)) in [
                (t!("book.recursive"), r.recursive),
                (t!("book.purge"), state.purge),
            ]
            .into_iter()
            .enumerate()
            {
                let entity = cx.weak_entity();
                panel = panel.child(
                    div().flex().justify_between().child(l.to_string()).child(
                        Switch::new(("exclude-choice", i), on)
                            .label(l.to_string())
                            .on_toggle(move |v, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if let Some(m) = this.history_menu.as_mut() {
                                        if i == 1 {
                                            m.book.purge = v
                                        } else if let Some(r) = m.book.exclude.as_mut() {
                                            r.recursive = v
                                        }
                                        cx.notify();
                                    }
                                });
                            }),
                    ),
                );
            }
            let rule = r.clone();
            let purge = state.purge;
            panel = panel.child(
                Button::new("confirm-history", t!("book.action").into_owned())
                    .in_row()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        tab_book::add_rules(cx, [rule.clone()], purge);
                        this.dismiss_history(cx);
                    })),
            );
        } else if let Some(e) = &state.edit {
            let mut profile = crate::platform::paths::profile_id().to_string();
            #[cfg(windows)]
            if let Some((p, _)) = crate::plugins::profiles::view() {
                profile = p.name;
            }
            panel = panel
                .child(t!("cmd.save_tab_state").into_owned())
                .child(format!("{profile}   ·   {}", summary(&e.windows)))
                .child(crate::net_dialog::field(&e.field, w, cx));
            if e.check {
                panel = panel.child(t!("book.warning").into_owned());
            }
            if state.failed {
                panel = panel.child(t!("book.error").into_owned());
            }
            panel = panel.child(
                Button::new("confirm-save", t!("profile.save").into_owned())
                    .in_row()
                    .on_click(cx.listener(|this, _, w, cx| this.save_book(w, cx))),
            );
        } else if state.library && state.confirm_clear {
            panel = panel.child(t!("book.clear_confirm").into_owned()).child(
                Button::new("confirm-clear-manual", t!("book.clear_manual").into_owned())
                    .in_row()
                    .on_click(cx.listener(|ws, _, _, cx| {
                        if let Some(m) = ws.history_menu.as_mut() {
                            m.book.confirm_clear = false;
                            m.book.preview = None;
                            ws.query_book(|b| { b.manual.clear(); true }, cx);
                        }
                    })),
            );
        } else if state.library {
            panel = panel.child(t!("cmd.restore_tab_state").into_owned()).child(
                div()
                    .id("saved-states")
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(self.book_rows(false, w, cx)),
            );
        } else {
            return None;
        }
        panel = panel.child(
            Button::new("close-book", t!("profile.cancel").into_owned())
                .in_row()
                .on_click(cx.listener(|this, _, w, cx| {
                    if let Some(m) = this.history_menu.as_mut() && m.book.confirm_clear {
                        m.book.confirm_clear = false;
                        cx.notify();
                    } else {
                        this.close_book(w, cx);
                    }
                })),
        );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.close_book(window, cx);
                    }),
                )
                .child(panel)
                .children(self.book_preview(x, y, width, h, w, cx))
                .into_any_element(),
        )
    }
}
