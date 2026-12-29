// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::{DRAG_ROOT, Explorer, MenuMeasure, SettingsStore};
use crate::explorer::{dnd::DropPlace, drop_policy::Role};
use gpui::{App, Bounds, Context, Pixels, Window, point};
use std::path::Path;

impl Explorer {
    pub(crate) fn drag_menu_shows(&self, folder: &Path) -> bool {
        self.quick_look
            .folders
            .as_ref()
            .is_some_and(|c| c.root == DRAG_ROOT && c.source == folder)
    }

    pub(crate) fn allows_drag_menu(&self, cx: &App) -> bool {
        self.picker.is_none()
            && !self.hover_pinned()
            && self.renaming.is_none()
            && self.context_menu.open.is_none()
            && !self.confirm_dialog.is_open()
            && (!self.quick_look.open || self.quick_look.hover.visible.is_some())
            && crate::plugins::HOVER.active(cx)
            && SettingsStore::try_global(cx).is_some_and(|s| {
                let s = &s.read(cx).settings;
                s.hover_enabled && s.hover_folders
            })
    }

    pub(super) fn menu_target(
        path: &Path,
        depth: usize,
        title: bool,
        origin: gpui::EntityId,
        cx: &Context<Self>,
    ) -> DropPlace {
        let role = if title { Role::Levels } else { Role::ListRow };
        DropPlace::folder(path, role, Self::drop_tab(cx)).popup(depth, origin)
    }

    pub(in crate::explorer) fn start_menu_drag(&mut self, cx: &mut Context<Self>) {
        self.cancel_hover_timer();
        if self.quick_look.hover.visible.is_some() {
            self.close_quick_look(cx);
        }
        if let Some(c) = self.quick_look.folders.as_mut() {
            c.root = DRAG_ROOT;
            c.delay = None;
            c.close = None;
            c.pointed = None;
            cx.notify();
        }
    }

    pub(crate) fn close_drag_menu(&mut self, cx: &mut Context<Self>) {
        if self
            .quick_look
            .folders
            .as_ref()
            .is_some_and(|c| c.root == DRAG_ROOT)
        {
            self.dismiss_folders(cx);
        }
    }

    pub(crate) fn open_drag_menu(
        &mut self,
        path: &Path,
        depth: Option<usize>,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mouse = window.mouse_position();
        if !self.allows_drag_menu(cx) || !bounds.contains(&mouse) {
            return;
        }
        if let Some(d) = depth {
            let Some(c) = self.quick_look.folders.as_mut() else {
                return;
            };
            if c.root != DRAG_ROOT
                || !c
                    .levels
                    .get(d)
                    .is_some_and(|l| path.parent() == Some(l.dir.as_path()))
            {
                return;
            }
            if c.levels.get(d + 1).is_some_and(|l| l.dir == path) {
                return;
            }
            c.levels.truncate(d + 1);
            self.load_level(path.to_owned(), mouse, true, cx);
        } else {
            self.cancel_hover_timer();
            if self.quick_look.hover.visible.is_some() {
                self.close_quick_look(cx);
            }
            let width = window.viewport_size().width;
            let menu = MenuMeasure::new(cx).base.min(width * 0.45);
            let beside = width - bounds.right() >= menu;
            let before = bounds.left() >= menu;
            let right = beside || (!before && (width - mouse.x >= menu || mouse.x < width * 0.5));
            let edge = if beside {
                bounds.right()
            } else if before {
                bounds.left()
            } else if right {
                bounds
                    .right()
                    .min(mouse.x + gpui::px(24.))
                    .min(width - menu)
            } else {
                bounds.left().max(mouse.x - gpui::px(24.)).max(menu)
            };
            self.start_at(DRAG_ROOT, path.to_owned(), point(edge, mouse.y), right, cx);
        }
    }
}
