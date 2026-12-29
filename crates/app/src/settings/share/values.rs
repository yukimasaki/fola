// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! V5 value coding. A substitution is always different from the selected reference.
//! Numeric values outside a short table keep their literal precision.

use super::{
    Error, Record, Result,
    arith::Coder,
    schema::{Domain, Field},
};
use serde_json::{Value, json};

enum Table {
    Range(usize, usize, usize),
    List(&'static [usize]),
}
impl Table {
    fn len(&self) -> usize {
        match *self {
            Self::List(v) => v.len(),
            Self::Range(lo, hi, step) => {
                if hi < lo {
                    0
                } else {
                    (hi - lo) / step + 1
                }
            }
        }
    }
    fn find(&self, n: usize) -> Option<usize> {
        match *self {
            Self::List(v) => v.iter().position(|x| *x == n),
            Self::Range(lo, hi, step) => {
                (n >= lo && n <= hi && (n - lo).is_multiple_of(step)).then(|| (n - lo) / step)
            }
        }
    }
    fn at(&self, i: usize) -> usize {
        match *self {
            Self::List(v) => v[i],
            Self::Range(lo, _, step) => lo + i * step,
        }
    }
}

fn table(key: &str, seen: &Record) -> Table {
    use Table::*;
    match key {
        "glass_opacity" => Range(70, 100, 5),
        "glass_strength" => Range(0, 100, 10),
        "glass_angle" => Range(0, 360, 15),
        "scrollbar_opacity" => Range(0, 100, 5),
        "scroll_markers" | "tab_icons" | "hover_icons" => Range(0, 2, 1),
        "tile_size_px" => List(&[0, 16, 20, 24, 32, 40, 48, 56, 64]),
        "tile_frame" | "tile_art" | "tool_art" | "file_style" | "tab_insert" | "hover_grid"
        | "pane_grid" | "hover_placement" | "pane_placement" => Range(0, 3, 1),
        "thumb_start" => Range(0, 5, 1),
        "top_tab_width" => Range(80, 320, 5),
        "tab_minimum" => {
            let wrapped = seen.get("multi_row_tabs").and_then(Value::as_bool) == Some(true)
                && seen.get("tab_strip_place").and_then(Value::as_str) == Some("own_row");
            let width = seen
                .get("top_tab_width")
                .and_then(Value::as_u64)
                .unwrap_or(if wrapped { 160 } else { 200 });
            Range(80, width.min(320) as usize, 5)
        }
        "tab_parent_width" => Range(40, 200, 5),
        "tab_parent_scale" => Range(70, 100, 5),
        "tab_rows" => Range(0, 10, 1),
        "tab_after" => Range(0, 4, 1),
        "tab_close_delay" => List(&[0, 250, 400, 600, 800, 1000, 1500, 2000]),
        "tab_undo" => List(&[10, 20, 50, 100, 200]),
        "hover_list" | "hover_photos" => Range(0, 1, 1),
        "tab_hover_delay_ms" | "hover_delay_ms" => {
            List(&[0, 100, 200, 300, 400, 500, 600, 750, 1000, 1500, 2000, 3000])
        }
        "folder_close_delay_ms" => List(&[
            0, 50, 100, 150, 200, 250, 300, 360, 400, 500, 750, 1000, 1500, 2000, 3000,
        ]),
        "folder_menu_width" => Range(160, 600, 1),
        "folder_menu_max_width" | "hover_media_width" => Range(300, 1200, 1),
        _ => List(&[]),
    }
}

pub(super) fn value(
    a: &mut Coder,
    f: &Field,
    x: &Value,
    base: &Value,
    seen: &Record,
) -> Result<Value> {
    let mut options = match f.domain {
        Domain::Bool => return Ok(Value::Bool(!base.as_bool().ok_or(Error)?)),
        Domain::DoubleClick => vec![false.into(), true.into(), "pin".into()],
        Domain::Rating => vec![Value::Null, false.into(), true.into()],
        Domain::Names(names) => names.iter().map(|s| Value::from(*s)).collect(),
        Domain::Num(bits, ..) => {
            let t = table(f.name, seen);
            let n = x.as_u64().unwrap_or(0) as usize;
            let index = t.find(n);
            if t.len() != 0 && !a.flag(index.is_none(), 1, 32)? {
                let skip = base.as_u64().and_then(|b| t.find(b as usize));
                let j = index.unwrap_or(0);
                let i = a.number(
                    j - usize::from(skip.is_some_and(|b| j > b)),
                    t.len() - usize::from(skip.is_some()),
                )?;
                return Ok(json!(t.at(i + usize::from(skip.is_some_and(|b| i >= b)))));
            }
            return Ok(json!(a.number(n, 1 << bits)?));
        }
    };
    options.retain(|v| v != base);
    if matches!(f.name, "accent" | "tint") && a.flag(!options.contains(x), 1, 8)? {
        let rgb = if a.reading() {
            0
        } else {
            let hex = x.as_str().and_then(|s| s.strip_prefix('#')).ok_or(Error)?;
            usize::from_str_radix(hex, 16).map_err(|_| Error)?
        };
        return Ok(Value::from(format!("#{:06x}", a.number(rgb, 1 << 24)?)));
    }
    if f.name == "default_icon_size" && a.flag(x.is_number(), 1, 8)? {
        return Ok(json!(a.number(x.as_u64().unwrap_or(0) as usize, 1 << 16)?));
    }
    let i = if a.reading() {
        0
    } else {
        options.iter().position(|v| v == x).ok_or(Error)?
    };
    Ok(options.swap_remove(a.number(i, options.len())?))
}
