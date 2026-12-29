// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! On-demand folder utilities. No traversal on opening the window.
mod scan;
use super::Explorer;
use crate::{labs::perf, plugins, text_input::TextInput, theme};
use arke_core::{
    format::format_size,
    organize::{Plan, Rule},
};
use gpui::{
    AnyElement, Bounds, Context, Entity, TitlebarOptions, WeakEntity, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, relative, size, uniform_list,
};
use rust_i18n::t;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
impl Explorer {
    pub(super) fn open_tools(&self, cx: &mut Context<Self>) {
        let Some(root) = self.current_path().map(Path::to_owned) else {
            return;
        };
        let owner = cx.weak_entity();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(900.), px(630.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(t!("tools.title").into_owned().into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(780.), px(520.))),
            focus: true,
            app_id: crate::app_windows::window_app_id(),
            ..Default::default()
        };
        if let Err(e) = cx.open_window(options, move |_, cx| {
            cx.new(|cx| Tools::new(root, owner, cx))
        }) {
            log::warn!("folder tools: {e}")
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Usage,
    Duplicates,
    Rules,
    Perf,
}
struct Tools {
    root: PathBuf,
    path: PathBuf,
    owner: WeakEntity<Explorer>,
    tab: Tab,
    rows: scan::Report,
    job: Option<Arc<AtomicBool>>,
    message: String,
    fields: Vec<Entity<TextInput>>,
    rules: Vec<Rule>,
    plan: Option<Arc<Plan>>,
    paired: Vec<(String, String)>,
    baseline: Vec<String>,
    current: Vec<String>,
}
impl Drop for Tools {
    fn drop(&mut self) {
        self.stop()
    }
}
fn file(name: &str) -> io::Result<PathBuf> {
    crate::paths::settings_file()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .ok_or(io::ErrorKind::NotFound.into())
}
fn save<T: serde::Serialize>(name: &str, value: &T) -> io::Result<()> {
    let path = file(name)?;
    arke_core::fs::replace_file(
        &path,
        &path.with_extension("json.tmp"),
        serde_json::to_vec(value)?,
    )
}
fn load<T: serde::de::DeserializeOwned + Default>(name: &str) -> io::Result<T> {
    match std::fs::read(file(name)?) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}
const RULES: &str = "folder-rules.json";
const BASE: &str = "performance-baseline.json";
fn relative_name(p: &Path, root: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}
// A metric may not occur in both runs. Never put two unrelated timings on one row.
fn align(a: &[String], b: &[String]) -> Vec<(String, String)> {
    fn key(s: &str) -> &str {
        if s.starts_with("Flutto ") {
            return "Flutto";
        }
        s.strip_prefix("✓  ")
            .or_else(|| s.strip_prefix("–  "))
            .unwrap_or_else(|| s.split("   ").next().unwrap_or(s))
    }
    let mut rows: Vec<_> = a.iter().map(|line| (line.clone(), String::new())).collect();
    for line in b {
        if let Some(pair) = rows
            .iter_mut()
            .find(|(left, right)| right.is_empty() && key(left) == key(line))
        {
            pair.1 = line.clone()
        } else {
            rows.push((String::new(), line.clone()))
        }
    }
    rows
}
fn report(cx: &gpui::App) -> Vec<String> {
    let mut lines = perf::report();
    if !lines.is_empty() {
        lines.insert(0, format!("Flutto {}", crate::build_info::VERSION));
        for plugin in plugins::ALL {
            lines.push(format!(
                "{}  {}",
                if plugin.active(cx) { "✓" } else { "–" },
                t!(plugin.title)
            ));
        }
    }
    lines
}
impl Tools {
    fn new(root: PathBuf, owner: WeakEntity<Explorer>, cx: &mut Context<Self>) -> Self {
        let fields = ["jpg, png", "…", "0", "0", "…", "…"]
            .into_iter()
            .map(|hint| cx.new(|cx| TextInput::new(hint, cx).key_stop()))
            .collect();
        Self {
            path: root.clone(),
            root,
            owner,
            fields,
            tab: Tab::Usage,
            rows: Default::default(),
            job: None,
            message: String::new(),
            rules: vec![],
            plan: None,
            paired: vec![],
            baseline: vec![],
            current: vec![],
        }
    }
    fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.store(true, Ordering::Release)
        }
    }
    fn reset(&mut self) {
        self.stop();
        self.rows = Default::default();
        self.plan = None;
        self.message.clear()
    }
    fn start(&mut self, cx: &mut Context<Self>) {
        self.reset();
        let stop = Arc::new(AtomicBool::new(false));
        self.job = Some(stop.clone());
        let path = self.path.clone();
        let tab = self.tab;
        let rules = self.rules.clone();
        let token = stop.clone();
        let job = cx.background_spawn(async move {
            if tab == Tab::Rules {
                Plan::for_rules(&path, rules).map(|p| (scan::Report::default(), Some(Arc::new(p))))
            } else {
                scan::scan(&path, tab == Tab::Duplicates, &token).map(|r| (r, None))
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                this.job = None;
                match result {
                    Err(e) => this.message = e.to_string(),
                    Ok((rows, plan)) => {
                        if let Some(p) = plan {
                            if p.moved() == 0 {
                                this.message = t!("organizer.empty").into_owned()
                            } else {
                                this.message = format!("{}   ·   Ctrl+Z", p.moved());
                                this.plan = Some(p)
                            }
                        } else {
                            this.message = format!(
                                "{}   ·   {}   ·   {} {}",
                                format_size(rows.bytes),
                                rows.rows.len(),
                                t!("tools.skipped"),
                                rows.skipped
                            );
                            this.rows = rows
                        }
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn add(&mut self, cx: &mut Context<Self>) -> io::Result<()> {
        let v = self
            .fields
            .iter()
            .map(|f| f.read(cx).text().trim().to_owned())
            .collect::<Vec<_>>();
        let number = |s: &String| {
            if s.is_empty() {
                Ok(0)
            } else {
                s.parse::<u64>().map_err(|_| io::ErrorKind::InvalidInput)
            }
        };
        let rule = Rule {
            extensions: v[0].clone(),
            contains: v[1].clone(),
            min_mb: number(&v[2])?,
            days: number(&v[3])?,
            folder: v[4].clone(),
            prefix: v[5].clone(),
        };
        if !rule.valid() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut rules = self.rules.clone();
        rules.push(rule);
        self.store(rules)?;
        for field in &self.fields {
            field.update(cx, |i, cx| i.set_text("", cx));
        }
        Ok(())
    }
    fn store(&mut self, rules: Vec<Rule>) -> io::Result<()> {
        if load::<Vec<Rule>>(RULES)? != self.rules {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        save(RULES, &rules)?;
        self.rules = rules;
        Ok(())
    }
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.plan.take() {
            let ok = self.owner.update(cx, |e, cx| {
                if !plugins::ORGANIZER.active(cx)
                    || e.current_path() != p.parent()
                    || e.search.mode
                    || e.picker.is_some()
                    || e.renaming.is_some()
                    || e.confirm_dialog.is_open()
                    || e.running.count() != 0
                    || cx.default_global::<super::ops::UndoHistory>().organizing
                {
                    return false;
                }
                e.start_organize(p, false, cx);
                true
            });
            if matches!(ok, Ok(true)) {
                window.remove_window()
            } else {
                self.message = t!("organizer.busy").into_owned()
            }
        }
    }
    fn button(
        id: &'static str,
        label: String,
        on: bool,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) -> io::Result<()> + 'static,
    ) -> impl IntoElement {
        use crate::components::{Button, ButtonVariant};
        Button::new(id, label)
            .key_stop()
            .variant(if on {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Standard
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Err(e) = action(this, w, cx) {
                    this.message = e.to_string()
                }
                cx.notify()
            }))
    }
    fn row(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        // A queued list layout can finish after a tab change or cancellation.
        let len = match self.tab {
            Tab::Perf => self.paired.len(),
            Tab::Rules => self.plan.as_ref().map_or(self.rules.len(), |p| p.moved()),
            _ => self.rows.rows.len(),
        };
        if i >= len {
            return div().h(px(34.)).into_any_element();
        }
        let row = div()
            .id(("entry", i))
            .w_full()
            .h(px(34.))
            .flex()
            .items_center()
            .px(theme::s_8())
            .gap(theme::s_8())
            .rounded(theme::r_8())
            .hover(|d| d.bg(theme::wash()));
        let cell = |s: String| div().flex_1().min_w_0().truncate().child(s);
        match self.tab {
            Tab::Rules => {
                if let Some(p) = &self.plan {
                    let (a, b) = p.paths(i);
                    row.child(cell(relative_name(a, &self.root)))
                        .child("→")
                        .child(cell(relative_name(b, &self.root)))
                        .into_any_element()
                } else {
                    let r = &self.rules[i];
                    row.child(cell(format!(
                        "{}   {}   {}   ≥{} MiB   ≥{} d   →   {} / {}*",
                        i + 1,
                        r.extensions,
                        r.contains,
                        r.min_mb,
                        r.days,
                        r.folder,
                        r.prefix
                    )))
                    .when(self.job.is_none(), |d| {
                        d.child(
                            div()
                                .id(("remove", i))
                                .cursor_pointer()
                                .text_color(theme::signal())
                                .child(t!("openwith.remove").into_owned())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if i < this.rules.len() {
                                        let mut rules = this.rules.clone();
                                        rules.remove(i);
                                        this.message = this
                                            .store(rules)
                                            .err()
                                            .map(|e| e.to_string())
                                            .unwrap_or_default();
                                        cx.notify()
                                    }
                                })),
                        )
                    })
                    .into_any_element()
                }
            }
            Tab::Perf => row
                .child(cell(self.paired[i].0.clone()))
                .child(cell(self.paired[i].1.clone()))
                .into_any_element(),
            _ => {
                let r = &self.rows.rows[i];
                let path = r.path.clone();
                let dir = r.dir;
                row.child(div().w(px(46.)).text_color(theme::signal()).child(if dir {
                    "▸".to_string()
                } else if r.group > 0 {
                    format!("#{}", r.group)
                } else {
                    String::new()
                }))
                .child(cell(relative_name(&path, &self.path)))
                .child(format_size(r.bytes))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if dir {
                        this.path = path.clone();
                        this.start(cx)
                    } else {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                            path.display().to_string(),
                        ));
                        this.message = format!("{}   {}", t!("menu.copy"), path.display());
                    }
                    cx.notify()
                }))
                .into_any_element()
            }
        }
    }
}

