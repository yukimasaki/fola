// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The names a rename of several items gives them, as File Explorer names them (#1173): all the
//! typed name when no two share an extension, since they can't clash; else every one numbered,
//! from 1 within each extension. Extensions are told apart as the file system does, ignoring
//! case; folders and files without one are together, as their names would clash.
//!
//! Nothing is asked about names that are taken: a number something else in the folder has is
//! passed over, and where nothing is numbered, the item whose name is taken gets the first free
//! number ("new (2).jpg") while the others keep the plain name. The items are renamed one after
//! another in this order, so:
//!
//! - an item's own name is free for it: one that already has a number passed over keeps it, and
//!   naming the same items the same way again changes nothing;
//! - the name of an item of the same rename is taken until that item has been renamed.
//!
//! The names are first worked out from the list. It leaves out hidden items, and may be behind,
//! so they are checked on the operation's own thread before anything is renamed, and worked out
//! again from the folder itself when one turns out to be taken.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::Fs;
use arke_core::site::off_disk;
use arke_core::tree;

/// An item of a rename of several.
struct Item {
    /// Its name in the list: with the folders it is in, for one in an expanded folder.
    row: Arc<str>,
    path: PathBuf,
    /// The folder it is in, in [`BatchRename::folders`].
    folder: usize,
    /// The extension it keeps, with the dot; empty for a folder and for a file without one.
    ext: String,
    is_dir: bool,
}

impl Item {
    fn own_name(&self) -> &str {
        tree::leaf(&self.row)
    }
}

/// A rename of several items to one name.
pub(super) struct BatchRename {
    /// The typed name, without an extension.
    stem: String,
    /// In the order shown.
    items: Vec<Item>,
    /// The folders the items are in: several when some are in folders expanded in the list.
    folders: Vec<PathBuf>,
}

impl BatchRename {
    /// Renames items of the folder `dir` to `stem`: each its name in the list, the extension it
    /// keeps (with the dot) and whether it is a folder.
    pub(super) fn new(
        dir: &Path,
        stem: String,
        items: impl IntoIterator<Item = (Arc<str>, String, bool)>,
    ) -> Self {
        let mut folders: Vec<PathBuf> = Vec::new();
        let mut known: HashMap<String, usize> = HashMap::new();
        let items = items
            .into_iter()
            .map(|(row, ext, is_dir)| {
                let path = dir.join(&*row);
                let parent = tree::parent(&row).unwrap_or_default();
                let folder = known.get(parent).copied().unwrap_or_else(|| {
                    // The path's own: a search hit's row at the top of a drive says "C:" only.
                    folders.push(path.parent().unwrap_or(dir).to_path_buf());
                    known.insert(parent.to_owned(), folders.len() - 1);
                    folders.len() - 1
                });
                Item {
                    row,
                    path,
                    folder,
                    ext,
                    is_dir,
                }
            })
            .collect();
        Self {
            stem,
            items,
            folders,
        }
    }

