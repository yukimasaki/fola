// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
//! A profile may still be locked. Run only the common UI components, never
//! start a resident, load session/history or recursively prepare a profile.
use crate::chrome::ChromeExt as _;
use crate::{
    components::{Button, ButtonVariant, Switch, field},
    masking,
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::{
    ClickEvent, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size,
};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    process::ExitCode,
};

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Warning,
    Confirm,
    Secret,
    Name,
    Hello,
    Import,
    Export,
}
#[derive(Deserialize)]
struct Options {
    labels: Vec<String>,
    selected: Vec<bool>,
    available: Option<Vec<bool>>,
    targets: Vec<String>,
    target: String,
    remap: String,
}
#[derive(Deserialize)]
struct Request {
    owner: isize,
    pid: u32,
    kind: Kind,
    title: String,
    message: String,
    value: String,
    choices: Option<Options>,
    masking: Option<masking::Config>,
    appearance: serde_json::Value,
    language: String,
    ok: String,
    cancel: String,
    add: String,
}

fn from_helper() -> bool {
    let Some(path) = crate::dialog_window::response_server_exe() else {
        return false;
    };
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/Flutto.Profiles.exe"));
    std::fs::read(path).is_ok_and(|file| file == bytes[..])
}

pub(crate) fn run() -> ExitCode {
    if !from_helper() {
        return ExitCode::FAILURE;
    }
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return ExitCode::FAILURE;
    }
    let Ok(mut req) = serde_json::from_str::<Request>(&line) else {
        return ExitCode::FAILURE;
    };
    let look = serde_json::from_value::<crate::settings::Settings>(req.appearance.take())
        .unwrap_or_default();
    theme::set_mica_available(crate::window_place::use_mica());
    rust_i18n::set_locale(&req.language);
    let (tx, rx) = flume::bounded(1);
    std::thread::spawn(move || {
        let _ = std::io::stdin().read(&mut [0]);
        let _ = tx.send(());
    });
    let success = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let opened = success.clone();
    gpui_platform::application()
        .with_assets(crate::Assets)
        .run(move |cx| {
            crate::platform::sys::sync_ui_settings(cx);
            crate::text_input::bind_keys(cx);
            if let Some(config) = &req.masking {
                masking::install(config, cx);
            }
            theme::set_scale(look.ui_scale);
            theme::set_text_size(look.text_size);
            let (width, height): (f32, f32) = match req.kind {
                Kind::Import => (500., 600.),
                Kind::Export => (460., 510.),
                Kind::Hello => (350., 145.),
                Kind::Warning | Kind::Confirm
                    if req.message.chars().count() > 78 || req.message.lines().count() > 2 =>
                {
                    (470., 340.)
                }
                Kind::Warning | Kind::Confirm => (360., 176.),
                _ => (360., 208.),
            };
            // Budget for full-width labels and the control gutter. Descriptive
            // paragraphs wrap rather than making the whole dialog wider.
            let units = |s: &str| {
                s.chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
            };
            let label = req
                .choices
                .iter()
                .flat_map(|o| o.labels.iter())
                .map(|s| units(s))
                .max()
                .unwrap_or(0);
            let width = width
                .max((label as f32 * 7.5 + 128.).min(600.))
                .max((units(&req.title) as f32 * 8.5 + 84.).min(560.))
                .max(((units(&req.ok) + units(&req.cancel)) as f32 * 7.5 + 100.).min(560.));
            let lines = req
                .message
                .lines()
                .map(|s| (units(s) as f32 * 7.5 / (width - 40.)).ceil().max(1.))
                .sum::<f32>();
            let height = if req.choices.is_some() {
                height
            } else {
                let base = match req.kind {
                    Kind::Hello => 92.,
                    Kind::Name | Kind::Secret => 164.,
                    _ => 127.,
                };
                (base + lines * 23.).clamp(160., 420.)
            };
            // The compact caption replaces the old padded two-line-height header.
            let height = (height - 21.).max(160.);
            let parent = crate::dialog_window::Parent {
                hwnd: req.owner,
                pid: req.pid,
            };
            let (bounds, display_id) = parent.place(
                size(theme::width_for_text(width), theme::width_for_text(height)),
                cx,
            );
            let result = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    display_id,
                    window_decorations: Some(crate::chrome::DECORATIONS),
                    is_minimizable: false,
                    window_min_size: Some(size(px(315.), px(160.))),
                    titlebar: Some(gpui::TitlebarOptions {
                        appears_transparent: true,
                        title: Some(
                            format!("Flutto   /   {}", rust_i18n::t!("plugins.profiles")).into(),
                        ),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |w, cx| {
                    crate::workspace::apply_window_look(w, cx, look);
                    // MainWindowHandle used by the Hello broker must be unowned.
                    if req.kind != Kind::Hello {
                        parent.attach(w, true);
                        let child = crate::dialog_window::Parent::here(w);
                        cx.on_app_quit(move |_| {
                            parent.restore_focus_from(child);
                            std::future::ready(())
                        })
                        .detach();
                    }
                    w.activate_window();
                    cx.new(|cx| Panel::new(req, w, cx))
                },
            );
            if result.is_err() {
                cx.quit();
                return;
            }
            opened.store(true, std::sync::atomic::Ordering::Release);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.spawn(async move |cx| {
                let _ = rx.recv_async().await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    if success.load(std::sync::atomic::Ordering::Acquire) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

struct Panel {
    req: Request,
    scope: FocusHandle,
    default: FocusHandle,
    inputs: Vec<Entity<TextInput>>,
    target: usize,
    events: Vec<gpui::Subscription>,
    sent: bool,
    scroll: gpui::ScrollHandle,
    drag: crate::scrollbar::ScrollbarDrag,
}
impl Panel {
    fn new(req: Request, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut s = Self {
            req,
            scope: cx.focus_handle(),
            default: cx.focus_handle(),
            inputs: vec![],
            target: 0,
            events: vec![],
            sent: false,
            scroll: Default::default(),
            drag: Default::default(),
        };
        if matches!(s.req.kind, Kind::Name | Kind::Secret | Kind::Import) {
            s.add(w, cx);
        }
        if let Some(input) = s.inputs.first().filter(|_| s.req.kind != Kind::Import) {
            w.focus(&input.focus_handle(cx), cx);
        } else {
            w.focus(&s.default, cx);
        }
        s
    }
    fn add(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut t = TextInput::new(
                if self.req.kind == Kind::Import {
                    r"D:\Work => E:\Work"
                } else {
                    ""
                },
                cx,
            )
            .key_stop();
            t.set_masked(self.req.kind == Kind::Secret, cx);
            if self.req.kind != Kind::Import {
                t.set_max_len(256);
            }
            t.set_text(self.req.value.clone(), cx);
            t.select_all_text(cx);
            t
        });
        self.events.push(
            cx.subscribe_in(&input, w, |s, _, event, w, cx| match event {
                InputEvent::Cancel => cx.quit(),
                InputEvent::Confirm if s.req.kind == Kind::Import => s.add(w, cx),
                InputEvent::Confirm => s.accept(cx),
                _ => {}
            }),
        );
        if !self.inputs.is_empty() {
            w.focus(&input.focus_handle(cx), cx);
            self.scroll.scroll_to_bottom();
        }
        self.inputs.push(input);
        cx.notify();
    }
    fn accept(&mut self, cx: &mut Context<Self>) {
        if self.sent || self.req.kind == Kind::Hello {
            return;
        }
        self.sent = true;
        let text = self
            .inputs
            .iter()
            .map(|i| i.read(cx).text())
            .collect::<Vec<_>>()
            .join("\n");
        let reply = serde_json::json!({"text":text,"target":self.target,"selected":self.req.choices.as_ref().map(|c|&c.selected)});
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
        cx.quit();
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div()
            .id("dialog-content")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(theme::surface())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .p(theme::s_16());
        if let Some(o) = &self.req.choices {
            for (i, name) in o.labels.iter().enumerate() {
                let disabled = o.available.as_ref().is_some_and(|a| !a[i]);
                let panel = cx.entity().downgrade();
                body = body.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme::s_8())
                        .rounded(theme::r_8())
                        .bg(theme::card())
                        .px(theme::s_12())
                        .py(theme::s_4())
                        .when(disabled, |d| d.text_color(theme::text_muted()))
                        .child(div().flex_1().child(name.clone()))
                        .child(
                            Switch::new(("section", i), o.selected[i])
                                .disabled(disabled)
                                .label(name.clone())
                                .key_stop()
                                .on_toggle(move |v, _, cx| {
                                    let _ = panel.update(cx, |s, cx| {
                                        if let Some(o) = s.req.choices.as_mut() {
                                            o.selected[i] = v;
                                        }
                                        cx.notify();
                                    });
                                }),
                        ),
                );
            }
            if self.req.kind == Kind::Import {
                body = body.child(div().flex_none().child(o.target.clone()));
                for (i, name) in o.targets.iter().enumerate() {
                    body = body.child(
                        div().flex_none().child(
                            Button::new(("dest", i), name.clone())
                                .key_stop()
                                .variant(if self.target == i {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Standard
                                })
                                .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                                    s.target = i;
                                    cx.notify();
                                })),
                        ),
                    );
                }
                body = body.child(div().flex_none().child(o.remap.clone()));
            }
        }
        if self.req.choices.is_none() {
            body = body.child(div().flex_none().child(self.req.message.clone()));
        }
        for i in &self.inputs {
            body = body.child(field(i, w, cx).flex_none());
        }
        if self.req.kind == Kind::Import {
            body = body.child(
                div().flex_none().child(
                    Button::new("more", self.req.add.clone())
                        .key_stop()
                        .on_click(cx.listener(|s, _: &ClickEvent, w, cx| s.add(w, cx))),
                ),
            );
        }
        let mut buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(theme::s_8());
        if !matches!(self.req.kind, Kind::Warning | Kind::Hello) {
            buttons = buttons.child(
                Button::new("cancel", self.req.cancel.clone())
                    .key_stop()
                    .track_focus(&self.default)
                    .on_click(|_, _, cx| cx.quit()),
            );
        }
        if self.req.kind != Kind::Hello {
            let mut ok = Button::new("approve", self.req.ok.clone())
                .key_stop()
                .variant(ButtonVariant::Primary)
                .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.accept(cx)));
            if self.req.kind == Kind::Warning {
                ok = ok.track_focus(&self.default);
            }
            buttons = buttons.child(ok);
        }
        // 32 logical pixels = 40 device pixels at 125% DPI. Leave room for larger fonts.
        let caption = px(32.).max(theme::fs_14() * 1.6);
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::surface())
            .when(crate::plugins::glass::enabled(), |d| {
                d.bg(crate::plugins::glass::frost())
            })
            .text_color(theme::text())
            .font(theme::ui_font_at(theme::fw_text()))
            .text_size(theme::fs_14())
            .track_focus(&self.scope)
            .on_key_down(cx.listener(
                |_, e: &KeyDownEvent, w, cx| match e.keystroke.key.as_str() {
                    "escape" => cx.quit(),
                    "tab" => {
                        if e.keystroke.modifiers.shift {
                            w.focus_prev(cx);
                        } else {
                            w.focus_next(cx);
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                },
            ))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(caption)
                    .bg(theme::card())
                    .when(crate::plugins::glass::enabled(), |d| {
                        d.bg(crate::plugins::glass::frost())
                    })
                    .border_b_1()
                    .border_color(theme::line())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_size(theme::fs_14())
                    .child(
                        div()
                            .id("profile-drag")
                            .caption_area(gpui::WindowControlArea::Drag)
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .pl(px(15.))
                            .overflow_hidden()
                            .child(self.req.title.clone()),
                    )
                    .child(
                        crate::components::IconButton::new(
                            "close-profile",
                            crate::assets::Icon::Close,
                            rust_i18n::t!("props.close").into_owned(),
                        )
                        .quiet()
                        .danger(true)
                        .key_stop()
                        .on_click(|_, _, cx| cx.quit())
                        .into_div_with_glyph(Some(
                            gpui::svg()
                                .path(crate::assets::Icon::Close.path())
                                .size(px(22.))
                                .text_color(theme::text())
                                .id("profile-close-icon")
                                .group_hover("icon-button-close-profile", |s| {
                                    s.text_color(theme::danger())
                                })
                                .into_any_element(),
                        ))
                        .w(px(44.))
                        .h_full(),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .child(crate::scrollbar::scrollbar(
                        self.scroll.clone(),
                        self.drag.clone(),
                    )),
            );
        root.children(crate::chrome::resize_frame(w))
            .when(self.req.kind != Kind::Hello, |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(theme::s_8())
                        .p(theme::s_12())
                        .bg(theme::card())
                        .border_t_1()
                        .border_color(theme::line())
                        .when(self.req.choices.is_some(), |d| {
                            d.child(
                                div()
                                    .text_size(theme::fs_12())
                                    .child(self.req.message.clone()),
                            )
                        })
                        .child(buttons),
                )
            })
    }
}
