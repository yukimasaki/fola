// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Inline folder tree in the Details view (setting "Expand folders in the list", off by default).
//!
//! - Folders get a chevron in the Name cell; clicking it, or → on the cursor folder, lists the
//!   folder's contents indented below it. ← collapses, or moves to the parent folder's row.
//! - Each expanded folder has its own [`DirService`]: listed off the UI thread with the tab's sort
//!   and hidden-items setting, then watched like the folder shown, so the tree stays current.
//!   F5 relists every expanded folder.
//! - The list stays one flat, virtualized list ([`arke_core::tree::flatten`], cached until the
//!   folder or an expanded listing changes). Nested rows are named by their path relative to the
//!   folder shown, so selection, rename, drag-and-drop, the context menu and the preview, which
//!   all join the folder shown with a row's name, work on them unchanged.
//! - Filtering and search show the plain list; leaving the folder or the Details view forgets the
//!   expansions.
//! - Rows appearing or disappearing never move what the user is looking at: a chevron click keeps
//!   its row where it was, and listings or changes arriving for expanded folders keep the first
//!   visible row in place ([`ScrollAnchor`]). Only keyboard moves scroll to the cursor.

use crate::a11y::A11yExt as _;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::tree::{self as core_tree, Expansion, TreeRow};
use arke_core::{
    DeltaOutcome, DirModel, DirService, Entry, Gen, IoEvent, ListOptions, Selection, service,
};
use gpui::{
    AnyElement, Context, ElementId, MouseButton, MouseDownEvent, Pixels, ScrollStrategy, Window,
    div, point, prelude::*, px, svg,
};
use rust_i18n::t;

use super::{AppEvent, Explorer, ToggleTree, ViewMode};
use super::sort_filter::{SortRevs, sort_entries};
use crate::assets::Icon;
use crate::theme;

/// The flattened entries and their rows.
type FlatList = (Arc<Vec<Entry>>, Arc<Vec<TreeRow>>);

/// Where an item sits in the viewport, to keep it there while rows above it come and go.
#[derive(Clone, Debug)]
pub(super) struct ScrollAnchor {
    name: Arc<str>,
    /// Item top minus the list's scroll top (negative when the item is partly above the top).
    offset: Pixels,
}

/// One expanded folder.
struct Node {
    options: crate::folder_options::RowOptions,
    /// Tells this node's events apart from an earlier node for the same folder.
    id: u64,
    service: DirService,
    model: DirModel,
    sorted_extras: SortRevs,
    rescan_pending: bool,
    rescan_after_listing: bool,
}

/// The flattened list for one state of the folder shown and the expansions.
struct FlatCache {
    key: (Gen, u64, usize, u64),
    unfiltered: usize,
    entries: Arc<Vec<Entry>>,
    rows: Arc<Vec<TreeRow>>,
}

/// Folders to expand again once the folder they were expanded in is listed: a saved workspace
/// opening (#760).
struct Restore {
    /// The folder shown they belong to.
    path: PathBuf,
    /// Their row names (paths relative to `path`), parents before what is inside them.
    names: Vec<Arc<str>>,
    // A completed rename can arrive just before its watcher notification.
    wait_until: Option<std::time::Instant>,
}

/// A tab's tree state.
pub(super) struct Tree {
    /// The setting is on.
    enabled: bool,
    /// Expanded folders by row name (path relative to the folder shown).
    nodes: HashMap<Arc<str>, Node>,
    next_id: u64,
    refresh_view: Option<(usize,usize)>,
    sorting: bool,
    /// Bumped whenever a node or its listing changes.
    revision: u64,
    flat: RefCell<Option<FlatCache>>,
    /// Expansions still to bring back, each once its parent is listed.
    restore: Option<Restore>,
}

impl Tree {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            nodes: HashMap::new(),
            next_id: 0,
            refresh_view: None,
            sorting: false,
            revision: 0,
            flat: RefCell::new(None),
            restore: None,
        }
    }

    fn changed(&mut self) {
        self.revision += 1;
        if self.nodes.is_empty() {
            self.refresh_view=None;
            self.flat.get_mut().take();
        }
    }

    /// Forgets the flattened list (`fresh.rs`); the next draw flattens it again.
    pub(super) fn forget_flat(&self) {
        self.flat.borrow_mut().take();
    }
}

impl Explorer {
    /// The Details view shows the tree right now (chevrons on folders, nested rows).
    pub(crate) fn tree_active(&self) -> bool {
        self.tree.enabled
            && self.view_mode == ViewMode::Details
            && !self.search.mode
            && !self.is_filtering()
    }

    /// Changes whenever a folder is expanded, collapsed or relisted.
    pub(super) const fn tree_revision(&self) -> u64 {
        self.tree.revision
    }

    /// The folders expanded, by row name, with their listings.
    pub(super) fn expanded_listings(&self) -> impl Iterator<Item = (&Arc<str>, &DirModel)> {
        self.tree
            .nodes
            .iter()
            .map(|(name, node)| (name, &node.model))
    }

