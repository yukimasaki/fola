// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Bounded readers run on the existing preview worker. No embedded code,
//! external references, system font registration or Office processes.
use super::PreviewData;
use arke_core::{
    Fs,
    office::{self, Block, Cell, Sheet, Span, Workbook},
};
use std::{io::Read, path::Path, sync::Arc};

fn cell(text: String) -> Cell {
    Cell {
        numeric: !text.starts_with('0') && text.parse::<f64>().is_ok(),
        text,
        ..Default::default()
    }
}
fn sheet(rows: Vec<Vec<Cell>>, names: Vec<String>, index: usize, truncated: bool) -> PreviewData {
    PreviewData::Workbook(Workbook {
        names,
        index,
        sheet: Sheet {
            rows,
            truncated,
            ..Default::default()
        },
    })
}

// Oversize and malformed tables retain the virtualized source view, including
// its incremental index. Quoted fields may span CRLFs and contain doubled quotes.
pub(super) fn table(bytes: &[u8], ext: &str) -> Option<PreviewData> {
    let sep = if ext == "tsv" { '\t' } else { ',' };
    let decoded;
    let text = if let Ok(t) = std::str::from_utf8(bytes) {
        t.trim_start_matches('\u{feff}')
    } else {
        decoded =
            encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)?;
        &decoded
    };
    if text.contains('\0') {
        return None;
    }
    let mut rows = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let (mut quoted, mut ended, mut separated) = (false, false, false);
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                    ended = true;
                }
            } else {
                field.push(c);
            }
        } else if c == sep || matches!(c, '\r' | '\n') {
            if row.len() >= office::SHEET_COLS as usize {
                return None;
            }
            row.push(cell(std::mem::take(&mut field)));
            ended = false;
            if c == sep {
                separated = true;
            } else {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                rows.push(std::mem::take(&mut row));
                if rows.len() > office::SHEET_ROWS as usize {
                    return None;
                }
            }
        } else if ended {
            return None;
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else {
            field.push(c);
        }
    }
    if quoted || !separated {
        return None;
    }
    if !row.is_empty() || !field.is_empty() || ended {
        row.push(cell(field));
        rows.push(row);
    }
    if rows.len() > office::SHEET_ROWS as usize
        || rows.iter().any(|r| r.len() > office::SHEET_COLS as usize)
    {
        return None;
    }
    Some(sheet(rows, vec![ext.to_ascii_uppercase()], 0, false))
}

// Validate JSON but preserve the source spelling of numbers, duplicate keys
// and member order. Reject expansion beyond the preview's memory budget.
pub(super) fn pretty(text: &str, ext: &str) -> Option<String> {
    if ext == "xml" {
        let doc = roxmltree::Document::parse(text).ok()?;
        if doc.descendants().any(|n| {
            n.is_element()
                && n.children().any(|k| k.is_element())
                && n.children()
                    .any(|k| k.is_text() && !k.text().unwrap_or("").trim().is_empty())
        }) {
            return None;
        }
        let mut reader = quick_xml::Reader::from_str(text);
        let mut writer = quick_xml::Writer::new_with_indent(Vec::new(), b' ', 2);
        let mut depth = 0usize;
        loop {
            use quick_xml::events::Event;
            let e = reader.read_event().ok()?;
            match &e {
                Event::Eof => break,
                Event::Start(_) => {
                    depth += 1;
                    if depth > 64 {
                        return None;
                    }
                }
                Event::End(_) => depth = depth.checked_sub(1)?,
                Event::DocType(_) => return None,
                _ => {}
            }
            writer.write_event(e).ok()?;
            if writer.get_ref().len() > 256 * 1024 {
                return None;
            }
        }
        return String::from_utf8(writer.into_inner()).ok();
    }
    if ext != "json" {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(text).ok()?;
    let mut out = String::new();
    let (mut quote, mut escape, mut depth, mut first) = (false, false, 0usize, false);
    for c in text.chars() {
        if quote {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                quote = false;
            }
            continue;
        }
        if c.is_whitespace() {
            continue;
        }
        let closing = matches!(c, ']' | '}');
        if closing {
            depth = depth.checked_sub(1)?;
        }
        if first != closing || (out.ends_with(',') && !closing) {
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', depth * 2));
        }
        first = matches!(c, '[' | '{');
        if first {
            depth += 1;
        }
        quote = c == '"';
        out.push(c);
        if c == ':' {
            out.push(' ');
        }
        if out.len() > 256 * 1024 {
            return None;
        }
    }
    Some(out)
}

