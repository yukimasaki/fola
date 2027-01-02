// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Preview: the side preview pane and Quick Look on Space (like macOS).
//!
//! Both show the item under the cursor.
//! - Images: decoded in the background to 1600 px on the long side (own decoder, no third-party
//!   thumbnail handlers).
//! - Text and code: the first 64 KB with encoding detection (UTF-8, UTF-16, legacy system code
//!   pages like Big5); binary-looking files are skipped. Code gets line numbers and basic
//!   highlighting (`arke_core::highlight`). Scrolled past that, the rest of a local file is read
//!   as it comes into view, and only the lines on screen are laid out (`explorer/preview/text.rs`).
//!   Markdown is parsed (`arke_core::markdown`) and laid out like GitHub.
//! - PDFs: rendered by Windows (`platform/src/windows/pdf.rs`), sized for the space in device pixels. The pane
//!   scrolls through every page (`explorer/preview/pdf_pane.rs`), Quick Look turns them (Left/Right, Page
//!   Up/Down, Home/End). Recent Quick Look pages are cached per tab.
//! - SVG: rendered with GPUI's own SVG renderer (the same resvg that draws Arke's icons) to an
//!   image; no third-party handlers.
//! - Plain `.gz` (one compressed file, not `.tar.gz`): the inner file's name and uncompressed size,
//!   and its text when it is small text. Only the header, the size field and the first 64 KB are
//!   read.
//! - Archives: list the contents without extracting (zip reads only the central directory, tar
//!   stops at a limit).
//! - Folders: list the contents (in column view the third column is the next level; clicking enters
//!   and selects).
//! - Office Open XML (`explorer/preview/office.rs`): Word text with basic structure, Excel sheets as a grid
//!   (Quick Look switches sheets), PowerPoint's embedded thumbnail and every slide's text in the
//!   pane, slide text cards in Quick Look (page keys turn slides). Parsed by Arke itself; no
//!   Office or preview handlers.
//! - Anything else: large icon and details. The icon is the list's for it, as in File Explorer
//!   (#1138): a program's own, or Windows' for a type Arke has no icon for, asked of the shared
//!   media cache at the preview's size.
//!
//! Quick Look is a card over the dimmed window, sized from the window: a title bar (name, details,
//! Open, Open with, Close), the content on a stage (images and PDF pages edge to edge, text like an
//! editor), and a bottom bar with key hints and the item's position.
//!
//! Reading and decoding run on background threads. Fast cursor movement is debounced and stale
//! results dropped.
//!
//! The text of text files, Markdown, Word documents and slides can be selected with the mouse and
//! copied with Ctrl+C or a right click (`preview/select.rs`, #273). The pane's details can be
//! folded away so the preview takes their room (#180).
//!
//! The preview is an entity of its own (`preview/pane.rs`), which each pane (`Explorer`) holds:
//! it keeps the item on screen and its reads (`preview/load.rs`), draws the side pane and Quick
//! Look (`preview/quick_look.rs`, zoom in `preview/zoom.rs`), and redraws on its own when a read
//! lands. This file is the pane's side: which item to show, Quick Look opening and closing, the
//! pane's edge, and a multiple selection's summary.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use arke_core::Entry;
use arke_core::archive::ArchiveListing;
use arke_core::exif::PhotoInfo;
use arke_core::format::format_size;
use arke_core::highlight::Token;
use arke_core::text::TextEncoding;
use gpui::{
    AnyElement, Context, Entity, MouseDownEvent, MouseMoveEvent, Pixels, RenderImage, SharedString,
    Window, div, prelude::*, px,
};
use rust_i18n::t;

use super::{AppEvent, Explorer, kind_icon, spawn_thread};
use office::{SlidesView, WorkbookView};

mod fast_picture;
#[cfg(windows)]
pub(super) mod floating;
mod folder_order;
mod pane_files;
mod folder_sweep;

// Both virtual lists share selection rules and freeze the paths for a drag.
#[derive(Clone, Default)]
struct FolderSelection {
    anchor: Option<usize>,
    indices: std::collections::BTreeSet<usize>,
    items: std::sync::Arc<Vec<(PathBuf, bool)>>,
}
impl FolderSelection {
    fn modify(&mut self, entries: &[arke_core::Entry], i: usize, mods: gpui::Modifiers,
              path: impl Fn(&str) -> std::path::PathBuf) {
        if i >= entries.len() { return; }
        let sel = self;
        if mods.shift {
            let from = *sel.anchor.get_or_insert(i);
            if !mods.control { sel.indices.clear(); }
            sel.indices.extend(from.min(i)..=from.max(i));
        } else {
            sel.anchor = Some(i);
            if !sel.indices.insert(i) { sel.indices.remove(&i); }
        }
        sel.items = std::sync::Arc::new(sel.indices.iter().map(|&n| {
            let item = &entries[n];
            (path(&item.name), item.is_dir_like())
        }).collect());
    }
}

mod folder_total;
mod formats;
mod hover;
mod load;
mod office;
mod pane;
mod pdf_pane;
mod quick_look;
mod select;
mod text;
mod video;
pub(super) mod comparison;
mod zoom;
use crate::splitter::{DragEnd, Splitter};
use crate::theme;
// The Length and Bitrate columns read the way the preview's details do (`explorer/reads.rs`).
pub(super) use load::media_details_of;
pub(super) use pane::preview_frame;
pub(crate) use pane::{PreviewEvent, PreviewIcon, PreviewPane, PreviewProps, program_rows};
pub(crate) use pdf_pane::RenderedPage;
pub(super) use select::{TextSelect, select_runs, text_piece};
use text::TextHead;
#[cfg(test)]
pub(crate) use text::take_built_rows_for_test;
pub(crate) use text::{TextDoc, TextUpdate};
pub(crate) use video::SEEK_STEP;
#[cfg(test)]
pub(crate) use video::VideoShown;
pub(crate) use zoom::SvgSharp;

/// Delay after the cursor stops before reading, so holding an arrow key doesn't read every row. The
/// test clock doesn't advance on its own, so tests skip the delay.
#[cfg(not(test))]
const PREVIEW_DELAY: Duration = Duration::from_millis(80);
#[cfg(test)]
const PREVIEW_DELAY: Duration = Duration::ZERO;
/// Only draw the loading skeleton after this long; most items finish first, so it doesn't flicker.
const MEDIA_WAIT: Duration = Duration::from_millis(300);
const LOADING_GRACE: Duration = Duration::from_millis(250);
/// Skeleton pulse period
const SKELETON_PULSE: Duration = Duration::from_millis(1200);
/// Long side of image previews
const IMAGE_SIDE: u32 = 1600;
/// Bytes read for text previews (scrolled past, the rest of the file is read as needed)
const TEXT_HEAD: u64 = 64 * 1024;
/// Max lines in Markdown previews
const TEXT_LINES: usize = 400;
/// Max folder preview entries (beyond that only the total is shown)
const FOLDER_ITEMS: usize = 500;
/// Max archive preview entries
const ARCHIVE_ITEMS: usize = 300;

// Comic-book aliases are read-only preview formats, not new shell associations.
fn preview_archive(name: &str) -> Option<arke_core::archive::ArchiveKind> {
    use arke_core::archive::{ArchiveKind, archive_kind};
    match name.rsplit_once('.') {
        Some((_, ext)) if ext.eq_ignore_ascii_case("cbz") => Some(ArchiveKind::Zip),
        Some((_, ext)) if ext.eq_ignore_ascii_case("cbr") => Some(ArchiveKind::Rar),
        _ => archive_kind(name),
    }
}

fn hover_archive(path: &std::path::Path) -> Option<arke_core::archive_path::ArchivePath> {
    use arke_core::archive_path::{ArchivePath, in_archive};
    let ext = path.extension()?.to_str()?;
    if in_archive(path) || arke_core::site::off_disk(path)
        || !["zip", "cbz", "rar", "cbr"].iter().any(|e| ext.eq_ignore_ascii_case(e))
        || preview_archive(path.file_name()?.to_str()?).is_none()
    {
        return None;
    }
    ArchivePath::new(path, "")
}

fn member_hoverable(path: &std::path::Path, entry: &Entry) -> bool {
    use arke_core::filetype::{known_kind, FileKind};
    // Avoid automatic full extraction of very large members and nested archives.
    entry.size <= 64 << 20 && preview_archive(&entry.name).is_none()
        && matches!(known_kind(path, entry), FileKind::Image | FileKind::Pdf | FileKind::Video | FileKind::Audio | FileKind::Font
            | FileKind::Text | FileKind::Code | FileKind::Document
            | FileKind::Spreadsheet | FileKind::Presentation)
}

/// One text preview line: the text and its highlight ranges (byte offsets within the line).
pub(crate) struct CodeLine {
    pub(crate) text: SharedString,
    pub(crate) marks: Vec<(std::ops::Range<usize>, Token)>,
}

/// Split text into lines and distribute highlight ranges per line (multi-line comments and strings
/// are marked on each line).
fn split_lines(text: &str, marks: &[(std::ops::Range<usize>, Token)]) -> Vec<CodeLine> {
    lines_with_marks(text, line_spans(text), marks)
}

/// The lines of `text` at `spans` (byte ranges, in order), each with the parts of `marks` in it.
fn lines_with_marks(
    text: &str,
    spans: impl Iterator<Item = (usize, usize)>,
    marks: &[(std::ops::Range<usize>, Token)],
) -> Vec<CodeLine> {
    let mut lines = Vec::new();
    let mut next = 0;
    for (start, end) in spans {
        // Skip ranges that ended before this line.
        while marks.get(next).is_some_and(|(r, _)| r.end <= start) {
            next += 1;
        }
        let line_marks = marks[next..]
            .iter()
            .take_while(|(r, _)| r.start < end)
            .filter_map(|(r, token)| {
                let s = r.start.max(start) - start;
                let e = r.end.min(end) - start;
                (s < e).then_some((s..e, *token))
            })
            .collect();
        lines.push(CodeLine {
            text: SharedString::from(text[start..end].to_owned()),
            marks: line_marks,
        });
    }
    lines
}

