// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
use super::{Explorer, PreviewBody, PreviewEvent, PreviewPane};
use crate::{explorer::dnd::DraggedFiles, theme};
use arke_core::filetype::known_kind;
use gpui::{Context, Pixels, Window, point, px};

impl PreviewPane {
    pub(super) fn layout_spec(&self) -> (usize, Pixels, Pixels) {
        let mode = self.props.grid.min(3);
        if mode == 0 {
            return (1, theme::s_24() + theme::s_4(), theme::icon());
        }
        let icon = theme::scaled_px([0., 24., 40., 64.][mode as usize]);
        let cols = ((self.pane_frame_w() - theme::scaled_px(13.)) / (icon + theme::scaled_px(44.)))
            .floor()
            .max(1.) as usize;
        (cols, icon + theme::scaled_px(30.), icon)
    }
    pub(super) fn drag_file(&self) -> Option<DraggedFiles> {
        let owner = self.props.file_owner.as_ref()?;
        let p = self.preview.as_ref()?;
        if p.entry.is_dir_like()
            || arke_core::site::off_disk(&p.path)
            || arke_core::archive_path::in_archive(&p.path)
            || self.props.archive_gallery
            || !p.path.is_absolute()
        {
            return None;
        }
        Some(DraggedFiles::from_popup(
            owner.clone(),
            p.path.clone(),
            known_kind(&p.path, &p.entry),
            owner.entity_id(),
        ))
    }
    pub(super) fn enter_child(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(p) = &self.preview else { return };
        let PreviewBody::Folder { entries, .. } = &p.body else {
            return;
        };
        let Some(e) = entries.get(i).cloned() else {
            return;
        };
        let path = p.path.join(&*e.name);
        if e.is_dir_like() {
            self.parents.push((p.path.clone(), p.entry.clone()));
            self.start_preview(path, e, self.pdf_target(), cx);
        } else if crate::plugins::PREVIEW_OPEN.active(cx) {
            cx.emit(PreviewEvent::OpenChild(path));
        } else {
            cx.emit(PreviewEvent::EnterSelecting {
                dir: p.path.clone(),
                name: e.name,
            });
        }
    }
    pub(super) fn ascend(&mut self, cx: &mut Context<Self>) {
        if let Some((path, entry)) = self.parents.pop() {
            self.start_preview(path, entry, self.pdf_target(), cx);
        }
    }
    pub(super) fn step_row(&mut self, key: &str, extend: bool, cx: &mut Context<Self>) {
        let Some(p) = &self.preview else { return };
        let PreviewBody::Folder { entries, .. } = &p.body else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        let (cols, h, _) = self.layout_spec();
        let last = entries.len() - 1;
        let from = self
            .key_row
            .or(self.folder_selection.anchor)
            .unwrap_or_default()
            .min(last);
        let i = match key {
            "home" => 0,
            "end" => last,
            _ if self.key_row.is_none() && self.folder_selection.anchor.is_none() => 0,
            "left" => from.saturating_sub(1),
            "right" => (from + 1).min(last),
            "up" => from.saturating_sub(cols),
            _ => (from + cols).min(last),
        };
        if !extend {
            self.folder_selection = Default::default();
        } else {
            self.folder_selection.anchor.get_or_insert(from);
        }
        self.folder_selection.modify(
            entries,
            i,
            gpui::Modifiers {
                shift: extend,
                ..Default::default()
            },
            |name| p.path.join(name),
        );
        self.key_row = Some(i);
        let scroll = &self.previewer.scroll;
        let y = h * (i / cols) as f32;
        let height = scroll.bounds().size.height.max(h);
        let top = (-scroll.offset().y).clamp((y + h - height).max(px(0.)), y);
        scroll.set_offset(point(px(0.), -top));
        cx.notify();
    }
}