    /// The items' names where `listed` (names in the list, as in [`Item::row`]) is all there is.
    pub(super) fn names_among<'a>(&self, listed: impl Iterator<Item = &'a str>) -> Vec<String> {
        let folder_of: HashMap<&str, usize> = self
            .items
            .iter()
            .map(|item| (tree::parent(&item.row).unwrap_or_default(), item.folder))
            .collect();
        let mut taken = vec![HashSet::new(); self.folders.len()];
        for row in listed {
            if let Some(&folder) = folder_of.get(tree::parent(row).unwrap_or_default()) {
                taken[folder].insert(tree::leaf(row).to_lowercase());
            }
        }
        self.names(taken)
    }

    /// The items' names worked out from the folders themselves, when something the list doesn't
    /// show has one of the names given in `renames`; `None` when nothing has, or when a folder
    /// can't be listed (what is taken there is then refused as it is renamed). Looks at the new
    /// names only, so a rename that is fine as it is doesn't wait for a big folder to be listed.
    /// Background thread.
    pub(super) fn names_around_unlisted(
        &self,
        fs: &dyn Fs,
        renames: &[(PathBuf, String)],
    ) -> Option<Vec<String>> {
        // Not on a server, a phone or in an archive, where each look is a request of its own.
        if self.folders.iter().any(|folder| off_disk(folder)) {
            return None;
        }
        // An item's own name counts as gone: whether it is by then was worked out already.
        let own: HashSet<(&Path, String)> = self
            .items
            .iter()
            .map(|item| {
                let folder = self.folders[item.folder].as_path();
                (folder, item.own_name().to_lowercase())
            })
            .collect();
        let clash = renames.iter().any(|(path, name)| {
            let folder = path.parent().unwrap_or_else(|| Path::new(""));
            !own.contains(&(folder, name.to_lowercase()))
                && fs.stat(&path.with_file_name(name)).is_ok()
        });
        if !clash {
            return None;
        }
        let taken = self
            .folders
            .iter()
            .map(|folder| {
                fs.read_dir(folder)
                    .ok()?
                    .map(|entry| entry.ok().map(|e| e.name.to_lowercase()))
                    .collect()
            })
            .collect::<Option<Vec<HashSet<String>>>>()?;
        Some(self.names(taken))
    }

    /// The items' names, in order, where each folder holds the names `taken` (lowercase), the
    /// items' own among them.
    fn names(&self, mut taken: Vec<HashSet<String>>) -> Vec<String> {
        let mut alike: HashMap<String, usize> = HashMap::new();
        for item in &self.items {
            *alike.entry(item.ext.to_lowercase()).or_default() += 1;
        }
        let numbered = alike.values().any(|&count| count > 1);
        // The number each extension goes on from: every one before it is given or taken, so none
        // is looked at twice.
        let mut next: HashMap<String, usize> = HashMap::new();
        self.items
            .iter()
            .map(|item| {
                let taken = &mut taken[item.folder];
                taken.remove(&item.own_name().to_lowercase());
                let name = if numbered {
                    let next = next.entry(item.ext.to_lowercase()).or_insert(1);
                    match self.number_of(item).filter(|own| *own < *next) {
                        Some(own) => self.numbered(own, &item.ext),
                        None => loop {
                            let name = self.numbered(*next, &item.ext);
                            *next += 1;
                            if !taken.contains(&name.to_lowercase()) {
                                break name;
                            }
                        },
                    }
                } else {
                    let plain = format!("{}{}", self.stem, item.ext);
                    crate::remote_shell::free_name(&plain, item.is_dir, taken)
                };
                taken.insert(name.to_lowercase());
                name
            })
            .collect()
    }

    fn numbered(&self, number: usize, ext: &str) -> String {
        format!("{} ({number}){ext}", self.stem)
    }

    /// The number the item has now, if it is named as this rename numbers items.
    fn number_of(&self, item: &Item) -> Option<usize> {
        let own = item.own_name().to_lowercase();
        let number: usize = own
            .strip_prefix(&self.stem.to_lowercase())?
            .strip_prefix(" (")?
            .strip_suffix(&item.ext.to_lowercase())?
            .strip_suffix(')')?
            .parse()
            .ok()?;
        // "(01)" and "(+1)" read as 1 too.
        (self.numbered(number, &item.ext).to_lowercase() == own).then_some(number)
    }

    /// What to rename for the items to have `names`: not the ones that have theirs already.
    pub(super) fn renames(&self, names: &[String]) -> Vec<(PathBuf, String)> {
        self.items
            .iter()
            .zip(names)
            .filter(|(item, name)| item.own_name() != name.as_str())
            .map(|(item, name)| (item.path.clone(), name.clone()))
            .collect()
    }

    /// The items in the list once they have `names`: each stays in its folder.
    pub(super) fn rows(&self, names: &[String]) -> Vec<Arc<str>> {
        let mut rows: Vec<_> = self.items.iter().zip(names)
            .map(|(item, name)| (PathBuf::from(&*item.row), PathBuf::from(&*item.row).with_file_name(name)))
            .collect();
        resolve_parents(&mut rows);
        rows.into_iter().map(|(_, p)| Arc::from(p.to_string_lossy().as_ref())).collect()
    }
}

