// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The filter section of the search panel (Type, Size, Date modified, Contents) and the content
//! search for "this folder".
//!
//! Each filter is a dropdown button showing its value ("Type: Images"); it opens a menu with a
//! check on the current choice, and a set filter is a token with an × to remove it. The buttons
//! are a view of the box text: picking writes the term (`type:image`, `size:>1mb`, `dm:thisweek`,
//! `content:"…"`) through `arke_core::index_query::set_facet`, and every render reads the state
//! back from the text, so typing a term sets its button and removing the button removes the term.
//!
//! Content search in "this folder" reads the folder's files on a background thread and streams
//! matches into the filtered list; "subfolders" does it in the search service. "This PC" can't
//! (the index has names only), which the Contents switch and the result area say.

pub(super) mod labs;

pub(crate) fn facets() -> impl Iterator<Item = Facet> {
    FACETS.into_iter().chain(labs::enabled())
}

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use arke_core::content::{ContentMatcher, worth_reading};
use arke_core::filter::NameHits;
use arke_core::index_query::{
    self as iq, DatePreset, Facet, FacetState, Query, SizePreset, TypeFilter,
};
use arke_core::site::{Site, site_of};
use arke_core::{Entry, Gen, SortSpec};
use gpui::{
    AnimationExt as _, AnyElement, App, Bounds, ClickEvent, Context, Focusable as _, MouseButton,
    MouseDownEvent, Pixels, Task, Window, canvas, div, prelude::*, svg,
};
use rust_i18n::t;

use super::scope::{PanelItem, Scope};
use super::similar::SimilarRow;
use super::tagging::Among;
use super::{Explorer, spawn_thread};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::theme;

/// Minimum time between list updates while matches stream in.
const STREAM_EVERY: Duration = Duration::from_millis(80);
/// Files of a network folder read at once by a content search: each waits on a round trip to
/// the server, not on a disk here.
const NET_READERS: usize = 8;

/// Why the files in `dir` aren't read for their contents: on a server every one would be
/// downloaded, in an archive every one unpacked. `None` where they are.
fn no_contents(dir: &Path) -> Option<Cow<'static, str>> {
    match site_of(dir) {
        Site::Disk => None,
        Site::Archive(_) => Some(arke_core::archive_fs::not_available().into()),
        Site::Server(_) | Site::Unknown => Some(t!("filter.contents_remote")),
    }
}

/// The dropdown filters, in panel order.
pub(crate) const FACETS: [Facet; 3] = [Facet::Type, Facet::Size, Facet::Date];

/// Inputs a filter result depends on: directory, content version, sort, query, and whether the
/// names similar to it are listed too; when it asks for tags, the state of the list of those too.
/// Any change means recompute.
pub(super) type FilterKey = (
    Gen,
    u64,
    SortSpec,
    String,
    bool,
    Option<u64>,
    super::scope::SearchMethod,
);

/// A filter result and the inputs it was made from.
pub(super) struct Filtered {
    pub(super) key: FilterKey,
    pub(super) entries: Arc<Vec<Entry>>,
    /// How many of `entries`, the last, are only similar to the query (`explorer/similar.rs`).
    similar: usize,
    /// Whether the query could have similar names at all.
    possible: bool,
}

impl Filtered {
    /// What was `found` for `query` with the inputs `key`.
    pub(super) fn new(key: FilterKey, query: &Query, found: NameHits) -> Self {
        Self {
            key,
            entries: Arc::new(found.entries),
            similar: found.similar,
            possible: query.names != iq::NameMatch::Exact && iq::has_similar(&query.text),
        }
    }

    /// The extra row of this result, with the item it comes before.
    fn similar_row(&self) -> Option<(usize, SimilarRow)> {
        let opened = self.key.4;
        SimilarRow::of(self.entries.len(), self.similar, opened, || self.possible)
    }
}

/// The filter box's query applied to the folder shown: the last result, and the filter
/// computing the next one (in the background, or reading files for `content:`).
#[derive(Default)]
pub(super) struct ListFilter {
    /// The last result; shown while the next one is computed so the full list doesn't flash
    /// back.
    pub(super) result: Option<Filtered>,
    /// The inputs of the filter running now.
    pub(super) inflight: Option<FilterKey>,
    pub(super) task: Option<Task<()>>,
    /// Content search (`content:`) running over this folder's files.
    pub(super) content: Option<ContentFilter>,
}

impl ListFilter {
    /// No filter: the result goes, and a running filter or content search stops.
    pub(super) fn clear(&mut self) {
        self.result = None;
        self.inflight = None;
        self.task = None;
        self.content = None;
    }

    /// Takes the similar names off the result, which needs no new filter. Not while one is
    /// running: its own result, for what is asked now, comes instead.
    pub(super) fn drop_similar(&mut self) {
        if self.inflight.is_some() {
            return;
        }
        if let Some(result) = self.result.as_mut() {
            let exact = result.entries.len().saturating_sub(result.similar);
            result.entries = Arc::new(result.entries[..exact].to_vec());
            result.similar = 0;
            result.key.4 = false;
        }
    }
}

/// A running content search over the current folder. Dropping it stops the reader thread.
pub(crate) struct ContentFilter {
    cancel: Arc<AtomicBool>,
    /// Files read so far.
    read: Arc<AtomicUsize>,
    /// Files to read (known once the reader has applied the other filters).
    total: Arc<AtomicUsize>,
}