impl Explorer {
    pub(crate) fn pane_key(
        &mut self,
        k: &gpui::Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.picker.is_some()
            || self.renaming.is_some()
            || self.confirm_dialog.is_open()
            || self.context_menu.open.is_some()
            || !(self.preview_shown() || self.hosts_shared_preview())
        {
            return false;
        }
        let pane = self
            .quick_look
            .side_folder
            .as_ref()
            .map(|p| p.0.clone())
            .unwrap_or_else(|| self.preview.clone());
        let p = pane.read(cx);
        let key = k.key.as_str();
        let m = k.modifiers;
        if p.props.look_open || p.order_menu.is_some() {
            return false;
        }
        let Some(preview) = &p.preview else {
            return false;
        };
        if !preview.entry.is_dir_like() || arke_core::site::off_disk(&preview.path) {
            return false;
        }
        if !p.folder_focus.is_focused(w) {
            if key == "tab"
                && !m.modified()
                && !m.shift
                && self.list_focus.is_focused(w)
                && self.quick_look.hover.visible.is_none()
                && matches!(preview.body, PreviewBody::Folder { .. })
            {
                let focus = p.folder_focus.clone();
                w.focus(&focus, cx);
                pane.update(cx, |p, cx| {
                    if p.folder_selection.indices.is_empty() {
                        p.step_row("home", false, cx)
                    }
                });
                return true;
            }
            return false;
        }
        let dir = preview.path.clone();
        let loaded = matches!(preview.body, PreviewBody::Folder { .. });
        if self.quick_look.side_folder.is_some() {
            self.close_quick_look(cx);
        }
        if key == "tab" || key == "escape" {
            if key == "tab" || !pane.update(cx, |p, cx| p.clear_folder_selection(cx)) {
                w.focus(&self.list_focus, cx);
            }
            return true;
        }
        if key == "backspace" || (m.alt && key == "up") {
            pane.update(cx, PreviewPane::ascend);
            return true;
        }
        if m.platform || m.alt {
            return false;
        }
        if m.control && matches!(key, "a" | "c" | "x" | "v") {
            if !loaded || m.shift {
                return true;
            }
            match key {
                "a" => pane.update(cx, |p, cx| {
                    p.set_rows(0, usize::MAX, false);
                    p.key_row = None;
                    cx.notify();
                }),
                "v" => self.paste_into(dir, cx),
                _ => {
                    let paths = pane
                        .read(cx)
                        .folder_selection
                        .items
                        .iter()
                        .map(|(p, _)| p.clone())
                        .collect();
                    self.put_batch_on_clipboard(paths, key == "x", cx);
                }
            }
            return true;
        }
        match key {
            "delete" => {
                if loaded && !m.control && !m.shift {
                    let paths = pane
                        .read(cx)
                        .folder_selection
                        .items
                        .iter()
                        .map(|(p, _)| p.clone())
                        .collect();
                    self.delete_dropped(paths, true, w, cx);
                }
            }
            "enter" | "space" if w.key_event_is_held() => return true,
            "enter" | "space" => pane.update(cx, |p, cx| {
                if p.folder_selection.indices.len() == 1
                    && let Some(&i) = p.folder_selection.indices.first()
                {
                    p.enter_child(i, cx);
                }
            }),
            "up" | "down" | "left" | "right" | "home" | "end" => {
                pane.update(cx, |p, cx| p.step_row(key, m.shift, cx))
            }
            _ => return false,
        }
        true
    }
    pub(in crate::explorer) fn refresh_pane_after_change(
        &self,
        gone: &[std::path::PathBuf],
        dest: Option<&std::path::Path>,
        cx: &mut Context<Self>,
    ) {
        let pane = self
            .quick_look
            .side_folder
            .as_ref()
            .map(|p| &p.0)
            .unwrap_or(&self.preview);
        pane.update(cx, |p, cx| {
            if let Some(v) = &p.preview
                && v.entry.is_dir_like()
                && !p.props.look_open
                && (dest == Some(v.path.as_path()) || gone.iter().any(|g| g.parent() == Some(v.path.as_path())))
            {
                p.start_preview(v.path.clone(), v.entry.clone(), p.pdf_target(), cx);
            }
        });
    }
}
