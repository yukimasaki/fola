// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Frozen v5 base, with an optional append-only v6 tail in the same coder.
//! No adaptive state survives the current code.

use super::{
    Error, Record, Result, Scope,
    arith::Coder,
    schema::{Domain, FIELDS, Field},
    values::value,
};
use serde_json::{Value, json};

const THEMES: usize = 3;
const PRESETS: usize = 6;
const MODES: usize = 4;
const BLOCKS: usize = 20;

macro_rules! values {
    ($($k:ident:$v:expr),* $(,)?) => { Record::from([$( (stringify!($k),json!($v)) ),*]) };
}
fn theme(i: usize) -> Record {
    let frost = i == 0;
    let classic = i == 2;
    values! {
        glass_style:!classic, frosted_glass:frost,
        material:if classic {"solid"} else {"mica_alt"},
        glass_angle:if frost {180} else {165},
        glass_strength:if frost {60} else {80},
        glass_opacity:if frost {90} else {95},
        tint:if frost {"paper"} else {"none"},
        accent:["#367fb3","#2878cd","arke"][i],
        file_style:0, file_icons:if classic {"arke"} else {"isark"}, tile_art:3-i, tool_art:3-i,
    }
}
fn reference(pid: usize) -> Record {
    let mut r: Record = FIELDS.iter().map(|f| (f.name, (f.base)())).collect();
    let preset = match pid {
        1 => {
            values! {tab_layout:"horizontal", show_checkboxes:true,tab_design:"classic",hover_enabled:false}
        }
        2 => {
            values! {tab_layout:"horizontal",multi_row_tabs:true,tab_rows:3,middle_click_foreground:true}
        }
        3 => {
            values! {default_view:"icons",preview_pane:true,rating_plugin:true,show_dimensions:true}
        }
        4 => values! {hover_enabled:false,glass_style:false,tab_flow:false},
        5 => values! {tab_layout:"horizontal",multi_row_tabs:true,tab_rows:3,frosted_glass:true,
        hover_delay_ms:600,hover_inactive:false,folder_close_delay_ms:100},
        _ => return r,
    };
    r.extend(preset);
    r
}

fn closest(data: &Record) -> Option<usize> {
    (0..THEMES)
        .map(|i| {
            let n = theme(i)
                .iter()
                .filter(|(k, v)| data.get(*k) != Some(*v))
                .count();
            (n, i)
        })
        .min()
        .filter(|(n, _)| *n <= 3)
        .map(|(_, i)| i)
}

