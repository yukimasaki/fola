// Copyright (C) 2027 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Disk codec for folder_views.json only. The live snapshot and legacy settings
//! still contain independent rules. No path lookup or inheritance at save time.
use super::{Density, FolderOptions, Rules, folder_key};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Field {
    Tree,
    Hidden,
    Extensions,
    Thumbnails,
    Sizes,
    Density,
    Descendants,
    Markers,
}

const FIELDS: [Field; 8] = [
    Field::Tree,
    Field::Hidden,
    Field::Extensions,
    Field::Thumbnails,
    Field::Sizes,
    Field::Density,
    Field::Descendants,
    Field::Markers,
];
type Row = [u16; FIELDS.len()];

// 0 means inherit. For booleans, 1 = on, 2 = off. Marker mode zero
// is a real override. Encode all 256 possible marker values without overflow.
fn encode(v: FolderOptions) -> Row {
    let flag = |v| match v {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    };
    [
        flag(v.tree),
        flag(v.hidden),
        flag(v.extensions),
        flag(v.thumbnails),
        flag(v.sizes),
        match v.density {
            None => 0,
            Some(Density::Standard) => 1,
            Some(Density::Compact) => 2,
            Some(Density::Comfortable) => 3,
        },
        u16::from(v.descendants),
        v.markers.map_or(0, |n| u16::from(n) + 1),
    ]
}

fn decode(fields: &[Field], row: &[u16]) -> Option<FolderOptions> {
    if fields.len() != row.len() {
        return None;
    }
    let mut v = FolderOptions::default();
    for (&field, &n) in fields.iter().zip(row) {
        if n == 0 {
            continue;
        }
        let flag = || match n {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        match field {
            Field::Tree => v.tree = Some(flag()?),
            Field::Hidden => v.hidden = Some(flag()?),
            Field::Extensions => v.extensions = Some(flag()?),
            Field::Thumbnails => v.thumbnails = Some(flag()?),
            Field::Sizes => v.sizes = Some(flag()?),
            Field::Descendants => v.descendants = flag()?,
            Field::Density => {
                v.density = Some(match n {
                    1 => Density::Standard,
                    2 => Density::Compact,
                    3 => Density::Comfortable,
                    _ => return None,
                })
            }
            Field::Markers => v.markers = Some(u8::try_from(n - 1).ok()?),
        }
    }
    v.specified().then_some(v)
}

// Parallel suffix and ID arrays also avoid treating arbitrary file names as
// object keys in the .NET profile helper. Prefixes retain the final separator.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packed<S, R> {
    format: u8,
    fields: Vec<Field>,
    rules: Vec<R>,
    groups: Vec<(S, Vec<S>, Vec<usize>)>,
}

// Shared with the profile helper. Never emit a table we would refuse to expand.
const MAX_PATH_BYTES: usize = 128 * 1024 * 1024;

fn pack<'a>(input: &'a Rules) -> Option<Packed<&'a str, Row>> {
    let mut parents = BTreeMap::<&str, Vec<(&str, Row)>>::new();
    let mut budget = MAX_PATH_BYTES;
    for (path, v) in input.iter() {
        budget = budget.checked_sub(path.len())?;
        let end = path.rfind('\\').map_or(0, |i| i + 1);
        let (base, _) = path.split_at(end);
        parents.entry(base).or_default().push((path, encode(v)));
    }
    let mut out = Packed {
        format: 2,
        fields: FIELDS.to_vec(),
        rules: Vec::new(),
        groups: Vec::new(),
    };
    let mut ids = HashMap::new();
    let mut singles = parents.remove("").unwrap_or_default();
    let mut group = |base: &'a str, mut paths: Vec<(&'a str, Row)>| {
        paths.sort_unstable_by_key(|&(k, _)| k);
        let mut names = Vec::with_capacity(paths.len());
        let mut refs = Vec::with_capacity(paths.len());
        for (key, row) in paths {
            names.push(&key[base.len()..]);
            refs.push(*ids.entry(row).or_insert_with(|| {
                out.rules.push(row);
                out.rules.len() - 1
            }));
        }
        out.groups.push((base, names, refs));
    };
    for (base, paths) in parents {
        if paths.len() == 1 {
            singles.extend(paths);
        } else {
            group(base, paths);
        }
    }
    if !singles.is_empty() {
        group("", singles);
    }
    Some(out)
}

fn json_len(value: &impl Serialize) -> Result<usize, serde_json::Error> {
    // Avoid allocating a second copy of a document just to compare sizes.
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut size = Count(0);
    serde_json::to_writer(&mut size, value)?;
    Ok(size.0)
}