impl Drop for ContentFilter {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum Found {
    /// A matching file.
    Match(Match),
    Progress,
    Done,
}

/// A file with the text looked for in it.
struct Match {
    /// Its name is only similar to the one typed with that text, and not as typed.
    similar: bool,
    /// Its place among the files read.
    at: usize,
    entry: Entry,
}

/// What a content search's reader threads share.
struct Reading {
    fs: Arc<dyn arke_core::Fs>,
    matcher: ContentMatcher,
    dir: PathBuf,
    cancel: Arc<AtomicBool>,
    /// Files read so far.
    read: Arc<AtomicUsize>,
    /// Files to read.
    total: Arc<AtomicUsize>,
    tx: flume::Sender<Found>,
}

fn tag_facet(facet: Facet) -> bool {
    match facet {
        Facet::Tag => true,
        #[cfg(feature = "labs")]
        Facet::Labs(iq::LabFacet::Tags) => true,
        _ => false,
    }
}

/// Keep rating and tags together when they fit. Extra Labs media filters
/// start on their own row and wrap using the same rules.
fn wrap_filters(items: &[(Facet, Pixels)], width: Pixels, gap: Pixels) -> Vec<Vec<Facet>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut used = Pixels::ZERO;
    let mut i = 0;
    while i < items.len() {
        let (facet, w) = items[i];
        let pair = facet == Facet::Labs(iq::LabFacet::Rating)
            && items.get(i + 1).is_some_and(|next| tag_facet(next.0));
        let need = if pair && w + gap + items[i + 1].1 <= width {
            w + gap + items[i + 1].1
        } else {
            w
        };
        let media = |f| matches!(f, Facet::Labs(v) if v != iq::LabFacet::Rating && !tag_facet(f));
        if !row.is_empty()
            && (used + gap + need > width || (media(facet) && !media(items[i - 1].0)))
        {
            rows.push(std::mem::take(&mut row));
            used = Pixels::ZERO;
        }
        if !row.is_empty() {
            used += gap;
        }
        used += w;
        row.push(facet);
        i += 1;
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

/// Where the panel and its filter buttons were drawn last frame, so a filter's menu can open
/// right under its button inside the panel (screen readers then keep it in the panel's tree).
#[derive(Default)]
pub(crate) struct PanelGeometry {
    pub(super) panel: Option<Bounds<Pixels>>,
    pub(super) search_box: Option<Bounds<Pixels>>,
    pub(super) dropdown: Option<Bounds<Pixels>>,
    pub(super) target: Option<Bounds<Pixels>>,
    pub(super) presets: Option<Bounds<Pixels>>,
    pub(super) rows: Vec<Vec<Facet>>,
    buttons: [Option<Bounds<Pixels>>; 10],
    pub(super) scroll: gpui::ScrollHandle,
    pub(super) drag: crate::scrollbar::ScrollbarDrag,
}

/// Which bounds a [`measure`] element records.
#[derive(Clone, Copy)]
pub(super) enum Measured {
    Panel,
    SearchBox,
    Dropdown,
    Target,
    Presets,
    Button(usize),
}

impl PanelGeometry {
    /// Records `bounds`; true when they moved (redraw so the menu follows).
    fn set(&mut self, what: Measured, bounds: Bounds<Pixels>) -> bool {
        let slot = match what {
            Measured::Panel => &mut self.panel,
            Measured::SearchBox => &mut self.search_box,
            Measured::Dropdown => &mut self.dropdown,
            Measured::Target => &mut self.target,
            Measured::Presets => &mut self.presets,
            Measured::Button(ix) => &mut self.buttons[ix],
        };
        let moved = *slot != Some(bounds);
        *slot = Some(bounds);
        moved
    }
}

/// Anchor every dropdown to its button, including in short or scaled windows.
/// Place it outside the clipping scroll area and keep the options accessible.
pub(super) fn place_menu(
    panel: Bounds<Pixels>,
    button: Bounds<Pixels>,
    viewport_height: Pixels,
    count: usize,
    width: Pixels,
) -> (gpui::Div, Pixels) {
    let width = width.min(panel.size.width);
    let left = (button.left() - panel.left())
        .min(panel.size.width - width)
        .max(Pixels::ZERO);
    let gap = theme::s_4();
    let below = viewport_height - button.bottom() - gap - theme::s_8();
    let above = button.top() - gap - theme::s_8();
    let ideal = (theme::h_ctl_md() * (count as f32)
        + theme::menu_inset() * 2.
        + theme::s_4()
        + gpui::px(1.))
    .min(theme::scaled_px(360.));
    let up = below < ideal && above > below;
    let height = if up { above } else { below }
        .min(ideal)
        .max(theme::h_ctl_md());
    let positioned = div().absolute().left(left).w(width).map(|d| {
        if up {
            d.bottom(panel.bottom() - button.top() + gap)
        } else {
            d.top(button.bottom() - panel.top() + gap)
        }
    });
    (positioned, height)
}

/// Invisible element recording where its parent was drawn.
pub(super) fn measure(geometry: &Rc<RefCell<PanelGeometry>>, what: Measured) -> impl IntoElement {
    let geometry = Rc::clone(geometry);
    canvas(
        move |bounds, window, _| {
            if geometry.borrow_mut().set(what, bounds) {
                crate::redraw::after_this_frame(window);
            }
        },
        |_, (), _, _| {},
    )
    // Pinned to the corner: without insets an absolute child starts inside its parent's padding,
    // which put a filter's menu and the press that closes it off its button.
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Records the panel's bounds (place it inside the panel).
pub(crate) fn panel_measure(geometry: &Rc<RefCell<PanelGeometry>>) -> impl IntoElement {
    measure(geometry, Measured::Panel)
}

fn type_label(t: TypeFilter) -> Cow<'static, str> {
    match t {
        TypeFilter::Folder => t!("filter.type_folder"),
        TypeFilter::Document => t!("filter.type_document"),
        TypeFilter::Image => t!("filter.type_image"),
        TypeFilter::Audio => t!("filter.type_audio"),
        TypeFilter::Video => t!("filter.type_video"),
        TypeFilter::Archive => t!("filter.type_archive"),
        TypeFilter::Code => t!("filter.type_code"),
        TypeFilter::Executable => t!("filter.type_app"),
    }
}

fn size_label(p: SizePreset) -> Cow<'static, str> {
    match p {
        SizePreset::Over1Mb => t!("filter.size_over", size = "1 MB"),
        SizePreset::Over100Mb => t!("filter.size_over", size = "100 MB"),
        SizePreset::Over1Gb => t!("filter.size_over", size = "1 GB"),
        SizePreset::Empty => t!("filter.size_empty"),
    }
}

fn date_label(p: DatePreset) -> Cow<'static, str> {
    match p {
        DatePreset::Today => t!("filter.date_today"),
        DatePreset::ThisWeek => t!("filter.date_week"),
        DatePreset::ThisMonth => t!("filter.date_month"),
        DatePreset::ThisYear => t!("filter.date_year"),
    }
}