    /// Whether the row named `name` is expanded.
    pub(super) fn tree_has(&self, name: &str) -> bool {
        self.tree.nodes.contains_key(name)
    }

    /// The tree is shown with at least one folder expanded.
    pub(crate) fn tree_expanding(&self) -> bool {
        self.tree_active() && !self.tree.nodes.is_empty()
    }

    /// Refresh once per expanded directory, never look up a folder rule for every row.
    pub(super) fn sync_tree_options(&mut self, s: &crate::settings::Settings) {
        let mut disabled = HashSet::new();
        let mut changed = false;
        for (name, node) in &mut self.tree.nodes {
            let next = s.options_at(Some(&node.model.path)).rows(s);
            if node.options.sizes != next.sizes {
                changed = true;
                if !next.sizes {
                    disabled.insert(Arc::clone(name));
                }
            }
            node.options = next;
        }
        if changed {
            self.folder_sizes.update_branches(&disabled);
        }
    }

    pub(super) fn row_options(&self, name: &str) -> crate::folder_options::RowOptions {
        if self.tree_expanding()
            && let Some(parent) = arke_core::tree::parent(name)
            && let Some(node) = self.tree.nodes.get(parent)
        {
            return node.options;
        }
        crate::folder_options::RowOptions {
            extensions: self.display.show_extensions,
            thumbnails: self.display.show_thumbnails,
            sizes: self.display.compute_sizes,
        }
    }

    pub(super) fn tree_needs_sizes(&self) -> bool {
        self.tree_expanding() && self.tree.nodes.values().any(|node| node.options.sizes)
    }

    /// The flattened list, when the tree is on and something is expanded (else the plain listing
    /// is the list). Cached until the listing or an expansion changes.
    pub(super) fn tree_view(&self) -> Option<Arc<Vec<Entry>>> {
        self.tree_flat().map(|(entries, _)| entries)
    }

    pub(super) fn tree_flat(&self) -> Option<FlatList> {
        if !self.tree_active() || self.tree.nodes.is_empty() {
            return None;
        }
        let model = self.model.as_ref()?;
        let key = (
            model.generation,
            model.version,
            Arc::as_ptr(&model.entries) as usize,
            self.tree.revision,
        );
        if let Some(cached) = self.tree.flat.borrow().as_ref().filter(|c| c.key == key) {
            return Some((Arc::clone(&cached.entries), Arc::clone(&cached.rows)));
        }
        let nodes = &self.tree.nodes;
        let mut flat = core_tree::flatten(&model.entries, |name| match nodes.get(name) {
            None => Expansion::Collapsed,
            Some(node) if node.model.entries.is_empty() && !node.model.complete => {
                Expansion::Loading
            }
            Some(node) => Expansion::Open(&node.model.entries),
        });
        let unfiltered = flat.entries.len();
        if let Some(filter) = &self.picker_filter {
            // Folders are always retained. Keep metadata in exactly the same
            // order as the displayed entries, including the keyboard targets.
            let mut kept = 0;
            for i in 0..flat.entries.len() {
                if filter.accepts(&flat.entries[i]) {
                    flat.entries.swap(i, kept);
                    flat.rows.swap(i, kept);
                    kept += 1;
                }
            }
            flat.entries.truncate(kept);
            flat.rows.truncate(kept);
        }
        let entries = Arc::new(flat.entries);
        let rows = Arc::new(flat.rows);
        *self.tree.flat.borrow_mut() = Some(FlatCache {
            unfiltered,
            key,
            entries: Arc::clone(&entries),
            rows: Arc::clone(&rows),
        });
        Some((entries, rows))
    }

    pub(super) fn tree_counts(&self) -> Option<(usize, usize)> {
        let entries = self.tree_view()?;
        Some((entries.len(), self.tree.flat.borrow().as_ref()?.unfiltered))
    }

    /// Depth and state of list row `ix` (all top level when nothing is expanded).
    pub(super) fn tree_row(&self, ix: usize) -> TreeRow {
        self.tree_flat()
            .and_then(|(_, rows)| rows.get(ix).copied())
            .unwrap_or_default()
    }

    /// Width of the space before the Name text taken by the chevron and the icon, for the header.
    pub(super) fn name_lead_width(&self) -> gpui::Pixels {
        if self.tree_active() {
            theme::tree_chevron() + theme::s_4() + theme::icon()
        } else {
            theme::icon()
        }
    }