pub(crate) fn serialize<S: Serializer>(rules: &Rules, s: S) -> Result<S::Ok, S::Error> {
    if rules.0.count < 2 {
        return rules.serialize(s);
    }
    let Some(data) = pack(rules) else {
        return rules.serialize(s);
    };
    // Sparse settings with few repeated rules can be shorter as simple objects.
    if (rules.0.count <= 32 || data.rules.len() > rules.0.count / 4)
        && json_len(rules).map_err(serde::ser::Error::custom)?
            <= json_len(&data).map_err(serde::ser::Error::custom)?
    {
        return rules.serialize(s);
    }
    data.serialize(s)
}

impl Packed<String, Vec<u16>> {
    fn expand(self) -> Result<Rules, &'static str> {
        if self.format != 2
            || self.fields.is_empty()
            || self
                .fields
                .iter()
                .enumerate()
                .any(|(i, f)| self.fields[..i].contains(f))
        {
            return Err("unsupported folder columns");
        }
        let rows = self
            .rules
            .iter()
            .map(|row| decode(&self.fields, row).ok_or("invalid folder rule"))
            .collect::<Result<Vec<_>, _>>()?;
        let mut result = Rules::default();
        let mut budget = MAX_PATH_BYTES;
        for (prefix, names, refs) in self.groups {
            if names.len() != refs.len()
                || names.is_empty()
                || (!prefix.is_empty() && !prefix.ends_with('\\'))
            {
                return Err("invalid folder group");
            }
            for (name, id) in names.into_iter().zip(refs) {
                let rule = *rows.get(id).ok_or("invalid folder reference")?;
                budget = budget
                    .checked_sub(prefix.len() + name.len())
                    .ok_or("expanded paths too large")?;
                let key = folder_key(Path::new(&format!("{prefix}{name}")));
                if !crate::folder_views::valid_folder_path(Path::new(&key))
                    || result.get(&key).specified()
                {
                    return Err("invalid or duplicate folder");
                }
                result.set(key, rule);
            }
        }
        if result.is_empty() {
            return Err("empty folder table");
        }
        Ok(result)
    }
}

// Peek at one key instead of deserializing the entire map to serde's
// intermediate representation to distinguish two untagged object types.
// The old keys are paths. The four reserved table names are never paths.
struct FirstKey<M> {
    first: Option<String>,
    rest: M,
}