pub(crate) fn facet_name(facet: Facet) -> Cow<'static, str> {
    match facet {
        Facet::Type => t!("filter.type"),
        Facet::Size => t!("filter.size"),
        Facet::Date => t!("filter.date"),
        Facet::Content => t!("filter.contents"),
        Facet::Labs(f) => Cow::Owned(labs::name(f)),
        Facet::Tag => t!("tag.word"),
    }
}

/// The "no filter" row of a menu.
fn any_label(facet: Facet) -> Cow<'static, str> {
    match facet {
        Facet::Size => t!("filter.any_size"),
        Facet::Date => t!("filter.any_date"),
        Facet::Type | Facet::Content | Facet::Tag => t!("filter.any_type"),
        Facet::Labs(f) => Cow::Owned(labs::name(f)),
    }
}

const fn facet_id(facet: Facet) -> &'static str {
    match facet {
        Facet::Type => "filter-type",
        Facet::Size => "filter-size",
        Facet::Date => "filter-date",
        Facet::Content => "filter-contents",
        Facet::Labs(f) => labs::id(f),
        Facet::Tag => "filter-tag",
    }
}

const fn facet_slot(facet: Facet) -> usize {
    match facet {
        Facet::Type | Facet::Content => 0,
        Facet::Tag => 9,
        Facet::Size => 1,
        Facet::Date => 2,
        Facet::Labs(f) => 3 + f as usize,
    }
}

/// What a set filter shows: the preset's name, or the terms as typed. `None` when off.
fn state_label<T: Copy>(
    state: &FacetState<T>,
    label: impl Fn(T) -> Cow<'static, str>,
) -> Option<String> {
    match state {
        FacetState::Off => None,
        FacetState::Preset(p) => Some(label(*p).into_owned()),
        FacetState::Custom(raw) => Some(raw.clone()),
    }
}

/// What a condition token in the search box says (`search_tokens.rs`): the preset's name
/// ("Images", "This week"), or the term as typed.
pub(super) fn take_conditions(text: &str, typing: bool) -> (Vec<String>, String) {
    iq::take_conditions_with(text, typing, |s| labs::active(s).is_some())

}

pub(super) fn condition_label(term: &str) -> String {
    if let Some(f) = labs::active(term)
        && let Some(label) = labs::value(f, term)
    {
        return format!("{} {}", labs::name(f), label);
    }
    if let Some(names) = iq::tag_term_names(term) {
        return t!("tag.on_item", tags = names.join(&t!("tag.between"))).into_owned();
    }
    state_label(&iq::type_state(term), type_label)
        .or_else(|| state_label(&iq::size_state(term), size_label))
        .or_else(|| {
            state_label(
                &iq::date_state(term, crate::platform::sys::clock()),
                date_label,
            )
        })
        .unwrap_or_else(|| term.to_owned())
}

/// One row of a filter menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MenuChoice {
    pub(crate) label: String,
    /// The term it writes; `None` removes the filter.
    pub(crate) term: Option<String>,
    pub(crate) selected: bool,
}

/// Menu rows for one facet's state: "Any …" first, then terms typed by hand (kept as they are),
/// then the presets.
fn choices<T: Copy + PartialEq>(
    facet: Facet,
    state: &FacetState<T>,
    presets: &[T],
    label: impl Fn(T) -> Cow<'static, str>,
    term: impl Fn(T) -> &'static str,
) -> Vec<MenuChoice> {
    let mut out = vec![MenuChoice {
        label: any_label(facet).into_owned(),
        term: None,
        selected: *state == FacetState::Off,
    }];
    if let FacetState::Custom(raw) = state {
        out.push(MenuChoice {
            label: t!("filter.custom", term = raw).into_owned(),
            term: Some(raw.clone()),
            selected: true,
        });
    }
    out.extend(presets.iter().map(|p| MenuChoice {
        label: label(*p).into_owned(),
        term: Some(term(*p).to_owned()),
        selected: *state == FacetState::Preset(*p),
    }));
    out
}

impl Explorer {
    /// Replaces the box text the way a filter does and reruns the search, keeping the panel open.
    /// `arke.exe --search <text>`: a whole computer search for `text`, the box filled in and focused.
    pub(crate) fn search_computer(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_search_options();
        self.set_scope(crate::explorer::scope::Scope::Computer, cx);
        self.write_query(text, None, true, window, cx);
    }