/// The first [`TEXT_LINES`] lines of a Markdown file, joined with `\n` (the layout splits on that),
/// with every hard break ending a line as in [`line_spans`].
fn markdown_lines(text: &str) -> String {
    line_spans(text)
        .take(TEXT_LINES)
        .map(|(start, end)| &text[start..end])
        .collect::<Vec<_>>()
        .join("\n")
}

/// Byte ranges of the lines in `text`, without their breaks. Every hard break DirectWrite knows
/// ends a line, not just `\n`: CRLF, a lone `\r` (old Mac CSV exports), VT, FF, NEL and the Unicode
/// line and paragraph separators. Left inside a line, DirectWrite breaks it into more lines than
/// GPUI's layout reads, and the whole line draws empty.
fn line_spans(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut start = Some(0);
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let from = start?;
        while let Some((ix, c)) = chars.next() {
            if matches!(
                c,
                '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
            ) {
                if c == '\r' && chars.next_if(|&(_, n)| n == '\n').is_some() {
                    start = Some(ix + 2);
                } else {
                    start = Some(ix + c.len_utf8());
                }
                return Some((from, ix));
            }
        }
        start = None;
        Some((from, text.len()))
    })
}

pub(crate) enum PreviewBody {
    /// Loading, with the start time (nothing is drawn for the first moment)
    Loading(std::time::Instant),
    Image {
        image: Arc<RenderImage>,
        /// Original size (already rotated per EXIF orientation)
        width: u32,
        height: u32,
        /// Capture info (photos only)
        info: Option<PhotoInfo>,
    },
    /// Text and code: lines with highlight ranges, read as they come into view
    Text {
        doc: Rc<TextDoc>,
        encoding: TextEncoding,
        /// Set for the text inside a `.gz` file (its details are listed with the file's)
        inner: Option<GzipInner>,
    },
    /// A `.gz` file whose content isn't small text: only what it holds is shown
    Gzip(GzipInner),
    /// A rendered PDF page
    Pdf(PdfView),
    /// Markdown, parsed, and the pictures in it that were read from its folder (#554), keyed by
    /// the source as written; they arrive after the text.
    Markdown(Arc<arke_core::markdown::Doc>, MdImages),
    /// Archive contents
    Archive(Arc<ArchiveListing>),
    /// Folder contents in the requested order and total count
    Folder {
        entries: Arc<Vec<Entry>>,
        total: usize,
    },
    /// Word document text
    Document(Arc<arke_core::office::Document>),
    /// Excel workbook: one sheet's grid
    Workbook(WorkbookView),
    /// PowerPoint slides (and the embedded thumbnail for the pane)
    Slides(SlidesView),
    /// Nothing to preview (shows a large icon and details)
    Nothing,
    /// Cloud placeholder: content isn't local and reading would trigger a download, so it's skipped
    Cloud,
    /// An archive that can't be listed, with the localized reason (e.g. a RAR on a Windows without
    /// a RAR reader), so it doesn't look like an empty preview
    Unreadable(SharedString),
    /// In an archive whose password isn't given yet, with a button to give it: looking at a file
    /// never asks by itself
    Locked,
}

/// A picture a Markdown file shows from its own folder, decoded.
#[derive(Clone)]
pub(crate) struct MdImage {
    pub(crate) image: Arc<RenderImage>,
    /// Size shown at most (the decoded picture's, which is the file's unless it was shrunk)
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// The pictures of a Markdown preview by source; one that isn't here shows its description.
pub(crate) type MdImages = Arc<std::collections::HashMap<String, MdImage>>;

/// What a plain `.gz` file holds.
#[derive(Clone, Debug)]
pub(crate) struct GzipInner {
    /// The name stored in the header, else the file's own name without `.gz`
    pub(crate) name: String,
    /// Uncompressed size, when it can be told
    pub(crate) size: Option<u64>,
}

pub(crate) struct Preview {
    pub(crate) path: PathBuf,
    pub(crate) entry: Entry,
    pub(crate) body: PreviewBody,
}

/// Content loaded in the background.
pub(crate) enum PreviewData {
    Image {
        image: Arc<RenderImage>,
        /// Original size (already rotated per EXIF orientation)
        width: u32,
        height: u32,
        /// Capture info (photos only)
        info: Option<PhotoInfo>,
    },
    Text(TextHead),
    /// A PDF page rendered for `target`
    Pdf {
        page: u32,
        target: (u32, u32),
        render: PdfPage,
    },
    Markdown(arke_core::markdown::Doc),
    Archive(ArchiveListing),
    /// A `.gz` file, with its content's text when that is small text
    Gzip {
        inner: GzipInner,
        text: Option<(Vec<CodeLine>, TextEncoding)>,
    },
    Folder {
        entries: Vec<Entry>,
        total: usize,
    },
    Document(arke_core::office::Document),
    Workbook(arke_core::office::Workbook),
    Slides {
        deck: arke_core::office::Presentation,
        thumb: Option<Arc<RenderImage>>,
    },
    Unreadable(String),
    Locked,
    Nothing,
}

/// A rendered PDF page, ready to draw.
#[derive(Clone)]
pub(crate) struct PdfPage {
    pub(crate) image: Arc<RenderImage>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pages: u32,
}

/// The PDF page on screen.
pub(crate) struct PdfView {
    pub(crate) page: u32,
    pub(crate) render: PdfPage,
    /// Box (device pixels) the page was rendered for
    target: (u32, u32),
    /// A page (and box) being rendered to replace this one
    pending: Option<(u32, (u32, u32))>,
    /// The pane's own pages, scrolled through
    pane: pdf_pane::PanePages,
}

#[cfg(test)]
impl PdfView {
    /// The page being turned to while it renders, else the one on screen.
    pub(crate) fn turning_to(&self) -> u32 {
        self.pending.map_or(self.page, |(page, _)| page)
    }
}

/// Where Quick Look goes for a page key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageTurn {
    Prev,
    Next,
    First,
    Last,
}

/// The page a turn leads to, or `None` at the ends (and for single pages).
pub(crate) const fn turned(page: u32, pages: u32, turn: PageTurn) -> Option<u32> {
    let last = pages.saturating_sub(1);
    let next = match turn {
        PageTurn::Prev if page > 0 => page - 1,
        PageTurn::Next if page < last => page + 1,
        PageTurn::First => 0,
        PageTurn::Last => last,
        _ => return None,
    };
    if next == page { None } else { Some(next) }
}

/// How an item's list entry differs from the one a preview was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    Same,
    /// Only the details (attributes) differ
    Details,
    /// Size, last write or kind differ: the file was written or replaced
    Content,
}

/// Compares what an editor's save changes: size and last write time (a replaced file has its own
/// times too, whatever way it got its name), then the other details.
pub(crate) fn saved_since(shown: &Entry, now: &Entry) -> Saved {
    if shown.size != now.size || shown.modified != now.modified || shown.kind != now.kind {
        Saved::Content
    } else if shown.attributes != now.attributes {
        Saved::Details
    } else {
        Saved::Same
    }
}

/// Space-bar Quick Look: whether it is open, and its fade out once dismissed. Opened and closed
/// in this module (`toggle_quick_look`, `close_quick_look`); the rest of the pane asks whether
/// it is open, and tests see it fading.
#[derive(Default)]
pub(crate) struct QuickLook {
    pub(super) hover: hover::Hover,
    hover_candidate: Option<(usize, gpui::Point<Pixels>)>,
    /// Preserve the live folder entity (including its scroll handles) while a
    /// separate Quick Look player is active. Subscription belongs to the player.
    pub(super) side_folder: Option<(Entity<PreviewPane>, gpui::Subscription)>,
    folders: Option<hover::Cascade>,
    /// Quick Look is open.
    pub(crate) open: bool,
    /// Quick Look was just dismissed and is fading out (see `motion::Leaving`).
    pub(crate) closing: Option<crate::motion::Leaving<()>>,
}

/// How long the selection rests before the external preview program is told about it, so that
/// arrowing through a folder sends one message, not one per item.
const EXTERNAL_SWITCH_DELAY: Duration = Duration::from_millis(120);

/// The external preview program's preview, as Arke believes it to be: it can't ask the program,
/// and the program closes its own preview by Esc, so this is only what Arke sent (Space toggles).
#[derive(Default)]
pub(crate) struct ExternalLook {
    /// Open: the item Arke last told the program about.
    pub(crate) told: Option<PathBuf>,
    /// The item the selection rests on now, once the pause is over (the timer sends it).
    wanted: Option<PathBuf>,
    /// Counts the selection changes, so that only the last pause sends.
    changes: u64,
}

impl ExternalLook {
    /// Space went to the program: the toggle opens its preview, or closes the one it showed.
    fn toggled(&mut self, item: PathBuf) {
        *self = if self.told.is_some() {
            Self::default()
        } else {
            Self {
                told: Some(item),
                ..Self::default()
            }
        };
    }
}

/// The preview pane's left edge, which the pane drags (in the column view it is the current
/// folder column's divider; in a split tab, the shared preview's edge).
#[derive(Default)]
pub(crate) struct PaneEdge {
    /// The edge was dragged (or reset) but the width is not saved yet.
    resized: bool,
    /// Pressed on the edge: where (x), and the pane's width then (until released).
    drag_start: Option<(Pixels, Pixels)>,
}

// GPUI normally sends hover-leave on a key press. A rating key must keep the
// popup anchored until the pointer actually leaves the row, tab or submenu.
pub(crate) fn rating_hover_mode() -> gpui::HoverListenerMode {
    if crate::labs::view(|r| {
        r.columns.iter().any(|col| {
            col.rating.as_ref().is_some_and(|opts| opts.keys && opts.kinds[3])
        })
    }) {
        return gpui::HoverListenerMode::InputModalityIndependent;
    }
    gpui::HoverListenerMode::default()
}

