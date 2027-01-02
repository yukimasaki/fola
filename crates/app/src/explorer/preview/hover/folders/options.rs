use super::*;
use crate::explorer::view::cells::shown_name;
use crate::settings::Settings;
use std::path::Path;

/// Options for this level, independent of the tab that opened the cascade.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MenuOptions {
    extensions: bool,
    pub(super) thumbnails: bool,
    pub(super) markers: u8,
}

impl MenuOptions {
    pub(super) fn read(s: &Settings, dir: &Path) -> Self {
        let local = s.options_at(Some(dir));
        let rows = local.rows(s);
        Self {
            extensions: rows.extensions,
            thumbnails: rows.thumbnails,
            markers: local.marker_mode(s),
        }
    }

    pub(super) fn name(self, entry: &Entry) -> gpui::SharedString {
        shown_name(entry, self.extensions)
    }

    pub(super) fn numbers(
        self,
        entries: &std::sync::Arc<Vec<Entry>>,
        cx: &App,
    ) -> Option<std::rc::Rc<std::collections::HashMap<usize, usize>>> {
        crate::masking::active(cx).then(|| {
            crate::masking::numbers(
                Some(entries),
                entries,
                self.extensions,
                |e| self.name(e),
                cx,
            )
        })
    }
}

impl Explorer {
    /// A pinned menu can stay open while settings change in another window.
    /// Update only the affected layout, keeping the listing, selection and scroll.
    pub(in crate::explorer) fn sync_popup_options(&mut self, cx: &mut Context<Self>) {
        let Some(chain) = self.quick_look.folders.as_mut() else {
            return;
        };
        let store = SettingsStore::global(cx);
        for (depth, level) in chain.levels.iter_mut().enumerate() {
            // In-flight reads, reorders and layout changes check again on completion.
            if level.read.is_some() {
                continue;
            }
            let Some(entries) = &level.entries else {
                continue;
            };
            let next = MenuOptions::read(&store.read(cx).settings, &level.dir);
            if next == level.options {
                continue;
            }
            let measure =
                (next.extensions != level.options.extensions).then(|| MenuMeasure::new(cx));
            let days = (next.markers != level.options.markers)
                .then(|| crate::explorer::groups::day_buckets(self.services.shell.as_ref()));
            let items = entries.clone();
            let order = level.order;
            let job = cx.background_executor().spawn(async move {
                let width = measure.map(|m| m.measure(&items, next, || false));
                let points = days.map(|days| {
                    crate::explorer::jumps::sections(&items, order, next.markers, days)
                });
                (width, points)
            });
            level.read = Some(cx.spawn(async move |this, cx| {
                let (width, points) = job.await;
                let _ = this.update(cx, |this, cx| {
                    let Some(level) = this
                        .quick_look
                        .folders
                        .as_mut()
                        .and_then(|c| c.levels.get_mut(depth))
                    else {
                        return;
                    };
                    level.read = None;
                    let store = SettingsStore::global(cx);
                    if next == MenuOptions::read(&store.read(cx).settings, &level.dir) {
                        level.options = next;
                        if let Some(width) = width {
                            level.width = width;
                        }
                        if let Some(points) = points {
                            level.points = points;
                        }
                        cx.notify();
                    } else {
                        this.sync_popup_options(cx);
                    }
                });
            }));
        }
    }

    #[cfg(test)]
    pub(crate) fn popup_labels_for_test(&self, depth: usize) -> Option<(Vec<String>, Vec<bool>)> {
        let level = self.quick_look.folders.as_ref()?.levels.get(depth)?;
        if level.read.is_some() {
            return None;
        }
        let entries = level.entries.as_ref()?;
        let names = entries
            .iter()
            .map(|e| level.options.name(e).to_string())
            .collect();
        let markers = level.points.iter().map(|(_, main, _)| *main).collect();
        Some((names, markers))
    }
}