    /// Focus stays in the panel when it has it (keyboard use); `focus_box` moves it to the box
    /// with the caret at `caret` (default: the end), for terms that need typing.
    pub(super) fn write_query(
        &mut self,
        text: String,
        caret: Option<usize>,
        focus_box: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The conditions become the box's tokens, the rest its text (`search_tokens.rs`); a caret
        // keeps its distance from the end, where `content:"…"` is.
        let (terms, rest) = take_conditions(&text, false);
        let rest = if self.search.method == super::scope::SearchMethod::Regex {
            self.filter_input.read(cx).query_text()
        } else {
            rest
        };
        let caret = caret.map(|at| rest.len().saturating_sub(text.len().saturating_sub(at)));
        self.filter_terms = terms;
        // Ctrl+Z in the box takes the filter back out.
        self.filter_input.update(cx, |input, cx| {
            input.replace_text(rest.clone(), cx);
            let at = caret.unwrap_or(rest.len());
            input.select_range(at..at, cx);
        });
        self.query = iq::join_conditions(&self.filter_terms, &rest);
        self.panel.strip_open = true;
        self.on_query_changed(cx);
        let focus = self.filter_input.read(cx).focus_handle(cx);
        if focus_box || !self.panel.focus.is_focused(window) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_facet(
        &mut self,
        facet: Facet,
        term: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Facet::Labs(f) = facet {
            self.panel.menu = None;
            self.write_query(
                labs::rewrite(self.query_syntax(), Some(f), term),
                None,
                false,
                window,
                cx,
            );
            return;
        }
        let text = iq::set_facet(self.query_syntax(), facet, term);
        self.panel.menu = None;
        self.write_query(text, None, false, window, cx);
    }

    pub(crate) fn toggle_contents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.method == super::scope::SearchMethod::Regex {
            return;
        }
        let on = !iq::has_content_term(self.query_syntax());
        let (terms, words) = take_conditions(&self.query, false);
        let text = iq::join_conditions(&terms, &iq::set_content_search(&words, on));
        // Empty `content:""`: put the caret between the quotes, ready to type.
        let empty = on && text.ends_with("\"\"");
        let caret = empty.then(|| text.len() - 1);
        self.panel.menu = None;
        self.write_query(text, caret, empty, window, cx);
    }