impl Explorer {
    pub(super) fn hover_rating_target(&self, cx: &gpui::App) -> Option<(usize, PathBuf, bool)> {
        if let Some((_, target, _)) = &self.quick_look.hover.visible {
            let (path, stars) = self.preview.read(cx).hover_rating()?;
            return (stars.options.keys && self.quick_look.hover.pages.as_ref().map_or(path == target, |pages| pages.current().0 == path))
                .then(|| (stars.index, path.to_owned(), false));
        }
        let (path, stars) = self.folder_rating()?;
        stars.options.keys.then(|| (stars.index, path.to_owned(), true))
    }

    /// The item to preview: the cursor item when it's selected, otherwise the only selected item.
    /// With nothing selected (Esc, a click on empty space, back from another folder) there's
    /// nothing to preview, even though the keyboard cursor still rests on an item; showing it
    /// would contradict the status line. Quick Look follows the cursor regardless, since Space on
    /// the cursor item asks for it explicitly.
    pub(super) fn foreground_look(&self) -> bool {
        self.quick_look.open && self.quick_look.hover.visible.is_none()
    }

    fn preview_target(&self) -> Option<(PathBuf, Entry)> {
        if let Some(p)=&self.quick_look.hover.pages{return Some(p.current())}
        if let Some(target) = &self.quick_look.hover.pinned {
            return Some(target.clone());
        }
        if let Some((ix, _, _)) = &self.quick_look.hover.visible {
            return self.hover_item(*ix);
        }
        self.item_target(self.quick_look.open)
    }

    /// [`preview_target`](Self::preview_target); `follow_cursor` takes the cursor item even when
    /// it isn't selected (Quick Look).
    fn item_target(&self, follow_cursor: bool) -> Option<(PathBuf, Entry)> {
        if self.search.mode {
            // The hit under the cursor, while it is selected (or asked for).
            let ix = self.current_cursor()?;
            let hit = self.search_hit(Some(ix))?;
            if !follow_cursor && !self.hit_selected(ix, &hit) {
                return None;
            }
            let root = &self.search.results.as_ref()?.root;
            return Some((root.join(&*hit.rel), hit.entry.clone()));
        }
        let model = self.model.as_ref()?;
        let view = self.view()?;
        let at_cursor = self.current_cursor().and_then(|ix| view.get(ix));
        let entry = match at_cursor {
            Some(entry) if follow_cursor || self.selection.contains(&entry.name) => entry,
            _ if follow_cursor || self.selection.len() != 1 => return None,
            _ => {
                let name = self.selection.names().next()?;
                view.iter().find(|e| e.name == *name)?
            }
        };
        Some((model.path.join(&*entry.name), entry.clone()))
    }

    // On the photo wall a portrait can span most of the window height. Pick
    // the closest usable edge once from the original pointer, not the live
    // pointer crossing the tile. Leave the real source intact for hover aim.
    fn portrait_anchor(&self) -> Option<(gpui::Point<gpui::Pixels>, bool)> {
        use arke_core::filetype::{FileKind, known_kind};
        let hover = &self.quick_look.hover;
        if !self.photos_active() || hover.history.is_some() || hover.floating.is_some() {
            return None;
        }
        let tile = hover.source?;
        let (ix, _, at) = hover.visible.as_ref()?;
        if tile.size.height <= tile.size.width * 1.2 || !tile.contains(at) {
            return None;
        }
        let (x, right) = portrait_side(tile, *at, self.measured.screen.0)?;
        let (path, entry) = self.hover_item(*ix)?;
        (known_kind(&path, &entry) == FileKind::Image).then_some((gpui::point(x, at.y), right))
    }

    /// What the preview draws from this pane's state.
    fn preview_props(&self, cx: &Context<Self>) -> PreviewProps {
        let portrait = self.portrait_anchor();
        let mut props = PreviewProps {
            compute_sizes: self.display.compute_sizes,
            archive_obstructed: false,
            grid: crate::settings::SettingsStore::try_global(cx).map_or(0,|s|s.read(cx).settings.pane_grid.min(3)),
            file_owner: self.picker.is_none().then(|| cx.weak_entity()),
            look_open: self.quick_look.open,
            hover_media_width: gpui::px(
                crate::settings::SettingsStore::try_global(cx).map_or(480., |s| {
                    f32::from(s.read(cx).settings.hover_media_width.clamp(300, 1200))
                }),
            ),
            // In a picker, opening would submit the selected path to the calling app.
            archive_can_launch: self.picker.is_none() && crate::plugins::PREVIEW_OPEN.active(cx),
            hover_can_launch: self.picker.is_none() && crate::plugins::HOVER.active(cx),
            hover_tile: self.quick_look.hover.source.filter(|_| portrait.is_none()),
            floating: self.quick_look.hover.floating.as_ref().map(|(_, size)| *size),
            hover_pinned: self.hover_pinned(),
            gallery_frame: self.quick_look.hover.pages.as_ref().and_then(|p| p.frame),
            gallery_rtl: self.gallery_rtl(cx),
            archive_gallery:self.quick_look.hover.pages.as_ref().is_some_and(|p| p.archived()),
            gallery:self.quick_look.hover.pages.as_ref().map(|p|p.count()),
            enlarged:self.quick_look.hover.enlarged,
            restored_at:self.quick_look.hover.restored_at,
            hover_origin: self.quick_look.hover.origin,
            hover_pin_button: crate::settings::SettingsStore::try_global(cx)
                .is_none_or(|s| s.read(cx).settings.hover_pin_button),
            hover_at: portrait.map(|p| p.0).or_else(|| self.quick_look.hover.visible.as_ref().map(|v| v.2)),
            hover_name_edge: self.quick_look.hover.visible.as_ref()
                .filter(|v| portrait.is_none() && v.0 < usize::MAX - 1)
                .and(self.quick_look.hover.name_edge),
            history_anchor: self
                .quick_look
                .hover
                .history
                .as_ref()
                .map(|_| self.quick_look.hover.right)
                .or_else(|| portrait.map(|p| p.1)),
            look_leaving: self
                .quick_look
                .closing
                .as_ref()
                .map(|ghost| ghost.id("quick-look-leave")),
            screen: self.measured.screen,
            width: self.preview_w(),
            bordered: !self.hosts_shared_preview(),
            search_mode: self.search.mode,
            visibility: self.display.visibility.clone(),
            hidden_rules: self.display.hidden_rules,
            sort: self.sort,
            folder_base: self.folder_view.base_sort.unwrap_or(self.sort),
            folder_order: folder_order::Order::read(cx),
            position: (self.current_cursor(), self.list_len()),
            icon: PreviewIcon::default(),
        };
        self.place_archive_card(&mut props, cx);
        props
    }

    /// Hands the preview this pane's state; it redraws only if that changed. The item's icon is
    /// asked for while drawing ([`Self::sync_preview`]): here the one handed over last stays.
    pub(super) fn push_preview_props(&mut self, cx: &mut Context<Self>) {
        let mut props = self.preview_props(cx);
        props.icon = self.preview.read(cx).props.icon.clone();
        self.preview.update(cx, |p, cx| p.set_props(props, cx));
    }

    /// The icon the side preview shows for an item it has nothing to preview of (#1138): what the
    /// list draws for it, at the preview's size. A program shows its own icon as in File
    /// Explorer, a file Arke's icon for its type, which wears the default app's. Asked of the
    /// shared media cache after the list's own pictures (read on the icon thread, kept by size),
    /// only while such an item is shown.
    fn preview_icon(&mut self, cx: &mut Context<Self>) -> PreviewIcon {
        if self.quick_look.open || !(self.preview_shown() || self.hosts_shared_preview()) {
            return PreviewIcon::default();
        }
        let Some((path, entry)) = self
            .preview
            .read(cx)
            .preview
            .as_ref()
            .filter(|p| matches!(p.body, PreviewBody::Nothing) && !p.entry.is_dir_like())
            .map(|p| (p.path.clone(), p.entry.clone()))
        else {
            return PreviewIcon::default();
        };
        let Some(dir) = path.parent().map(Path::to_path_buf) else {
            return PreviewIcon::default();
        };
        let px = crate::media::icon_source_px(
            f32::from(pane::preview_icon_size()),
            self.measured.ui_scale,
        );
        let key = if self.media_ok(&dir, cx) {
            self.media.update(cx, |media, cx| {
                media.shown_key(path.clone(), &entry, None, cx)
            })
        } else {
            crate::media::MediaKey::unread(&dir, &entry, false)
        };
        let key = key.map(|k| k.with_icon_px(px));
        let badge_px = super::view::cells::app_badge_side(pane::nothing_icon_size())
            .map(|side| crate::media::icon_source_px(f32::from(side), self.measured.ui_scale));
        let badge = badge_px
            .filter(|_| key.is_none())
            .and_then(|px| crate::media::MediaKey::app_badge(&entry, px));
        let wanted: Vec<crate::media::MediaKey> = key.iter().chain(&badge).cloned().collect();
        if wanted.is_empty() {
            return PreviewIcon::default();
        }
        let view = cx.entity_id();
        self.media.update(cx, |m, cx| m.want_side(view, wanted, cx));
        let media = self.media.read(cx);
        PreviewIcon {
            image: key.as_ref().and_then(|k| media.get(k)),
            badge: badge.as_ref().and_then(|k| media.get(k)),
            path: Some(path),
        }
    }

