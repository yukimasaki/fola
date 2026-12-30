// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Profile metadata host. Ratings are native. Script discovery and all other providers require Labs.
mod list;
pub(crate) mod storage;
#[cfg(feature = "labs")]
pub(crate) mod tabs;
pub(crate) use storage::Cached;
pub(crate) fn revision() -> u64 {
    HOST.with_borrow(|h| h.revision)
}
pub(crate) mod perf;
pub(crate) mod rating;
#[cfg(windows)]
pub(crate) mod windows;
pub(crate) use list::{Order, Predicate, Query, query};
pub(crate) struct Changed;
impl gpui::Global for Changed {}

/// Settings-only changes must not restart an active tag/rating query.
pub(crate) struct SettingsChanged;
impl gpui::Global for SettingsChanged {}
pub(crate) fn generation() -> u64 {
    HOST.with_borrow(|h| h.generation)
}
use gpui::App;
#[cfg(feature = "labs")]
use rhai::{Array, Engine, ImmutableString, Map};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    enabled: BTreeSet<String>,
    #[serde(default)]
    tags: BTreeMap<PathBuf, BTreeSet<String>>,
    #[serde(default)]
    labels: BTreeSet<String>,
    #[serde(default)]
    write: bool,
    #[serde(default)]
    tags_initialized: bool,
    #[serde(default)]
    rating: rating::Options,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    rating_db: bool,
    #[serde(skip)]
    db: Option<Arc<storage::Store>>,
    values: BTreeMap<String, BTreeMap<PathBuf, u8>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Column {
    pub id: String,
    pub title: String,
    pub width: i32,
    pub choices: Vec<String>,
    folders: bool,
    extensions: Vec<String>,
    pub(crate) rating: Option<Arc<rating::Options>>,
}
impl Column {
    pub(crate) fn native_rating(options: &rating::Options) -> Self {
        Self {
            id:storage::ID.into(), title:"plugins.ratings".into(), width:100, folders:true,
            choices:(1..=5).map(|n|"★".repeat(n)).collect(),
            extensions:"jpg jpeg jpe tif tiff png webp bmp gif heic avif mp3 wav flac wma m4a mp4 m4v mov avi wmv mkv webm".split_whitespace().map(String::from).collect(),
            rating:Some(Arc::new(options.clone())),
        }
    }
    pub(crate) fn title(&self) -> String {
        #[cfg(feature = "labs")]
        if crate::explorer::labs_media::extra(&self.id) {
            return crate::explorer::labs_media::title(&self.id);
        }
        if self.id == "tags" {
            t!("labs.tags").into_owned()
        } else if self.title == "plugins.ratings" {
            t!("plugins.ratings").into_owned()
        } else {
            self.title.clone()
        }
    }
    pub(crate) fn supports(&self, path: &Path, folder: bool) -> bool {
        if self.choices.is_empty() {
            return false;
        }
        if let Some(options) = &self.rating {
            return options.supports(path, folder);
        }
        if folder {
            return self.folders;
        }
        self.script_supports_file(path)
    }
    fn script_supports_file(&self, path: &Path) -> bool {
        self.extensions.is_empty()
            || path
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| self.extensions.iter().any(|e| e.eq_ignore_ascii_case(x)))
    }
}
#[cfg(feature = "labs")]
fn strings(map: &mut Map, name: &str, max: usize) -> Result<Vec<String>, String> {
    let a = map
        .remove(name)
        .and_then(|v| v.try_cast::<Array>())
        .ok_or(name)?;
    if a.len() > max {
        return Err(name.into());
    }
    a.into_iter()
        .map(|s| {
            s.try_cast::<ImmutableString>()
                .filter(|x| {
                    !x.trim().is_empty()
                        && x.chars().count() <= 32
                        && !x.chars().any(char::is_control)
                })
                .map(|x| x.to_string())
                .ok_or_else(|| name.to_string())
        })
        .collect()
}