// Recursively split the longest side near half the total weight.
fn tiles(values: &[u64], rect: [f32; 4], out: &mut Vec<[f32; 4]>) {
    if values.len() < 2 {
        if !values.is_empty() {
            out.push(rect)
        }
        return;
    }
    let total = values.iter().map(|v| *v as f64).sum::<f64>();
    let mut k = 1;
    let mut part = values[0] as f64;
    while k < values.len() - 1 && part < total / 2. {
        part += values[k] as f64;
        k += 1
    }
    let axis = usize::from(rect[3] > rect[2] * 5.);
    let mut a = rect;
    let mut b = rect;
    a[axis + 2] *= (part / total) as f32;
    b[axis] += a[axis + 2];
    b[axis + 2] -= a[axis + 2];
    tiles(&values[..k], a, out);
    tiles(&values[k..], b, out)
}
impl Render for Tools {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = div().flex().flex_wrap().gap(theme::s_8());
        for (tab, key) in [
            (Tab::Usage, "tools.usage"),
            (Tab::Duplicates, "tools.duplicates"),
            (Tab::Rules, "tools.rules"),
            (Tab::Perf, "tools.perf"),
        ] {
            if tab == Tab::Rules && !plugins::ORGANIZER.active(cx) {
                continue;
            }
            tabs = tabs.child(Self::button(
                key,
                t!(key).into_owned(),
                tab == self.tab,
                cx,
                move |this, _, cx| {
                    this.reset();
                    this.path = this.root.clone();
                    this.tab = tab;
                    if tab == Tab::Rules {
                        this.rules = load(RULES)?
                    }
                    if tab == Tab::Perf {
                        this.current = report(cx);
                        this.baseline = load(BASE)?
                    }
                    Ok(())
                },
            ));
        }
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .p(theme::s_16())
            .text_size(theme::fs_14())
            .bg(theme::surface())
            .text_color(theme::text())
            .child(tabs)
            .child(
                div()
                    .truncate()
                    .text_color(theme::text_muted())
                    .child(self.path.display().to_string()),
            );
        let mut actions = div().flex().items_center().gap(theme::s_8());
        let mut len = self.rows.rows.len();
        if self.job.is_some() {
            actions = actions
                .child(Self::button(
                    "stop",
                    t!("props.stop").into_owned(),
                    true,
                    cx,
                    |s, _, _| {
                        s.stop();
                        Ok(())
                    },
                ))
                .child(t!("organizer.scan").into_owned())
        } else if self.tab == Tab::Perf {
            self.paired = align(&self.current, &self.baseline);
            len = self.paired.len();
            actions = actions.child(Self::button(
                "measure",
                if perf::enabled() {
                    t!("props.stop")
                } else {
                    t!("welcome.start")
                }
                .into_owned(),
                true,
                cx,
                |s, _, cx| {
                    if perf::enabled() {
                        s.current = report(cx);
                        perf::toggle(false)
                    } else {
                        perf::toggle(true);
                        s.current = report(cx)
                    }
                    Ok(())
                },
            ));
            if perf::enabled() {
                actions = actions.child(Self::button(
                    "refresh",
                    t!("nav.refresh").into_owned(),
                    false,
                    cx,
                    |s, _, cx| {
                        s.current = report(cx);
                        Ok(())
                    },
                ))
            }
            if !self.current.is_empty() {
                actions = actions.child(Self::button(
                    "save",
                    t!("tools.baseline").into_owned(),
                    false,
                    cx,
                    |s, _, cx| {
                        if perf::enabled() {
                            s.current = report(cx)
                        }
                        save(BASE, &s.current)?;
                        s.baseline = s.current.clone();
                        Ok(())
                    },
                ))
            }
            body = body.child(
                div()
                    .flex()
                    .child(div().flex_1().child("A"))
                    .child(div().flex_1().child("B")),
            );
        } else if self.tab == Tab::Rules {
            if let Some(plan) = &self.plan {
                len = plan.moved();
                actions = actions
                    .child(Self::button(
                        "apply",
                        t!("organizer.execute").into_owned(),
                        true,
                        cx,
                        |s, w, cx| {
                            s.apply(w, cx);
                            Ok(())
                        },
                    ))
                    .child(Self::button(
                        "back",
                        t!("profile.cancel").into_owned(),
                        false,
                        cx,
                        |s, _, _| {
                            s.reset();
                            Ok(())
                        },
                    ));
            } else {
                len = self.rules.len();
                let mut fields = div().flex().gap(theme::s_8());
                for (field, key) in self.fields.iter().zip([
                    "col.extension",
                    "tools.contains",
                    "≥ MiB",
                    "tools.days",
                    "net.folder",
                    "tools.prefix",
                ]) {
                    fields = fields.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(theme::s_4())
                            .child(if key == "≥ MiB" {
                                key.to_owned()
                            } else {
                                t!(key).into_owned()
                            })
                            .child(crate::components::field(field, window, cx)),
                    )
                }
                body = body.child(t!("tools.scope").into_owned()).child(fields);
                actions = actions.child(Self::button(
                    "add",
                    t!("profile.save").into_owned(),
                    false,
                    cx,
                    |s, _, cx| {
                        s.message.clear();
                        s.add(cx)
                    },
                ));
                if len > 0 {
                    actions = actions.child(Self::button(
                        "preview",
                        t!("tools.preview").into_owned(),
                        true,
                        cx,
                        |s, _, cx| {
                            s.start(cx);
                            Ok(())
                        },
                    ))
                }
            }
        } else {
            actions = actions.child(Self::button(
                "scan",
                t!("welcome.start").into_owned(),
                true,
                cx,
                |s, _, cx| {
                    s.start(cx);
                    Ok(())
                },
            ));
            if self.path != self.root {
                actions = actions.child(Self::button("up", "↑".into(), false, cx, |s, _, cx| {
                    s.path.pop();
                    s.start(cx);
                    Ok(())
                }))
            }
            actions = actions.child(t!("tools.recursive").into_owned());
            if self.tab == Tab::Usage && self.rows.bytes != 0 {
                let mut map = div().relative().w_full().h(px(156.)).flex_none();
                let mut weights = self
                    .rows
                    .rows
                    .iter()
                    .take(16)
                    .map(|r| r.bytes)
                    .take_while(|v| *v > 0)
                    .collect::<Vec<_>>();
                let rest = self.rows.bytes.saturating_sub(weights.iter().sum());
                if rest > 0 {
                    weights.push(rest)
                }
                let mut rects = Vec::new();
                tiles(&weights, [0., 0., 1., 1.], &mut rects);
                for (i, [x, y, w, h]) in rects.into_iter().enumerate() {
                    let r = &self.rows.rows[i];
                    let other = i == 16;
                    let name = if other {
                        "…".into()
                    } else {
                        relative_name(&r.path, &self.path)
                    };
                    let block = div()
                        .absolute()
                        .left(relative(x))
                        .top(relative(y))
                        .w(relative(w))
                        .h(relative(h))
                        .p(px(1.))
                        .overflow_hidden();
                    let mut tile = div()
                        .size_full()
                        .id(("tile", i))
                        .rounded(theme::r_8())
                        .overflow_hidden()
                        .p(theme::s_8())
                        .bg([
                            theme::signal_tint(),
                            theme::wash_strong(),
                            theme::signal_wash(),
                        ][i % 3])
                        .child(div().truncate().child(name))
                        .child(format_size(weights[i]));
                    if !other && r.dir {
                        let path = r.path.clone();
                        tile = tile
                            .cursor_pointer()
                            .hover(|d| d.bg(theme::wash()))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.path = path.clone();
                                s.start(cx);
                                cx.notify()
                            }))
                    }
                    map = map.child(block.child(tile));
                }
                body = body.child(map);
            }
        }
        body.child(actions)
            .child(
                div()
                    .truncate()
                    .text_color(theme::text_muted())
                    .child(self.message.clone()),
            )
            .child(
                uniform_list(
                    "tools-results",
                    len,
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| s.row(i, cx)).collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .w_full()
                .min_h_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_timings_and_changed_switches_align() {
        let rows = align(
            &["tab/add   3".into(), "✓  Tabs".into()],
            &["preview   5".into(), "–  Tabs".into()],
        );
        assert_eq!(rows[0].1, "");
        assert_eq!(rows[1].1, "–  Tabs");
        assert_eq!(rows[2].0, "");
    }
    #[test]
    fn treemap_preserves_proportions() {
        let mut out = vec![];
        tiles(&[50, 25, 20, 5], [0., 0., 1., 1.], &mut out);
        assert_eq!(out.len(), 4);
        for (rect, weight) in out.iter().zip([0.5, 0.25, 0.2, 0.05]) {
            assert!((rect[2] * rect[3] - weight).abs() < 0.00001)
        }
    }
}