    /// Called on every render: when the preview is open and the cursor moved to another item,
    /// the preview reads it.
    pub(super) fn sync_preview(&mut self, cx: &mut Context<Self>) {
        if self.text_comparison.is_some() && self.comparison_pair().as_ref()!=self.text_comparison.as_ref().map(|c|&c.pair) {
            self.text_comparison=None;
        }
        self.validate_hover(cx);
        if let Some((folder, _)) = &self.quick_look.side_folder {
            let mut props = self.preview_props(cx);
            props.look_open = false;
            props.hover_at = None;
            props.history_anchor = None;
            folder.update(cx, |p, cx| p.set_props(props, cx));
        }
        let mut props = self.preview_props(cx);
        // Asked of the media cache while drawing, with the list's own pictures.
        props.icon = self.preview_icon(cx);
        if let Some(pages)=&self.quick_look.hover.pages
            && let Some(key)=&pages.thumb
            && let Some(image)=self.media.read(cx).get_or_nearby(key) {
            props.icon.path=Some(pages.current().0);
            props.icon.image=Some(image);
        }
        if props.hover_at.is_some()
            && let Some((path, entry)) = self.preview_target()
            && fast_picture::eligible(&path, &entry)
            && let Some(key) = crate::media::MediaKey::at(path.clone(), &entry, Some(256))
        {
            props.icon.image = self.media.read(cx).get_or_nearby(&key);
            props.icon.path = Some(path);
        }
        self.preview.update(cx, |p, cx| p.set_props(props, cx));
        self.follow_external_preview(cx);
        if !(self.quick_look.open || self.preview_shown() || self.hosts_shared_preview()) {
            return;
        }
        let Some((path, entry)) = self.preview_target() else {
            // A delete in Quick Look has cleared the selection and waits for the list to lose the
            // item, which then selects the next one: Quick Look stays open for it (it closes by
            // the check below once that finds nothing left).
            // An empty side pane redraws even while a hover is counting down.
            // Closing Quick Look cancels that timer, so only close an open one.
            if self.quick_look.open {
                if self.awaited.reselect.is_some() {
                    return;
                }
                self.close_quick_look(cx);
            }
            self.preview.update(cx, PreviewPane::clear);
            return;
        };
        self.preview.update(cx, |p, cx| p.show(path, entry, cx));
    }