    /// Removes every filter (the name text stays; content text becomes name text again).
    pub(crate) fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut text = iq::set_content_search(self.query_syntax(), false);
        {
            text = labs::rewrite(&text, None, None);
        }
        for facet in FACETS.into_iter().chain([Facet::Tag]) {
            text = iq::set_facet(&text, facet, None);
        }
        self.panel.menu = None;
        self.write_query(text, None, false, window, cx);
    }

    /// Why Contents can't be used here: whole-PC search only knows names, and elsewhere see
    /// [`no_contents`].
    fn contents_unavailable(&self) -> Option<Cow<'static, str>> {
        if self.scope() == Scope::Computer {
            Some(t!("filter.contents_unavailable"))
        } else if self.search.method == super::scope::SearchMethod::Regex {
            Some(t!("filter.regex_names_only"))
        } else {
            self.display_path().and_then(no_contents)
        }
    }

    /// Contents can be switched now (it can always be turned off).
    pub(crate) fn contents_usable(&self) -> bool {
        self.contents_unavailable().is_none() || iq::has_content_term(self.query_syntax())
    }

    /// The value a Type, Size or Date filter shows; `None` when off.
    pub(crate) fn facet_value(&self, facet: Facet) -> Option<String> {
        let text = self.query_syntax();
        match facet {
            Facet::Type => state_label(&iq::type_state(text), type_label),
            Facet::Size => state_label(&iq::size_state(text), size_label),
            Facet::Date => state_label(
                &iq::date_state(text, crate::platform::sys::clock()),
                date_label,
            ),
            Facet::Content => iq::has_content_term(text).then(|| facet_name(facet).into_owned()),
            Facet::Labs(f) => labs::value(f, text),
            Facet::Tag => iq::has_tag_term(text).then(|| {
                iq::tokens(text)
                    .iter()
                    .filter_map(|(_, term)| iq::tag_term_names(term))
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", ")
            }),
        }
    }

    /// Some filter is set (Clear filters shows).
    pub(crate) fn any_filter(&self) -> bool {
        facets().any(|f| self.facet_value(f).is_some())
            || iq::has_content_term(self.query_syntax())
            || iq::has_tag_term(self.query_syntax())
    }

    /// Rows of `facet`'s menu for the current text.
    pub(crate) fn menu_choices(&self, facet: Facet, cx: &App) -> Vec<MenuChoice> {
        let text = self.query_syntax();
        match facet {
            Facet::Type => choices(
                facet,
                &iq::type_state(text),
                &TypeFilter::ALL,
                type_label,
                type_term,
            ),
            Facet::Size => choices(
                facet,
                &iq::size_state(text),
                &SizePreset::ALL,
                size_label,
                SizePreset::term,
            ),
            Facet::Date => choices(
                facet,
                &iq::date_state(text, crate::platform::sys::clock()),
                &DatePreset::ALL,
                date_label,
                DatePreset::term,
            ),
            Facet::Content => Vec::new(),
            Facet::Tag => {
                let mut choices = vec![MenuChoice {
                    label: t!("filter.remove").into_owned(),
                    term: None,
                    selected: !iq::has_tag_term(text),
                }];
                choices.extend(crate::tags::tags(cx).into_iter().map(|tag| MenuChoice {
                    term: Some(iq::tag_term("tag", [tag.name.as_str()])),
                    selected: self.facet_value(facet).as_deref() == Some(tag.name.as_str()),
                    label: tag.name,
                }));
                choices
            }
            Facet::Labs(f) => labs::choices(f, text),
        }
    }

    /// Opens `facet`'s menu (or closes it when open) with the cursor on the current choice, shown
    /// when opened with the keys (`keys`). The panel takes keyboard focus so the arrows move in the
    /// menu.
    pub(crate) fn toggle_filter_menu(
        &mut self,
        facet: Facet,
        keys: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel.extra = None;
        self.panel.presets.editor = None;
        if self.panel.menu == Some(facet) {
            self.panel.menu = None;
        } else {
            self.panel.menu = Some(facet);
            self.panel.geometry.borrow_mut().scroll = gpui::ScrollHandle::new();
            self.panel.menu_keys = keys;
            self.panel.menu_cursor = self
                .menu_choices(facet, cx)
                .iter()
                .position(|c| c.selected)
                .unwrap_or(0);
        }
        self.panel.cursor = PanelItem::Filter(facet);
        self.panel.strip_open = true;
        window.focus(&self.panel.focus, cx);
        cx.notify();
    }

    /// Picks row `ix` of `facet`'s menu and closes it.
    pub(crate) fn pick_menu_choice(
        &mut self,
        facet: Facet,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(choice) = self.menu_choices(facet, cx).into_iter().nth(ix) {
            self.set_facet(facet, choice.term.as_deref(), window, cx);
        }
        self.panel.menu = None;
        cx.notify();
    }

    /// Measure the actual translated chips, including values in bold and the
    /// removal button. Keyboard navigation reads the same rows as the renderer.
    pub(super) fn measure_filter_rows(&self, width: Pixels, window: &Window, cx: &App) {
        let mut items = Vec::new();
        let mut enabled = facets().collect::<Vec<_>>();
        // The native tag store and the optional Labs label store each have
        // their own syntax. Offer one button and keep either kind of typed chip.
        if !enabled.iter().copied().any(tag_facet)
            && crate::tags::on(cx)
            && !crate::tags::tags(cx).is_empty()
        {
            let after_rating = usize::from(enabled.contains(&Facet::Labs(iq::LabFacet::Rating)));
            enabled.insert(FACETS.len() + after_rating, Facet::Tag);
        }
        for facet in enabled {
            let name = facet_name(facet);
            let label = |s: &str, weight| {
                super::top_bar::text_width(s, theme::fs_12(), weight, window).ceil()
            };
            let inner = if let Some(value) = self.facet_value(facet) {
                label(&format!("{name}:"), gpui::FontWeight::NORMAL)
                    + label(&value, theme::FW_STRONG).min(theme::filter_value_max_w())
                    + theme::s_6() * 2.
                    + theme::s_20()
                    + theme::s_4()
            } else {
                label(&name, gpui::FontWeight::NORMAL)
                    + theme::s_6()
                    + theme::icon_sm()
                    + theme::s_8()
            };
            items.push((facet, inner + theme::scaled_px(10.) + gpui::px(2.)));
        }
        let rows = wrap_filters(&items, width, theme::s_6());
        self.panel.geometry.borrow_mut().rows = rows;
    }

    /// The filter heading and buttons, in their keyboard order.
    pub(super) fn render_filter_section(
        &self,
        cursor: Option<PanelItem>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let clear = self.any_filter().then(|| {
            let at = cursor == Some(PanelItem::ClearFilters);
            crate::components::Button::new("filter-clear-all", t!("filter.clear_all").into_owned())
                .variant(crate::components::ButtonVariant::Subtle)
                .into_div()
                // The panel's keyboard cursor: the ring of a focused control (the panel keeps the
                // real focus in its search box).
                .when(at, |d| {
                    d.aria_active_descendant().shadow(theme::focus_ring())
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.clear_filters(window, cx);
                }))
                .into_any_element()
        });
        let geometry = self.panel.geometry.borrow();
        let rows = geometry.rows.iter().map(|row| {
            div()
                .flex()
                .gap(theme::s_6())
                .children(row.iter().copied().map(|facet| {
                    let at = cursor == Some(PanelItem::Filter(facet));
                    self.filter_button(facet, at, cx)
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(super::scope::panel_heading(t!("filter.section"), clear))
            .child(
                div()
                    .id("filter-group")
                    .a11y(gpui::Role::Group, t!("filter.section"))
                    .flex()
                    .flex_col()
                    .gap(theme::s_6())
                    .children(rows),
            )
            .into_any_element()
    }

    /// A Type / Size / Date dropdown: "Type ⌄" when off; when set, a token "Type: Images ×".
    fn filter_button(&self, facet: Facet, at: bool, cx: &mut Context<Self>) -> AnyElement {
        use crate::workspace::TooltipBelowExt as _;
        let value = self.facet_value(facet);
        let set = value.is_some();
        let open = self.panel.menu == Some(facet);
        let name = facet_name(facet).into_owned();
        let spoken = value
            .clone()
            .unwrap_or_else(|| any_label(facet).into_owned());
        let remove = value.as_ref().map(|v| {
            let label = t!("filter.remove_named", name = format!("{name}: {v}")).into_owned();
            crate::components::IconButton::new(
                match facet {
                    Facet::Type => "filter-type-clear",
                    Facet::Size => "filter-size-clear",
                    Facet::Date | Facet::Content => "filter-date-clear",
                    Facet::Tag => "filter-tag-clear",
                    Facet::Labs(f) => labs::clear_id(f),
                },
                Icon::Close,
                label,
            )
            .size(crate::components::IconButtonSize::Small)
            .into_div()
            // A button in the panel's row of filters: its tooltip below it.
            .tooltip_below(t!("filter.remove").into_owned())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.set_facet(facet, None, window, cx);
            }))
        });
        div()
            .id(facet_id(facet))
            .a11y_combo_named(name.clone(), spoken, open)
            .a11y_open_close(open, cx.entity().downgrade(), move |this, window, cx| {
                this.toggle_filter_menu(facet, true, window, cx);
            })
            .when(set, |d| d.aria_keyshortcuts("Delete"))
            .when(
                at && !open,
                gpui::StatefulInteractiveElement::aria_active_descendant,
            )
            .relative()
            .flex_none()
            .h(theme::h_ctl_md())
            .pl(theme::scaled_px(10.))
            .max_w_full()
            // The ×'s center sits 14 px from the edge.
            .pr(if set { theme::s_4() } else { theme::s_8() })
            .flex()
            .items_center()
            .gap(theme::s_6())
            .rounded(theme::r_8())
            .border_1()
            .cursor_pointer()
            .text_size(theme::fs_12())
            .text_color(theme::text())
            .whitespace_nowrap()
            .border_color(if set {
                theme::clear()
            } else {
                theme::line_strong()
            })
            .when(at, |d| d.shadow(theme::focus_ring()))
            .when(set, |d| d.bg(theme::signal_wash()))
            .when(!set, |d| {
                d.bg(if open {
                    theme::wash_strong()
                } else {
                    theme::wash()
                })
                .hover(|s| s.bg(theme::wash_strong()))
            })
            .child(measure(
                &self.panel.geometry,
                Measured::Button(facet_slot(facet)),
            ))
            .child(div().child(if set { format!("{name}:") } else { name }))
            .when_some(value, |d, v| {
                d.child(
                    div()
                        .min_w_0()
                        .max_w(theme::filter_value_max_w())
                        .truncate()
                        .font_weight(theme::FW_STRONG)
                        .child(v),
                )
            })
            .when(!set, |d| d.child(chevron()))
            .children(remove)
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.toggle_filter_menu(facet, e.is_keyboard(), window, cx);
            }))
            .into_any_element()
    }

    /// Row `ix` of `facet`'s menu (`count` rows): a check on the current choice, `at` the
    /// keyboard row (`focused`: reported as focused).
    fn menu_option(
        facet: Facet,
        ix: usize,
        count: usize,
        choice: MenuChoice,
        focused: bool,
        at: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        crate::components::DropdownOption::new((facet_id(facet), ix), choice.label)
            .selected(choice.selected)
            .highlighted(at)
            .focused(focused)
            .position(ix, count)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.pick_menu_choice(facet, ix, window, cx);
            }))
            .into_any_element()
    }

    /// The open filter's menu, placed under its button. Drawn last inside the panel so it covers
    /// what is below; `keyboard`: the panel has focus (the cursor row is reported as focused).
    pub(super) fn render_filter_menu(
        &self,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let facet = self.panel.menu?;
        let choices = self.menu_choices(facet, cx);
        let count = choices.len();
        let g = self.panel.geometry.borrow();
        let width = if matches!(facet, Facet::Labs(_) | Facet::Tag) {
            theme::scaled_px(300.)
        } else {
            theme::filter_menu_w().max(theme::scaled_px(218.))
        };
        let (anchor, height) = place_menu(
            g.panel?,
            g.buttons[facet_slot(facet)]?,
            self.measured.screen.0.height,
            count,
            width,
        );
        if self.panel.menu_keys {
            let ix = self.panel.menu_cursor;
            g.scroll.scroll_to_item(ix + usize::from(ix > 0));
        }
        let mut rows: Vec<AnyElement> = Vec::with_capacity(count + 1);
        for (ix, choice) in choices.into_iter().enumerate() {
            let at = ix == self.panel.menu_cursor;
            rows.push(Self::menu_option(
                facet,
                ix,
                count,
                choice,
                keyboard && at,
                self.panel.menu_keys && at,
                cx,
            ));
            // "Any …" stands apart from the choices.
            if ix == 0 {
                rows.push(crate::components::dropdown_divider().into_any_element());
            }
        }
        Some(
            anchor
                .child(
                    crate::components::Dropdown::new(("filter-menu", facet_slot(facet)), count)
                        .label(facet_name(facet).into_owned())
                        .scrolls(true)
                        .children(rows)
                        .into_div()
                        .relative()
                        .w_full()
                        .track_scroll(&g.scroll)
                        .max_h(height)
                        .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                        })
                        // A press anywhere else closes it, like any menu. Its own button is left
                        // to the button's click, which closes it (closing here would reopen it).
                        .on_mouse_down_out({
                            let geometry = Rc::clone(&self.panel.geometry);
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                let on_button = geometry.borrow().buttons[facet_slot(facet)]
                                    .is_some_and(|b| b.contains(&e.position));
                                if !on_button && this.panel.menu == Some(facet) {
                                    this.panel.menu = None;
                                    cx.notify();
                                }
                            })
                        })
                        // A dropdown's list appears as a menu does: a short fade in place.
                        .with_animation(
                            ("filter-menu-appear", facet_slot(facet)),
                            crate::motion::menu_enter(),
                            crate::motion::fade_in,
                        ),
                )
                .child(measure(&self.panel.geometry, Measured::Dropdown))
                .child(crate::scrollbar::scrollbar(
                    g.scroll.clone(),
                    Rc::clone(&g.drag),
                ))
                .into_any_element(),
        )
    }

    /// "Search file contents" switch, with what it does or why it can't be used here.
    pub(super) fn contents_row(&self, at: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = iq::has_content_term(self.query_syntax());
        let usable = self.contents_usable();
        let label = t!("filter.contents_tip").into_owned();
        let detail = self
            .contents_unavailable()
            .unwrap_or_else(|| t!("filter.contents_desc"))
            .into_owned();
        div()
            .id("filter-contents")
            .a11y(gpui::Role::Switch, label.clone())
            .aria_toggled(crate::a11y::toggled(on))
            .aria_description(detail.clone())
            .a11y_disabled(!usable)
            .when(at, gpui::StatefulInteractiveElement::aria_active_descendant)
            .min_h(theme::h_ctl())
            // The text lines up with the rest of the panel; hover and focus reach past it.
            .mx(-theme::s_8())
            .px(theme::s_8())
            .py(theme::s_4())
            .flex()
            .items_center()
            .gap(theme::s_12())
            .rounded(theme::r_8())
            .when(at, |d| d.shadow(theme::focus_ring()))
            .when(usable, |d| {
                d.cursor_pointer().hover(|s| s.bg(theme::wash()))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(theme::fs_13())
                            .text_color(if usable {
                                theme::text()
                            } else {
                                theme::text_muted()
                            })
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_subtle())
                            .child(detail),
                    ),
            )
            // The row takes the click and tells screen readers about the switch.
            .child(crate::components::Switch::look(on, usable))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if this.contents_usable() {
                    this.panel.cursor = PanelItem::Contents;
                    this.toggle_contents(window, cx);
                }
            }))
            .into_any_element()
    }

    /// Content search in this folder is running.
    pub(crate) const fn content_searching(&self) -> bool {
        self.filter.content.is_some() && self.filter.inflight.is_some()
    }

    /// Context bar text for a content search in this folder.
    pub(super) fn content_info(&self) -> Option<String> {
        let filter = self.filter.content.as_ref()?;
        let read = filter.read.load(Ordering::Relaxed);
        let total = filter.total.load(Ordering::Relaxed);
        Some(if self.content_searching() {
            t!(
                "info.content_reading",
                read = arke_core::format::format_count(read),
                total = arke_core::format::format_count(total)
            )
            .into_owned()
        } else {
            tn!("info.content_read", total).into_owned()
        })
    }

    /// The inputs of the filter of the list as it is now.
    pub(super) fn filter_key(&self, cx: &App) -> Option<FilterKey> {
        let model = self.model.as_ref()?;
        Some((
            model.generation,
            model.version,
            model.sorted_by,
            self.query.clone(),
            self.similar_opened(),
            self.tags_revision(cx),
            self.search.method,
        ))
    }

    /// The filter result on show; `None` without a filter, and before the folder's first result.
    pub(super) fn shown_filter(&self) -> Option<&Filtered> {
        let generation = self.model.as_ref()?.generation;
        self.filter
            .result
            .as_ref()
            .filter(|f| self.is_filtering() && f.key.0 == generation)
    }

    /// The extra row of the folder's filtered list, with the item it comes before.
    pub(super) fn filter_similar_row(&self) -> Option<(usize, SimilarRow)> {
        self.shown_filter()?.similar_row()
    }

    /// Starts reading this folder's files for `query`'s content text; matches stream into the
    /// filtered list. Replacing or dropping `filter.content` stops it. The files are those whose
    /// name is as typed, and then the similar ones once they were opened or when none of the
    /// others has the text; only those `among` when tags are asked for too.
    pub(super) fn start_content_filter(
        &mut self,
        key: FilterKey,
        entries: Arc<Vec<Entry>>,
        query: Query,
        among: Option<Among>,
        cx: &mut Context<Self>,
    ) {
        let (Some(matcher), Some(dir)) = (
            query.content_needle().and_then(ContentMatcher::new),
            self.model.as_ref().map(|m| m.path.clone()),
        ) else {
            return;
        };
        // No matches, and say why.
        if let Some(why) = no_contents(&dir) {
            self.filter.content = None;
            self.filter.inflight = None;
            self.filter.result = Some(Filtered::new(key, &query, NameHits::default()));
            self.notice.text = Some(why.into_owned());
            cx.notify();
            return;
        }
        let filter = ContentFilter {
            cancel: Arc::new(AtomicBool::new(false)),
            read: Arc::new(AtomicUsize::new(0)),
            total: Arc::new(AtomicUsize::new(0)),
        };
        let (tx, rx) = flume::unbounded::<Found>();
        let reading = Reading {
            fs: Arc::clone(&self.services.fs),
            matcher,
            dir,
            cancel: Arc::clone(&filter.cancel),
            read: Arc::clone(&filter.read),
            total: Arc::clone(&filter.total),
            tx,
        };
        self.filter.content = Some(filter);
        // Start empty: the last query's matches would be wrong for this one.
        self.filter.result = Some(Filtered::new(key.clone(), &query, NameHits::default()));
        self.filter.inflight = Some(key.clone());
        let (asked, similar) = (query.clone(), key.4);
        spawn_thread("content-filter", move || {
            reading.run(&entries, &asked, among.as_ref(), similar);
        });
        self.filter.task = Some(cx.spawn(async move |this, cx| {
            let mut found: Vec<Match> = Vec::new();
            loop {
                let mut done = rx
                    .recv_async()
                    .await
                    .map_or(true, |msg| take(msg, &mut found));
                // Take whatever else is ready, so matches arrive in batches.
                while !done && let Ok(msg) = rx.try_recv() {
                    done = take(msg, &mut found);
                }
                let hits = NameHits {
                    entries: found.iter().map(|m| m.entry.clone()).collect(),
                    similar: found.iter().filter(|m| m.similar).count(),
                };
                let current = this
                    .update(cx, |this, cx| {
                        if this.filter.inflight.as_ref() != Some(&key) {
                            return false;
                        }
                        this.filter.result = Some(Filtered::new(key.clone(), &query, hits));
                        if done {
                            this.filter.inflight = None;
                        }
                        this.drop_filtered_out();
                        this.resolve_cursor();
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !current || done {
                    return;
                }
                cx.background_executor().timer(STREAM_EVERY).await;
            }
        }));
    }
}

impl Reading {
    /// Reads the files among `entries` that `query` is for: those named as typed, then the
    /// similar ones if `similar` asks for them or none of the others has the text (as a search
    /// of the subfolders falls back to them).
    fn run(&self, entries: &[Entry], query: &Query, among: Option<&Among>, similar: bool) {
        let (names, mut others) = candidates(entries, query, among, similar);
        let found = self.read_files(names, false) || self.cancel.load(Ordering::Relaxed);
        if !(found || similar) && others.is_empty() && iq::has_similar(&query.text) {
            others = candidates(entries, query, among, true).1;
        }
        self.read_files(others, true);
        if !self.cancel.load(Ordering::Relaxed) {
            let _ = self.tx.send(Found::Done);
        }
    }

    /// Reads those of `files` worth it, sending matches and progress. On a file server each file
    /// waits on a round trip: several are read at once. Matches carry their place in the folder,
    /// so the list keeps the folder's order. Whether there was a match.
    fn read_files(&self, files: Vec<Entry>, similar: bool) -> bool {
        let files: Vec<Entry> = files.into_iter().filter(worth_reading).collect();
        self.total.fetch_add(files.len(), Ordering::Relaxed);
        let _ = self.tx.send(Found::Progress);
        let readers = if arke_core::fs::is_network_path(&self.dir) {
            NET_READERS
        } else {
            1
        };
        let next = AtomicUsize::new(0);
        let found = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..readers.min(files.len()) {
                scope.spawn(|| {
                    let mut last = Instant::now();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(entry) = files.get(at) else {
                            return;
                        };
                        if self.cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        let path = self.dir.join(&*entry.name);
                        let hit = self.matcher.find_in(&*self.fs, &path, &self.cancel);
                        self.read.fetch_add(1, Ordering::Relaxed);
                        if hit.is_some() {
                            found.store(true, Ordering::Relaxed);
                            let _ = self.tx.send(Found::Match(Match {
                                similar,
                                at,
                                entry: entry.clone(),
                            }));
                        } else if last.elapsed() >= STREAM_EVERY {
                            let _ = self.tx.send(Found::Progress);
                            last = Instant::now();
                        }
                    }
                });
            }
        });
        found.into_inner()
    }
}