struct Model<'a> {
    a: &'a mut Coder,
    input: &'a Record,
    base: Record,
    out: Record,
}
impl Model<'_> {
    fn differs(&self, f: &Field) -> bool {
        self.input.get(f.name) != self.base.get(f.name)
    }
    fn put(&mut self, f: &Field, changed: bool) -> Result<()> {
        let base = &self.base[f.name];
        let x = if changed {
            value(
                self.a,
                f,
                self.input.get(f.name).unwrap_or(&Value::Null),
                base,
                &self.out,
            )?
        } else {
            base.clone()
        };
        if (x != *base) != changed || !f.valid(&x) {
            return Err(Error);
        }
        self.out.insert(f.name, x);
        Ok(())
    }

    // A known change count, or a predictor conditioned on the type and its siblings.
    fn sequential(&mut self, fields: &[&Field], typed: bool) -> Result<()> {
        let mut hits = [(0usize, 0usize); BLOCKS];
        let mut remaining = if typed {
            0
        } else {
            self.a.number(
                if self.a.reading() {
                    0
                } else {
                    fields.iter().filter(|f| self.differs(f)).count()
                },
                fields.len() + 1,
            )?
        };
        for (i, f) in fields.iter().enumerate() {
            let (yes, total) = &mut hits[f.block];
            let (freq, n) = if typed {
                let binary = matches!(f.domain, Domain::Bool | Domain::Names([_, _]));
                (1 + *yes, *total + if binary { 16 } else { 6 })
            } else {
                (remaining, fields.len() - i)
            };
            let changed = self.a.flag(self.differs(f), freq, n)?;
            *yes += usize::from(changed);
            *total += 1;
            if !typed && changed {
                remaining -= 1;
            }
            self.put(f, changed)?;
        }
        Ok(())
    }

    // An untouched block costs one flag. In an active block the last flag can be
    // inferred if no earlier field changed. A dense block can change as a unit.
    fn blocks(&mut self, fields: &mut [&Field], dense: bool) -> Result<()> {
        fields.sort_unstable_by_key(|f| (f.block, f.pos));
        let mut used = 0;
        for (count, group) in fields.chunk_by(|x, y| x.block == y.block).enumerate() {
            let (p, t) = if dense { (1 + used, 2 + count) } else { (1, 2) };
            if !self.a.flag(group.iter().any(|f| self.differs(f)), p, t)? {
                for f in group {
                    self.put(f, false)?;
                }
                continue;
            }
            used += 1;
            let all = dense && self.a.flag(group.iter().all(|f| self.differs(f)), 1, 2)?;
            let mut touched = 0;
            for (j, f) in group.iter().enumerate() {
                let (p, t) = if dense {
                    (1 + touched, 2 + j)
                } else {
                    (1, if (f.base)().is_boolean() { 4 } else { 3 })
                };
                let changed = all
                    || (j + 1 == group.len() && touched == 0)
                    || self.a.flag(self.differs(f), p, t)?;
                touched += usize::from(changed);
                self.put(f, changed)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Header {
    scope: Scope,
    mode: usize,
    preset: usize,
}

// Elias gamma: one positive ID, independent of how many IDs a later reader
// knows. Bound the prefix before shifting or using any untrusted length.
fn last_id(a: &mut Coder, known: usize) -> Result<usize> {
    let mut start = 1;
    while a.flag(start <= known / 2, 1, 2)? {
        if start > known / 2 {
            return Err(Error);
        }
        start *= 2;
    }
    let id = start + a.number(known.saturating_sub(start), start)?;
    if id > known {
        return Err(Error);
    }
    Ok(id)
}

#[test]
fn share_code_extension_id_is_independent_of_reader_catalog_size() {
    for id in [
        1, 2, 3, 4, 15, 16, 127, 128, 255, 256, 1_024, 65_535, 65_536,
    ] {
        let mut writer = Coder::writer();
        assert_eq!(last_id(&mut writer, id).unwrap(), id);
        let bits = writer.finish();
        assert_eq!(
            last_id(&mut Coder::reader(bits.clone()), id + 1_000).unwrap(),
            id
        );
        assert!(last_id(&mut Coder::reader(bits), id - 1).is_err());
    }
}

fn process(
    a: &mut Coder,
    h: Header,
    data: &Record,
    registry: &[Field],
) -> Result<(Header, Record, usize)> {
    let scope = if a.flag(h.scope != Scope::All, 1, 2)? {
        Scope::LIST[1 + a.number((h.scope as usize).saturating_sub(1), 4)?]
    } else {
        Scope::All
    };
    let mode = a.number(h.mode, MODES)?;
    let preset = if a.flag(h.preset != 0, 1, 2)? {
        1 + a.number(h.preset.saturating_sub(1), PRESETS - 1)?
    } else {
        0
    };
    let mut model = Model {
        a,
        input: data,
        base: reference(preset),
        out: Record::new(),
    };
    if matches!(scope, Scope::All | Scope::Display) {
        let near = if model.a.reading() {
            None
        } else {
            closest(data)
        };
        if model.a.flag(near.is_some(), 1, 8)? {
            let t = theme(model.a.number(near.unwrap_or(0), THEMES)?);
            if model
                .a
                .flag(t.iter().all(|(k, v)| data.get(k) == Some(v)), 1, 2)?
            {
                model.out = t;
            } else {
                model.base.extend(t);
            }
        }
    }
    let mut fields: Vec<_> = scope
        .fields()
        .filter(|f| !model.out.contains_key(f.name))
        .collect();
    if mode < 2 {
        model.sequential(&fields, mode == 1)?;
    } else {
        model.blocks(&mut fields, mode == 3)?;
    }
    // Only the sending version's prefix belongs to the code. A previously
    // shared default must be restored, but a later addition must be left alone.
    let end = if registry.is_empty() {
        0
    } else {
        let id = last_id(model.a, registry.len())?;
        if !scope.includes(&registry[id - 1]) {
            return Err(Error);
        }
        let mut tail: Vec<_> = registry[..id]
            .iter()
            .filter(|f| scope.includes(f))
            .collect();
        model.base.extend(tail.iter().map(|f| (f.name, (f.base)())));
        model.blocks(&mut tail, true)?;
        id
    };
    Ok((
        Header {
            scope,
            mode,
            preset,
        },
        model.out,
        end,
    ))
}

fn write(h: Header, data: &Record, registry: &[Field]) -> Result<Vec<bool>> {
    let mut a = Coder::writer();
    let (_, out, _) = process(&mut a, h, data, registry)?;
    if out != *data {
        return Err(Error);
    }
    Ok(a.finish())
}

pub(super) fn encode(scope: Scope, data: &Record, registry: &[Field]) -> Result<Vec<bool>> {
    let mut best: Option<Vec<bool>> = None;
    for mode in 0..MODES {
        for preset in 0..PRESETS {
            let bits = write(
                Header {
                    scope,
                    mode,
                    preset,
                },
                data,
                registry,
            )?;
            if best.as_ref().is_none_or(|b| bits.len() < b.len()) {
                best = Some(bits);
            }
        }
    }
    best.ok_or(Error)
}

pub(super) fn decode(bits: Vec<bool>, registry: &[Field]) -> Result<(Scope, Record, usize)> {
    let mut a = Coder::reader(bits.clone());
    let (h, out, end) = process(
        &mut a,
        Header {
            scope: Scope::All,
            mode: 0,
            preset: 0,
        },
        &Record::new(),
        registry,
    )?;
    // Reject alternate encodings, trailing data, and malformed probability paths.
    if write(h, &out, &registry[..end])? != bits {
        return Err(Error);
    }
    Ok((h.scope, out, end))
}