/// Indices grouped by the number of ancestors that are also renamed. Keep
/// numbering/UI order within each pass. Flat batches need no extra shell call.
pub(super) fn levels(paths: &[&Path]) -> Option<Vec<Vec<usize>>> {
    let first = paths.first()?.parent();
    if paths.iter().all(|p| p.parent() == first) {
        return None;
    }
    let all: HashSet<_> = paths.iter().copied().collect();
    let mut levels = vec![Vec::new()];
    for (ix, path) in paths.iter().enumerate() {
        let depth = path.ancestors().skip(1).filter(|p| all.contains(p)).count();
        levels.resize_with(levels.len().max(depth + 1), Vec::new);
        levels[depth].push(ix);
    }
    (levels.len() > 1).then_some(levels)
}

/// Identity of the source at its original name. This never reads contents.
/// Only a batch that has to be undone in passes needs this state.
#[derive(Clone, Default)]
pub(super) struct RenameGuard(HashMap<PathBuf,crate::shell::FileId>);

impl RenameGuard {
    pub(super) fn capture(op:&crate::shell::FileOp,individual:Option<&HashSet<PathBuf>>,folder_ids:impl Fn(&Path)->Option<bool>,read:impl Fn(&Path)->Option<crate::shell::FileId>) -> Option<Box<Self>> {
        let crate::shell::FileOp::RenameMany{items}=op else {return None};
        levels(&items.iter().map(|(path,_)|path.as_path()).collect::<Vec<_>>())?;
        // Only an explicit negative on the exact parent can suppress a lookup.
        // Search hits, reparse points and directories are never inferred from siblings.
        // Unknown identities stay unknown, including on subsequent retries.
        let mut supported = HashMap::new();
        let ids = items
            .iter()
            .filter_map(|(path, _)| {
                if individual.is_some_and(|paths| !paths.contains(path))
                    && let Some(parent) = path.parent()
                    && *supported
                        .entry(parent)
                        .or_insert_with(|| folder_ids(parent))
                        == Some(false)
                {
                    return None;
                }
                read(path).map(|id| (path.clone(), id))
            })
            .collect();
        Some(Box::new(Self(ids)))
    }

    /// Compare against the original operation, never against a fresh capture of a replacement.
    pub(super) fn verify<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a Path>,
        mut read: impl FnMut(&Path) -> Option<crate::shell::FileId>,
    ) -> Result<bool, &'a Path> {
        let mut known = true;
        for path in paths {
            let Some(&expected) = self.0.get(path) else {
                known = false;
                continue;
            };
            match read(path) {
                Some(actual) if expected != actual => return Err(path),
                None => known = false,
                _ => {}
            }
        }
        Ok(known)
    }

    /// Unknown IDs never count as a match, nor as proof of replacement.
    pub(super) fn matches(&self, item:&crate::shell::PutBack, at_home:bool,read:impl FnOnce(&Path)->Option<crate::shell::FileId>)-> Option<bool> {
        let home=item.parent.join(&item.name);
        let expected=self.0.get(&home)?;
        let path=if at_home {home.as_path()}else{Path::new(&item.now)};
        Some(*expected==read(path)?)
    }
}

#[test]
fn unsupported_folder_never_weakens_other_paths_or_new_operations() {
    use crate::shell::{FileId, FileOp};
    use std::cell::Cell;
    let paths = ["a", "a/x", "a/y", "a/link", "other/ok", "unknown/file"].map(PathBuf::from);
    let op = FileOp::RenameMany {
        items: paths
            .iter()
            .cloned()
            .map(|p| (p, "new".to_string()))
            .collect(),
    };
    let individual = HashSet::from([paths[0].clone(), paths[3].clone()]);
    let probes = Cell::new(0);
    let id = FileId { volume: 7, item: 2 };
    let guard = RenameGuard::capture(
        &op,
        Some(&individual),
        |p| {
            probes.set(probes.get() + 1);
            match p.to_str() {
                Some("a") => Some(false),
                Some("other") => Some(true),
                _ => None,
            }
        },
        |_| Some(id),
    )
    .unwrap();
    assert_eq!(probes.get(), 3);
    assert_eq!(guard.0.len(), 4);
    assert_eq!(
        guard.verify([paths[1].as_path()], |_| panic!("unverified")),
        Ok(false)
    );
    let again = RenameGuard::capture(&op, Some(&individual), |_| None, |_| Some(id)).unwrap();
    assert_eq!(again.0.len(), 6);
}

