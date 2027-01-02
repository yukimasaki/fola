use super::*;
use arke_core::filetype::{FileKind, kind_for_extension};

type Pair = [PathBuf; 2];
pub(in crate::explorer) struct Comparison {
    pub(super) pair: Pair,
    _task: gpui::Task<()>,
    pub(in crate::explorer) expanded: bool,
    changes: Vec<usize>,
    width_row: Option<usize>,
    cursor: Option<usize>,
    reverse: bool,
    scroll: gpui::UniformListScrollHandle,
    horizontal: crate::scrollbar::ScrollbarDrag,
    vertical: crate::scrollbar::ScrollbarDrag,
    lines: Option<Result<Arc<Vec<Line>>, ()>>,
}

struct Line {
    number: usize,
    text: String,
    sign: char,
    mark: std::ops::Range<usize>,
}

fn changed_span(a: &str, b: &str) -> std::ops::Range<usize> {
    let start: usize = a
        .chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    start..a.len() - suffix
}

// Beyond the LCS budget index occurrences once. Look for the nearest
// resynchronization in either direction without scanning repeated lines.
fn positions<'a>(lines: &[&'a str]) -> std::collections::HashMap<&'a str, Vec<usize>> {
    let mut map = std::collections::HashMap::<_, Vec<usize>>::new();
    for (i, &s) in lines.iter().enumerate() {
        map.entry(s).or_default().push(i);
    }
    map
}
fn distance(
    map: &std::collections::HashMap<&str, Vec<usize>>,
    s: &str,
    start: usize,
) -> Option<usize> {
    let indices = map.get(s)?;
    indices
        .get(indices.partition_point(|&n| n < start))
        .map(|n| n - start)
}

fn diff(a: &str, b: &str) -> Vec<Line> {
    let a: Vec<_> = a.split('\n').map(|s| s.trim_end_matches('\r')).collect();
    let b: Vec<_> = b.split('\n').map(|s| s.trim_end_matches('\r')).collect();
    let cols = b.len() + 1;
    let cells = (a.len() + 1).saturating_mul(cols);
    let mut dp = vec![0u32; if cells <= 4_000_000 { cells } else { 0 }];
    if !dp.is_empty() {
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                let k = i * cols + j;
                dp[k] = if a[i] == b[j] {
                    dp[k + cols + 1] + 1
                } else {
                    dp[k + cols].max(dp[k + 1])
                };
            }
        }
    }
    let index = dp.is_empty().then(|| (positions(&a), positions(&b)));
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(Line {
                number: j + 1,
                text: a[i].to_owned(),
                sign: ' ',
                mark: 0..0,
            });
            i += 1;
            j += 1;
            continue;
        }
        let (x, y) = (i, j);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                break;
            }
            let k = i * cols + j;
            if let Some((left, right)) = &index {
                let remove = b.get(j).and_then(|s| distance(left, s, i));
                let insert = a.get(i).and_then(|s| distance(right, s, j));
                match (remove, insert) {
                    (Some(x), Some(y)) if x <= y => i += x,
                    (_, Some(y)) => j += y,
                    (Some(x), None) => i += x,
                    _ => {
                        i += usize::from(i < a.len());
                        j += usize::from(j < b.len());
                    }
                }
                continue;
            }
            if j == b.len() || (i < a.len() && dp[k + cols] >= dp[k + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        for (sign, lines, other) in [('−', &a[x..i], &b[y..j]), ('+', &b[y..j], &a[x..i])] {
            for (n, text) in lines.iter().enumerate() {
                out.push(Line {
                    number: if sign == '+' { y + n + 1 } else { x + n + 1 },
                    text: (*text).to_owned(),
                    sign,
                    mark: changed_span(text, other.get(n).copied().unwrap_or("")),
                });
            }
        }
    }
    out
}