fn attr<'a>(n: roxmltree::Node<'a, '_>, key: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == key).map(|a| a.value())
}
fn content(n: roxmltree::Node<'_, '_>) -> String {
    let mut s = String::new();
    for k in n.descendants() {
        if k.is_text() {
            s.push_str(k.text().unwrap_or(""));
        } else if k.is_element() {
            match k.tag_name().name() {
                "s" => s.extend(std::iter::repeat_n(
                    ' ',
                    attr(k, "c")
                        .and_then(|c| c.parse::<usize>().ok())
                        .unwrap_or(1)
                        .min(64),
                )),
                "tab" => s.push('\t'),
                "line-break" => s.push('\n'),
                _ => {}
            }
        }
        if s.len() > 8192 {
            break;
        }
    }
    s.chars().take(8192).collect()
}

pub(super) fn odf(fs: &dyn Fs, path: &Path, ext: &str, index: usize) -> Option<PreviewData> {
    let mut z = zip::ZipArchive::new(fs.open(path).ok()?).ok()?;
    let part = z.by_name("content.xml").ok()?;
    const MAX: u64 = 4 * 1024 * 1024;
    if part.size() > MAX {
        return None;
    }
    let mut text = String::new();
    part.take(MAX + 1).read_to_string(&mut text).ok()?;
    if text.len() > MAX as usize {
        return None;
    }
    let doc = roxmltree::Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            nodes_limit: 120000,
            ..Default::default()
        },
    )
    .ok()?;
    let body = doc.descendants().find(|n| n.has_tag_name("body"))?;
    let paras =
        |n: roxmltree::Node<'_, '_>| n.is_element() && matches!(n.tag_name().name(), "p" | "h");
    match ext {
        "odt" => {
            let mut d = office::Document::default();
            for n in body.descendants().filter(|n| paras(*n)) {
                if d.blocks.len() >= 600 {
                    d.truncated = true;
                    break;
                }
                let spans = vec![Span {
                    text: content(n),
                    bold: false,
                    italic: false,
                }];
                d.blocks.push(if n.has_tag_name("h") {
                    Block::Heading { level: 1, spans }
                } else {
                    Block::Paragraph(spans)
                });
            }
            Some(PreviewData::Document(d))
        }
        "odp" => {
            let mut deck = office::Presentation::default();
            for n in body.descendants().filter(|n| n.has_tag_name("page")) {
                deck.count += 1;
                if deck.slides.len() >= 100 {
                    deck.truncated = true;
                    continue;
                }
                let mut lines = n
                    .descendants()
                    .filter(|k| paras(*k))
                    .map(content)
                    .filter(|s| !s.is_empty());
                let title = lines.next().unwrap_or_default();
                deck.slides.push(office::Slide {
                    title,
                    lines: lines.by_ref().take(128).map(|s| (0, s)).collect(),
                });
                deck.truncated |= lines.next().is_some();
            }
            Some(PreviewData::Slides { deck, thumb: None })
        }
        "ods" => {
            let tables: Vec<_> = body
                .descendants()
                .filter(|n| n.has_tag_name("table"))
                .take(100)
                .collect();
            let names = tables
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    attr(*n, "name")
                        .map_or_else(|| (i + 1).to_string(), |v| v.chars().take(128).collect())
                })
                .collect();
            let mut rows = vec![];
            let mut truncated = false;
            let mut budget = 1024 * 1024usize;
            let repeat = |k, key| {
                attr(k, key)
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1)
            };
            'outer: for n in tables
                .get(index)?
                .descendants()
                .filter(|n| n.has_tag_name("table-row"))
            {
                let mut row = vec![];
                for k in n.children().filter(|k| {
                    k.has_tag_name("table-cell") || k.has_tag_name("covered-table-cell")
                }) {
                    let mut v = content(k);
                    if v.is_empty() {
                        v = attr(k, "string-value")
                            .or_else(|| attr(k, "value"))
                            .unwrap_or("")
                            .chars()
                            .take(8192)
                            .collect();
                    }
                    let count = repeat(k, "number-columns-repeated");
                    let cap = office::SHEET_COLS as usize - row.len();
                    truncated |= count > cap;
                    for _ in 0..count.min(cap) {
                        row.push(cell(v.clone()));
                    }
                    if count > cap {
                        break;
                    }
                }
                let cost = row.iter().map(|c| c.text.len()).sum::<usize>();
                for _ in 0..repeat(n, "number-rows-repeated") {
                    if rows.len() >= office::SHEET_ROWS as usize || cost > budget {
                        truncated = true;
                        break 'outer;
                    }
                    budget -= cost;
                    rows.push(row.clone());
                }
            }
            Some(sheet(rows, names, index, truncated))
        }
        _ => None,
    }
}

struct Outline(tiny_skia::PathBuilder);
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y)
    }
    fn quad_to(&mut self, x: f32, y: f32, a: f32, b: f32) {
        self.0.quad_to(x, y, a, b)
    }
    fn curve_to(&mut self, x: f32, y: f32, a: f32, b: f32, c: f32, d: f32) {
        self.0.cubic_to(x, y, a, b, c, d)
    }
    fn close(&mut self) {
        self.0.close()
    }
}
fn image(frames: Vec<image::Frame>) -> PreviewData {
    let (width, height) = frames[0].buffer().dimensions();
    PreviewData::Image {
        image: Arc::new(gpui::RenderImage::new(frames)),
        width,
        height,
        info: None,
    }
}