impl<'de, M: serde::de::MapAccess<'de>> serde::de::MapAccess<'de> for FirstKey<M> {
    type Error = M::Error;

    fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        if let Some(key) = self.first.take() {
            return seed
                .deserialize(serde::de::value::StringDeserializer::<M::Error>::new(key))
                .map(Some);
        }
        self.rest.next_key_seed(seed)
    }

    fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        self.rest.next_value_seed(seed)
    }
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Rules, D::Error> {
    struct Reader;
    impl<'de> serde::de::Visitor<'de> for Reader {
        type Value = Rules;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a folder map or rule table")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut rest: M) -> Result<Rules, M::Error> {
            let first = rest.next_key::<String>()?;
            let table = matches!(
                first.as_deref(),
                Some("format" | "fields" | "rules" | "groups")
            );
            let reader = serde::de::value::MapAccessDeserializer::new(FirstKey { first, rest });
            if table {
                Packed::deserialize(reader)?
                    .expand()
                    .map_err(M::Error::custom)
            } else {
                Rules::deserialize(reader)
            }
        }
    }
    d.deserialize_map(Reader)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_views::decode_views;

    #[derive(Serialize, Deserialize)]
    struct Document(#[serde(with = "super")] Rules);

    fn read(bytes: &[u8]) -> Rules {
        serde_json::from_slice::<Document>(bytes).unwrap().0
    }

    #[test]
    fn all_columns_and_explicit_overrides() {
        for n in 0..3u32.pow(5) * 4 * 5 * 2 {
            let mut left = n;
            let mut flag = || {
                let v = left % 3;
                left /= 3;
                [None, Some(false), Some(true)][v as usize]
            };
            let v = FolderOptions {
                tree: flag(),
                hidden: flag(),
                extensions: flag(),
                thumbnails: flag(),
                sizes: flag(),
                density: [
                    None,
                    Some(Density::Compact),
                    Some(Density::Standard),
                    Some(Density::Comfortable),
                ][left as usize % 4],
                markers: [None, Some(0), Some(1), Some(2), Some(255)][left as usize / 4 % 5],
                descendants: left >= 20,
            };
            let row = encode(v);
            assert_eq!(decode(&FIELDS, &row), v.specified().then_some(v));
        }
    }

    #[test]
    fn legacy_and_mixed_hierarchy_keep_independent_choices() {
        let legacy = br#"{"c:\\data":{"hidden":true,"tree":true,"descendants":true}}"#;
        let mut input = read(legacy);
        assert_eq!(
            serde_json::to_vec(&Document(input.clone())).unwrap().len(),
            legacy.len()
        );
        for i in 0..60 {
            let k = folder_key(Path::new(&format!(r"C:\data\日本語🚀\{i}")));
            input.set(
                k,
                FolderOptions {
                    tree: Some(false),
                    markers: Some(0),
                    ..Default::default()
                },
            );
        }
        for path in [
            r"C:\",
            r"\\nas\share",
            r"\\nas\share\__type",
            r"\\nas\share\商品",
            r"F:\unrelated",
        ] {
            input.set(
                folder_key(Path::new(path)),
                FolderOptions {
                    sizes: Some(false),
                    ..Default::default()
                },
            );
        }
        let original = serde_json::to_vec(&input).unwrap();
        let bytes = serde_json::to_vec(&Document(input.clone())).unwrap();
        assert!(bytes.len() < original.len());
        let table: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(table["rules"].as_array().unwrap().len(), 3);
        let mut restored = read(&bytes);
        assert_eq!(input, restored);
        assert_eq!(
            bytes,
            serde_json::to_vec(&Document(restored.clone())).unwrap()
        );
        let a = folder_key(Path::new(r"C:\DATA\日本語🚀\1"));
        let b = folder_key(Path::new(r"C:\data\日本語🚀\2"));
        assert_eq!(restored.resolve(&a).tree, Some(false));
        assert_eq!(restored.resolve(&a).hidden, Some(true));
        restored.set(a.clone(), FolderOptions::default());
        assert_eq!(restored.resolve(&a).tree, Some(true));
        assert_eq!(restored.get(&b).tree, Some(false));
        assert_eq!(restored.get(&b).markers, Some(0));
        assert_eq!(input.get(&a).tree, Some(false));
    }

    #[test]
    fn shuffled_columns_and_invalid_tables() {
        use serde_json::json;
        let good = json!({"format":2,"fields":["markers","hidden","tree"],"rules":[[1,2,0]],"groups":[["c:\\",["abc"],[0]]]});
        let rule = read(&serde_json::to_vec(&good).unwrap()).get(r"c:\abc");
        assert_eq!(
            (rule.tree, rule.hidden, rule.markers),
            (None, Some(false), Some(0))
        );
        for (field, value) in [
            ("format", json!(3)),
            ("fields", json!(["tree", "tree", "sizes"])),
            ("fields", json!(["future", "hidden", "tree"])),
            ("rules", json!([[1, 2]])),
            ("rules", json!([[0, 0, 0]])),
            ("rules", json!([[257, 1, 1]])),
            ("rules", json!([[1, 3, 1]])),
            ("groups", json!([["", ["a", "b"], [0]]])),
            ("groups", json!([["c:\\", ["a"], [1]]])),
            ("groups", json!([["c:\\", ["a", "A"], [0, 0]]])),
            ("groups", json!([])),
        ] {
            let mut broken = good.clone();
            broken[field] = value;
            let raw = json!({"version":1,"options":broken,"folders":[]});
            let parsed = decode_views(
                &serde_json::to_vec(&raw).unwrap(),
                Path::new("folder_views.json"),
            )
            .unwrap();
            assert!(!parsed.whole);
            assert!(parsed.value.options.is_empty());
        }
    }

    #[test]
    fn many_unique_sparse_rules_do_not_grow() {
        let mut input = Rules::default();
        for i in 0..=255 {
            input.set(
                format!(r"c:\dir{i}\item"),
                FolderOptions {
                    markers: Some(i),
                    ..Default::default()
                },
            );
        }
        let old = serde_json::to_vec(&input).unwrap();
        let saved = serde_json::to_vec(&Document(input.clone())).unwrap();
        assert_eq!(saved, old);
        assert_eq!(read(&saved), input);
    }

    #[test]
    fn thirty_thousand_unc_paths_round_trip() {
        let mut input = Rules::default();
        let v = FolderOptions {
            tree: Some(true),
            hidden: Some(false),
            markers: Some(0),
            density: Some(Density::Compact),
            sizes: Some(true),
            extensions: Some(false),
            thumbnails: Some(true),
            descendants: true,
        };
        for i in 0..30000 {
            input.set(format!(r"\\offline\share\folder{i}"), v);
        }
        let old = serde_json::to_vec(&input).unwrap();
        let new = serde_json::to_vec(&Document(input.clone())).unwrap();
        assert!(new.len() * 9 < old.len());
        assert_eq!(read(&new), input);
        assert_eq!(read(&old), input);
        println!("Folder rules old={} compact={}", old.len(), new.len());
    }
}
