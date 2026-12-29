// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::{App, Arc, Path, PathBuf, generation, view};
use crate::theme;
use arke_core::{
    Entry,
    filetype::{FileKind, kind_for_extension},
};
use gpui::{AnyElement, MouseButton, div, prelude::*};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, sync::Weak};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub kinds: [bool; 7],
    pub extensions: String,
    pub empty: bool,
    pub preview: bool,
    pub keys: bool,
    pub click: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            kinds: [true, true, true, false, false, false, false],
            extensions: String::new(),
            empty: false,
            preview: true,
            keys: true,
            click: true,
        }
    }
}

impl Options {
    pub(super) fn supports(&self, path: &Path, folder: bool) -> bool {
        if folder {
            return self.kinds[3];
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !ext.is_empty() && !self.extensions.is_empty() {
            for rule in self
                .extensions
                .rsplit(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '、' | '，'))
            {
                if rule
                    .trim_start_matches(['-', '+', '*', '.'])
                    .eq_ignore_ascii_case(ext)
                {
                    return !rule.starts_with('-');
                }
            }
        }
        let lower;
        let ext = if ext.bytes().any(|b| b.is_ascii_uppercase()) {
            lower = ext.to_ascii_lowercase();
            &lower
        } else {
            ext
        };
        let kind = match ext {
            "cbz" | "cbr" | "cb7" | "epub" | "mobi" | "azw" | "azw3" | "fb2" => 4,
            "jpe" => 0,
            "m4v" => 1,
            _ => match kind_for_extension(ext) {
                FileKind::Image => 0,
                FileKind::Video => 1,
                FileKind::Audio => 2,
                FileKind::Archive => 4,
                FileKind::Pdf
                | FileKind::Document
                | FileKind::Text
                | FileKind::Spreadsheet
                | FileKind::Presentation => 5,
                _ => 6,
            },
        };
        self.kinds[kind]
    }
}
pub(crate) fn options() -> Option<Arc<Options>> {
    view(|r| r.columns.iter().find_map(|c| c.rating.clone()))
}
pub(crate) fn change(cx: &mut App, f: impl FnOnce(&mut Options) + Send + 'static) {
    super::edit("star-rating", cx, move |d| {
        f(&mut d.rating);
        Ok(())
    })
}

#[derive(Default)]
pub(crate) struct Visibility(RefCell<Option<Snapshot>>);
struct Snapshot {
    items: Weak<Vec<Entry>>,
    dir: PathBuf,
    generation: u64,
    mode: u8,
    visible: bool,
}
impl Visibility {
    pub(crate) fn visible(&self, dir: &Path, items: &Arc<Vec<Entry>>, mode: u8) -> bool {
        let generation = super::revision();
        if let Some(s) = self.0.borrow().as_ref()
            && s.generation == generation
            && s.mode == mode
            && s.dir == dir
            && s.items.as_ptr() == Arc::as_ptr(items)
        {
            return s.visible;
        }
        let visible = view(|r| {
            let Some(col) = r.columns.iter().find(|c| c.rating.is_some()) else {
                return false;
            };
            if !dir.is_absolute() || arke_core::archive_path::in_archive(dir) {
                return false;
            }
            let values = r.data.db.as_ref().and_then(|db| db.cached(dir));
            if mode == 2 && values.is_none_or(|v| v.is_empty()) {
                return false;
            }
            items.iter().any(|e| {
                col.supports(Path::new(&*e.name), e.is_dir_like())
                    && (mode == 1 || r.value(col, &dir.join(&*e.name)) > 0)
            })
        });
        *self.0.borrow_mut() = Some(Snapshot {
            items: Arc::downgrade(items),
            dir: dir.into(),
            generation,
            mode,
            visible,
        });
        visible
    }
}

pub(crate) struct Stars {
    pub index: usize,
    pub value: u8,
    pub options: Arc<Options>,
}
pub(crate) fn for_preview(path: &Path, folder: bool) -> Option<Stars> {
    if !path.is_absolute() || arke_core::archive_path::in_archive(path) {
        return None;
    }
    view(|r| {
        let (index, col) = r
            .columns
            .iter()
            .enumerate()
            .find(|(_, c)| c.rating.is_some())?;
        col.supports(path, folder).then(|| Stars {
            index,
            value: r.value(col, path),
            options: col.rating.clone().unwrap(),
        })
    })
}
impl Stars {
    pub(crate) fn render(
        &self,
        path: &Path,
        folder: bool,
        row: Option<usize>,
        width: f32,
    ) -> AnyElement {
        self.render_at(path, folder, row, width, 0)
    }

    pub(crate) fn render_at(
        &self, path: &Path, folder: bool, row: Option<usize>, width: f32, depth: usize,
    ) -> AnyElement {
        let gen_id = generation();
        let n = self.value;
        let index = self.index;
        let clickable = row.is_none() || self.options.click;
        let ix = row.unwrap_or(depth);
        let prefix = if folder && row.is_none() {
            "folder-star"
        } else if row.is_some() {
            "labs-star"
        } else {
            "preview-star"
        };
        let group: gpui::SharedString = format!("{prefix}-{ix}").into();
        div()
            .flex()
            .flex_none()
            .group(group.clone())
            .w(theme::scaled_px(width))
            .items_center()
            .children((1..=5u8).map(|value| {
                div()
                    .id((prefix, ix * 5 + value as usize))
                    .debug_selector(move || format!("{prefix}-{ix}-{value}"))
                    .text_size(if folder && row.is_none() {
                        theme::fs_12()
                    } else {
                        theme::fs_13()
                    })
                    .w(theme::scaled_px(width / 5.))
                    .text_color(if value <= n {
                        theme::signal()
                    } else {
                        theme::text_muted()
                    })
                    .child(if value <= n { "★" } else { "☆" })
                    .when(row.is_some() && !self.options.empty && value > n, |d| {
                        d.opacity(0.).when(clickable, |d| {
                            d.group_hover(group.clone(), |s| gpui::Styled::opacity(s, 1.))
                        })
                    })
                    .when(clickable, |d| {
                        let path = path.to_owned();
                        d.cursor_pointer()
                            .hover(|s| s.text_color(theme::accent_hover()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                super::select(
                                    gen_id,
                                    index,
                                    if n == value { 0 } else { value },
                                    vec![(path.clone(), folder)],
                                    cx,
                                );
                            })
                    })
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kinds_and_overrides() {
        let mut o = Options::default();
        for name in ["a.JPG", "v.mp4", "s.FlAc"] {
            assert!(o.supports(Path::new(name), false));
        }
        for name in ["a.cbz", "x.ZIP", "doc.pdf", "noext"] {
            assert!(!o.supports(Path::new(name), false));
        }
        assert!(!o.supports(Path::new("fake.jpg"), true));
        o.extensions = "*.xyz, -JPG +.PDF; -png、PNG".into();
        for name in ["a.XYZ", "a.pdf", "b.png"] {
            assert!(o.supports(Path::new(name), false));
        }
        assert!(!o.supports(Path::new("a.jpg"), false));
        o.kinds = [false, false, false, true, true, true, false];
        assert!(o.supports(Path::new("fake.jpg"), true));
        for name in ["x.cbr", "x.epub", "a.rar", "a.docx"] {
            assert!(o.supports(Path::new(name), false));
        }
    }
}