pub(super) fn font(bytes: &[u8]) -> Option<PreviewData> {
    use tiny_skia::*;
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let mut pix = Pixmap::new(1000, 530)?;
    pix.fill(Color::WHITE);
    let mut ink = Paint::default();
    ink.set_color_rgba8(38, 48, 64, 255);
    let mut drawn = 0;
    for (sample, size, y) in [
        ("Aa Bb Cc  123", 94., 112.),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 46., 205.),
        ("abcdefghijklmnopqrstuvwxyz", 50., 270.),
        ("0123456789 !? @ # % & ( )", 46., 335.),
        ("あいうえお アイウエオ 漢字 日本語", 46., 410.),
        ("春夏秋冬  風景と光のサンプル", 46., 478.),
    ] {
        let scale = size / f32::from(face.units_per_em());
        let mut x = 38.;
        for c in sample.chars() {
            let Some(id) = face.glyph_index(c) else {
                continue;
            };
            let mut outline = Outline(PathBuilder::new());
            if face.outline_glyph(id, &mut outline).is_some()
                && let Some(path) = outline.0.finish()
            {
                pix.fill_path(
                    &path,
                    &ink,
                    FillRule::Winding,
                    Transform::from_row(scale, 0., 0., -scale, x, y),
                    None,
                );
                drawn += 1;
            }
            x += f32::from(face.glyph_hor_advance(id).unwrap_or(0)) * scale;
            if x > 967. {
                break;
            }
        }
    }
    if drawn == 0 {
        return None;
    }
    let mut px = pix.take();
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(image(vec![image::Frame::new(image::RgbaImage::from_raw(
        1000, 530, px,
    )?)]))
}

// Cap decoded pixels, not just the small compressed file. Fall back to a
// still rather than holding a partial loop for an oversized animation.
pub(super) fn animation(bytes: &[u8], ext: &str, keep: impl Fn() -> bool) -> Option<PreviewData> {
    use image::{AnimationDecoder, ImageDecoder};
    let input = std::io::Cursor::new(bytes);
    fn frames<'a>(d: impl AnimationDecoder<'a> + ImageDecoder + 'a, keep:impl Fn()->bool) -> Option<PreviewData> {
        let (w, h) = d.dimensions();
        let area = u64::from(w) * u64::from(h);
        if area == 0 || area > 2_097_152 {
            return None;
        }
        let limit = (6_291_456 / area).min(240) as usize;
        let mut output = vec![];
        let mut frames=d.into_frames();
        while keep() {
            let Some(frame)=frames.next() else{break};
            if output.len()>=limit {
                // Use the already decoded poster. Never start another full decode.
                output.truncate(1);
                break;
            }
            let mut frame=frame.ok()?;
            for p in frame.buffer_mut().chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            output.push(frame);
        }
        (!output.is_empty()).then(||image(output))
    }
    if ext == "gif" {
        frames(image::codecs::gif::GifDecoder::new(input).ok()?,keep)
    } else {
        let d = image::codecs::webp::WebPDecoder::new(input).ok()?;
        if !d.has_animation() {
            return None;
        }
        frames(d,keep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delimited() {
        let Some(PreviewData::Workbook(book)) =
            table(b"\xef\xbb\xbf\"a,b\",\"a\"\"b\"\r\n\"x\ny\",", "csv")
        else {
            panic!()
        };
        assert_eq!(book.sheet.rows[0][1].text, "a\"b");
        assert_eq!(book.sheet.rows[1][0].text, "x\ny");
        let Some(PreviewData::Workbook(book)) =
            table(&encoding_rs::SHIFT_JIS.encode("名前\t金額").0, "tsv")
        else {
            panic!()
        };
        assert_eq!(book.sheet.rows[0][0].text, "名前");
        assert!(table(b"x,\"open", "csv").is_none());
        assert!(table("a,b\n".repeat(5000).as_bytes(), "csv").is_none());
    }
    #[test]
    fn structured() {
        let json = r#"{"z":[1,{}],"a":"\"","z":1.20}"#;
        let result = pretty(json, "json").unwrap();
        assert!(result.contains("\n  \"z\": [") && result.contains("1.20"));
        assert_eq!(result.matches("\"z\"").count(), 2);
        assert!(pretty("<a><b/></a>", "xml").unwrap().contains("\n  <b/>"));
        assert!(pretty("<a>abc<b/></a>", "xml").is_none());
        assert!(pretty("<!DOCTYPE a><a/>", "xml").is_none());
        assert!(pretty("{x", "json").is_none());
        assert!(font(b"invalid").is_none());
        assert!(animation(b"invalid", "gif",||true).is_none());
    }
}