impl Explorer {
    pub(super) fn comparison_pair(&self) -> Option<Pair> {
        if self.search.mode || self.selection.len() != 2 || self.picker.is_some() {
            return None;
        }
        let dir = self.current_path()?;
        if arke_core::archive_path::in_archive(dir) || arke_core::site::off_disk(dir) {
            return None;
        }
        let mut paths = self.selection.names().map(|name| dir.join(&**name));
        let mut pair = [paths.next()?, paths.next()?];
        pair.sort();
        if pair.iter().all(|p| {
            matches!(
                kind_for_extension(
                    p.extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str()
                ),
                FileKind::Code | FileKind::Text
            )
        }) {
            Some(pair)
        } else {
            None
        }
    }
    fn start_comparison(
        &mut self,
        pair: Pair,
        reverse: bool,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        let fs = self.services.fs.clone();
        let shell = self.services.shell.clone();
        let mut paths = pair.clone();
        if reverse {
            paths.swap(0, 1);
        }
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let read = |path: &Path| {
                        const MAX: u64 = 2 * 1024 * 1024;
                        let entry = fs.stat(path).ok()?;
                        if entry.is_dir_like() || entry.is_cloud_placeholder() || entry.size > MAX {
                            return None;
                        }
                        let bytes = fs.read_head(path, MAX + 1).ok()?;
                        if bytes.len() as u64 > MAX {
                            return None;
                        }
                        let (text, _) =
                            arke_core::text::decode_text(&bytes, &|b| shell.decode_ansi(b))?;
                        (text.lines().count() <= 50000).then_some(text)
                    };
                    Some(Arc::new(diff(&read(&paths[0])?, &read(&paths[1])?)))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(state) = &mut this.text_comparison {
                    if let Some(rows) = &result {
                        // UniformList measures only one row (by default the first).
                        // Prefer long lines, accounting for full-width Japanese text.
                        state.width_row = rows
                            .iter()
                            .enumerate()
                            .max_by_key(|(_, line)| {
                                line.text
                                    .chars()
                                    .map(|c| match c {
                                        '\t' => 4usize,
                                        'i' | 'l' | '!' | '.' | ',' | ' ' => 1,
                                        'M' | 'W' | '@' => 4,
                                        c if c.is_ascii() => 2,
                                        _ => 4,
                                    })
                                    .sum::<usize>()
                            })
                            .map(|(i, _)| i);
                        state.changes = rows
                            .iter()
                            .enumerate()
                            .filter_map(|(i, l)| {
                                (l.sign != ' ' && (i == 0 || rows[i - 1].sign == ' ')).then_some(i)
                            })
                            .collect();
                    }
                    if let Some(&first) = state.changes.first() {
                        state.cursor = Some(0);
                        state
                            .scroll
                            .scroll_to_item(first, gpui::ScrollStrategy::Center);
                    }
                    state.lines = Some(result.ok_or(()));
                    cx.notify();
                }
            });
        });
        self.text_comparison = Some(Comparison {
            pair,
            _task: task,
            reverse,
            expanded,
            changes: vec![],
            width_row: None,
            cursor: None,
            scroll: gpui::UniformListScrollHandle::new(),
            vertical: Default::default(),
            horizontal: Default::default(),
            lines: None,
        });
        cx.notify();
    }
    pub(super) fn comparison_panel(
        &self,
        pane: gpui::Div,
        mut pair: Pair,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.text_comparison.as_ref().filter(|s| s.pair == pair);
        let open = state.is_some();
        let target = pair.clone();
        let action = div()
            .id("compare-text")
            .cursor_pointer()
            .rounded(theme::r_4())
            .px(theme::s_8())
            .py(theme::s_4())
            .bg(theme::wash_strong())
            .child(
                if open {
                    t!("toast.close")
                } else {
                    t!("preview.text_diff")
                }
                .into_owned(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if open {
                    this.text_comparison = None;
                    cx.notify();
                } else {
                    this.start_comparison(target.clone(), false, false, cx);
                }
            }));
        if !open {
            return self.selection_summary(pane.child(action));
        }
        let s = state.unwrap();
        if s.reverse {
            pair.swap(0, 1);
        }
        let count = s.changes.len();
        let step = |next: bool| {
            div()
                .id(if next { "diff-next" } else { "diff-prev" })
                .cursor_pointer()
                .p(theme::s_4())
                .hover(|d| d.bg(theme::wash_strong()))
                .child(if next { "▼" } else { "▲" })
                .tooltip(crate::workspace::tooltip(if next {
                    t!("preview.next_edit")
                } else {
                    t!("preview.prev_edit")
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = &mut this.text_comparison {
                        let n = s.changes.len();
                        if n == 0 {
                            return;
                        }
                        let index = match (s.cursor, next) {
                            (None, true) => 0,
                            (None, false) => n - 1,
                            (Some(i), true) => (i + 1) % n,
                            (Some(i), false) => (i + n - 1) % n,
                        };
                        s.cursor = Some(index);
                        // A shorter change may be entirely left of the current viewport.
                        let base = s.scroll.0.borrow().base_handle.clone();
                        base.set_offset(gpui::point(px(0.), base.offset().y));
                        s.scroll
                            .scroll_to_item(s.changes[index], gpui::ScrollStrategy::Center);
                        cx.notify();
                    }
                }))
        };
        let pane = pane
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_4())
                    .items_center()
                    .text_size(theme::fs_12())
                    .child(action)
                    .child(
                        div()
                            .id("swap-files")
                            .cursor_pointer()
                            .p(theme::s_4())
                            .hover(|d| d.bg(theme::wash_strong()))
                            .child("⇄")
                            .tooltip(crate::workspace::tooltip(t!("preview.swap_files")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = &this.text_comparison {
                                    this.start_comparison(
                                        s.pair.clone(),
                                        !s.reverse,
                                        s.expanded,
                                        cx,
                                    );
                                }
                            })),
                    )
                    .when(count > 0, |d| {
                        d.child(step(false))
                            .child(format!("{} / {}", s.cursor.map_or(0, |i| i + 1), count))
                            .child(step(true))
                    })
                    .child(
                        div()
                            .id("zoom-comparison")
                            .p(theme::s_4())
                            .cursor_pointer()
                            .child(if s.expanded { "⊟ Space" } else { "⊞ Space" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = &mut this.text_comparison {
                                    s.expanded = !s.expanded;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .children(pair.iter().zip(["−", "+"]).map(|(p, s)| {
                div().truncate().text_size(theme::fs_12()).child(format!(
                    "{s} {}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                ))
            }));
        let rows = match state.and_then(|s| s.lines.as_ref()) {
            None => {
                return pane
                    .child(t!("info.loading").into_owned())
                    .into_any_element();
            }
            Some(Err(())) => {
                return pane
                    .child(t!("preview.no_preview").into_owned())
                    .into_any_element();
            }
            Some(Ok(rows)) => rows.clone(),
        };
        if count == 0 {
            return pane
                .child(t!("compare.same").into_owned())
                .into_any_element();
        }
        let current = s.cursor.map(|i| s.changes[i]);
        let list = gpui::uniform_list("text-diff-lines", rows.len(), move |range, _, _| {
            range
                .map(|i| {
                    let line = &rows[i];
                    let ink = if line.sign == '−' {
                        theme::danger()
                    } else {
                        theme::link_arrow()
                    };
                    let style = gpui::HighlightStyle {
                        background_color: Some(ink.opacity(0.25).into()),
                        font_weight: Some(gpui::FontWeight::BOLD),
                        ..Default::default()
                    };
                    let text = gpui::StyledText::new(line.text.clone()).with_highlights(
                        (!line.mark.is_empty()).then_some((line.mark.clone(), style)),
                    );
                    div()
                        .h(theme::h_ctl_sm())
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .text_size(theme::fs_12())
                        .when(current == Some(i), |d| {
                            d.border_l_2().border_color(theme::signal())
                        })
                        .child(
                            div()
                                .flex_none()
                                .w(theme::scaled_px(52.))
                                .text_color(theme::text_subtle())
                                .child(line.number.to_string()),
                        )
                        .when(line.sign != ' ', |d| d.bg(ink.opacity(0.09)))
                        .child(
                            div()
                                .w(px(20.))
                                .text_color(ink)
                                .child(line.sign.to_string()),
                        )
                        .child(div().flex_none().child(text))
                })
                .collect::<Vec<_>>()
        });
        let base = s.scroll.0.borrow().base_handle.clone();
        pane.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(
                    list.track_scroll(&s.scroll)
                        .with_width_from_item(s.width_row)
                        .with_horizontal_sizing_behavior(
                            gpui::ListHorizontalSizingBehavior::Unconstrained,
                        )
                        .size_full(),
                )
                .child(crate::scrollbar::scrollbar(
                    base.clone(),
                    s.vertical.clone(),
                ))
                .child(crate::scrollbar::hscrollbar(base, s.horizontal.clone())),
        )
        .into_any_element()
    }
}

#[test]
fn japanese_edits_align_after_insertion() {
    let d = diff("先頭\n初稿を確認\n末尾", "追加\n先頭\n再校を確認\n末尾");
    assert_eq!(d.iter().map(|l| l.sign).collect::<String>(), "+ −+ ");
    assert_eq!(&d[2].text[d[2].mark.clone()], "初稿");
    assert_eq!(&d[3].text[d[3].mark.clone()], "再校");
}

#[test]
fn large_edits_realign_repeated_lines() {
    let a = vec!["反復"; 49990];
    let mut b = a.clone();
    b.insert(0, "先頭");
    b.insert(12345, "途中");
    b[33000] = "末尾付近";
    for (x, y) in [(&a, &b), (&b, &a)] {
        let d = diff(&x.join("\n"), &y.join("\n"));
        assert_eq!(d.iter().filter(|l| l.sign != ' ').count(), 4);
    }
}