/// The entries `query`'s name text and conditions leave: those named as typed, and the similar
/// ones.
fn candidates(
    entries: &[Entry],
    query: &Query,
    among: Option<&Among>,
    similar: bool,
) -> (Vec<Entry>, Vec<Entry>) {
    let mut names = super::tagging::find(entries, query, among, similar);
    let exact = names.entries.len() - names.similar;
    let others = names.entries.split_off(exact);
    (names.entries, others)
}

/// Adds a match in its place in the folder, the similar names after the others; true once the
/// readers are done.
fn take(msg: Found, found: &mut Vec<Match>) -> bool {
    match msg {
        Found::Match(hit) => {
            let place = found.partition_point(|m| (m.similar, m.at) < (hit.similar, hit.at));
            found.insert(place, hit);
            false
        }
        Found::Progress => false,
        Found::Done => true,
    }
}

/// The term a Type choice writes.
const fn type_term(t: TypeFilter) -> &'static str {
    match t {
        TypeFilter::Folder => "type:folder",
        TypeFilter::Document => "type:document",
        TypeFilter::Image => "type:image",
        TypeFilter::Audio => "type:audio",
        TypeFilter::Video => "type:video",
        TypeFilter::Archive => "type:archive",
        TypeFilter::Code => "type:code",
        TypeFilter::Executable => "type:app",
    }
}

