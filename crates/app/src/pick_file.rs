// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Internal open dialogs. A cancelled selection must never reopen the native picker.
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(windows)]
use crate::plugins::picker::{Command, Request};
use gpui::{Context, Window};

use crate::shell::{PickRequest, Shell, window_ref};

pub(crate) fn pick_file<T: 'static>(
    shell: &Arc<dyn Shell>,
    request: PickRequest,
    window: &Window,
    cx: &Context<T>,
    picked: impl FnOnce(&mut T, PathBuf, &mut Context<T>) + 'static,
) {
    let shell = Arc::clone(shell);
    let owner = window_ref(window);
    let parent = window.window_handle();
    cx.spawn(async move |this, cx| {
        if let Some(path) = choose_one(shell, request, parent, owner, cx).await {
            let _ = this.update(cx, |this, cx| picked(this, path, cx));
        }
    })
    .detach();
}

#[cfg(windows)]
pub(crate) async fn local(
    parent: gpui::AnyWindowHandle,
    req: Request,
    rx: flume::Receiver<Command>,
    cx: &mut gpui::AsyncApp,
) -> Option<Command> {
    use crate::workspace::{Workspace, picker};
    let source = parent
        .update(cx, |_, win, _| crate::dialog_window::Parent::here(win))
        .ok()?;
    let opened = cx.update(|cx| {
        if picker::is_picker(parent.window_id()) {
            return None;
        }
        let host = parent.downcast::<Workspace>().or_else(|| {
            cx.windows()
                .into_iter()
                .filter(|h| !picker::is_picker(h.window_id()))
                .find_map(|h| h.downcast::<Workspace>())
        })?;
        let services = host.read_with(cx, |ws, _| ws.services.clone()).ok()?;
        crate::app_windows::open_picker_for(cx, &services, req, Some(source))
    });
    let Some(handle) = opened else {
        return Some(Command::Native(0));
    };
    // Take exactly one reply. Dropping a Request can also send a fallback.
    let result = rx.recv_async().await.ok();
    let active = handle
        .update(cx, |_, win, _| {
            let active = win.is_window_active();
            win.remove_window();
            active
        })
        .unwrap_or(false);
    if active {
        let _ = parent.update(cx, |_, win, _| win.activate_window());
    }
    result
}

pub(crate) async fn choose_one(
    shell: Arc<dyn Shell>,
    request: PickRequest,
    parent: gpui::AnyWindowHandle,
    owner: Option<crate::shell::WindowRef>,
    cx: &mut gpui::AsyncApp,
) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let (req, rx) = Request::local(&request, false);
        match local(parent, req, rx, cx).await {
            Some(Command::Choose(_, path, _)) => return Some(path.into()),
            Some(Command::Native(_)) => {}
            _ => return None,
        }
    }
    #[cfg(not(windows))]
    let _ = (parent, cx);
    let (tx, rx) = flume::bounded(1);
    crate::platform::spawn_thread("pick-file", move || {
        let _ = tx.send(shell.pick_file(&request, owner));
    });
    match rx.recv_async().await.ok()? {
        Ok(path) => path,
        Err(err) => {
            log::warn!("file dialog failed: {err}");
            None
        }
    }
}

pub(crate) fn folders(
    window: &Window,
    multiple: bool,
    title: String,
    cx: &mut gpui::App,
    chosen: impl FnOnce(Vec<PathBuf>, &mut gpui::App) + 'static,
) {
    #[cfg(windows)]
    let parent = window.window_handle();
    #[cfg(not(windows))]
    let _ = window;
    cx.spawn(async move |cx| {
        #[cfg(windows)]
        {
            let (req, rx) = Request::local(
                &PickRequest {
                    folders: true,
                    title: title.clone(),
                    ..Default::default()
                },
                multiple,
            );
            match local(parent, req, rx, cx).await {
                Some(Command::Folders(paths)) => return cx.update(|cx| chosen(paths, cx)),
                Some(Command::Choose(_, path, _)) => {
                    return cx.update(|cx| chosen(vec![path.into()], cx));
                }
                Some(Command::Native(_)) => {}
                _ => return,
            }
        }
        let paths = cx.update(|cx| {
            cx.prompt_for_paths(gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple,
                prompt: Some(title.into()),
            })
        });
        if let Ok(Ok(Some(paths))) = paths.await {
            cx.update(|cx| chosen(paths, cx));
        }
    })
    .detach();
}