    /// Row lead in the Name cell: indent, chevron (folders) and the item's icon. Without the tree
    /// it's just the icon.
    pub(super) fn tree_lead(
        &self,
        ix: usize,
        entry: &Entry,
        visual: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.tree_active() {
            return visual;
        }
        let row = self.tree_row(ix);
        let name = Arc::clone(&entry.name);
        let chevron = entry.is_dir_like().then(|| {
            div()
                .id(ElementId::NamedInteger(
                    "tree-chevron".into(),
                    u64::try_from(ix).unwrap_or_default(),
                ))
                .debug_selector(|| format!("tree-chevron {name}"))
                .size(theme::tree_chevron())
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::r_4())
                .cursor_pointer()
                .hover(|s| s.bg(theme::wash_strong()))
                .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                    cx.stop_propagation();
                    this.tree_hover_stop(event.position, cx);
                }))
                // Toggles without selecting the row or starting a drag.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.list_focus, cx);
                        this.tree_hover_stop(window.mouse_position(), cx);
                        this.toggle_expanded(&name, cx);
                    }),
                )
                .child(
                    svg()
                        .path(Icon::ChevronRight.path())
                        .size(theme::icon_sm())
                        .text_color(if row.loading {
                            theme::text_disabled()
                        } else {
                            theme::text_subtle()
                        })
                        .with_transformation(gpui::Transformation::rotate(gpui::radians(
                            if row.expanded {
                                std::f32::consts::FRAC_PI_2
                            } else {
                                0.
                            },
                        ))),
                )
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .pl(theme::tree_indent() * f32::from(row.depth))
            .child(
                div()
                    .size(theme::tree_chevron())
                    .flex_none()
                    .children(chevron),
            )
            .child(div().w(theme::s_4()).flex_none())
            .child(visual)
            .into_any_element()
    }

    /// Screen reader nesting of row `ix` in the Details tree: its level, and whether a folder is
    /// expanded. Rows of the plain list are left alone.
    pub(super) fn tree_a11y<E: gpui::StatefulInteractiveElement>(
        &self,
        ix: usize,
        entry: &Entry,
        row: E,
        cx: &Context<Self>,
    ) -> E {
        if !self.tree_active() {
            return row;
        }
        let tree_row = self.tree_row(ix);
        let row = row.aria_level(usize::from(tree_row.depth) + 1);
        if entry.is_dir_like() {
            let name = Arc::clone(&entry.name);
            row.a11y_open_close(
                tree_row.expanded,
                cx.entity().downgrade(),
                move |this, _, cx| {
                    this.toggle_expanded(&name, cx);
                },
            )
        } else {
            row
        }
    }

    // ───────────────────────── Expanding and collapsing ─────────────────────────

    /// Chevron click: expand or collapse the folder row `name` (by name: its index may have moved
    /// since the row was drawn). The row stays where it is on screen, and the cursor, which may be
    /// far away, isn't scrolled to.
    fn toggle_expanded(&mut self, name: &Arc<str>, cx: &mut Context<Self>) {
        let Some(entry) = self
            .view()
            .and_then(|v| v.iter().find(|e| e.name == *name).cloned())
        else {
            return;
        };
        let anchor = self.scroll_anchor(Some(name));
        if self.tree.nodes.contains_key(&entry.name) {
            self.collapse(&entry.name, false, cx);
        } else {
            self.expand(&entry, cx);
        }
        self.restore_scroll_anchor(anchor);
    }

    /// Expands the folder row `name` in place if it isn't already, keeping it where it is on
    /// screen. `false`: no such folder row in the tree shown.
    pub(super) fn tree_open_row(&mut self, name: &Arc<str>, cx: &mut Context<Self>) -> bool {
        if !self.tree_active() {
            return false;
        }
        let Some(entry) = self
            .view()
            .and_then(|v| v.iter().find(|e| e.name == *name).cloned())
            .filter(Entry::is_dir_like)
        else {
            return false;
        };
        if !self.tree.nodes.contains_key(name) {
            let anchor = self.scroll_anchor(Some(name));
            self.expand(&entry, cx);
            self.restore_scroll_anchor(anchor);
        }
        true
    }

    /// The listing of the expanded folder row `name`, while the tree is shown.
    pub(super) fn tree_folder(&self, name: &str) -> Option<&DirModel> {
        if !self.tree_active() {
            return None;
        }
        self.tree.nodes.get(name).map(|node| &node.model)
    }

    pub(super) fn listed_folder(&self, dir: &Path) -> Option<&DirModel> {
        let model = self.model.as_ref()?;
        if dir == model.path { return Some(model); }
        self.tree_folder(dir.strip_prefix(&model.path).ok()?.to_str()?)
    }

    /// One expanded parent owns the output. Mixed selections use the pane root.
    pub(super) fn operation_parent<'a>(&self, mut paths: impl Iterator<Item = &'a Path>) -> Option<&Path> {
        let root = self.current_path()?;
        if self.tree_expanding()
            && let Some(parent) = paths.next().and_then(Path::parent)
            && paths.all(|path| path.parent() == Some(parent))
            && let Some(model) = self.listed_folder(parent)
        {
            return Some(&model.path);
        }
        Some(root)
    }

    pub(super) fn result_row(&self, parent: &Path, name: &str) -> Option<Arc<str>> {
        self.listed_folder(parent)?;
        let rel = parent.strip_prefix(self.current_path()?).ok()?;
        Some(Arc::from(rel.join(name).to_str()?))
    }

    /// Lists `entry` (a folder row) below itself.
    fn expand(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        if !entry.is_dir_like() || self.tree.nodes.contains_key(&entry.name) {
            return;
        }
        let Some(dir) = self.current_path() else {
            return;
        };
        // Off the disk in one spelling, as `navigate` does (`Path::join` adds a backslash).
        let path = arke_core::site::canonical(dir.join(&*entry.name));
        let id = self.tree.next_id;
        self.tree.next_id += 1;
        let tx = self.events_tx.clone();
        let rel = Arc::clone(&entry.name);
        let mut service = DirService::new(
            Arc::clone(&self.services.fs),
            Arc::new(move |event| {
                let _ = tx.send(AppEvent::Tree {
                    node: id,
                    rel: Arc::clone(&rel),
                    event,
                });
            }),
        );
        if let Some(probe) = self.services.shell.net_probe() {
            service = service.with_probe(probe);
        }
        let generation = service.navigate(path.clone(), self.tree_list_options()(&path));
        let options = crate::settings::SettingsStore::try_global(cx)
            .map(|store| {
                let s = &store.read(cx).settings;
                s.options_at(Some(&path)).rows(s)
            })
            .unwrap_or_else(|| self.row_options(&entry.name));
        let model = DirModel::new(path, generation, self.sort);
        self.tree
            .nodes
            .insert(Arc::clone(&entry.name), Node { id, service, model, options,
                sorted_extras: SortRevs::default(), rescan_pending: false, rescan_after_listing:false });
        self.tree.changed();
        cx.notify();
    }

    /// Collapse drops hidden selections. A pointer click never selects a new operation target.
    /// `follow`: a keyboard collapse, so the cursor (now on the folder) is scrolled into view.
    fn collapse(&mut self, name: &Arc<str>, follow: bool, cx: &mut Context<Self>) {
        let before = self.tree.nodes.len();
        self.tree
            .nodes
            .retain(|key, _| key != name && !core_tree::is_within(key, name));
        if self.tree.nodes.len() == before {
            return;
        }
        let cursor_inside = self
            .selection
            .cursor()
            .is_some_and(|c| core_tree::is_within(c, name));
        drop_within(&mut self.selection, |n| core_tree::is_within(n, name));
        if cursor_inside {
            self.selection.set_cursor_name(Some(Arc::clone(name)));
        }
        self.tree.changed();
        self.resolve_cursor();
        if follow && let Some(ix) = self.cursor {
            self.scroll_to_index(ix, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// → in the Details view: expand the cursor folder, or step into it once expanded. Returns
    /// whether the key was used.
    pub(super) fn tree_right(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.tree_active() || self.renaming.is_some() {
            return false;
        }
        let Some(ix) = self.cursor else { return false };
        let Some(entry) = self.view().and_then(|v| v.get(ix).cloned()) else {
            return false;
        };
        if !entry.is_dir_like() {
            return false;
        }
        if !self.tree.nodes.contains_key(&entry.name) {
            self.expand(&entry, cx);
        } else if let Some((_, rows)) = self.tree_flat()
            && let Some(child) = core_tree::first_child_row(&rows, ix)
        {
            self.select_index(child, cx);
        }
        true
    }

    /// ← in the Details view: collapse the cursor folder, or move to the folder holding the cursor
    /// item. Returns whether the key was used.
    pub(super) fn tree_left(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.tree_active() || self.renaming.is_some() {
            return false;
        }
        let Some(ix) = self.cursor else { return false };
        let Some(entry) = self.view().and_then(|v| v.get(ix).cloned()) else {
            return false;
        };
        if self.tree.nodes.contains_key(&entry.name) {
            self.collapse(&entry.name, true, cx);
        } else if let Some((_, rows)) = self.tree_flat()
            && let Some(parent) = core_tree::parent_row(&rows, ix)
        {
            self.select_index(parent, cx);
        }
        true
    }

    /// Follow the same scope as the switch in View options.
    pub(super) fn toggle_tree(&mut self, _: &ToggleTree, _: &mut Window, cx: &mut Context<Self>) {
        self.flip_view_switch(super::toolbar::ViewSwitch::DetailsTree, cx);
    }

    /// The setting changed.
    pub(super) fn tree_setting(&mut self, enabled: bool) {
        if self.tree.enabled != enabled {
            self.tree.enabled = enabled;
            if !enabled {
                self.tree_clear();
            }
        }
    }

    /// Forgets every expansion (another folder, another view, setting off).
    pub(super) fn tree_clear(&mut self) {
        if self.tree.nodes.is_empty() {
            return;
        }
        self.tree.nodes.clear();
        self.tree.changed();
        drop_within(&mut self.selection, |n| core_tree::parent(n).is_some());
        if self.selection.cursor().is_some_and(|n| core_tree::parent(n).is_some()) {
            self.selection.set_cursor_name(None);
        }
        // During navigation the new model is not installed yet.
        if self.cursor.is_some() {
            self.cursor = self.view().and_then(|v| self.selection.cursor_index(&v, None));
        }
    }

    // ───────────────────────── Saved workspaces (#760) ─────────────────────────

    /// The folders expanded in the Details list, by row name (`sub\deeper`), parents first: what
    /// a saved workspace keeps of this pane. Those still waiting to come back count too, so a
    /// workspace updated right after it opened keeps them.
    pub(crate) fn expanded_folders(&self) -> Vec<String> {
        let mut names: Vec<String> = self.tree.nodes.keys().map(ToString::to_string).collect();
        if let Some(restore) = &self.tree.restore
            && self
                .display_path()
                .is_some_and(|p| super::same_folder(p, &restore.path))
        {
            names.extend(restore.names.iter().map(ToString::to_string));
        }
        names.sort_by(|a, b| by_depth(a, b));
        names.dedup();
        names
    }

    /// Expands the folders `names` (row names, as [`Self::expanded_folders`] gives them) once
    /// `path` is listed in this pane, each as soon as the folder holding it is: a saved workspace
    /// opening (#760). Forgotten when the pane goes elsewhere first, when the tree isn't shown
    /// there, and for a folder that is no longer there.
    pub(crate) fn restore_expanded(&mut self, path: PathBuf, names: &[String]) {
        let mut names: Vec<Arc<str>> = names
            .iter()
            .filter(|n| !n.is_empty())
            .map(|n| Arc::from(n.as_str()))
            .collect();
        names.sort_by(|a, b| by_depth(a, b));
        names.dedup();
        self.tree.restore = (!names.is_empty()).then_some(Restore { path, names, wait_until: None });
    }

    /// After renaming a folder together with its contents, show those contents
    /// under the final paths. Reuse the workspace expansion mechanism, including
    /// its parent-before-child ordering. Undo and redo arrive through here too.
    pub(super) fn restore_renamed_rows(
        &mut self,
        targets: &[&Path],
        cx: &mut Context<Self>,
    ) -> Option<Vec<Arc<str>>> {
        if !self.tree_active() || targets.len() < 2 {
            return None;
        }
        let root = self.current_path()?;
        let rows: Vec<_> = targets.iter().map(|to| {
            to.strip_prefix(root).ok()?.to_str().map(Arc::<str>::from)
        }).collect::<Option<_>>()?;
        let targets: HashSet<&str> = rows.iter().map(AsRef::as_ref).collect();
        if !rows.iter().any(|row| core_tree::ancestor(row, |p| targets.contains(p)).is_some()) {
            return None;
        }
        let mut dirs = HashSet::new();
        for row in &rows {
            let mut at = core_tree::parent(row);
            while let Some(name) = at {
                if !dirs.insert(name.to_owned()) { break; }
                at = core_tree::parent(name);
            }
        }
        let names: Vec<_> = dirs.into_iter().collect();
        self.restore_expanded(root.to_path_buf(), &names);
        if let Some(plan) = &mut self.tree.restore {
            plan.wait_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
        }
        self.tree_apply_restore(cx);
        Some(rows)
    }

    /// Expands what [`Self::restore_expanded`] asked for whose folder is listed by now. Runs
    /// whenever the listing or an expanded folder's listing changes; only looks at the listing
    /// while something is still to come back.
    pub(super) fn tree_apply_restore(&mut self, cx: &mut Context<Self>) {
        let Some(restore) = self.tree.restore.take() else {
            return;
        };
        let here = self
            .display_path()
            .is_some_and(|p| super::same_folder(p, &restore.path));
        if !here || self.failed.is_some() {
            // Gone somewhere else, or the folder can't be listed: nothing to come back to.
            if self.display_path().is_none() {
                self.tree.restore = Some(restore);
            }
            return;
        }
        // Wait for the folder's whole listing, and for a navigation still on its way.
        if self.pending.is_some() || !self.model.as_ref().is_some_and(|m| m.complete) {
            self.tree.restore = Some(restore);
            return;
        }
        if !self.tree_active() {
            return;
        }
        let Restore { path, names, wait_until } = restore;
        let wanted: HashSet<&str> = names.iter().map(|n| &**n).collect();
        let found: HashMap<Arc<str>, Entry> = self
            .view()
            .iter()
            .flat_map(|view| view.iter())
            .filter(|e| e.is_dir_like() && wanted.contains(&*e.name))
            .map(|e| (Arc::clone(&e.name), e.clone()))
            .collect();
        let mut waiting: Vec<Arc<str>> = Vec::new();
        // Parents come first, so a folder expanded here is a node by the time its own folders
        // are looked at: they wait for its listing.
        for name in &names {
            if self.tree.nodes.contains_key(name) {
                continue;
            }
            if let Some(entry) = found.get(name) {
                self.expand(entry, cx);
                continue;
            }
            let parent_listing = core_tree::parent(name).is_some_and(|parent| {
                self.tree.nodes.get(parent).map_or_else(
                    || waiting.iter().any(|w| &**w == parent),
                    |node| !node.model.complete,
                )
            });
            if parent_listing || wait_until.is_some_and(|t| std::time::Instant::now() < t) {
                waiting.push(Arc::clone(name));
            }
        }
        if !waiting.is_empty() {
            self.tree.restore = Some(Restore {
                path,
                wait_until,
                names: waiting,
            });
        }
    }

    // ───────────────────────── Listings ─────────────────────────

    /// How expanded folders and the column view's parent column are listed: the tab's sort and
    /// hidden-items setting, watched. A folder shortcut shows what it holds: only opening it goes
    /// to its target.
    pub(super) fn tree_list_options(&self) -> impl Fn(&std::path::Path) -> ListOptions + use<> {
        let sort = self.sort;
        let visibility = self.display.visibility.clone();
        move |dir| ListOptions {
            sort,
            show_hidden: visibility.shows(dir),
            watch: true,
            follow_shortcut: false,
        }
    }

    pub(super) fn recheck_tree(&self) {
        for node in self.tree.nodes.values() {
            node.service.recheck();
        }
    }

    /// F5 or hidden items toggled: list every expanded folder again (the old contents stay on
    /// screen until the new ones arrive).
    fn tree_viewport(&self)->(usize,usize) {
        let height=self.laid_out_row_height();
        if height<=px(0.){return (0,0);}
        let handle=self.scroll.0.borrow();
        let first=(-handle.base_handle.offset().y / height).floor().max(0.) as usize;
        let count=(handle.base_handle.bounds().size.height / height).ceil().max(1.) as usize + 1;
        (first,count)
    }

    fn visible_branches(&self,(first,count):(usize,usize))-> HashSet<Arc<str>> {
        let mut visible=HashSet::new();
        if let Some(view)=self.view(){
            for row in first..first + count {
                if let Some(entry) = self.item_at_row(row).and_then(|ix| view.get(ix)) {
                    let mut name = Some(entry.name.as_ref());
                    while let Some(rel) = name {
                        if let Some((key, _)) = self.tree.nodes.get_key_value(rel) {
                            visible.insert(Arc::clone(key));
                        }
                        name = core_tree::parent(rel);
                    }
                }
            }
        }
        visible
    }

    // Rendering covers wheel, scrollbar and keyboard scrolling. Once there
    // are no more queued reads the ordinary render path is one Option check.
    pub(super) fn prioritize_tree_refresh(&mut self){
        let Some(old)=self.tree.refresh_view else{return};
        if !self.tree_active(){self.tree.refresh_view=None;return;}
        let viewport=self.tree_viewport();
        if old==viewport{return;}
        let visible=self.visible_branches(viewport);
        let queued=DirService::prioritize_refresh(self.tree.nodes.iter().filter(|(_,node)|node.rescan_pending)
            .map(|(rel,node)|(&node.service,visible.contains(rel))));
        self.tree.refresh_view=queued.then_some(viewport);
    }

    pub(super) fn tree_relist(&mut self) {
        if self.tree.nodes.is_empty() {
            return;
        }
        let opts = self.tree_list_options();
        let viewport=self.tree_viewport();
        self.tree.refresh_view=(self.tree.nodes.len()>1).then_some(viewport);
        let visible=self.visible_branches(viewport);
        for priority in [true, false] {
            for (rel, node) in &mut self.tree.nodes {
                if visible.contains(rel) != priority {
                    continue;
                }
                node.rescan_pending = true;
                node.rescan_after_listing=false;
                node.model.generation = node
                    .service
                    .navigate(node.model.path.clone(), opts(&node.model.path));
            }
        }
    }

    /// Reuse each listing, including its live watch. Slow sorts run in one batch
    /// off-thread. A newer listing, sort, or expansion supersedes stale results.
    pub(super) fn tree_resort(&mut self, revs: SortRevs, cx: &mut Context<Self>) {
        if self.tree.sorting || self.tree.nodes.is_empty() { return; }
        let spec = self.sort;
        let mut batch = Vec::new();
        let mut changed = false;
        let start = std::time::Instant::now();
        for (rel, node) in &mut self.tree.nodes {
            let model = &mut node.model;
            if !model.complete || (model.sorted_by == spec && node.sorted_extras == revs) { continue; }
            // A listing with at most one row cannot move. Replacing it would
            // invalidate the flattened tree every time a sibling size arrives.
            if model.entries.len() <= 1 {
                model.sorted_by = spec;
                node.sorted_extras = revs;
                continue;
            }
            if model.sorted_by == spec && revs.0.is_some() && self.folder_sizes.computing() {
                continue;
            }
            if revs == SortRevs::default() && start.elapsed().as_millis() < 3
                && let Some(sorted) = service::resort_at_once(&model.entries, spec) {
                model.replace_sorted(Arc::new(sorted), spec);
                node.sorted_extras = revs;
                changed = true;
            } else {
                batch.push((Arc::clone(rel), node.id, model.version, Arc::clone(&model.entries)));
            }
        }
        if changed { self.tree.changed(); }
        if batch.is_empty() { return; }
        self.tree.sorting = true;
        let extras = self.sort_extras(revs);
        cx.spawn(async move |this, cx| {
            let results = cx.background_executor().spawn(async move {
                let mut children = extras.into_children();
                batch.into_iter().map(|(rel, id, version, entries)| {
                    let values = children.remove(&rel).unwrap_or_default();
                    (rel, id, version, sort_entries(&entries, spec, &values))
                }).collect::<Vec<_>>()
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.tree.sorting = false;
                let mut changed = false;
                if this.sort == spec {
                    for (rel, id, version, entries) in results {
                        if let Some(node) = this.tree.nodes.get_mut(&rel)
                            && node.id == id && node.model.version == version {
                            node.model.replace_sorted(Arc::new(entries), spec);
                            node.sorted_extras = revs;
                            changed = true;
                        }
                    }
                }
                if changed {
                    this.tree.changed();
                    this.ensure_filtered(cx);
                    this.resolve_cursor();
                    cx.notify();
                }
                this.ensure_sorted(cx);
            });
        }).detach();
    }

    /// A listing, change or failure for the expanded folder `rel`.
    pub(super) fn handle_tree_io(&mut self, node: u64, rel: &Arc<str>, event: IoEvent, cx: &mut Context<Self>) {
        self.handle_tree_batch(std::iter::once((node, Arc::clone(rel), event)), cx);
    }

    pub(super) fn handle_tree_batch(&mut self, batch: impl Iterator<Item=(u64, Arc<str>, IoEvent)>, cx: &mut Context<Self>) {
        let revision = self.tree.revision;
        let anchor = self.scroll_anchor(None);
        for (node, rel, event) in batch { self.apply_tree_event(node, &rel, event, cx); }
        if self.tree.revision != revision {
            self.after_content_change(cx);
            self.restore_scroll_anchor(anchor);
        }
    }

    fn apply_tree_event(
        &mut self,
        node_id: u64,
        rel: &Arc<str>,
        event: IoEvent,
        cx: &mut Context<Self>,
    ) {
        let opts = self.tree_list_options();
        if self.tree.nodes.get(rel).is_none_or(|n| n.id != node_id) {
            return;
        }
        let Some(node) = self.tree.nodes.get_mut(rel) else {
            return;
        };
        let current = node.service.current_gen();
        let mut watched = false;
        let relist = match event {
            IoEvent::Listing {
                generation,
                entries,
                sorted_by,
                complete,
                cached, ..
            } if generation == current => {
                let mut again = node.model.set_snapshot(entries, sorted_by, complete) == DeltaOutcome::NeedsRescan;
                if complete && !cached {
                    node.rescan_pending = false;
                    again |= std::mem::take(&mut node.rescan_after_listing);
                    if !again {
                        let mut selected: Vec<_> = self.selection.names()
                            .filter(|name| core_tree::parent(name) == Some(rel.as_ref())).cloned().collect();
                        if !selected.is_empty() {
                            let present: HashSet<_> = node.model.entries.iter().map(|e| e.name.as_ref()).collect();
                            selected.retain(|n| !present.contains(core_tree::leaf(n)));
                            self.selection.remove_names(&selected);
                        }
                    }
                }
                again
            }
            IoEvent::Delta { generation, delta } if generation == current => {
                watched = !delta.is_empty();
                let removed: Vec<Arc<str>> = delta
                    .removed
                    .iter()
                    .map(|name| core_tree::join(Some(rel), name))
                    .collect();
                self.selection.remove_names(&removed);
                node.model.apply_delta(delta) == DeltaOutcome::NeedsRescan
            }
            IoEvent::NeedsRescan { generation } if generation == current => {
                watched = true;
                // A lost SMB watch during an in-flight refresh still needs
                // a fresh subscription once this listing has landed.
                node.rescan_after_listing=node.rescan_pending;
                true
            },
            IoEvent::ListFailed {
                generation,
                path,
                error,
                ..
            } if generation == current => {
                // Can't be listed (access denied, gone): fold it back up and say why.
                let name = Arc::clone(rel);
                self.error = Some(
                    t!(
                        "error.open_failed",
                        name = super::short_path(&path),
                        error = error
                    )
                    .into_owned(),
                );
                self.collapse(&name, false, cx);
                return;
            }
            // Stale: an earlier listing of this folder.
            _ => return,
        };
        node.sorted_extras = SortRevs::default();
        if relist && !node.rescan_pending {
            node.rescan_pending = true;
            node.model.generation = node.service.navigate(node.model.path.clone(), opts(&node.model.path));
        }
        if watched {
            super::sizes::outdate(std::iter::once(node.model.path.clone()), cx);
            self.invalidate_tree_sizes(rel, cx);
            self.watched_change(cx);
        }
        self.tree.changed();
    }

    // ───────────────────────── Keeping rows in place ─────────────────────────

    /// Keep the first visible row in place when rows above it shift.
    pub(super) fn scroll_anchor(&self, name: Option<&Arc<str>>) -> Option<ScrollAnchor> {
        // The plain list keeps its usual behavior; only nested rows shift what's on screen.
        if !self.tree_active() || (name.is_none() && !self.tree_expanding()) {
            return None;
        }
        if name.is_none() && self.scroll.0.borrow().base_handle.offset().y >= px(0.) {
            return None;
        }
        let view = self.view()?;
        let row_h = self.laid_out_row_height();
        if row_h <= px(0.) {
            return None;
        }
        let top = -self.scroll.0.borrow().base_handle.offset().y;
        let ix = if let Some(name) = name {
            view.iter().position(|e| e.name == *name)?
        } else {
            // A header row (grouping) has no item: take the next item below it.
            let first = (top / row_h).floor().max(0.);
            // Not negative, and a row count.
            let first = first as usize;
            (first..first + 4).find_map(|row| self.item_at_row(row))?
        };
        let entry = view.get(ix)?;
        let item_top = row_h * self.display_row(ix) as f32;
        Some(ScrollAnchor {
            name: Arc::clone(&entry.name),
            offset: item_top - top,
        })
    }

    /// Scrolls so the anchored item is back where [`Self::scroll_anchor`] saw it. If it's gone,
    /// the list stays at the same scroll position.
    pub(super) fn restore_scroll_anchor(&self, anchor: Option<ScrollAnchor>) {
        let Some(anchor) = anchor else { return };
        if !self.tree_active() {
            return;
        }
        let Some(ix) = self
            .view()
            .and_then(|v| v.iter().position(|e| e.name == anchor.name))
        else {
            return;
        };
        let item_top = self.laid_out_row_height() * self.display_row(ix) as f32;
        let top = (item_top - anchor.offset).max(px(0.));
        let state = self.scroll.0.borrow();
        let x = state.base_handle.offset().x;
        // The list clamps it to the end of the content when it paints.
        state.base_handle.set_offset(point(x, -top));
    }

    /// Drops expansions whose folder is gone from its parent's listing (deleted, renamed, now
    /// hidden), and everything below them.
    pub(super) fn tree_prune(&mut self) {
        let Some(model) = self.model.as_ref().filter(|m| m.complete) else {
            return;
        };
        if self.tree.nodes.is_empty() {
            return;
        }
        let mut keys: Vec<Arc<str>> = self.tree.nodes.keys().cloned().collect();
        keys.sort_by_key(|k| core_tree::depth_of(k));
        let mut gone: HashSet<Arc<str>> = HashSet::new();
        for key in keys {
            let parent = core_tree::parent(&key);
            let listing: Option<&[Entry]> = match parent {
                None => Some(&model.entries),
                Some(p) if gone.contains(p) => None,
                Some(p) => match self.tree.nodes.get(p) {
                    // Parent still listing: can't tell yet.
                    Some(n) if !n.model.complete => continue,
                    Some(n) => Some(&n.model.entries),
                    None => None,
                },
            };
            let leaf = core_tree::leaf(&key);
            let present = listing
                .is_some_and(|list| list.iter().any(|e| e.is_dir_like() && &*e.name == leaf));
            if !present {
                gone.insert(key);
            }
        }
        if gone.is_empty() {
            return;
        }
        self.tree.nodes.retain(|k, _| !gone.contains(k));
        drop_within(&mut self.selection, |n| {
            gone.iter().any(|g| core_tree::is_within(n, g))
        });
        self.tree.changed();
    }

    #[cfg(all(test,windows))]
    pub(crate) fn fold_picker_branch_for_test(&mut self,cx:&mut Context<Self>){
        self.collapse(&Arc::from("alpha"),false,cx);
    }

    /// Full path of the expanded folder row `name` (tests).
    #[cfg(test)]
    pub(crate) fn tree_expanded(&self) -> Vec<String> {
        let mut v: Vec<String> = self.tree.nodes.keys().map(ToString::to_string).collect();
        v.sort();
        v
    }

    /// Where a drop on the row `ix` goes, and whether that row is drawn as the target (tests).
    #[cfg(test)]
    pub(crate) fn drop_dir_for_test(&self, ix: usize) -> Option<(std::path::PathBuf, bool)> {
        self.drop_dir(ix)
    }

    /// Whether `dir` is the folder an expanded row lists (tests).
    #[cfg(test)]
    pub(crate) fn tree_lists(&self, dir: &std::path::Path) -> bool {
        self.tree.nodes.values().any(|n| n.model.path == dir)
    }
}

/// Row names in the order they can be expanded: a folder before the folders inside it.
fn by_depth(a: &str, b: &str) -> std::cmp::Ordering {
    core_tree::depth_of(a)
        .cmp(&core_tree::depth_of(b))
        .then_with(|| a.cmp(b))
}

/// Removes selected names matching `inside` (the cursor stays; it resolves to nothing if hidden).
fn drop_within(selection: &mut Selection, inside: impl Fn(&str) -> bool) {
    let names: Vec<Arc<str>> = selection.names().filter(|n| inside(n)).cloned().collect();
    if !names.is_empty() {
        selection.remove_names(&names);
    }
}
