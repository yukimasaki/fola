// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Manual, non-recursive rules. Only names from the scan become sources.
use super::*;
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
/// One manual rule. Conditions are combined with AND.
pub struct Rule {
    /// Comma or space separated file extensions.
    pub extensions: String,
    /// Case-insensitive substring of the file name.
    pub contains: String,
    /// Minimum size in MiB.
    pub min_mb: u64,
    /// Minimum elapsed days since modification.
    pub days: u64,
    /// Destination child name, empty to keep in place.
    pub folder: String,
    /// Prefix to add once.
    pub prefix: String,
}
fn leaf(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with([' ', '.'])
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !matches!(
            stem.as_str(),
            "NUL" | "AUX" | "PRN" | "CON" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|s| {
                (s.len() == 1 && s.as_bytes()[0].is_ascii_digit()) || matches!(s, "¹" | "²" | "³")
            })
        })
}
impl Rule {
    /// Require at least one filter and one safe action.
    pub fn valid(&self) -> bool {
        (!self.folder.is_empty() || !self.prefix.is_empty())
            && (self.folder.is_empty() || leaf(&self.folder))
            && (self.prefix.is_empty() || leaf(&format!("{}x", self.prefix)))
            && (!self.contains.trim().is_empty()
                || !self.extensions.trim().is_empty()
                || self.min_mb != 0
                || self.days != 0)
    }
    fn matches(&self, path: &Path, stamp: &Stamp, now: SystemTime) -> bool {
        let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        (self.extensions.trim().is_empty()
            || self
                .extensions
                .split([',', ';', ' '])
                .any(|v| !v.is_empty() && v.trim_start_matches('.').eq_ignore_ascii_case(ext)))
            && name.contains(&self.contains.to_lowercase())
            && stamp.size >= self.min_mb.saturating_mul(1 << 20)
            && (self.days == 0
                || stamp
                    .modified
                    .and_then(|m| now.duration_since(m).ok())
                    .is_some_and(|v| v.as_secs() / 86400 >= self.days))
    }
}
impl Plan {
    /// Preview first-match actions without changing the filesystem.
    pub fn for_rules(dir: &Path, rules: Vec<Rule>) -> io::Result<Self> {
        if rules.is_empty() || !rules.iter().all(Rule::valid) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        check_dir(dir)?;
        let mut moves = Vec::new();
        let mut create = Vec::new();
        let mut reserved = HashSet::new();
        let now = SystemTime::now();
        for item in fs::read_dir(dir)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            let from = item.path();
            let stamp = match inspect(&from) {
                Ok(s) => s,
                Err(e) if e.kind() == io::ErrorKind::Unsupported => continue,
                Err(e) => return Err(e),
            };
            let Some(rule) = rules.iter().find(|r| r.matches(&from, &stamp, now)) else {
                continue;
            };
            let file = item.file_name();
            let name = file.to_str().ok_or_else(changed)?;
            let target = if rule.prefix.is_empty() || name.starts_with(&rule.prefix) {
                name.to_owned()
            } else {
                format!("{}{}", rule.prefix, name)
            };
            if !leaf(&target) {
                return Err(changed());
            }
            let dest = if rule.folder.is_empty() {
                dir.to_owned()
            } else {
                dir.join(&rule.folder)
            };
            let to = dest.join(target);
            if from == to {
                continue;
            }
            if !rule.folder.is_empty() {
                if unused(&dest)? {
                    if !create.contains(&dest) {
                        create.push(dest.clone());
                    }
                } else {
                    check_dir(&dest)?
                }
            }
            if !reserved.insert(to.to_string_lossy().to_lowercase()) || !unused(&to)? {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{}", to.display()),
                ));
            }
            moves.push(Transfer { from, to, stamp });
        }
        moves.sort_by(|a, b| a.from.cmp(&b.from));
        create.sort();
        Ok(Self {
            mode: Mode::Rules,
            roots: vec![dir.to_owned()],
            moves,
            create,
            remove: vec![],
            conflicts: 0,
            rules,
        })
    }
    /// Source and destination at a preview index below moved().
    pub fn paths(&self, i: usize) -> (&Path, &Path) {
        (&self.moves[i].from, &self.moves[i].to)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let file = root.join("book.PDF");
        fs::write(&file, b"ok").unwrap();
        let r = Rule {
            extensions: "pdf, jpg".into(),
            folder: "docs".into(),
            prefix: "a-".into(),
            ..Default::default()
        };
        let p = Plan::for_rules(root, vec![r.clone()]).unwrap();
        assert_eq!(p.moved(), 1);
        assert!(file.exists());
        p.run(false).unwrap();
        assert!(root.join("docs/a-book.PDF").exists());
        p.run(true).unwrap();
        assert!(file.exists());
        assert!(!root.join("docs").exists());
        fs::write(&file, b"modified").unwrap();
        assert!(p.run(false).is_err());
        for name in ["..", "../other", "C:\\outside", "NUL", "x:bad", "bad."] {
            assert!(
                !Rule {
                    folder: name.into(),
                    ..r.clone()
                }
                .valid()
            );
        }
        fs::create_dir(root.join("docs")).unwrap();
        fs::write(root.join("docs/a-book.PDF"), b"other").unwrap();
        assert!(Plan::for_rules(root, vec![r]).is_err());
    }
}
