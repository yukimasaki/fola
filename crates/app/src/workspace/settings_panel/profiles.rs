// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI owns the profile page and editor. The helper keeps authentication and disk writes.
use super::{OpenSettings, SettingsPanel, Workspace, registry::PageId, rows};

use crate::{
    assets::Icon,
    components::{Button, ButtonVariant, Dialog, DialogButtons, DialogWidth, Switch, error_line},
    net_dialog::{field, label},
    platform::paths::profile_id,
    plugins::profiles::{self as backend, Catalog, Item, Reply},
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::Focusable;
include!("mask_cards.rs");
use gpui::{AnyElement, ClickEvent, Context, Entity, FocusHandle, Window, div, prelude::*, rgb};

#[derive(Default)]
pub(super) struct State {
    draft: Option<MaskEdit>,
    catalog: Option<Catalog>,
    expanded: String,
    busy: bool,
    error: Option<String>,
    pub(super) edit: Option<Editor>,
    pub(super) switch_prompt: Option<Entity<backend::SwitchPrompt>>,
}

impl State {
    pub(super) fn reload(&mut self) {
        self.draft=None;
        self.catalog = if profile_id() == "guest" {
            None
        } else {
            backend::snapshot().ok()
        };
    }
}

pub(super) struct Editor {
    data: Item,
    focus: FocusHandle,
    name: Entity<TextInput>,
    icon: Entity<TextInput>,
    color: Entity<TextInput>,
    apps: Entity<TextInput>,
    idle: Entity<TextInput>,
    secret: Entity<TextInput>,
    repeat: Entity<TextInput>,
    scroll: gpui::ScrollHandle,
    drag: crate::scrollbar::ScrollbarDrag,
    presentation: bool,
    mask_user: bool,
    folder: Entity<TextInput>,
    security: bool,
    show_shared: bool,
    listing: Option<gpui::Task<()>>,
    running: Option<Vec<String>>,
    tx: flume::Sender<Vec<u8>>,
    _events: Vec<gpui::Subscription>,
}

impl Workspace {
    pub(crate) fn open_profile_settings(
        &mut self,
        add: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() || !crate::plugins::PROFILES.active(cx) {
            return;
        }
        self.open_settings(&OpenSettings, window, cx);
        if let Some(page) = &self.pages.settings {
            page.panel.update(cx, |panel, cx| {
                panel.show_category(PageId::Profiles.ix(), cx);
                if add {
                    panel.profile_action("add", String::new(), -1, window, cx);
                }
            });
        }
    }
}

impl SettingsPanel {
    fn choose_profile_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::plugins::picker::{Command, Request};
        let parent = window.window_handle();
        self.profiles.busy = true;
        self.profiles.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (req, rx) = Request::profile_import();
            let result=crate::pick_file::local(parent,req,rx,cx).await;
            let _ = parent.update(cx, |_, win, cx| {
                let _ = this.update(cx, |panel, cx| {
                    panel.profiles.busy = false;
                    match result {
                        Some(Command::Choose(_, path, _)) => {
                            panel.profile_action("import-file", path, -1, win, cx)
                        }
                        Some(Command::Native(_)) => {
                            panel.profile_action("import-native", String::new(), -1, win, cx)
                        }
                        _ => cx.notify(),
                    }
                });
            });
        })
        .detach();
    }

    fn profile_action(
        &mut self,
        action: &'static str,
        id: String,
        display: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles.busy
            || self.profiles.edit.is_some()
            || !crate::plugins::PROFILES.active(cx)
        {
            return;
        }
        if action == "import" {
            self.choose_profile_archive(window, cx);
            return;
        }
        let action = if action == "import-native" {
            "import"
        } else {
            action
        };
        if action == "more" {
            self.profiles.expanded = if self.profiles.expanded == id {
                String::new()
            } else {
                id
            };
            cx.notify();
            return;
        }
        self.profiles.busy = true;
        self.profiles.error = None;
        cx.notify();
        let security_tab = action == "edit-security";
        let action = if security_tab { "edit" } else { action };
        let rx = backend::request(
            action,
            id,
            display,
            &mut self.profiles.switch_prompt,
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(reply) = rx.recv_async().await {
                let done = matches!(reply, Reply::Done(_));
                if this
                    .update_in(cx, |panel, window, cx| {
                        let state = &mut panel.profiles;
                        state.busy = false;
                        match reply {
                            Reply::Ready(item, tx) => {
                                if panel.category != PageId::Profiles.ix()
                                    || !panel.search.query(cx).is_empty()
                                    || !crate::plugins::PROFILES.active(cx)
                                {
                                    return;
                                }
                                let focus = cx.focus_handle();
                                let mut events = Vec::new();
                                let mut input = |text: String, masked: bool| {
                                    let field = cx.new(|cx| {
                                        let mut f = TextInput::new("", cx);
                                        f.set_masked(masked, cx);
                                        f.set_text(text, cx);
                                        f
                                    });
                                    events.push(cx.subscribe_in(
                                        &field,
                                        window,
                                        |panel, _, e, window, cx| match e {
                                            InputEvent::Cancel => panel.cancel_profile(window, cx),
                                            InputEvent::Confirm => panel.save_profile(cx),
                                            _ => {}
                                        },
                                    ));
                                    field
                                };
                                let editor = Editor {
                                    name: input(item.name.clone(), false),
                                    icon: input(item.icon.clone(), false),
                                    apps: input(item.apps.clone(), false),
                                    color: input(format!("#{:06X}", item.color), false),
                                    idle: input(item.idle.to_string(), false),
                                    secret: input(String::new(), true),
                                    repeat: input(String::new(), true),
                                    focus,
                                    data: item,
                                    tx,
                                    presentation:false,
                                    mask_user:true,
                                    folder:input(String::new(),false),
                                    security: security_tab,
                                    show_shared: false,
                                    listing: None,
                                    running: None,
                                    _events: events,
                                    scroll: gpui::ScrollHandle::new(),
                                    drag: Default::default(),
                                };
                                let mut editor = editor;
                                editor
                                    ._events
                                    .push(cx.observe(&editor.color, |_, _, cx| cx.notify()));
                                editor
                                    ._events
                                    .push(cx.observe(&editor.apps, |_, _, cx| cx.notify()));
                                window.focus(&editor.name.focus_handle(cx), cx);
                                state.edit = Some(editor);
                            }
                            Reply::Invalid(msg) => state.error = Some(msg),
                            Reply::Done(code) => {
                                if state.edit.take().is_some() {
                                    window.focus(&panel.focus, cx);
                                }
                                state.reload();
                                if code != 0 && code != 2 {
                                    state.error =
                                        Some(rust_i18n::t!("profile.busy").into_owned().into());
                                }
                                window.refresh();
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn cancel_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.profiles.busy && self.profiles.edit.take().is_some() {
            self.profiles.busy = true; // the helper releases its mutex on EOF
            self.profiles.error = None;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn save_profile(&mut self, cx: &mut Context<Self>) {
        if self.profiles.busy {
            return;
        }
        let Some(e) = &self.profiles.edit else { return };
        let result = e.submission(cx).and_then(|msg| {
            e.tx.try_send(msg)
                .map_err(|_| rust_i18n::t!("profile.connect").into_owned())
        });
        self.profiles.busy = result.is_ok();
        self.profiles.error = result.err();
        cx.notify();
    }

    pub(super) fn profile_cards(&self, section: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let state = &self.profiles;
        let title = div();
        let mut result = Vec::new();
        let enabled = crate::plugins::PROFILES.active(cx);
        let command =
            |action: &'static str, name: String, key: &str, index: usize, primary: bool| {
                let key = key.to_owned();
                let selector = format!("profile-{action}-{index}");
                Button::new((action, index), name)
                    .selector(selector)
                    .in_row()
                    .key_stop()
                    .variant(if primary {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Standard
                    })
                    .disabled(state.busy)
                    .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                        panel.profile_action(
                            if section == 2 && action == "edit" {
                                "edit-security"
                            } else {
                                action
                            },
                            key.clone(),
                            index as i32,
                            window,
                            cx,
                        );
                    }))
            };
        let bar = || div().flex().items_center().flex_wrap().gap(theme::s_8());
        let note = |s: String| {
            div()
                .text_size(theme::fs_13())
                .text_color(theme::text_muted())
                .child(s)
                .into_any_element()
        };
        let head = bar().justify_between().pb(theme::s_8()).child(title);
        if section != 0 && (!enabled || profile_id() == "guest" || state.catalog.is_none()) {
            return result;
        }
        if !enabled || profile_id() == "guest" {
            result.push(head.into_any_element());
            result.push(note(if !enabled {
                rust_i18n::t!("profile.enable").into_owned()
            } else {
                rust_i18n::t!("profile.guest_readonly").into_owned()
            }));
            return result;
        }
        if section == 0 {
            result.push(
                head.child(command(
                    "add",
                    rust_i18n::t!("profile.add").into_owned(),
                    "",
                    0,
                    true,
                ))
                .into_any_element(),
            );
            if let Some(msg) = &state.error {
                result.push(error_line(msg.clone()).into_any_element());
            }
        }
        let Some(cat) = &state.catalog else {
            result.push(note(rust_i18n::t!("profile.load").into_owned()));
            return result;
        };
        let mut cards = Vec::new();
        for (i, p) in cat.items.iter().enumerate() {
            let current = p.id == profile_id();
            let default = cat.default == p.id;
            let expanded = section == 0 && state.expanded == p.id;
            let mut tags = Vec::new();
            if current {
                tags.push(rust_i18n::t!("profile.active").into_owned());
            }
            if default {
                tags.push(rust_i18n::t!("profile.default").into_owned());
            }
            if p.auth != 0 {
                tags.push(rust_i18n::t!("profile.protected").into_owned());
            }
            let mut controls = bar();
            if section == 0 && !current {
                controls = controls.child(command(
                    "switch",
                    rust_i18n::t!("profile.switch").into_owned(),
                    &p.id,
                    i,
                    false,
                ));
            }
            if section == 3 {
                controls = controls.child(command(
                    "export",
                    rust_i18n::t!("profile.export").into_owned(),
                    &p.id,
                    i,
                    false,
                ));
            } else {
                controls = controls
                    .child(command(
                        "edit",
                        rust_i18n::t!("profile.edit").into_owned(),
                        &p.id,
                        i,
                        false,
                    ))
                    .when(section == 0, |v| {
                        v.child(command(
                            "more",
                            if expanded {
                                rust_i18n::t!("profile.close").into_owned()
                            } else {
                                rust_i18n::t!("profile.more").into_owned()
                            },
                            &p.id,
                            i,
                            false,
                        ))
                    });
            }
            let name = format!("{} {}", p.icon, p.name).trim().to_owned();
            let main = bar()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s_12())
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .flex_none()
                                .rounded(theme::R_FULL)
                                .size(theme::scaled_px(12.))
                                .bg(rgb(p.color)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(theme::s_4())
                                .child(div().truncate().child(name))
                                .when(!tags.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(theme::fs_12())
                                            .text_color(if current {
                                                theme::signal()
                                            } else {
                                                theme::text_muted()
                                            })
                                            .child(tags.join("  ·  ")),
                                    )
                                }),
                        ),
                )
                .child(controls);
            let mut card = div()
                .id(("profile-card", i))
                .debug_selector(move || format!("profile-card-{i}"))
                .flex()
                .flex_col()
                .px(theme::s_16())
                .py(theme::s_12())
                .gap(theme::s_12())
                .child(main);
            if expanded {
                let mut more = bar();
                for (act, caption) in [
                    ("separate", rust_i18n::t!("profile.window").into_owned()),
                    ("default", rust_i18n::t!("profile.set_default").into_owned()),
                    ("shortcut", rust_i18n::t!("profile.shortcut").into_owned()),
                    ("duplicate", rust_i18n::t!("profile.duplicate").into_owned()),
                    ("export", rust_i18n::t!("profile.export").into_owned()),
                    ("delete", rust_i18n::t!("profile.delete").into_owned()),
                ] {
                    if (act == "default" && default)
                        || (act == "delete" && (default || current || p.id == "main"))
                    {
                        continue;
                    }
                    more = more.child(command(act, caption, &p.id, i, false));
                }
                card = card.child(more);
            }
            cards.push(card.into_any_element());
        }
        result.push(rows::group(None, cards));
        if matches!(section, 1 | 2) {
            return result;
        }
        if section == 3 {
            let backup = rows::card(
                Icon::Folder,
                rust_i18n::t!("profile.backup").into_owned(),
                None,
                bar()
                    .child(command(
                        "backup",
                        rust_i18n::t!("profile.save_all").into_owned(),
                        "",
                        0,
                        false,
                    ))
                    .child(command(
                        "import",
                        rust_i18n::t!("profile.restore").into_owned(),
                        "",
                        0,
                        false,
                    ))
                    .into_any_element(),
            );
            result.push(rows::group(None, vec![backup]));
            return result;
        }
        let mut modes = bar();
        for (i, name) in [
            rust_i18n::t!("profile.both").into_owned(),
            rust_i18n::t!("profile.color_only").into_owned(),
            rust_i18n::t!("profile.integrated").into_owned(),
            rust_i18n::t!("profile.hidden").into_owned(),
        ]
        .into_iter()
        .enumerate()
        {
            modes = modes.child(command("display", name, "", i, cat.display == i as i32));
        }
        result.push(rows::group(
            Some(rust_i18n::t!("profile.display").into_owned().into()),
            vec![
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    .p(theme::s_16())
                    .child(rust_i18n::t!("profile.indicator").into_owned())
                    .child(modes)
                    .child(note(rust_i18n::t!("profile.auto_hide").into_owned()))
                    .into_any_element(),
            ],
        ));
        let mut actions = vec![rows::card(
            Icon::Folder,
            rust_i18n::t!("profile.guest_mode").into_owned(),
            Some(rust_i18n::t!("profile.guest_desc").into_owned().into()),
            command(
                "guest",
                rust_i18n::t!("profile.open").into_owned(),
                "",
                0,
                false,
            )
            .into_any_element(),
        )];
        if cat
            .items
            .iter()
            .any(|p| p.id == profile_id() && p.auth != 0)
        {
            actions.push(rows::card(
                Icon::Settings,
                rust_i18n::t!("profile.lock_current").into_owned(),
                None,
                command(
                    "lock",
                    rust_i18n::t!("profile.lock").into_owned(),
                    "",
                    0,
                    false,
                )
                .into_any_element(),
            ));
        }
        result.push(rows::group(None, actions));
        result
    }

    fn list_profile_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &mut self.profiles.edit else {
            return;
        };
        window.focus(&e.focus, cx);
        e.scroll.set_offset(Default::default());
        if e.listing.take().is_none() {
            let scan = cx
                .background_executor()
                .spawn(async { crate::plugins::picker::native::running_apps() });
            e.listing = Some(cx.spawn(async move |this, cx| {
                let names = scan.await;
                let _ = this.update(cx, |panel, cx| {
                    if let Some(e) = &mut panel.profiles.edit {
                        e.running = Some(names);
                        cx.notify();
                    }
                });
            }));
        } else {
            e.running = None;
        }
        cx.notify();
    }

    pub(super) fn profile_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let e = self.profiles.edit.as_ref()?;
        let data = &e.data;
        let section = || div().flex().flex_col().gap(theme::s_12());
        let row = || div().flex().flex_wrap().items_center().gap(theme::s_8());
        let field_box = |name: String, input: &Entity<TextInput>| {
            div()
                .flex()
                .flex_col()
                .gap(theme::s_4())
                .child(label(name))
                .child(field(input, window, cx))
        };
        let hint = |s: String| {
            div()
                .text_size(theme::fs_12())
                .text_color(theme::text_muted())
                .child(s)
        };
        let toggle = |id: &'static str, title: String, on: bool, change: fn(&mut Item, bool)| {
            let handle = cx.entity().downgrade();
            row().justify_between().child(title.clone()).child(
                Switch::new(id, on)
                    .label(title)
                    .on_toggle(move |value, _, cx| {
                        let _ = handle.update(cx, |panel, cx| {
                            if let Some(e) = &mut panel.profiles.edit {
                                change(&mut e.data, value);
                                cx.notify();
                            }
                        });
                    }),
            )
        };
        let btn = |id: &'static str, title: String, active: bool| {
            Button::new(id, title)
                .selector(id)
                .in_row()
                .variant(if active {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Standard
                })
        };
        let mut tabs = row();
        for (name, id, security) in [
            (
                rust_i18n::t!("profile.basic").into_owned(),
                "profile-general",
                false,
            ),
            (
                rust_i18n::t!("profile.security").into_owned(),
                "profile-locks",
                true,
            ),
        ] {
            tabs = tabs.child(btn(id, name, e.security == security).on_click(cx.listener(
                move |p, _: &ClickEvent, w, cx| {
                    if let Some(e) = &mut p.profiles.edit {
                        e.security = security;
                        e.listing = None;
                        e.running = None;
                        e.scroll.set_offset(Default::default());
                        w.focus(&e.focus, cx);
                        cx.notify();
                    }
                },
            )));
        }
        let mut body = section();
        if !e.security && data.id.is_empty() {
            let mut templates=row();
            for (on,id,title) in [(false,"profile-standard",rust_i18n::t!("profile.standard")),(true,"profile-presentation",rust_i18n::t!("profile.presentation"))] {
                templates=templates.child(btn(id,title.into_owned(),on==e.presentation).on_click(cx.listener(move |p,_:&ClickEvent,_,cx|{
                    if let Some(e)=&mut p.profiles.edit {
                        e.presentation=on;
                        e.data.independent=on;
                        e.data.tint=on;
                        let default=rust_i18n::t!("profile.presentation").into_owned();
                        if e.name.read(cx).text().is_empty() || e.name.read(cx).text()==default {
                            e.name.update(cx,|f,cx|f.set_text(if on {default}else{String::new()},cx));
                        }
                        cx.notify();
                    }
                })));
            }
            tabs=tabs.justify_between().child(templates);
            if e.presentation {
                let dest=e.folder.clone();
                let handle=cx.entity().downgrade();
                let text=rust_i18n::t!("profile.mask_user").into_owned();
                body=body.child(hint(rust_i18n::t!("profile.presentation_info").into_owned()))
                    .child(row().child(field_box(rust_i18n::t!("profile.demo_folder").into_owned(),&e.folder).flex_1().min_w_0())
                        .child(btn("profile-pick-demo","…".into(),false).on_click(move |_,win,cx|{
                            let dest=dest.clone();
                            crate::pick_file::folders(win,false,rust_i18n::t!("profile.demo_folder").into_owned(),cx,move|paths,cx|{
                                if let Some(path)=paths.first(){
                                    dest.update(cx,|input,cx|input.set_text(path.to_string_lossy().into_owned(),cx));
                                }
                            });
                        })))
                    .child(row().justify_between().child(text.clone()).child(Switch::new("profile-user-mask",e.mask_user).label(text).on_toggle(move |v,_,cx|{
                        let _=handle.update(cx,|p,cx|{if let Some(e)=&mut p.profiles.edit{e.mask_user=v;cx.notify();}});
                    })));
            }
        }
        if !e.security {
            body = body.child(
                row()
                    .child(
                        field_box(rust_i18n::t!("profile.name").into_owned(), &e.name)
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(
                        field_box(rust_i18n::t!("profile.icon").into_owned(), &e.icon)
                            .w(theme::scaled_px(104.)),
                    ),
            );
            let mut colors = row();
            for (i, color) in [
                0x367ad8u32,
                0x168268,
                0x12a9ba,
                0x7955c7,
                0xc4497b,
                0xc74936,
                0xe29122,
                0x687789,
            ]
            .into_iter()
            .enumerate()
            {
                let code = format!("#{color:06X}");
                let input = e.color.clone();
                colors = colors.child(
                    div()
                        .id(("profile-color", i))
                        .cursor_pointer()
                        .size(theme::s_24())
                        .rounded(theme::R_FULL)
                        .bg(rgb(color))
                        .when(
                            e.color.read(cx).text().trim().eq_ignore_ascii_case(&code),
                            |d| d.border_2().border_color(theme::text()),
                        )
                        .hover(|d| d.border_2().border_color(theme::text()))
                        .on_click(move |_, _, cx| {
                            input.update(cx, |f, cx| f.set_text(code.clone(), cx))
                        }),
                );
            }
            body = body
                .child(
                    row()
                        .child(
                            field_box(rust_i18n::t!("profile.color").into_owned(), &e.color)
                                .w(theme::scaled_px(112.)),
                        )
                        .child(colors),
                )
                .child(toggle(
                    "profile-tint",
                    rust_i18n::t!("profile.tint").into_owned(),
                    data.tint,
                    |p, b| p.tint = b,
                ));
            if data.id != "main" && !e.presentation {
                body = body
                    .child(toggle(
                        "profile-inherit",
                        rust_i18n::t!("profile.use_main").into_owned(),
                        !data.independent,
                        |p, b| p.independent = !b,
                    ))
                    .child(hint(rust_i18n::t!("profile.inherit").into_owned()))
                    .child(
                        row().child(
                            btn(
                                "profile-details",
                                rust_i18n::t!("profile.details").into_owned(),
                                e.show_shared,
                            )
                            .on_click(cx.listener(
                                |p, _: &ClickEvent, _, cx| {
                                    if let Some(e) = &mut p.profiles.edit {
                                        e.show_shared = !e.show_shared;
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                    );
                if e.show_shared {
                    body = body.child(hint(rust_i18n::t!("profile.shared_list").into_owned()));
                }
            }
            let choosing = e.listing.is_some();
            if choosing {
                body = section();
            }
            let title = if choosing {
                rust_i18n::t!("profile.done")
            } else {
                rust_i18n::t!("profile.add_app")
            };
            body = body
                .child(
                    row()
                        .justify_between()
                        .child(label(rust_i18n::t!("profile.apps").into_owned()))
                        .child(
                            btn("profile-app-list", title.into_owned(), choosing).on_click(
                                cx.listener(|p, _: &ClickEvent, w, cx| p.list_profile_apps(w, cx)),
                            ),
                        ),
                )
                .child(hint(rust_i18n::t!("profile.apps_hint").into_owned()))
                .child(field(&e.apps, window, cx));
            if choosing {
                if let Some(names) = &e.running {
                    let mut choices = row();
                    let mut count = 0;
                    for (i, name) in names.iter().enumerate() {
                        if self.profiles.catalog.as_ref().is_some_and(|cat| {
                            cat.items.iter().any(|p| {
                                p.id != data.id && crate::plugins::picker::excluded(name, &p.apps)
                            })
                        }) {
                            continue;
                        }
                        count += 1;
                        let name = name.clone();
                        let selected =
                            crate::plugins::picker::excluded(&name, e.apps.read(cx).text());
                        choices = choices.child(
                            Button::new(("profile-app", i), name.clone())
                                .selector(format!("profile-app-{i}"))
                                .in_row()
                                .key_stop()
                                .variant(if selected {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Standard
                                })
                                .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                                    if let Some(e) = &panel.profiles.edit {
                                        e.apps.update(cx, |field, cx| {
                                            let next = toggle_app(field.text(), &name);
                                            field.set_text(next, cx);
                                        });
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    body = body
                        .child(hint(if count == 0 {
                            rust_i18n::t!("profile.no_apps").into_owned()
                        } else {
                            rust_i18n::t!("profile.running_apps").into_owned()
                        }))
                        .child(choices);
                } else {
                    body = body.child(hint(rust_i18n::t!("home.loading").into_owned()));
                }
            } else {
                body = body.child(hint(format!(
                    "{}  EXCEL.EXE; notepad.exe",
                    rust_i18n::t!("profile.sample")
                )));
            }
        } else {
            let mut methods = row();
            for (i, (id, name)) in [
                ("profile-none", rust_i18n::t!("profile.none").into_owned()),
                ("profile-pin", "PIN".to_owned()),
                (
                    "profile-pass",
                    rust_i18n::t!("profile.password").into_owned(),
                ),
                ("profile-hello", "Windows Hello".to_owned()),
            ]
            .into_iter()
            .enumerate()
            {
                methods = methods.child(btn(id, name, data.auth == i as i32).on_click(
                    cx.listener(move |p, _: &ClickEvent, _, cx| {
                        if let Some(e) = &mut p.profiles.edit {
                            e.data.auth = i as i32;
                            for f in [&e.secret, &e.repeat] {
                                f.update(cx, |v, cx| v.set_text("", cx));
                            }
                            cx.notify();
                        }
                    }),
                ));
            }
            body = body.child(methods);
            if matches!(data.auth, 1 | 2) {
                body = body
                    .child(
                        row()
                            .child(
                                field_box(rust_i18n::t!("profile.secret").into_owned(), &e.secret)
                                    .min_w_0()
                                    .flex_1(),
                            )
                            .child(
                                field_box(rust_i18n::t!("profile.repeat").into_owned(), &e.repeat)
                                    .min_w_0()
                                    .flex_1(),
                            ),
                    )
                    .child(hint(rust_i18n::t!("profile.requirements").into_owned()));
            }
            if data.auth != 0 {
                body = body
                    .child(toggle(
                        "profile-startup-auth",
                        rust_i18n::t!("profile.startup_auth").into_owned(),
                        data.require_startup,
                        |p, b| p.require_startup = b,
                    ))
                    .when(!data.require_startup, |d| {
                        d.child(hint(rust_i18n::t!("profile.resume_hint").into_owned()))
                    })
                    .child(toggle(
                        "profile-switch-lock",
                        rust_i18n::t!("profile.switch_lock").into_owned(),
                        data.lock_switch,
                        |p, b| p.lock_switch = b,
                    ))
                    .child(toggle(
                        "profile-windows-lock",
                        rust_i18n::t!("profile.windows_lock").into_owned(),
                        data.lock_windows,
                        |p, b| p.lock_windows = b,
                    ))
                    .child(
                        row()
                            .justify_between()
                            .child(rust_i18n::t!("profile.idle").into_owned())
                            .child(field(&e.idle, window, cx).w(theme::scaled_px(86.))),
                    )
                    .child(hint(rust_i18n::t!("profile.verify_actions").into_owned()))
                    .child(toggle(
                        "profile-copy-auth",
                        rust_i18n::t!("profile.verify_copy").into_owned(),
                        data.require_copy,
                        |p, b| p.require_copy = b,
                    ))
                    .child(toggle(
                        "profile-export-auth",
                        rust_i18n::t!("profile.verify_export").into_owned(),
                        data.require_export,
                        |p, b| p.require_export = b,
                    ))
                    .child(toggle(
                        "profile-delete-auth",
                        rust_i18n::t!("profile.verify_delete").into_owned(),
                        data.require_delete,
                        |p, b| p.require_delete = b,
                    ))
                    .child(toggle(
                        "profile-reveal-auth",
                        rust_i18n::t!("profile.verify_reveal").into_owned(),
                        data.require_reveal,
                        |p, b| p.require_reveal = b,
                    ))
                    .child(toggle(
                        "profile-hidden-auth",
                        rust_i18n::t!("profile.verify_hidden").into_owned(),
                        data.require_hidden,
                        |p, b| p.require_hidden = b,
                    ));
            }
            body = body.child(hint(rust_i18n::t!("profile.protection").into_owned()));
        }
        let busy = self.profiles.busy;
        // The settings paper can be considerably smaller than the window with
        // multiple tab rows. Keep the header and both buttons outside the scroll area.
        let body_height = (self.scroll.bounds().size.height - theme::scaled_px(220.))
            .max(theme::scaled_px(80.))
            .min(window.viewport_size().height * 0.50);
        let mut dialog = Dialog::new(
            "profile-editor",
            if data.id.is_empty() {
                rust_i18n::t!("profile.add_title").into_owned()
            } else {
                rust_i18n::t!("profile.edit_title").into_owned()
            },
        )
        .width(DialogWidth::Form)
        .focus_scope(&e.focus)
        .on_dismiss(cx.listener(|panel, _: &gpui::MouseDownEvent, window, cx| {
            panel.cancel_profile(window, cx)
        }))
        .child(tabs)
        .child(
            div()
                .relative()
                .min_h_0()
                .child(
                    div()
                        .id("profile-scroll")
                        .max_h(body_height)
                        .overflow_y_scroll()
                        .track_scroll(&e.scroll)
                        .child(body.pr(theme::s_12())),
                )
                .child(crate::scrollbar::scrollbar(
                    e.scroll.clone(),
                    e.drag.clone(),
                )),
        );
        if let Some(msg) = &self.profiles.error {
            dialog = dialog.child(error_line(msg.clone()));
        }
        Some(
            dialog
                .buttons(DialogButtons::new(
                    Button::new(
                        "profile-cancel",
                        rust_i18n::t!("profile.cancel").into_owned(),
                    )
                    .selector("profile-cancel")
                    .disabled(busy)
                    .on_click(cx.listener(|p, _: &ClickEvent, w, cx| p.cancel_profile(w, cx))),
                    Button::new("profile-save", rust_i18n::t!("profile.save").into_owned())
                        .selector("profile-save")
                        .disabled(busy)
                        .on_click(cx.listener(|p, _: &ClickEvent, _, cx| p.save_profile(cx))),
                ))
                .into_any_element(),
        )
    }
}

fn toggle_app(list: &str, name: &str) -> String {
    let mut items: Vec<_> = list
        .split([';', ',', '、', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if crate::plugins::picker::excluded(name, list) {
        items.retain(|item| !crate::plugins::picker::excluded(name, item));
    } else {
        items.push(name);
    }
    items.join("; ")
}

#[test]
fn profile_app_selection_preserves_manual_entries() {
    assert_eq!(toggle_app("EXCEL; notes.exe", "excel.exe"), "notes.exe");
    assert_eq!(
        toggle_app("one.exe、two, ", "three.exe"),
        "one.exe; two; three.exe"
    );
    assert_eq!(toggle_app("App.exe; app", "app.exe"), "");
}

impl Editor {
    fn submission(&self, cx: &gpui::App) -> Result<Vec<u8>, String> {
        let mut data = self.data.clone();
        data.name = self.name.read(cx).text().trim().to_owned();
        data.icon = self.icon.read(cx).text().trim().to_owned();
        data.apps = self.apps.read(cx).text().trim().to_owned();
        let color = self.color.read(cx).text().trim().trim_start_matches('#');
        if color.len() != 6 || !color.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(rust_i18n::t!("profile.color_error").into_owned());
        }
        data.color = u32::from_str_radix(color, 16)
            .map_err(|_| rust_i18n::t!("profile.color_error").into_owned())?;
        data.idle = self
            .idle
            .read(cx)
            .text()
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|v| (0..=1440).contains(v))
            .ok_or(rust_i18n::t!("profile.idle_error").into_owned())?;
        serde_json::to_vec(&serde_json::json!({"Presentation":self.presentation,"MaskUser":self.mask_user,"Folder":self.folder.read(cx).text(),"Data":data,"Secret":self.secret.read(cx).text(),"Repeat":self.repeat.read(cx).text()})).map_err(|_|rust_i18n::t!("profile.connect").into_owned())
    }
}