    fn edit_preview_file(&mut self,path:PathBuf,video:bool,choose:bool,window:&Window,cx:&mut Context<Self>){
        use crate::settings::SettingsStore;
        let settings=&SettingsStore::global(cx).read(cx).settings;
        let configured=if video{&settings.video_editor}else{&settings.image_editor};
        if !choose && let Some(exe)=configured{
            self.run_with_dropped(exe.clone(),vec![path],cx);
            return;
        }
        let shell=Arc::clone(&self.services.shell);
        let owner=crate::shell::window_ref(window);
        let target=path.clone();
        let parent=window.window_handle();
        cx.spawn(async move |this,cx|{
            if !choose {
                let edit=shell.clone();
                if cx.background_executor().spawn(async move{edit.edit_default(&target,owner)}).await{return;}
            }
            let request=crate::shell::PickRequest{
                title:if video{t!("hover.video_editor")}else{t!("hover.image_editor")}.into_owned(),
                filter_name:t!("openwith.filter").into_owned(),
                patterns:"*.exe".into(),
                ..Default::default()
            };
            if let Some(exe)=crate::pick_file::choose_one(shell,request,parent,owner,cx).await && exe.is_absolute()
                && exe.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("exe")){
                let _=this.update(cx,|this,cx|{
                    SettingsStore::global(cx).update(cx,|store,cx|store.update(|s|{
                        if video{s.video_editor=Some(exe.clone());}else{s.image_editor=Some(exe.clone());}
                    },cx));
                    if !choose{this.run_with_dropped(exe,vec![path],cx);}
                });
            }
        }).detach();
    }

    // Resolve delayed callbacks by entity, even if the user pinned or closed the
    // card while the callback was queued. Never fall through to another card.
    fn with_preview(&mut self, id: gpui::EntityId, cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Context<Self>)) {
        if self.preview.entity_id() == id {
            run(self, cx);
            return;
        }
        #[cfg(windows)]
        if let Some(i) = self.pins.iter().position(|pin| pin.pane.entity_id() == id) {
            let mut pin = self.pins.remove(i);
            std::mem::swap(&mut self.preview, &mut pin.pane);
            std::mem::swap(&mut self.quick_look, &mut pin.look);
            run(self, cx);
            std::mem::swap(&mut self.quick_look, &mut pin.look);
            std::mem::swap(&mut self.preview, &mut pin.pane);
            if pin.look.hover.floating.is_some() {
                self.pins.insert(i, pin);
            }
        }
    }

    pub(super) fn on_preview_event(
        &mut self,
        source: &Entity<PreviewPane>,
        event: &PreviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The still-visible folder list drives its temporary media popup.
        if self.quick_look.side_folder.as_ref().is_some_and(|(folder, _)| folder == source) {
            self.handle_preview_event(event, window, cx);
            return;
        }
        self.with_preview(source.entity_id(), cx, |this, cx| {
            this.handle_preview_event(event, window, cx);
        });
    }

    fn handle_preview_event(&mut self, event: &PreviewEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PreviewEvent::RecycleShown(path) => {
                self.recycle_preview(path,window,cx);
            }
            PreviewEvent::Open {
                path,
                is_dir,
                close_look,
            } => {
                if *close_look {
                    self.close_quick_look(cx);
                }
                if *is_dir {
                    self.navigate(path.clone(), arke_core::NavKind::New, cx);
                } else {
                    self.open_file(path.clone(), cx);
                }
            }
            PreviewEvent::PlayAt(path, ms) => {
                self.close_quick_look(cx);
                self.open_file_sorted(path.clone(), Some(self.sort), Some(*ms), cx);
            }
            PreviewEvent::Edit(path,video,choose) => {
                if arke_core::site::off_disk(path) || !path.is_absolute(){return;}
                self.close_quick_look(cx);
                self.edit_preview_file(path.clone(),*video,*choose,window,cx);
            }
            PreviewEvent::OpenWith(path) => self.choose_app(path.clone(), window, cx),
            PreviewEvent::GivePassword(path) => self.give_password(path.clone()),
            PreviewEvent::CopyPath { path, is_dir } => {
                self.copy_paths(&[(path.clone(), *is_dir)], cx);
            }
            PreviewEvent::Properties { path, is_dir } => {
                self.open_properties(vec![(path.clone(), *is_dir)], cx);
            }
            PreviewEvent::PaneHover { path, entry } => {
                self.pane_hover(path, entry.as_deref(), window, cx)
            }
            PreviewEvent::PaneSelection => {
                self.cancel_hover_timer();
                if self.quick_look.side_folder.is_some() {self.close_quick_look(cx);}
                let focus=self.preview.read(cx).folder_focus.clone();
                window.focus(&focus, cx);
            }
            PreviewEvent::ChildMenu(targets, position) => {
                if self.picker.is_none() {
                    self.cancel_hover_timer();
                    if self.quick_look.side_folder.is_some() { self.close_quick_look(cx); }
                    cx.emit(crate::explorer::ExplorerEvent::PreviewItemMenu {
                        targets: targets.clone(), position: *position,
                    });
                }
            }
            PreviewEvent::OpenChild(path) => {
                if self.preview.read(cx).archive_focus.is_focused(window) { window.focus(&self.list_focus,cx); }
                self.close_quick_look(cx);
                self.open_file_elsewhere(path.clone(), cx);
            }
            PreviewEvent::EnterSelecting { dir, name } => {
                // From Quick Look's folder list: it closes, the pane shows the folder.
                self.close_quick_look(cx);
                // The location button replaces the focused folder list with a file.
                window.focus(&self.list_focus, cx);
                self.navigate_selecting(
                    dir.clone(),
                    arke_core::NavKind::New,
                    Some(Arc::clone(name)),
                    cx,
                );
            }
            PreviewEvent::GallerySeek(index) => {
                if self.quick_look.hover.visible.is_some() && self.seek_hover_page(*index, cx)
                    && self.preview.read(cx).gallery_drag.get().is_none()
                {
                    // Keep the scrubber on the requested page during the deferred read.
                    self.push_preview_props(cx);
                }
            }
            PreviewEvent::Step { forward } => self.look_step(*forward, cx),
            PreviewEvent::AimCard(start, pos, bounds) => self.aim_card(*start, *pos, *bounds, cx),
            PreviewEvent::Enlarge(at) => {
                let h=&mut self.quick_look.hover;
                h.enlarged=!h.enlarged;
                // Keep the restored preview under the pointer when returning
                // from the large stage, without moving a pinned card.
                h.restored_at=(!h.enlarged && h.pinned.is_none()).then_some(*at);
                if let Some(at) = h.restored_at
                    && let Some(frame) = h.pages.as_mut().and_then(|pages| pages.frame.as_mut())
                {
                    frame.origin = gpui::point(at.x - frame.size.width * 0.5, at.y - frame.size.height * 0.5);
                }
                h.close=None;
                self.preview.update(cx,|p,cx|p.reset_zoom(cx));
                self.push_preview_props(cx);
                cx.notify();
            }
            PreviewEvent::PinHover => self.toggle_hover_pin(window, None, cx),
            PreviewEvent::FloatHover(edge, at) => {
                if !self.hover_pinned() {
                    self.toggle_hover_pin(window, Some((*edge, *at)), cx);
                }
            }
            PreviewEvent::GrabHover(offset) => self.grab_hover(*offset),
            PreviewEvent::MoveHover(pos) => self.move_hover(*pos, cx),
            PreviewEvent::HoverCard(over) => self.hover_card(*over, cx),
            PreviewEvent::CloseLook => self.close_quick_look(cx),
            PreviewEvent::Pressed => self.pressed_preview(window, cx),
            PreviewEvent::SplitMoved => Self::save_preview_split(cx),
            PreviewEvent::TextMenu { position } => {
                self.open_preview_text_menu(*position, window, cx);
            }
        }
    }

    /// Ctrl+C: the text selected in the preview, while there is some (#273); `false` leaves the
    /// key to the files.
    pub(super) fn copy_preview_text(&self, cx: &gpui::App) -> bool {
        self.preview.read(cx).copy_text()
    }

    /// The "Show or hide the preview's details" command (#180).
    #[expect(
        clippy::unused_self,
        reason = "an action handler; the choice is the window's, not this pane's"
    )]
    pub(super) fn toggle_preview_details(
        &mut self,
        _: &super::TogglePreviewDetails,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        pane::toggle_info(cx);
    }

    /// The archive is a single keyboard stop. Only vetted file names may launch,
    /// using the same virtual archive paths as the mouse.
    pub(crate) fn archive_key(
        &mut self,
        k: &gpui::Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let p = self.preview.read(cx);
        let inside = p.archive_focus.is_focused(w);
        let key = k.key.as_str();
        let m = k.modifiers;
        if m.control
            || m.alt
            || m.platform
            || self.confirm_dialog.is_open()
            || self.context_menu.open.is_some()
        {
            return false;
        }
        if !inside
            && (key != "tab"
                || !self.list_focus.is_focused(w)
                || self.renaming.is_some()
                || self.quick_look.hover.visible.is_some()
                || !(self.quick_look.open || (self.preview_shown() && !m.shift)))
        {
            return false;
        }
        let Some(Preview {
            body: PreviewBody::Archive(items),
            path,
            ..
        }) = p.preview.as_ref()
        else {
            return false;
        };
        if !p.props.archive_can_launch || self.preview_target().as_ref().is_none_or(|v| &v.0 != path) {
            return false;
        }
        let valid = |i: &usize| {
            let e = &items.items[*i];
            !e.is_dir && pane::archive_member_name(&e.path)
        };
        let count = items.items.len();
        let at = p.archive_row.filter(|i| *i < count && valid(i));
        if inside && matches!(key, "tab" | "escape" | "space" | "enter") {
            if key == "enter" && w.key_event_is_held() { return true; }
            let launch = if key == "enter" {
                at.and_then(|i| {
                    Some(
                        arke_core::archive_path::ArchivePath::new(path, "")?
                            .join(&items.items[i].path)
                            .to_path(),
                    )
                })
            } else {
                None
            };
            w.focus(&self.list_focus, cx);
            self.preview.update(cx, |p, cx| {
                p.archive_row = None;
                cx.notify();
            });
            if key == "tab" && !m.shift && !self.quick_look.open {
                // From the side pane continue around the window instead of
                // trapping Tab between the archive and the main file list.
                w.dispatch_action(Box::new(crate::workspace::sidebar_keys::FocusNextStop),cx);
            } else if key != "tab" {
                self.close_quick_look(cx);
            }
            if let Some(file) = launch {
                self.open_file_elsewhere(file, cx);
            }
            return true;
        }
        let next = match key {
            "home" => (0..count).find(valid),
            "end" => (0..count).rev().find(valid),
            "tab" if m.shift => (0..count).rev().find(valid),
            "tab" => (0..count).find(valid),
            "up" => (0..at.unwrap_or(count)).rev().find(valid).or(at),
            "down" => (at.map_or(0, |i| i + 1)..count).find(valid).or(at),
            _ => return false,
        };
        let Some(i) = next else { return false };
        let focus = p.archive_focus.clone();
        let scroll = if self.quick_look.open {
            &p.previewer.look_scroll
        } else {
            &p.previewer.scroll
        };
        scroll.scroll_to_item(i);
        self.preview.update(cx, |p, cx| {
            p.archive_row = Some(i);
            cx.notify();
        });
        w.focus(&focus, cx);
        true
    }

    /// Quick Look's previous / next buttons: the item before or after the cursor, as ↑ and ↓ do
    /// in a list.
    fn look_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.quick_look.hover.visible.is_some(){
            self.turn_hover_media(forward,cx);
            return;
        }
        let Some(cursor) = self.current_cursor() else {
            return;
        };
        let next = if forward {
            cursor + 1
        } else if let Some(prev) = cursor.checked_sub(1) {
            prev
        } else {
            return;
        };
        if next < self.list_len() {
            self.select_index(next, cx);
        }
    }

    /// Results of the preview's background reads, which come to this pane's channel: handed on
    /// to the preview, which redraws on its own (this pane doesn't).
    pub(super) fn preview_result(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        let folder_total = matches!(event, AppEvent::PreviewFolderTotal { .. });
        if matches!(event, AppEvent::PreviewUnpacked { .. }) {
            // Quick Look's video starts when the pane is drawn (`sync_video`).
            cx.notify();
        }
        let generation = match &event {
            AppEvent::PanePdfPage(page) => page.generation,
            AppEvent::Preview { generation, .. }
            | AppEvent::PreviewUnpacked { generation, .. }
            | AppEvent::PreviewText { generation, .. }
            | AppEvent::PreviewCreated { generation, .. }
            | AppEvent::PreviewMedia { generation, .. }
            | AppEvent::PreviewProgram { generation, .. }
            | AppEvent::PreviewImages { generation, .. }
            | AppEvent::ZoomImage { generation, .. }
            | AppEvent::ZoomSvg { generation, .. }
            | AppEvent::PreviewFolderTotal { generation, .. } => *generation,
            _ => return,
        };
        let panes = std::iter::once(&self.preview)
            .chain(self.quick_look.side_folder.iter().map(|(folder, _)| folder));
        #[cfg(windows)]
        let panes = panes.chain(self.pins.iter().map(|pin| &pin.pane));
        let Some(target) = panes.into_iter().find(|pane| pane.read(cx).previewer.generation == generation) else {
            return;
        };
        target.update(cx, |p, cx| match event {
            AppEvent::Preview { generation, data } => p.handle_preview(generation, data, cx),
            AppEvent::PreviewUnpacked { generation, copy } => {
                p.unpacked(generation, copy);
                cx.notify();
            }
            AppEvent::PanePdfPage(page) => p.handle_pane_pdf_page(page, cx),
            AppEvent::PreviewText { generation, update } => {
                p.handle_preview_text(generation, update, cx);
            }
            AppEvent::PreviewCreated {
                generation,
                created,
            } => p.handle_preview_created(generation, created, cx),
            AppEvent::PreviewMedia {
                generation,
                details,
            } => p.handle_preview_media(generation, details, cx),
            AppEvent::PreviewProgram {
                generation,
                program,
            } => p.handle_preview_program(generation, program, cx),
            AppEvent::PreviewImages { generation, images } => {
                p.handle_preview_images(generation, images, cx);
            }
            AppEvent::ZoomImage { generation, image } => {
                p.handle_zoom_image(generation, image, cx);
            }
            AppEvent::ZoomSvg {
                generation,
                parsed,
                sharp,
            } => {
                p.handle_zoom_svg(generation, parsed, sharp, cx);
            }
            AppEvent::PreviewFolderTotal { generation, total } => {
                p.handle_folder_total(generation, total, cx);
            }
            _ => {}
        });
        if folder_total && let Some((path, bytes)) = target.read(cx).known_folder_total() {
            self.keep_asked_size(&path, bytes, cx);
        }
    }

    /// Tests: a read of the preview lands with `data`, as one from its thread would.
    #[cfg(test)]
    pub(crate) fn preview_landed_for_test(&mut self, data: PreviewData, cx: &mut Context<Self>) {
        let generation = self.preview.read(cx).previewer.generation;
        self.preview_result(AppEvent::Preview { generation, data }, cx);
    }

    /// Quick Look turns a PDF's pages or a presentation's slides (see
    /// [`PreviewPane::turn_pdf_page`]).
    pub(super) fn turn_pdf_page(&mut self, turn: PageTurn, cx: &mut Context<Self>) -> bool {
        self.preview.update(cx, |p, cx| p.turn_pdf_page(turn, cx))
    }

    /// Ctrl+= / Ctrl+- / Ctrl+0 in Quick Look (see [`PreviewPane::look_zoom_key`]).
    pub(super) fn look_zoom_key(
        &mut self,
        steps: Option<i32>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.preview
            .update(cx, |p, cx| p.look_zoom_key(steps, window, cx));
    }

    /// Ctrl+Shift+Enter in Quick Look (see [`PreviewPane::look_open_with_key`]).
    pub(super) fn look_open_with_key(&mut self, cx: &mut Context<Self>) {
        self.preview.update(cx, PreviewPane::look_open_with_key);
    }

    /// Pages such as Home cover the list, but still have the history controls.
    pub(crate) fn history_over_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        // A page replaces the file list, but the tab strip still owns its popup.
        if self.tab_folder_open() {
            self.validate_hover(cx);
        }
        let folders = (self.tab_folder_open() || self.history_folder_open())
            .then(|| self.folder_popups(window, cx))
            .flatten();
        let preview = if self.quick_look.hover.history.is_some() {
            self.sync_preview(cx);
            self.sync_video(window, cx);
            self.preview
                .update(cx, |pane, cx| pane.render_quick_look(window, cx))
        } else {
            if self.preview.read(cx).has_video_window() {
                self.hide_video_preview(window, cx);
            }
            None
        };
        match (folders, preview) {
            (Some(menu), Some(card)) => Some(div().absolute().child(menu).child(card).into_any_element()),
            (menu, card) => menu.or(card),
        }
    }

    /// A hidden pane will not run its render-time player cleanup.
    pub(crate) fn hide_video_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview.update(cx, |p,_| p.previewer.pane_movie = None);
        self.quick_look.folders = None;
        self.quick_look.hover_candidate = None;
        self.quick_look.hover.dismissed = None;
        self.cancel_hover_timer();
        if self.quick_look.hover.visible.is_some() || self.preview.read(cx).has_video_window() {
            self.close_quick_look(cx);
            self.sync_video(window, cx);
        }
    }

    /// Starts or closes the video Quick Look shows (see [`PreviewPane::sync_video`]).
    pub(super) fn sync_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_look.hover.floating.is_none() {
            let stop = !(self.preview_shown() || self.hosts_shared_preview()) || self.selection.len() > 1 || self.quick_look.open;
            self.preview.update(cx, |p, cx| {
                if stop { p.previewer.pane_movie = None; }
                p.sync_video(window, cx);
            });
        }
    }

    /// Left and Right in Quick Look on a playing video seek.
    pub(super) fn video_seek_by(&mut self, seconds: f64, cx: &mut Context<Self>) -> bool {
        self.preview
            .update(cx, |p, cx| p.video_seek_by(seconds, cx))
    }

    /// K plays or pauses the video Quick Look plays.
    pub(super) fn video_toggle_play(&mut self, cx: &mut Context<Self>) -> bool {
        self.preview.update(cx, PreviewPane::video_toggle_play)
    }

    /// F switches the video Quick Look plays to fullscreen and back.
    pub(super) fn video_toggle_fullscreen(&mut self, cx: &mut Context<Self>) -> bool {
        self.preview
            .update(cx, PreviewPane::video_toggle_fullscreen)
    }

    /// Esc leaves the video's fullscreen before it closes Quick Look.
    pub(super) fn video_leave_fullscreen(&mut self, cx: &mut Context<Self>) -> bool {
        self.preview.update(cx, PreviewPane::video_leave_fullscreen)
    }

    /// Space: the external preview program when that setting is set (it toggles its own preview,
    /// so Space again closes it, as QuickLook does), otherwise Arke's Quick Look. The setting is a
    /// command line, or a line for a named pipe with a command line as its fallback
    /// (`external.rs`). When neither works (exe gone, a pipe that isn't there and no fallback, a
    /// setting it can't read), Arke's Quick Look opens instead.
    pub(super) fn space_preview(&mut self, cx: &mut Context<Self>) {
        if !self.quick_look.open && (self.preview_shown() || self.hosts_shared_preview())
            && let Some(state)=&mut self.text_comparison {
            state.expanded=!state.expanded;
            cx.notify();
            return;
        }
        let program = crate::external::Preview::parse(
            &crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .external_preview,
        );
        // Servers (SFTP, WebDAV) and archives are Arke's own; another program can't read them.
        let item = (program.is_some() && !self.quick_look.open)
            .then(|| self.item_target(true))
            .flatten()
            .filter(|(path, _)| !arke_core::site::off_disk(path));
        let (Some(program), Some((item, _))) = (program, item) else {
            self.toggle_quick_look(cx);
            return;
        };
        let program = match program {
            Ok(program) => program,
            Err(err) => {
                log::info!("the external preview program setting can't be used, Quick Look: {err}");
                self.toggle_quick_look(cx);
                return;
            }
        };
        self.external_look.toggled(item.clone());
        let shell = Arc::clone(&self.services.shell);
        let (tx, rx) = flume::bounded(1);
        spawn_thread("external-preview", move || {
            let _ = tx.send(program.open(&*shell, &item));
        });
        cx.spawn(async move |this, cx| {
            let Ok(Err(err)) = rx.recv_async().await else {
                return;
            };
            log::info!("the external preview program did not start, Quick Look: {err}");
            let _ = this.update(cx, |this, cx| {
                this.external_look = ExternalLook::default();
                if !this.quick_look.open {
                    this.toggle_quick_look(cx);
                }
            });
        })
        .detach();
    }

    /// While the external preview is open, a selection that moved to another item is told to the
    /// program, once it rests (the "message on selection change" setting; empty: nothing is
    /// sent). Called on every render, so it costs nothing while the preview is closed.
    fn follow_external_preview(&mut self, cx: &mut Context<Self>) {
        let Some(told) = self.external_look.told.as_ref() else {
            return;
        };
        let store = crate::settings::SettingsStore::global(cx).read(cx);
        if store.settings.external_preview_switch.trim().is_empty() {
            return;
        }
        let Some((path, _)) = self
            .item_target(true)
            .filter(|(path, _)| !arke_core::site::off_disk(path))
        else {
            return;
        };
        let look = &self.external_look;
        if look.wanted.as_ref().unwrap_or(told) == &path {
            return;
        }
        let look = &mut self.external_look;
        look.wanted = Some(path);
        look.changes += 1;
        let change = look.changes;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EXTERNAL_SWITCH_DELAY).await;
            let _ = this.update(cx, |this, cx| this.send_external_switch(change, cx));
        })
        .detach();
    }

    /// The pause after selection change number `change` is over: tells the external preview
    /// program, unless the selection moved again (a later pause sends) or the preview closed.
    fn send_external_switch(&mut self, change: u64, cx: &mut Context<Self>) {
        let look = &mut self.external_look;
        if look.changes != change || look.told.is_none() {
            return;
        }
        let Some(path) = look.wanted.take() else {
            return;
        };
        if look.told.as_ref() == Some(&path) {
            return;
        }
        look.told = Some(path.clone());
        let settings = &crate::settings::SettingsStore::global(cx).read(cx).settings;
        let message = settings.external_preview_switch.clone();
        let Some(Ok(program)) = crate::external::Preview::parse(&settings.external_preview) else {
            return;
        };
        let shell = Arc::clone(&self.services.shell);
        spawn_thread("external-preview-switch", move || {
            if let Err(err) = program.switch(&*shell, &message, &path) {
                log::debug!("the external preview program wasn't told of the selection: {err}");
            }
        });
    }

    /// Space: toggle Quick Look. Closing fades the card out; the item (and zoom) stay until the
    /// fade is over so the ghost doesn't change under it.
    pub(super) fn toggle_quick_look(&mut self, cx: &mut Context<Self>) {
        if self.preview.read(cx).archive_row.is_some() {
            self.preview.update(cx,|p,cx| {p.archive_row=None; cx.notify();});
        }
        self.quick_look.hover.pending = None;
        if self.quick_look.open && self.quick_look.hover.visible.is_some() {
            if let Some((folder, _)) = self.quick_look.side_folder.take() {
                let full = self
                    .preview
                    .update(cx, |p, _| std::mem::take(&mut p.previewer.full));
                self.preview = folder;
                self.preview.update(cx, |p, cx| {
                    p.previewer.full = full;
                    cx.notify();
                });
            }
            self.quick_look.hover = Default::default();
            self.quick_look.open = false;
            self.after_quick_look(cx);
            self.push_preview_props(cx);
            cx.notify();
            return;
        }

        if !self.quick_look.open && self.quick_look.hover.visible.is_some(){self.prepare_gallery(cx);}
        self.quick_look.hover.enlarged=false;
        self.quick_look.open = !self.quick_look.open;
        if self.quick_look.open {
            self.quick_look.closing = None;
        } else {
            crate::motion::Leaving::start(self, (), |this| &mut this.quick_look.closing, cx);
            if self.quick_look.closing.is_some() {
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(crate::motion::EXIT + std::time::Duration::from_millis(40))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if !this.quick_look.open {
                            this.after_quick_look(cx);
                        }
                    });
                })
                .detach();
            } else {
                self.after_quick_look(cx);
            }
        }
        self.push_preview_props(cx);
        cx.notify();
    }

    /// Quick Look is closed (and done fading): back to normal zoom, and drop the item unless the
    /// preview pane shows it.
    fn after_quick_look(&mut self, cx: &mut Context<Self>) {
        let keep = self.display.preview_pane;
        self.preview.update(cx, |p, cx| p.after_look(keep, cx));
    }

    pub(crate) fn is_close_preview_key(key: &gpui::Keystroke) -> bool {
        key.key == "w" && key.modifiers == gpui::Modifiers::control()
    }

    /// Closes Quick Look if it's open (navigation, window deactivation, nothing left to show).
    pub(crate) fn close_quick_look(&mut self, cx: &mut Context<Self>) {
        self.quick_look.hover.pending = None;
        if self.quick_look.open {
            self.toggle_quick_look(cx);
        }
    }

    // ───────────────────────── PDF pages ─────────────────────────

    /// Width of the side preview this pane draws into: its own, or the split tab's shared one.
    fn preview_w(&self) -> Pixels {
        match self.pane.preview_host {
            Some(shared) if self.hosts_shared_preview() => shared.width,
            _ => self.measured.fit.preview_w,
        }
    }

    /// Split tab: the tab's shared preview shows this pane's item. A column view showing its
    /// own last column keeps the item there instead, so it isn't drawn twice.
    pub(super) fn hosts_shared_preview(&self) -> bool {
        self.pane.preview_host.is_some() && !self.preview_shown()
    }

    /// Takes the workspace's layout info for this pane. A side that stops being the shared
    /// preview's host drops its preview and any read still on the way, so a late result from
    /// the side left behind can't land anywhere and its images leave the GPU.
    pub(crate) fn set_pane_info(&mut self, info: super::PaneInfo, cx: &mut Context<Self>) {
        if self.pane == info {
            return;
        }
        let lost_host = self.pane.preview_host.is_some() && info.preview_host.is_none();
        self.pane = info;
        if lost_host && !self.quick_look.open && !self.preview_shown() {
            self.preview.update(cx, PreviewPane::forget);
        }
    }

    /// Divider on the preview pane's left edge: drag to resize the pane (app-wide), double click
    /// to go back to the automatic width. Same feel as the Details column dividers. In the column
    /// view it is the current folder column's divider instead (drag to size that column, double
    /// click to fit it to its names; the preview takes the rest).
    /// `in_gap`: a split tab's shared preview, whose edge is the gap left of its paper.
    pub(super) fn preview_resize_handle(
        &self,
        in_gap: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let gap = super::layout::shared_gap();
        // Centered on the gap, and no narrower than the pane's own edge when the gap is thin
        // (compact density): the rest reaches over the preview's edge.
        let hit_w = gap.max(theme::s_8());
        let hit = div()
            .absolute()
            .top_0()
            .bottom_0()
            // Starts on the border and covers the pane's padding: the list's scrollbar stops at
            // the border, so both stay easy to grab.
            .when(!in_gap, |d| d.left_0().w(theme::s_8()))
            // The gap lies over the right pane's box: keep the press from reaching that pane,
            // which would make it the active side and hand the preview (and this drag) over.
            .when(in_gap, |d| d.left(-(gap + hit_w) / 2.).w(hit_w).occlude());
        let line = div()
            .absolute()
            .top(if in_gap { theme::r_paper() } else { px(0.) })
            .bottom(if in_gap { theme::r_paper() } else { px(0.) })
            .left(if in_gap { hit_w / 2. - px(1.) } else { px(0.) })
            .w(px(2.))
            .when(in_gap, |d| d.rounded(theme::R_FULL));
        Splitter::new("preview-resize", gpui::CursorStyle::ResizeColumn)
            .round(in_gap)
            .dragging(self.preview_edge.drag_start.is_some())
            // Where the press started and the width then: the drag moves the edge by as much as
            // the cursor moved, so it neither jumps to the cursor nor lags behind it.
            .on_start(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                this.pressed_preview(window, cx);
                this.preview_edge.drag_start = Some((e.position.x, this.preview_w()));
                // In the column view this edge is the current folder column's divider.
                this.column_view.drag = (this.columns_active() && !in_gap).then(|| {
                    let current = crate::prefs::ViewColumn::Current;
                    (current, e.position.x, this.view_column_shown_width(current))
                });
            }))
            .on_double_click(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.pressed_preview(window, cx);
                if this.columns_active() && !in_gap {
                    this.fit_view_column(crate::prefs::ViewColumn::Current, window, cx);
                } else {
                    crate::prefs::set_preview_width(None, cx);
                    crate::prefs::set_preview_room(None, cx);
                    this.preview_edge.resized = true;
                    this.save_preview_width(cx);
                }
            }))
            .on_drag(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                this.drag_preview_edge(e.position.x, cx);
            }))
            .on_end(cx.listener(|this, _: &DragEnd, _, cx| {
                if this.preview_edge.drag_start.take().is_some() {
                    this.column_view.drag = None;
                    this.save_view_column_widths(cx);
                    this.save_preview_width(cx);
                    cx.notify();
                }
            }))
            .render(hit, line)
    }

    /// A press on the preview's dividers, which go no further: what a press anywhere in the
    /// preview does (it leaves the path and filter boxes), and in split view the side becomes
    /// the active one.
    fn pressed_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_on_press(cx);
        self.cancel_path_edit(window, cx);
    }

    /// The preview's edge moved during a drag, to `x`. The preview is anchored to the right edge:
    /// dragging left widens it by as much as the cursor moved since the press.
    fn drag_preview_edge(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some((col, from, start)) = self.column_view.drag {
            self.drag_view_column(col, start + x - from, cx);
            return;
        }
        let Some((from, start)) = self.preview_edge.drag_start else {
            return;
        };
        let input = self.fit_input(self.measured.paper_width, self.measured.screen.0.width);
        let (room, shared_room) = match self.pane.preview_host {
            Some(shared) if self.hosts_shared_preview() => (shared.room, shared.content),
            _ => (super::layout::preview_room(&input), input.bar),
        };
        let width = (start + from - x).clamp(super::layout::preview_min(), room);
        crate::prefs::set_preview_width(Some(width), cx);
        // The width is kept as a share of the room it was dragged in (see `layout::user_width`).
        crate::prefs::set_preview_room(Some(shared_room), cx);
        self.preview_edge.resized = true;
        cx.notify();
    }

    /// After dragging the preview pane's edge: save its width to settings (shared by all windows).
    pub(super) fn save_preview_width(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.preview_edge.resized) {
            return;
        }
        let width = crate::prefs::stored_preview_width();
        let room = crate::prefs::stored_preview_room();
        log::info!("preview pane width: {width:?} of {room:?}");
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |st| {
                    st.preview_width = width;
                    st.preview_room = room;
                },
                cx,
            );
        });
        cx.notify();
    }

    /// Tests: whether a divider of this pane (a Details column's, the column view's, the
    /// preview's edge or its boundary) is being dragged.
    #[cfg(test)]
    pub(crate) fn divider_drag_for_test(&self, cx: &gpui::App) -> bool {
        self.details.dragging()
            || self.column_view.drag.is_some()
            || self.preview_edge.drag_start.is_some()
            || self.preview.read(cx).split_held()
    }

    /// After dragging the boundary under the preview's frame (or resetting it): save the share to
    /// settings (all windows).
    fn save_preview_split(cx: &mut Context<Self>) {
        let share = crate::prefs::stored_preview_split();
        log::info!("preview split: {share:?}");
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|st| st.preview_split = share, cx);
        });
        cx.notify();
    }

    /// The side preview (pane or the column view's last column) is on and fits at this width.
    /// One switch (the Preview button's setting) controls both: in column view the preview
    /// column is the pane, and off leaves just the parent and current folder columns.
    pub(super) fn preview_shown(&self) -> bool {
        self.display.preview_pane && self.measured.fit.preview
    }

    /// Side preview pane (inside the paper, right of the list).
    /// What the preview pane shows, for screen readers: the item's name and details.
    pub(super) fn preview_a11y_description(&self, cx: &gpui::App) -> Option<String> {
        if self.selection.len() > 1 && !self.search.mode {
            return Some(tn!("preview.selected", self.selection.len()).into_owned());
        }
        self.preview.read(cx).a11y_description(cx)
    }

    pub(super) fn expanded_diff(&self,cx:&mut Context<Self>)->Option<AnyElement>{
        let state=self.text_comparison.as_ref()?;
        if !state.expanded || self.quick_look.open || !(self.preview_shown() || self.hosts_shared_preview()) {return None;}
        let panel=div().absolute().inset_0().bg(gpui::Rgba{a:1.,..theme::card()}).flex().flex_col().gap(theme::s_8()).p(theme::s_16()).occlude();
        Some(self.comparison_panel(panel,state.pair.clone(),cx))
    }

    pub(super) fn render_preview_pane(&self,cx:&mut Context<Self>) -> Option<AnyElement> {
        if !self.preview_shown() {
            return None;
        }
        let frame = || {
            preview_frame(self.measured.fit.preview_w)
                .border_l_1()
                .border_color(theme::line())
        };
        if self.quick_look.open && self.quick_look.side_folder.is_none() {
            // Quick Look shows the item itself, but the pane keeps its room: the list behind it
            // would otherwise reflow into more columns, and Up and Down would step by that many
            // instead of the rows seen when it opened.
            return Some(frame().into_any_element());
        }
        Some(self.side_preview(frame,cx))
    }

    /// What the side preview shows: a summary of a multiple selection in `frame` (previewing the
    /// cursor item means little then), else the preview, which draws its own frame from the
    /// props (`sync_preview` hands them over before this is drawn). Drawn as its own view, the
    /// preview redraws without this pane when a read lands.
    pub(super) fn side_preview(&self, frame: impl FnOnce() -> gpui::Div,cx:&mut Context<Self>) -> AnyElement {
        if self.selection.len() > 1 && !self.search.mode {
            if let Some(pair) = self.comparison_pair() {
                if self.text_comparison.as_ref().is_some_and(|s|s.expanded) {return frame().into_any_element();}
                return self.comparison_panel(frame(),pair,cx);
            }
            return self.selection_summary(frame());
        }
        self.quick_look
            .side_folder
            .as_ref()
            .map_or(&self.preview, |(folder, _)| folder)
            .clone()
            .into_any_element()
    }

    /// Modified-date range of the selection, from its oldest and newest modified time (a single
    /// value if all share the same minute).
    fn modified_range(
        &self,
        range: Option<(std::time::SystemTime, std::time::SystemTime)>,
    ) -> Option<String> {
        let (first, last) = range?;
        let shell = &self.services.shell;
        let (a, b) = (shell.format_time(first), shell.format_time(last));
        Some(if a == b {
            a
        } else {
            t!("preview.range", from = a, to = b).into_owned()
        })
    }

    /// Multi-select summary: count, files and folders, total size, modified range, counts by kind.
    fn selection_summary(&self, pane: gpui::Div) -> AnyElement {
        let count = self.selection.len();
        let subtle = |text: String| {
            div()
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
                .child(text)
        };
        let pane = pane.child(
            div()
                .font_weight(theme::FW_STRONG)
                .text_size(theme::fs_15())
                .child(tn!("preview.selected", count).into_owned()),
        );
        // The list on screen, so items in expanded tree folders count too.
        if self.view().is_none() {
            return pane.into_any_element();
        }
        // Counted once for the list and the selection, not on every frame. A long list is counted
        // in the background.
        let (Some(totals), Some(kinds)) = (self.selection_totals(), self.selection_kinds()) else {
            return pane
                .child(subtle(t!("props.calculating").into_owned()))
                .into_any_element();
        };
        let (files, dirs) = (totals.files, totals.dirs);
        let mut rows: Vec<(String, String)> = Vec::new();
        if let Some(size) = totals.size {
            let mut size = format_size(size);
            // Folders count once their size is known: how many aren't in it.
            if totals.uncounted_dirs > 0 {
                size.push_str(&tn!("sel.left_out", totals.uncounted_dirs));
            }
            rows.push((t!("preview.total_size").into_owned(), size));
        }
        if let Some(range) = self.modified_range(totals.modified) {
            rows.push((t!("preview.modified_range").into_owned(), range));
        }
        let other: usize = kinds.iter().skip(KINDS_SHOWN).map(|k| k.2).sum();
        // Don't write "0 files" when there are only files or only folders.
        let parts = match (files, dirs) {
            (_, 0) => tn!("preview.files_only", files),
            (0, _) => tn!("preview.dirs_only", dirs),
            _ => t!(
                "preview.selected_parts",
                files = tn!("preview.files_only", files),
                dirs = tn!("preview.dirs_only", dirs)
            ),
        };
        pane.child(subtle(parts.into_owned()))
            .child(PreviewPane::details_grid(rows))
            .child(
                div()
                    .mt(theme::s_8())
                    .child(subtle(t!("preview.by_type").into_owned())),
            )
            .children(kinds.iter().take(KINDS_SHOWN).map(|(label, kind, n)| {
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .text_size(theme::fs_12())
                    .child(kind_icon(*kind, theme::icon()))
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .child(
                        div()
                            .text_color(theme::text_subtle())
                            .child(arke_core::format::format_count(*n)),
                    )
            }))
            .when(other > 0, |d| {
                d.child(subtle(
                    t!(
                        "preview.other_types",
                        count = arke_core::format::format_count(other)
                    )
                    .into_owned(),
                ))
            })
            .into_any_element()
    }
}