#[test]
fn retry_compares_both_volume_and_item_only_for_nested_batches(){
    use crate::shell::{FileOp,FileId,PutBack};
    let id=FileId{volume:7,item:13};
    let path=PathBuf::from("folder");
    let child=path.join("a");
    let back=PutBack{parent:path.clone(),name:"a".into(),now:path.join("renamed").to_string_lossy().into_owned()};
    let mut op=FileOp::RenameMany{items:vec![(child.clone(),"renamed".into())]};
    assert!(RenameGuard::capture(&op,None,|_|None,|_|panic!("flat")).is_none());
    if let FileOp::RenameMany{items}=&mut op{items.push((path.clone(),"new".into()));}
    let guard=RenameGuard::capture(&op,None,|_|None,|_|Some(id)).unwrap();
    assert_eq!(guard.verify([path.as_path()],|_|Some(id)),Ok(true));
    assert_eq!(guard.verify([path.as_path()],|_|None),Ok(false));
    assert_eq!(guard.verify([path.as_path(),child.as_path()],|p| (p==child).then_some(FileId{volume:8,item:13})),Err(child.as_path()));
    assert_eq!(guard.matches(&back,false,|_|Some(id)),Some(true));
    assert_eq!(guard.matches(&back,false,|_|None),None);
    assert_eq!(guard.matches(&back,true,|_|Some(FileId{item:14,..id})),Some(false));
    assert_eq!(guard.matches(&back,false,|_|Some(FileId{volume:8,..id})),Some(false));
}

/// Order the remaining paths themselves. The original redo list identifies
/// retries containing only one unfinished level, including a single child.
pub(super) fn undo_levels(
    undo: &crate::shell::Undo,
    redo: Option<&crate::shell::FileOp>,
) -> Option<Vec<Vec<usize>>> {
    let crate::shell::Undo::PutBack(items) = undo else {
        return None;
    };
    let Some(crate::shell::FileOp::RenameMany { items: original }) = redo else {
        return None;
    };
    let paths: Vec<_> = items
        .iter()
        .map(|item| item.parent.join(&item.name))
        .collect();
    levels(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>()).or_else(|| {
        if original.len() <= items.len() {
            return None;
        }
        levels(
            &original
                .iter()
                .map(|(path, _)| path.as_path())
                .collect::<Vec<_>>(),
        )?;
        Some(vec![(0..items.len()).collect()])
    })
}

/// Only used after a failed/cancelled pass on the file-operation thread.
/// A name collision (both paths exist) is not a completed restore.
pub(super) fn restored(fs: &dyn Fs, item: &crate::shell::PutBack) -> bool {
    let source = Path::new(&item.now);
    let home = item.parent.join(&item.name);
    if fs.stat(&home).is_err() {
        return false;
    }
    if fs
        .stat(source)
        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
    {
        return true;
    }
    super::super::same_folder(source, &home)
        && fs.listed_name(source).is_some_and(|s| s == item.name)
}

pub(super) fn remove_restored(undo: &mut crate::shell::Undo, restored: &[crate::shell::PutBack]) {
    let finished: HashSet<_> = restored.iter().map(|i| (&i.parent, &i.name)).collect();
    if let crate::shell::Undo::PutBack(items) = undo {
        items.retain(|i| !finished.contains(&(&i.parent, &i.name)));
    }
}

#[test]
fn partial_undo_keeps_conflicts_and_unattempted_items() {
    use crate::shell::{PutBack, Undo};
    let fs = arke_core::fake::FakeFs::new();
    let dir = Path::new("folder");
    let item = |name: &str, now: &str| PutBack {
        parent: dir.into(),
        name: name.into(),
        now: dir.join(now).to_string_lossy().into_owned(),
    };
    let done = item("old", "new");
    let conflict = item("taken", "other");
    let pending = item("later", "later2");
    for name in ["old", "taken", "other", "later2"] {
        fs.add_file(dir, name, 1)
    }
    assert!(restored(&*fs, &done));
    assert!(!restored(&*fs, &conflict));
    assert!(!restored(&*fs, &pending));
    let mut undo = Undo::PutBack(vec![done.clone(), conflict.clone(), pending.clone()]);
    remove_restored(&mut undo, &[done]);
    assert_eq!(undo, Undo::PutBack(vec![conflict, pending]));
}