#[cfg(feature = "labs")]
fn compile(id: &str, src: &str) -> Result<Column, String> {
    let mut engine = Engine::new();
    engine
        .set_max_operations(5000)
        .set_max_expr_depths(24)
        .set_max_variables(32)
        .set_max_string_size(1024)
        .set_max_array_size(64)
        .set_max_map_size(12)
        .disable_symbol("eval")
        .disable_symbol("print")
        .disable_symbol("debug");
    let mut m = engine.eval::<Map>(src).map_err(|e| e.to_string())?;
    let title = m
        .remove("title")
        .and_then(|v| v.try_cast::<ImmutableString>())
        .ok_or("title")?
        .to_string();
    let width = m
        .remove("width")
        .and_then(|v| v.try_cast::<i32>())
        .ok_or("width")?;
    let folders = m
        .remove("folders")
        .and_then(|v| v.try_cast::<bool>())
        .ok_or("folders")?;
    let choices = strings(&mut m, "choices", 12)?;
    let extensions = strings(&mut m, "extensions", 64)?;
    if title.trim().is_empty()
        || title.chars().count() > 40
        || title.chars().any(char::is_control)
        || !(64..=240).contains(&width)
        || (choices.is_empty() && id != "tags")
        || !m.is_empty()
    {
        return Err("title / width / choices".into());
    }
    Ok(Column {
        id: id.into(),
        title,
        width,
        choices,
        folders,
        rating: None,
        extensions,
    })
}
fn bounded(path: &Path, limit: u64) -> io::Result<String> {
    let mut s = String::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut s)?;
    if s.len() as u64 > limit {
        return Err(io::Error::other("Labs: size limit"));
    }
    Ok(s)
}
const LIMIT: u64 = 8 * 1024 * 1024;
#[derive(Default)]
pub(crate) struct Runtime {
    origin: Option<PathBuf>,
    bytes: usize,
    pub plugins: Vec<String>,
    pub columns: Vec<Column>,
    pub errors: Vec<String>,
    data: Arc<Data>,
}
impl Runtime {
    pub(crate) fn rating_extensions(&self) -> String {
        self.data.rating.extensions.clone()
    }
    pub(crate) fn enabled(&self, id: &str) -> bool {
        (id == storage::ID || cfg!(feature = "labs")) && self.data.enabled.contains(id)
    }
    pub(crate) fn value(&self, col: &Column, path: &Path) -> u8 {
        if col.id == storage::ID
            && let Some(db) = &self.data.db
        {
            return db.value(path);
        }
        self.data
            .values
            .get(&col.id)
            .and_then(|v| v.get(path))
            .copied()
            .unwrap_or(0)
    }
    fn load(dir: &Path, mut data: Arc<Data>) -> io::Result<Self> {
        storage::Store::attach(dir, Arc::make_mut(&mut data))?;
        let mut runtime = Runtime {
            bytes: serde_json::to_vec(&*data)?.len(),
            data,
            ..Self::default()
        };
        if runtime.enabled(storage::ID) {
            runtime
                .columns
                .push(Column::native_rating(&runtime.data.rating));
        }
        #[cfg(feature = "labs")]
        {
            for entry in fs::read_dir(dir.join("plugins"))? {
                let e = entry?;
                let id = e.file_name().to_string_lossy().to_string();
                if !e.file_type()?.is_dir()
                    || id.len() > 48
                    || !id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
                {
                    continue;
                }
                runtime.plugins.push(id);
            }
            use crate::explorer::labs_media as media;
            runtime
                .plugins
                .retain(|id| id != storage::ID && !media::FIELDS.contains(&id.as_str()));
            for id in [media::RATIO, media::CODEC] {
                if runtime.enabled(id) {
                    runtime.columns.push(Column {
                        id: id.into(),
                        title: id.into(),
                        width: if id == media::RATIO { 96 } else { 136 },
                        choices: vec![],
                        rating: None,
                        extensions: vec![],
                        folders: false,
                    });
                }
            }
            runtime.plugins.sort();
            for id in &runtime.plugins {
                if !runtime.enabled(id) {
                    continue;
                }
                let result = bounded(&dir.join("plugins").join(id).join("main.rhai"), 16384)
                    .map_err(|e| e.to_string())
                    .and_then(|src| compile(id, src.trim_start_matches('\u{feff}')));
                match result {
                    Ok(mut col) => {
                        if id == "tags" {
                            col.choices = runtime.data.labels.iter().cloned().collect();
                        }
                        runtime.columns.push(col);
                    }
                    Err(e) => runtime.errors.push(format!("{id}: {e}")),
                }
            }
        }
        Ok(runtime)
    }
    #[cfg(any(test, feature = "labs"))]
    fn initial(dir: &Path) -> io::Result<Self> {
        Self::initial_with(dir, None)
    }
    fn initial_with(dir: &Path, preference: Option<bool>) -> io::Result<Self> {
        let mut data: Data = match bounded(&dir.join("data.json"), LIMIT) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e),
        };
        #[cfg(feature = "labs")]
        if !data.tags_initialized && dir.join("plugins/tags/main.rhai").is_file() {
            data.enabled.insert("tags".into());
            data.tags_initialized = true;
        }
        if let Some(on) = preference {
            if on {
                data.enabled.insert(storage::ID.into());
            } else {
                data.enabled.remove(storage::ID);
            }
        }
        Self::load(dir, Arc::new(data))
    }
}
enum Pending {
    Move(crate::workspace::Renames, Vec<PathBuf>),
    Rate(u8, Vec<(PathBuf, bool)>),
    Enable(bool),
}
#[derive(Default)]
struct Host {
    dir: PathBuf,
    active: Runtime,
    busy: bool,
    blocked: bool,
    loader: Option<flume::Sender<storage::Request>>,
    revision: u64,
    pending: std::collections::VecDeque<Pending>,
    generation: u64,
}
thread_local! {static HOST:RefCell<Host>=RefCell::new(Host::default());}
pub(crate) fn view<T>(f: impl FnOnce(&Runtime) -> T) -> T {
    HOST.with_borrow(|host| f(&host.active))
}
#[cfg(windows)]
pub(crate) fn import_title() -> std::borrow::Cow<'static, str> {
    #[cfg(feature = "labs")]
    if view(|r| r.has("tags")) {
        return t!("labs.import");
    }
    t!("ratings.import")
}
#[cfg(windows)]
pub(crate) fn import_hint() -> std::borrow::Cow<'static, str> {
    #[cfg(feature = "labs")]
    if view(|r| r.has("tags")) {
        return t!("labs.import_hint");
    }
    t!("plugins.ratings_desc")
}
pub(crate) fn menu(
    targets: &[(PathBuf, bool)],
) -> Vec<(u64, usize, String, Vec<String>, Option<u8>)> {
    HOST.with_borrow(|host| {
        let runtime = &host.active;
        runtime
            .columns
            .iter()
            .enumerate()
            .filter(|(_, col)| {
                !targets.is_empty()
                    && targets
                        .iter()
                        .all(|(p, d)| p.is_absolute() && col.supports(p, *d))
            })
            .map(|(i, col)| {
                let first = runtime.value(col, &targets[0].0);
                let checked = targets
                    .iter()
                    .all(|(p, _)| runtime.value(col, p) == first)
                    .then_some(first);
                (
                    host.generation,
                    i,
                    col.title(),
                    col.choices.clone(),
                    checked,
                )
            })
            .collect()
    })
}
pub(crate) fn init(cx: &mut App) {
    if let Some(p) =
        crate::paths::settings_file().and_then(|p| p.parent().map(|p| p.join("Metadata")))
    {
        storage::install(cx);
        HOST.with_borrow_mut(|h| h.dir = p);
        #[cfg(feature="labs")]
        crate::tab_transfer::tuning::init(cx);
        #[cfg(feature = "labs")]
        tabs::init(cx);
        crate::plugins::ratings::follow(cx);
    }
}
pub(crate) fn busy() -> bool {
    HOST.with_borrow(|h| h.busy)
}
pub(crate) fn directory() -> PathBuf {
    HOST.with_borrow(|h| h.dir.clone())
}
fn save(dir: &Path, data: &Data) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(data)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("Labs: size limit"));
    }
    arke_core::fs::replace_file(&dir.join("data.json"), &dir.join("data.tmp"), bytes)
}
// Serialize mutations, publish only after an atomic save, and reject old menu commands.
fn run<T: Into<Option<Runtime>> + Send + 'static>(
    cx: &mut App,
    label: String,
    job: impl FnOnce(&Path, Arc<Data>) -> io::Result<T> + Send + 'static,
) {
    let Some((dir, data)) = HOST.with_borrow_mut(|h| {
        if h.busy || (h.blocked && label != "reload") || h.dir.as_os_str().is_empty() {
            return None;
        }
        h.busy = true;
        Some((h.dir.clone(), h.active.data.clone()))
    }) else {
        return;
    };
    let start = perf::start();
    let work = cx
        .background_executor()
        .spawn(async move { job(&dir, data) });
    cx.spawn(async move |cx| {
        let result = work.await.map(Into::into);
        let publish = !matches!(result, Ok(None));
        cx.update(|cx| {
            HOST.with_borrow_mut(|host| {
                perf::end(&label, start);
                host.busy = false;
                if !publish {
                    return;
                }
                if label == "reload" {
                    host.blocked = result.is_err();
                }
                host.generation = host.generation.wrapping_add(1);
                host.revision = host.revision.wrapping_add(1);
                match result {
                    Ok(None) => {}
                    Ok(Some(runtime)) => {
                        if let Some(p) = &runtime.origin {
                            host.dir = p.clone();
                        }
                        let old = std::mem::replace(&mut host.active, runtime);
                        if old.data.db.is_some()
                            && host
                                .active
                                .data
                                .db
                                .as_ref()
                                .is_none_or(|new| !Arc::ptr_eq(new, old.data.db.as_ref().unwrap()))
                        {
                            cx.background_executor()
                                .spawn(async move { drop(old) })
                                .detach();
                        }
                    }
                    Err(e) => host.active.errors = vec![e.to_string()],
                }
            });
            if label == "reload" && HOST.with_borrow(|h| !h.blocked) {
                crate::plugins::ratings::adopt_previous(cx);
            }
            while let Some(pending) = HOST.with_borrow_mut(|h| h.pending.pop_front()) {
                match pending {
                    Pending::Enable(on) => request_rating(on, cx),
                    Pending::Move(batch, sources) => move_records(batch, sources, cx),
                    Pending::Rate(n, targets) => {
                        if let Some(i) =
                            view(|r| r.columns.iter().position(|c| c.id == storage::ID))
                        {
                            select(generation(), i, n, targets, cx);
                        }
                    }
                }
                if busy() {
                    break;
                }
            }
            if publish {
                cx.set_global(Changed);
            }
        });
    })
    .detach();
}
pub(crate) fn follow(pairs: &[(PathBuf, PathBuf)], cx: &mut App) {
    if pairs.is_empty()
        || HOST.with_borrow(|h| {
            h.dir.as_os_str().is_empty()
                || (!h.busy
                    && h.active
                        .data
                        .db
                        .as_ref()
                        .is_none_or(|db| db.count.load(std::sync::atomic::Ordering::Relaxed) == 0)
                    && (!cfg!(feature = "labs")
                        || (h.active.data.tags.is_empty()
                            && h.active.data.values.values().all(BTreeMap::is_empty))))
        })
    {
        return;
    }
    // Shell rename events are system-wide. Skip unrelated paths in O(log n).
    if !busy()
        && !view(|r| {
            r.data
                .db
                .as_ref()
                .is_some_and(|db| db.count.load(std::sync::atomic::Ordering::Relaxed) > 0)
                || pairs.iter().any(|(from, _)| {
                    let has = |first: Option<&PathBuf>| first.is_some_and(|p| p.starts_with(from));
                    has(r.data.tags.range(from.clone()..).next().map(|(p, _)| p))
                        || r.data
                            .values
                            .values()
                            .any(|map| has(map.range(from.clone()..).next().map(|(p, _)| p)))
                })
        })
    {
        return;
    }
    let batch =
        crate::workspace::Renames::new(pairs.iter().map(|(a, b)| (a.as_path(), b.as_path())));
    let sources = pairs.iter().map(|(p, _)| p.clone()).collect();
    if busy() {
        HOST.with_borrow_mut(|h| h.pending.push_back(Pending::Move(batch, sources)));
    } else {
        move_records(batch, sources, cx);
    }
}
#[cfg(feature = "labs")]
fn rebase<V>(map: &mut BTreeMap<PathBuf, V>, batch: &crate::workspace::Renames) -> bool {
    let keys: Vec<_> = map
        .keys()
        .filter_map(|p| {
            batch
                .rebased(p)
                .filter(|to| to != p)
                .map(|to| (p.clone(), to))
        })
        .collect();
    let changed = !keys.is_empty();
    let items: Vec<_> = keys
        .into_iter()
        .filter_map(|(from, to)| map.remove(&from).map(|v| (to, v)))
        .collect();
    map.extend(items);
    changed
}
fn move_records(batch: crate::workspace::Renames, sources: Vec<PathBuf>, cx: &mut App) {
    let (columns, plugins, errors) =
        view(|r| (r.columns.clone(), r.plugins.clone(), r.errors.clone()));
    run(cx, "move".into(), move |dir, mut data| {
        let d = Arc::make_mut(&mut data);
        let moved = if let Some(db) = &d.db {
            db.follow(&sources, &batch)?
        } else {
            false
        };
        #[cfg(feature = "labs")]
        let changed = {
            let mut changed = rebase(&mut d.tags, &batch);
            for map in d.values.values_mut() {
                changed |= rebase(map, &batch);
            }
            changed
        };
        #[cfg(not(feature = "labs"))]
        let changed = false;
        if changed {
            save(dir, d)?;
        } else if !moved {
            return Ok(None);
        }
        Ok(Some(Runtime {
            origin: None,
            bytes: serde_json::to_vec(d)?.len(),
            data,
            columns,
            plugins,
            errors,
        }))
    });
}
pub(crate) fn reload(cx: &mut App) {
    let preference = crate::plugins::ratings::preference(cx);
    run(cx, "reload".into(), move |dir, _| {
        let legacy = dir.with_file_name("Labs");
        let dir =
            if !dir.join("data.json").try_exists()? && legacy.join("data.json").try_exists()? {
                legacy.as_path()
            } else {
                dir
            };
        #[cfg(feature = "labs")]
        {
            let tags = dir.join("plugins/tags");
            if !tags.try_exists()? {
                fs::create_dir_all(&tags)?;
                fs::write(
                    tags.join("main.rhai"),
                    include_str!("../../../labs/tags/main.rhai"),
                )?;
            }
        }
        let mut runtime = Runtime::initial_with(dir, preference)?;
        runtime.origin = Some(dir.into());
        Ok(runtime)
    });
}
pub(crate) fn request_rating(on: bool, cx: &mut App) {
    if busy() {
        HOST.with_borrow_mut(|h| h.pending.push_back(Pending::Enable(on)));
    } else if view(|r| r.enabled(storage::ID)) != on {
        toggle(storage::ID.into(), on, cx)
    }
}
pub(crate) fn toggle(id: String, on: bool, cx: &mut App) {
    run(cx, format!("toggle/{id}"), move |dir, mut data| {
        let set = &mut Arc::make_mut(&mut data).enabled;
        if on {
            set.insert(id);
        } else {
            set.remove(&id);
        }
        let runtime = Runtime::load(dir, data)?;
        save(dir, &runtime.data)?;
        Ok(runtime)
    });
}
fn edit(
    label: &str,
    cx: &mut App,
    change: impl FnOnce(&mut Data) -> io::Result<()> + Send + 'static,
) {
    run(cx, label.into(), move |dir, mut data| {
        change(Arc::make_mut(&mut data))?;
        let runtime = Runtime::load(dir, data)?;
        save(dir, &runtime.data)?;
        Ok(runtime)
    });
}
#[cfg(feature = "labs")]
pub(crate) fn labels() -> Vec<String> {
    view(|r| r.data.labels.iter().cloned().collect())
}
#[cfg(feature = "labs")]
pub(crate) fn label(name: String, add: bool, cx: &mut App) {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
        return;
    }
    edit("tags/labels", cx, move |d| {
        if add {
            if d.labels.len() < 32
                && !d
                    .labels
                    .iter()
                    .any(|s| s.to_lowercase() == name.to_lowercase())
            {
                d.labels.insert(name);
            }
        } else if !d.tags.values().any(|tags| tags.contains(&name)) {
            d.labels.remove(&name);
        }
        Ok(())
    });
}
pub(crate) fn tagged(targets: &[(PathBuf, bool)], name: &str) -> bool {
    view(|r| {
        targets
            .iter()
            .all(|(p, _)| r.data.tags.get(p).is_some_and(|tags| tags.contains(name)))
    })
}
#[cfg(feature = "labs")]
pub(crate) fn unused(name: &str) -> bool {
    view(|r| !r.data.tags.values().any(|tags| tags.contains(name)))
}
impl Runtime {
    #[cfg(feature = "labs")]
    pub(crate) fn tag_text(&self, p: &Path) -> String {
        self.data
            .tags
            .get(p)
            .map(|s| s.iter().map(String::as_str).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    }
}
fn assign_tags(data: &mut Data, label: Option<String>, targets: Vec<(PathBuf, bool)>) {
    let remove = label.as_ref().is_some_and(|name| {
        targets
            .iter()
            .all(|(p, _)| data.tags.get(p).is_some_and(|tags| tags.contains(name)))
    });
    for (path, _) in targets {
        if let Some(name) = &label {
            let tags = data.tags.entry(path.clone()).or_default();
            if remove {
                tags.remove(name);
            } else {
                tags.insert(name.clone());
            }
            if tags.is_empty() {
                data.tags.remove(&path);
            }
        } else {
            data.tags.remove(&path);
        }
    }
}
fn assign(data: &mut Data, id: String, n: u8, targets: Vec<(PathBuf, bool)>) {
    let rows = data.values.entry(id).or_default();
    for (p, _) in targets {
        if n == 0 {
            rows.remove(&p);
        } else {
            rows.insert(p, n);
        }
    }
}
pub(crate) fn select(
    generation: u64,
    i: usize,
    n: u8,
    targets: Vec<(PathBuf, bool)>,
    cx: &mut App,
) -> bool {
    let Some((id, columns, plugins, errors)) = HOST.with_borrow(|h| {
        let r = &h.active;
        let col = r.columns.get(i)?;
        ((!h.busy || col.id == storage::ID)
            && generation == h.generation
            && usize::from(n) <= col.choices.len()
            && !targets.is_empty()
            && targets
                .iter()
                .all(|(p, d)| p.is_absolute() && col.supports(p, *d)))
        .then(|| {
            (
                col.id.clone(),
                r.columns.clone(),
                r.plugins.clone(),
                r.errors.clone(),
            )
        })
    }) else {
        return false;
    };
    if id == storage::ID && busy() {
        HOST.with_borrow_mut(|h| h.pending.push_back(Pending::Rate(n, targets)));
        return true;
    }
    let bytes = view(|r| r.bytes);
    run(cx, format!("save/{id}"), move |dir, mut data| {
        if id == storage::ID
            && let Some(db) = &data.db
        {
            let changes = targets.into_iter().map(|(p, _)| (p, n)).collect::<Vec<_>>();
            db.write(&changes, false)?;
            return Ok(Runtime {
                origin: None,
                bytes,
                columns,
                plugins,
                errors,
                data,
            });
        }
        if id == "tags" {
            let label = n
                .checked_sub(1)
                .and_then(|v| columns[i].choices.get(v as usize))
                .cloned();
            assign_tags(Arc::make_mut(&mut data), label, targets);
        } else {
            assign(Arc::make_mut(&mut data), id, n, targets);
        }
        save(dir, &data)?;
        Ok(Runtime {
            origin: None,
            bytes: serde_json::to_vec(&*data)?.len(),
            columns,
            plugins,
            errors,
            data,
        })
    });
    true
}

#[cfg(test)]
pub(crate) struct TestProfile;
#[cfg(test)]
impl Drop for TestProfile {
    fn drop(&mut self) {
        HOST.set(Host::default());
    }
}

#[cfg(test)]
pub(crate) fn mount(path: &Path) {
    if !path.join("data.json").exists() && path.join("plugins/star-rating/main.rhai").exists() {
        let mut d = Data::default();
        d.enabled.insert(storage::ID.into());
        save(path, &d).unwrap();
    }
    let runtime = Runtime::initial(path).unwrap();
    HOST.with_borrow_mut(|h| {
        *h = Host {
            dir: path.to_owned(),
            active: runtime,
            ..Host::default()
        }
    });
}

#[cfg(all(test, feature = "labs"))]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../../../labs/star-rating/main.rhai");
    #[test]
    fn ratings_tags_sort_filter_search_and_rename() {
        use arke_core::{Entry, EntryKind};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for (id, source) in [
            ("star-rating", SOURCE),
            ("tags", include_str!("../../../labs/tags/main.rhai")),
        ] {
            let plugin = root.join("plugins").join(id);
            fs::create_dir_all(&plugin).unwrap();
            fs::write(plugin.join("main.rhai"), source).unwrap();
        }
        let before = root.join("before");
        let after = root.join("after");
        fs::create_dir(&before).unwrap();
        let p = before.join("a.jpg");
        let q = root.join("b.jpg");
        for file in [&p, &q] {
            fs::write(file, b"sample").unwrap();
        }
        let mut data = Data::default();
        data.enabled.insert("star-rating".into());
        data.labels.extend(["Work".into(), "Todo".into()]);
        assign(&mut data, "star-rating".into(), 5, vec![(p.clone(), false)]);
        assign(&mut data, "star-rating".into(), 2, vec![(q.clone(), false)]);
        let items = vec![(p.clone(), false), (q.clone(), false)];
        assign_tags(&mut data, Some("Work".into()), items.clone());
        assign_tags(&mut data, Some("Todo".into()), items.clone());
        assign_tags(&mut data, Some("Todo".into()), vec![(q.clone(), false)]);
        fs::rename(&before, &after).unwrap();
        let batch = crate::workspace::Renames::new([(before.as_path(), after.as_path())]);
        assert!(rebase(&mut data.tags, &batch));
        assert!(rebase(data.values.get_mut("star-rating").unwrap(), &batch));
        save(root, &data).unwrap();
        mount(root);
        assert!(query("rating:8").is_none());
        assert_eq!(
            query("rating:>=4")
                .unwrap()
                .search(root.into(), true, 1)
                .matched,
            1
        );
        assert_eq!(
            query("rating:2")
                .unwrap()
                .search(PathBuf::new(), true, 1)
                .matched,
            1
        );
        assert_eq!(
            query("labtag:work")
                .unwrap()
                .search(root.into(), true, 1)
                .matched,
            2
        );
        assert_eq!(
            query("labtag:Todo")
                .unwrap()
                .search(after.clone(), true, 1)
                .matched,
            1
        );
        assert_eq!(
            query("labtag:Todo").unwrap().search(before, true, 1).matched,
            0
        );
        let entries = Arc::new(
            ["other.jpg", "a.jpg"]
                .into_iter()
                .map(|name| Entry::new(name, EntryKind::File, 0, None, 0))
                .collect::<Vec<_>>(),
        );
        assert_eq!(query("rating:5").unwrap().filter(&after, &entries).len(), 1);
        let mut order = Order::default();
        order.descending = Some(true);
        let sorted = order.apply(&after, entries.clone());
        assert_eq!(sorted[0].name.as_ref(), "a.jpg");
        assert!(Arc::ptr_eq(&sorted, &order.apply(&after, entries.clone())));
        order.descending = Some(false);
        assert_eq!(order.apply(&after, entries)[0].name.as_ref(), "other.jpg");
        HOST.set(Host::default());
    }
    #[test]
    fn script_contract_and_limits() {
        let c = compile("stars", SOURCE).unwrap();
        assert_eq!(c.choices, ["★", "★★", "★★★", "★★★★", "★★★★★"]);
        assert!(c.supports(Path::new("ABC.JPG"), false));
        assert!(c.supports(Path::new("docs"), true));
        assert!(!c.supports(Path::new("notes.txt"), false));
        for bad in [
            "loop {}",
            "read_file(\"secret\")",
            "eval(\"42\")",
            "#{width: -1}",
            "let x = ;",
        ] {
            assert!(compile("bad", bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn reload_isolated_and_persistent() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let plugin = dir.join("plugins/star-rating");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("main.rhai"), SOURCE).unwrap();
        let other = dir.join("plugins/other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("main.rhai"), "loop {}").unwrap();
        let paths = vec![(dir.join("a.jpg"), false), (dir.join("folder"), true)];
        let mut data = Data::default();
        data.enabled.extend(["star-rating".into(), "other".into()]);
        assign(&mut data, "star-rating".into(), 5, paths.clone());
        save(dir, &data).unwrap();
        let r = Runtime::initial(dir).unwrap();
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.columns.len(), 1);
        for (path, _) in &paths {
            assert_eq!(r.value(&r.columns[0], path), 5);
        }
        fs::write(plugin.join("main.rhai"), SOURCE.replace("100", "128")).unwrap();
        assert_eq!(Runtime::initial(dir).unwrap().columns[0].width, 100); // Labs cannot override native ratings.
        assign(&mut data, "star-rating".into(), 0, paths);
        data.enabled.clear();
        save(dir, &data).unwrap();
        let r = Runtime::initial(dir).unwrap();
        assert!(r.columns.is_empty() && r.errors.is_empty());
        assert!(r.data.values["star-rating"].is_empty());
        fs::write(dir.join("data.json"), "{").unwrap();
        assert!(Runtime::initial(dir).is_err());
    }
}