/// Down chevron of a closed dropdown.
pub(super) fn chevron() -> impl IntoElement {
    svg()
        .path(Icon::ChevronRight.path())
        .flex_none()
        .size(theme::icon_sm())
        .text_color(theme::text_muted())
        .with_transformation(gpui::Transformation::rotate(gpui::radians(
            std::f32::consts::FRAC_PI_2,
        )))
}

#[cfg(test)]
impl Explorer {
    /// The search panel's bounds and `facet`'s button, as last drawn.
    pub(crate) fn panel_geometry_for_test(
        &self,
        facet: Facet,
    ) -> (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
        let g = self.panel.geometry.borrow();
        (g.panel, g.buttons[facet_slot(facet)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_start_with_any_and_keep_typed_terms() {
        let off = choices(
            Facet::Size,
            &FacetState::<SizePreset>::Off,
            &SizePreset::ALL,
            size_label,
            SizePreset::term,
        );
        assert_eq!(off.len(), 1 + SizePreset::ALL.len());
        assert!(off[0].selected && off[0].term.is_none());
        let preset = choices(
            Facet::Size,
            &FacetState::Preset(SizePreset::Over1Gb),
            &SizePreset::ALL,
            size_label,
            SizePreset::term,
        );
        let picked: Vec<Option<&str>> = preset
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.term.as_deref())
            .collect();
        assert_eq!(picked, [Some("size:>1gb")]);
        let custom = choices(
            Facet::Size,
            &FacetState::<SizePreset>::Custom("size:>5mb".into()),
            &SizePreset::ALL,
            size_label,
            SizePreset::term,
        );
        assert_eq!(custom[1].term.as_deref(), Some("size:>5mb"));
        assert!(custom[1].selected && !custom[0].selected);
    }

    #[test]
    fn type_terms_round_trip_through_the_query() {
        for t in TypeFilter::ALL {
            assert_eq!(iq::type_state(type_term(t)), FacetState::Preset(t), "{t:?}");
        }
    }
}