/// Convert the shell's intermediate destinations to the final visible paths.
pub(super) fn resolve_parents(pairs: &mut [(PathBuf, PathBuf)]) {
    let Some(levels) = levels(&pairs.iter().map(|(p, _)| p.as_path()).collect::<Vec<_>>()) else {
        return;
    };
    let mut moved = HashMap::new();
    for level in levels {
        for i in level {
            let (from, to) = &mut pairs[i];
            if let Some((old, new)) = from.ancestors().skip(1)
                .find_map(|p| moved.get(p).map(|n: &PathBuf| (p, n)))
                && let Ok(rest) = to.strip_prefix(old)
            {
                *to = new.join(rest);
            }
            moved.insert(from.clone(), to.clone());
        }
    }
}

#[test]
fn nested_renames_preserve_numbering_and_rebase_all_ancestors() {
    let mut pairs = vec![
        (PathBuf::from("a"), PathBuf::from("x")),
        (PathBuf::from("a/b/c"), PathBuf::from("a/b/z")),
        (PathBuf::from("a/b"), PathBuf::from("a/y")),
        (PathBuf::from("aa/b"), PathBuf::from("aa/j")),
    ];
    let order = levels(&pairs.iter().map(|(p, _)| p.as_path()).collect::<Vec<_>>()).unwrap();
    assert_eq!(order, [vec![0, 3], vec![2], vec![1]]);
    resolve_parents(&mut pairs);
    assert_eq!(pairs[1].1, Path::new("x/y/z"));
    assert_eq!(pairs[3].1, Path::new("aa/j"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use arke_core::fake::FakeFs;
    use arke_core::{Entry, EntryKind};

    /// `items` of one folder, by name: one ending in "/" is a folder.
    fn batch(stem: &str, items: &[&str]) -> BatchRename {
        let items = items.iter().map(|item| {
            let name = item.trim_end_matches('/');
            let is_dir = name.len() < item.len();
            let ext = (!is_dir)
                .then(|| Path::new(name).extension())
                .flatten()
                .map_or_default(|e| format!(".{}", e.to_string_lossy()));
            (Arc::<str>::from(name), ext, is_dir)
        });
        BatchRename::new(Path::new("folder"), stem.to_owned(), items)
    }

    /// The names `items` get in a folder that also holds `others`.
    fn named(stem: &str, items: &[&str], others: &[&str]) -> Vec<String> {
        let batch = batch(stem, items);
        let own = items.iter().map(|item| item.trim_end_matches('/'));
        batch.names_among(own.chain(others.iter().copied()))
    }

    /// Checked against File Explorer on Windows 11 (#1173): a.txt, b.docx and c.png renamed to
    /// "x" become x.txt, x.docx and x.png; a.txt, b.docx, c.txt and d.png become x (1).txt,
    /// x (1).docx, x (2).txt and x (1).png.
    #[test]
    fn several_items_are_named_as_file_explorer_names_them() {
        assert_eq!(
            named("x", &["a.txt", "b.docx", "c.png"], &[]),
            ["x.txt", "x.docx", "x.png"]
        );
        assert_eq!(
            named("x", &["a.txt", "b.docx", "c.txt", "d.png"], &[]),
            ["x (1).txt", "x (1).docx", "x (2).txt", "x (1).png"]
        );
        // The same extension in another case, and a folder with a file without one, would clash.
        assert_eq!(
            named("x", &["a.TXT", "b.txt"], &[]),
            ["x (1).TXT", "x (2).txt"]
        );
        assert_eq!(named("x", &["a/", "b"], &[]), ["x (1)", "x (2)"]);
        assert_eq!(named("x", &["a/", "b.jpg"], &[]), ["x", "x.jpg"]);
    }

    /// Checked against File Explorer (#2150): numbers something else has are passed over.
    #[test]
    fn taken_numbers_are_passed_over() {
        assert_eq!(
            named("new", &["a.dat", "b.dat"], &["NEW (1).dat", "new (1).txt"]),
            ["new (2).dat", "new (3).dat"]
        );
        assert_eq!(
            named(
                "new",
                &["a.dat", "b.dat", "c.txt"],
                &["new (2).dat", "new.txt"]
            ),
            ["new (1).dat", "new (3).dat", "new (1).txt"]
        );
    }

    /// Where nothing is numbered, only the item whose name is taken gets a number.
    #[test]
    fn a_taken_plain_name_gets_the_first_free_number() {
        assert_eq!(
            named(
                "new",
                &["a.jpg", "b.png", "c/"],
                &["new.jpg", "new (2).jpg"]
            ),
            ["new (3).jpg", "new.png", "new"]
        );
    }

    /// What the items themselves are called: their own names are free for them, and another's is
    /// taken until it has been renamed.
    #[test]
    fn the_items_own_names_are_theirs_to_keep() {
        // Named the same way again, in whatever order: nothing changes.
        let again = ["new (3).dat", "new (1).dat", "new (2).dat"];
        let same = batch("new", &again);
        let names = same.names_among(again.into_iter());
        assert_eq!(names, again);
        assert!(same.renames(&names).is_empty());
        // "new (1).dat" is still there when "a.dat" is renamed.
        assert_eq!(
            named("new", &["a.dat", "new (1).dat", "b.dat"], &[]),
            ["new (2).dat", "new (1).dat", "new (3).dat"]
        );
        // A gap is filled, and only the case typed changes.
        assert_eq!(
            named("New", &["a.dat", "new (7).dat", "new (01).dat"], &[]),
            ["New (1).dat", "New (2).dat", "New (3).dat"]
        );
    }

    /// Items in folders expanded in the list are numbered with the others, and only what is in
    /// their own folder is in their way.
    #[test]
    fn each_folder_has_its_own_taken_names() {
        let sub = |name: &str| tree::join(Some("sub"), name);
        let batch = BatchRename::new(
            Path::new("folder"),
            "new".to_owned(),
            [
                (Arc::from("a.dat"), ".dat".to_owned(), false),
                (sub("b.dat"), ".dat".to_owned(), false),
            ],
        );
        let taken = sub("new (2).dat");
        let names = batch.names_among(["a.dat", "sub", &*sub("b.dat"), &*taken].into_iter());
        assert_eq!(names, ["new (1).dat", "new (3).dat"]);
        assert_eq!(
            batch.rows(&names),
            [Arc::from("new (1).dat"), sub("new (3).dat")]
        );
        let folder = Path::new("folder");
        assert_eq!(
            batch.renames(&names),
            [
                (folder.join("a.dat"), "new (1).dat".to_owned()),
                (folder.join("sub").join("b.dat"), "new (3).dat".to_owned())
            ]
        );
    }

    /// An item the list leaves out (a hidden one) has a name too: the folder itself is listed
    /// then, and only then.
    #[test]
    fn a_name_the_list_doesnt_show_is_passed_over() {
        let fs = FakeFs::new();
        let entry = |name: &str| Entry::new(name, EntryKind::File, 1, None, 0);
        let folder = std::env::temp_dir().join("arke-batch-names");
        fs.insert_dir(
            &folder,
            vec![entry("a.dat"), entry("b.dat"), entry("new (2).dat")],
        );
        let items =
            ["a.dat", "b.dat"].map(|name| (Arc::<str>::from(name), ".dat".to_owned(), false));
        let batch = |stem: &str| BatchRename::new(&folder, stem.to_owned(), items.clone());
        let listed = ["a.dat", "b.dat"];

        let new = batch("new");
        let names = new.names_among(listed.into_iter());
        assert_eq!(names, ["new (1).dat", "new (2).dat"]);
        assert_eq!(
            new.names_around_unlisted(&*fs, &new.renames(&names))
                .unwrap(),
            ["new (1).dat", "new (3).dat"]
        );
        assert_eq!(fs.listings_of(&folder), 1);

        let other = batch("other");
        let names = other.names_among(listed.into_iter());
        let renames = other.renames(&names);
        assert_eq!(other.names_around_unlisted(&*fs, &renames), None);
        assert_eq!(fs.listings_of(&folder), 1, "nothing in the way: not listed");
    }
}