fn portrait_side(
    tile: gpui::Bounds<Pixels>,
    at: gpui::Point<Pixels>,
    screen: gpui::Size<Pixels>,
) -> Option<(Pixels, bool)> {
    let above = tile.top();
    let below = screen.height - tile.bottom();
    let vertical = if below >= above {
        tile.bottom() - at.y
    } else {
        at.y - tile.top()
    };
    // Near the top of a tall photo the closest edge may leave barely any room
    // after the header, seek bar and rating. Prefer a usable side in that
    // case. Still allow a vertical placement in a narrow window.
    let squeezed = above.max(below) < tile.size.height.min(screen.height * 0.6);
    let min_room = crate::theme::scaled_px(204.) + px(8.);
    [(tile.right(), true), (tile.left(), false)]
        .into_iter()
        .filter(|&(x, right)| {
            let room = if right { screen.width - x } else { x };
            room >= min_room && (squeezed || (x - at.x).abs() < vertical)
        })
        .min_by(|a, b| {
            (a.0 - at.x)
                .abs()
                .partial_cmp(&(b.0 - at.x).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// Number of kinds listed in the multi-select summary
const KINDS_SHOWN: usize = 6;

#[cfg(test)]
impl PreviewBody {
    /// Tests: text preview content, as far as it was read with the head (lines joined by
    /// newlines).
    pub(crate) fn text(&self) -> Option<String> {
        match self {
            Self::Text { doc, .. } => Some(doc.head_text()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod code_tests {
    use std::path::Path;

    use super::pane::wrappable_path;
    use super::*;

    #[test]
    fn portrait_near_top_uses_a_roomy_side_instead_of_a_tiny_vertical_strip() {
        use gpui::{Bounds, point, size};
        let tile = Bounds::new(point(px(603.), px(230.)), size(px(268.), px(540.)));
        let window = size(px(1460.), px(1000.));
        let high = Bounds::new(point(px(603.), px(235.)), tile.size);
        assert_eq!(
            portrait_side(high, point(px(748.), px(238.)), window),
            Some((high.right(), true))
        );
        assert_eq!(
            portrait_side(high, point(px(714.), px(238.)), window),
            Some((high.left(), false))
        );
        let tall = size(px(1460.), px(1450.));
        assert_eq!(portrait_side(tile, point(px(718.), px(768.)), tall), None);
        let narrow = Bounds::new(point(px(60.), px(230.)), tile.size);
        assert_eq!(
            portrait_side(narrow, narrow.center(), size(px(380.), px(1000.))),
            None
        );
    }

    #[test]
    fn marks_are_split_per_line() {
        let text = "let a = 1; /* x\ny */ let";
        let lang = arke_core::highlight::lang_for("rs").unwrap();
        let marks = arke_core::highlight::highlight(text, lang);
        let lines = split_lines(text, &marks);
        assert_eq!(lines.len(), 2);
        let first: Vec<_> = lines[0]
            .marks
            .iter()
            .map(|(r, t)| (&lines[0].text[r.clone()], *t))
            .collect();
        assert_eq!(
            first,
            [
                ("let", Token::Keyword),
                ("1", Token::Number),
                ("/* x", Token::Comment)
            ]
        );
        let second: Vec<_> = lines[1]
            .marks
            .iter()
            .map(|(r, t)| (&lines[1].text[r.clone()], *t))
            .collect();
        assert_eq!(second, [("y */", Token::Comment), ("let", Token::Keyword)]);
    }

    /// A long location wraps between folders, not inside a name.
    #[test]
    fn paths_may_wrap_after_each_separator() {
        assert_eq!(
            wrappable_path(r"C:\Users\me\專案"),
            "C:\\\u{200b}Users\\\u{200b}me\\\u{200b}專案"
        );
        assert_eq!(wrappable_path("plain"), "plain");
        assert_eq!(wrappable_path(r"D:\My Files"), "D:\\\u{200b}My\u{a0}Files");
    }

    /// Markdown saved with lone CRs previewed empty (one line with a CR per paragraph), and a
    /// paragraph with form feeds vanished; both now split like text does.
    #[test]
    fn markdown_lines_end_at_every_hard_break() {
        assert_eq!(
            markdown_lines("# Title\r\rtext\r- item\r\nlast"),
            "# Title\n\ntext\n- item\nlast"
        );
        assert_eq!(markdown_lines("a\u{c}b\u{c}c"), "a\nb\nc");
        let long = "line\r".repeat(TEXT_LINES + 10);
        assert_eq!(markdown_lines(&long).lines().count(), TEXT_LINES);
    }

    /// A PNG of one color.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([10, 120, 200, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    /// Markdown pictures (#554): the ones in the folder are decoded; one that is missing, too big
    /// or not a picture, and any path out of the folder, is left out (it shows its description).
    #[test]
    fn markdown_pictures_come_from_the_folder_and_are_limited() {
        let fs = arke_core::fake::FakeFs::new();
        // Joined with this system's separator, as the preview joins what the document names.
        let docs = Path::new("docs");
        fs.set_content(docs.join("img").join("a.png"), png(8, 6));
        fs.set_content(docs.join("b.png"), png(4, 4));
        fs.set_content("up.png", png(4, 4));
        fs.set_content(r"C:\abs.png", png(4, 4));
        fs.set_content(docs.join("broken.png"), b"not a picture".to_vec());
        fs.set_content(
            docs.join("huge.png"),
            vec![0; arke_core::filetype::MAX_THUMBNAIL_SOURCE as usize + 1],
        );
        let sources: Vec<String> = [
            "img/a.png",
            "../up.png",
            r"C:\abs.png",
            "//srv/share/n.png",
            "https://example.com/w.png",
            "gone.png",
            "broken.png",
            "huge.png",
            "b.png",
        ]
        .map(String::from)
        .to_vec();
        let found = load::load_markdown_images(&*fs, docs, &sources);
        let names: Vec<&str> = found.iter().map(|(src, _)| src.as_str()).collect();
        assert_eq!(names, ["img/a.png", "b.png"]);
        assert_eq!((found[0].1.width, found[0].1.height), (8, 6));
    }

    /// A long document reads only so many pictures.
    #[test]
    fn markdown_pictures_are_capped() {
        let fs = arke_core::fake::FakeFs::new();
        let docs = Path::new("docs");
        let sources: Vec<String> = (0..load::MD_IMAGES_MAX + 10)
            .map(|i| {
                fs.set_content(docs.join(format!("{i}.png")), png(2, 2));
                format!("{i}.png")
            })
            .collect();
        let found = load::load_markdown_images(&*fs, docs, &sources);
        assert_eq!(found.len(), load::MD_IMAGES_MAX);
    }

    /// A CSV saved with lone CRs (old Mac Excel), or with CRs, VTs, FFs or NELs inside its fields,
    /// used to preview empty: the line reached DirectWrite with more breaks than GPUI reads.
    #[test]
    fn every_hard_break_ends_a_line() {
        let text = "a,1\rb,2\rc,3\rd,4\re,5\r\nf\u{b}g\u{c}h\u{85}i\u{2028}j\u{2029}k\n";
        let lines: Vec<_> = split_lines(text, &[])
            .into_iter()
            .map(|l| l.text.to_string())
            .collect();
        assert_eq!(
            lines,
            [
                "a,1", "b,2", "c,3", "d,4", "e,5", "f", "g", "h", "i", "j", "k", ""
            ]
        );
        let lang = arke_core::highlight::lang_for("rs").unwrap();
        let text = "let\r/* x */\rlet";
        let lines = split_lines(text, &arke_core::highlight::highlight(text, lang));
        assert_eq!(lines[1].marks, [(0..7, Token::Comment)]);
        assert_eq!(lines[2].marks, [(0..3, Token::Keyword)]);
    }

    #[test]
    fn crlf_lines_keep_marks_inside_the_text() {
        let text = "// a
let
";
        let lang = arke_core::highlight::lang_for("rs").unwrap();
        let lines = split_lines(text, &arke_core::highlight::highlight(text, lang));
        assert_eq!(lines[0].text.as_ref(), "// a");
        assert_eq!(lines[0].marks, [(0..4, Token::Comment)]);
        assert_eq!(lines[1].text.as_ref(), "let");
        assert_eq!(lines[1].marks, [(0..3, Token::Keyword)]);
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;

    #[test]
    fn page_turns_stop_at_the_ends() {
        assert_eq!(turned(0, 3, PageTurn::Next), Some(1));
        assert_eq!(turned(2, 3, PageTurn::Next), None);
        assert_eq!(turned(0, 3, PageTurn::Prev), None);
        assert_eq!(turned(2, 3, PageTurn::Prev), Some(1));
        assert_eq!(turned(1, 3, PageTurn::First), Some(0));
        assert_eq!(turned(1, 3, PageTurn::Last), Some(2));
        assert_eq!(turned(2, 3, PageTurn::Last), None);
        assert_eq!(turned(0, 1, PageTurn::Next), None);
        assert_eq!(turned(0, 0, PageTurn::Last), None);
    }
}

impl Explorer {
    fn recycle_preview(&mut self,path:&Path,window:&mut Window,cx:&mut Context<Self>) {
        if self.picker.is_some() || !self.hover_pinned() || self.confirm_dialog.is_open()
            || arke_core::site::off_disk(path) || arke_core::archive_path::in_archive(path)
            || !self.preview.read(cx).shown().is_some_and(|p|p.path == path && !p.entry.is_dir_like())
            || !self.preview_target().is_some_and(|(p,_)|p == path) {return;}
        let next = self.view().and_then(|entries| {
            let dir = self.current_path()?;
            let at = entries.iter().position(|e| dir.join(&*e.name) == path)?;
            entries[at+1..].iter().chain(entries[..at].iter().rev())
                .find(|e| !e.is_dir_like() && !e.is_cloud_placeholder())
                .map(|e|(dir.join(&*e.name),e.clone()))
        });
        self.delete_preview_path(path.to_owned(),next,window,cx);
    }

    pub(super) fn preview_deleted(&mut self,id:gpui::EntityId,path:&Path,next:Option<(PathBuf,Entry)>,cx:&mut Context<Self>) {
        self.with_preview(id,cx,|this,cx| {
            if !this.hover_pinned() || !this.preview_target().is_some_and(|(p,_)|p==path) {return;}
            this.quick_look.hover.turning=None;
            let target = match &mut this.quick_look.hover.pages {
                Some(p) => p.remove_current(),
                None => next,
            };
            if let Some((p,entry))=target {
                this.preview.update(cx,|pane,cx|pane.show(p.clone(),entry.clone(),cx));
                this.quick_look.hover.pinned=Some((p,entry));
                this.push_preview_props(cx);
                cx.notify();
            } else {
                this.quick_look.hover.pages=None;
                this.close_quick_look(cx);
            }
        });
    }
}
