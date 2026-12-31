//! Installed Apps page.

use super::kit::{self, empty_state, stat_grid, StatTile};
use super::pro_pages::{page_layout, toolbar};
use super::table::{self, cmp_str, Cell, Col};
use super::theme;
use super::widgets::{self, Icon};
use super::{App, FrameData};
use crate::metrics::reading::NONE_TEXT;
use crate::pro::apps::App as InstalledApp;
use crate::process::format_bytes;
use eframe::egui::{self};
use std::collections::HashSet;
use std::path::PathBuf;

impl App {
    pub fn apps_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let pal = fd.pal;
        let st = theme::status(&pal);
        if self.pro.apps.poll() {
            self.pro.apps_sized = !crate::pro::apps::SIZES_LATER;
        }
        // macOS: the list is shown first, the sizes (a walk of every bundle) follow.
        if self.pro.apps_sizes.poll() {
            if let (Some(sizes), Some(apps)) = (self.pro.apps_sizes.ok().cloned(), self.pro.apps.ok_mut()) {
                crate::pro::apps::apply_sizes(apps, &sizes);
            }
            self.pro.apps_sized = true;
        }
        let sizing = !self.pro.apps_sized && self.pro.apps.ok().is_some();
        if sizing && !self.pro.apps.is_loading() && !self.pro.apps_sizes.is_loading() {
            let locations = self.pro.apps.ok().map(|a| a.iter().map(|a| a.location.clone()).filter(|l| !l.is_empty()).collect()).unwrap_or_default();
            self.pro.apps_sizes.start(move || crate::pro::apps::sizes(locations));
        }
        let windows = cfg!(windows);
        let source = match self.pro.apps.ok() {
            _ if windows => "the Uninstall registry keys".to_string(),
            Some(a) if !a.is_empty() => crate::pro::apps::sources(a),
            _ => "the package databases".to_string(),
        };
        let subtitle = match self.pro.apps.ok() {
            Some(a) => format!("from {source} \u{b7} {}", entries_text(a.len())),
            None => format!("from {source}"),
        };
        let body = self.page_title(ui, &pal, "Installed Apps", &subtitle);
        let (tools, area) = page_layout(body, 360.0);
        let mut refresh = false;
        toolbar(ui, tools, |ui| {
            refresh = widgets::button(ui, "Refresh", &pal, Some(Icon::Refresh)).clicked();
            widgets::search_box(ui, &mut self.pro.apps_table.filter, "Filter by name, publisher or version", 240.0, &pal);
        });
        if refresh || (self.pro.apps.get().is_none() && !self.pro.apps.is_loading()) {
            self.pro.apps.start(crate::pro::apps::read);
        }
        let p = ui.painter().clone();
        let apps: &[InstalledApp] = self.pro.apps.ok().map(|v| v.as_slice()).unwrap_or(&[]);
        let (total, biggest) = size_figures(apps);
        let user = apps.iter().filter(|a| a.scope == "User").count();
        let x86 = apps.iter().filter(|a| a.scope == "Machine (32-bit)").count();
        let publishers: HashSet<&str> = apps.iter().map(|a| a.publisher.as_str()).filter(|p| !p.is_empty()).collect();
        let biggest = biggest.filter(|_| !sizing);
        let mut largest = StatTile::new("Largest", if sizing { String::new() } else { size_text(biggest.map(|b| b.1)) }, biggest.map(|b| b.0.name.clone()).unwrap_or_default());
        if let Some(b) = biggest {
            largest = largest.bar(b.1 as f32 / total.unwrap_or(0).max(1) as f32, st.warn);
        }
        let breakdown = if windows { format!("{user} per-user, {x86} 32-bit") } else { source_counts(apps) };
        let tiles = [
            StatTile::new("Apps", apps.len().to_string(), breakdown),
            StatTile::new("Reported size", if sizing { "\u{2026}".into() } else { size_text(total) }, if sizing { "Calculating sizes\u{2026}" } else if windows { "Sum of EstimatedSize" } else { "Sum of the reported sizes" }),
            StatTile::new("Publishers", publishers.len().to_string(), "Distinct publishers"),
            largest,
        ];
        let tiles_h = stat_grid(&p, area, &pal, &tiles, 190.0);
        let table_rect = egui::Rect::from_min_max(egui::pos2(area.left(), area.top() + tiles_h + 14.0), area.max);
        if apps.is_empty() {
            empty_state(&p, table_rect, &pal, apps_empty_text(self.pro.apps.get().map(|r| r.as_ref().map(|_| ())), windows));
            return;
        }
        let st_table = &self.pro.apps_table;
        let mut order: Vec<usize> = (0..apps.len()).filter(|i| table::matches(&st_table.filter, &[&apps[*i].name, &apps[*i].publisher, &apps[*i].version, if windows { "" } else { apps[*i].scope }])).collect();
        st_table.sort(apps, &mut order, |a, b, col| app_order(a, b, col, st_table.desc));
        let cols = [Col::text("Name", 320.0), Col::text("Publisher", 220.0), Col::text("Version", 130.0), Col::text("Installed", 100.0), Col::num("Size", 90.0), Col::text(if windows { "Scope" } else { "Source" }, 130.0), Col::text("Location", 300.0)];
        let key = |i: usize| format!("{}|{}", apps[i].key, apps[i].scope);
        let cell = |i: usize, col: usize| -> Cell {
            let a = &apps[i];
            match col {
                0 => Cell::new(&a.name),
                1 => Cell::new(&a.publisher).dim(&pal),
                2 => Cell::new(&a.version).mono(),
                3 => Cell::new(&a.install_date).mono(),
                4 => Cell::new(size_text(a.size)),
                5 => Cell::new(a.scope).dim(&pal),
                _ => Cell::new(&a.location).mono().color(pal.text_faint),
            }
        };
        let icons = &mut self.icons;
        if let Some(i) = table::show(ui, table_rect, "apps-table", &pal, &cols, &order, &mut self.pro.apps_table, &key, &cell, icons) {
            let loc = PathBuf::from(&apps[i].location);
            if !apps[i].location.is_empty() {
                kit::reveal_or_report(ui.ctx(), &loc);
            }
        }
    }
}

/// The order of two apps by column `col` (0 name, 1 publisher, 2 version, 3 install date, 4
/// size, 5 scope or source, else the location). `TableState::sort` reverses it for a descending
/// sort (`desc`); an app without a size is after every app with one in both directions, a size
/// of 0 included (rule 48, [`table::cmp_opt`]).
fn app_order(a: &InstalledApp, b: &InstalledApp, col: usize, desc: bool) -> std::cmp::Ordering {
    match col {
        0 => cmp_str(&a.name, &b.name),
        1 => cmp_str(&a.publisher, &b.publisher),
        2 => a.version.cmp(&b.version),
        3 => a.install_date.cmp(&b.install_date),
        4 => table::cmp_opt(a.size, b.size, desc, u64::cmp),
        5 => a.scope.cmp(b.scope),
        _ => cmp_str(&a.location, &b.location),
    }
}

/// A size as the table and the tiles show it: the bytes, also when 0 (a size the source gave,
/// rule 34), and "—" when the source gave none (rules 33 and 50: a table cell, a tile's figure).
fn size_text(size: Option<u64>) -> String {
    size.map_or_else(|| NONE_TEXT.to_string(), |b| format_bytes(b as f64))
}

/// The "Reported size" and "Largest" tiles: the sum of the sizes the sources gave (`None` when
/// no app has one, never "0 B"; apps without a size add nothing, as the tile says it sums the
/// reported sizes) and the app with the largest size, with that size; of apps with an equal
/// largest size the last in the list is named (the list comes sorted by name, so the one last
/// by name); apps without a size are never the largest.
fn size_figures(apps: &[InstalledApp]) -> (Option<u64>, Option<(&InstalledApp, u64)>) {
    let sized = || apps.iter().filter_map(|a| a.size.map(|s| (a, s)));
    let total = sized().map(|(_, s)| s).reduce(u64::saturating_add);
    (total, sized().max_by_key(|(_, s)| *s))
}

/// What the empty table says: the error of a failed read, "none found" for a read that finished
/// with nothing, and "Reading ..." only while no result exists yet.
fn apps_empty_text(read: Option<Result<(), &String>>, windows: bool) -> &str {
    match read {
        Some(Err(e)) => e.as_str(),
        Some(Ok(())) => "No installed apps were found",
        None if windows => "Reading the Uninstall registry keys\u{2026}",
        None => "Reading installed packages\u{2026}",
    }
}

/// "1890 dpkg, 12 Flatpak, 3 Snap": entries per source, the largest three.
fn source_counts(apps: &[InstalledApp]) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for a in apps {
        match counts.iter_mut().find(|c| c.0 == a.scope) {
            Some(c) => c.1 += 1,
            None => counts.push((a.scope, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    counts.iter().take(3).map(|(s, n)| format!("{n} {s}")).collect::<Vec<_>>().join(", ")
}

/// "1 entry", "N entries" (#322): the count in the page subtitle.
fn entries_text(n: usize) -> String {
    widgets::counted(n as u64, "entry", "entries")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_entries_words() {
        assert_eq!([0, 1, 2].map(entries_text), ["0 entries", "1 entry", "2 entries"]);
    }

    #[test]
    fn empty_table_text() {
        let err = "boom".to_string();
        assert_eq!(apps_empty_text(None, false), "Reading installed packages\u{2026}");
        assert_eq!(apps_empty_text(None, true), "Reading the Uninstall registry keys\u{2026}");
        assert_eq!(apps_empty_text(Some(Err(&err)), false), "boom");
        assert_eq!(apps_empty_text(Some(Ok(())), false), "No installed apps were found");
    }

    /// The Size column: an app without a size is "—" and sorts after every app with one (a size
    /// of 0 included) in both directions; a size of 0 that was given shows as "0 B" (rules 33,
    /// 34, 48).
    #[test]
    fn apps_without_a_size_sort_last_both_ways() {
        use super::super::table::TableState;
        // Index: 0 none, 1 = 5, 2 = 0, 3 none, 4 = 9, 5 = 5 (ties with 1).
        let apps: Vec<InstalledApp> = [None, Some(5), Some(0), None, Some(9), Some(5)].into_iter().map(|size| InstalledApp { size, ..Default::default() }).collect();
        for (desc, want) in [(false, [2, 1, 5, 4, 0, 3]), (true, [4, 1, 5, 2, 0, 3])] {
            let state = TableState::sorted_by(4, desc);
            let mut order: Vec<usize> = (0..apps.len()).collect();
            state.sort(&apps, &mut order, |a, b, col| app_order(a, b, col, state.desc));
            assert_eq!(order, want, "desc {desc}");
        }
        assert_eq!(apps.iter().map(|a| size_text(a.size)).collect::<Vec<_>>(), [NONE_TEXT, "5 B", "0 B", NONE_TEXT, "9 B", "5 B"]);
    }

    /// The tiles: the sum of the sizes given and the largest app; no size anywhere is no figure.
    #[test]
    fn size_tiles() {
        let app = |name: &str, size| InstalledApp { name: name.into(), size, ..Default::default() };
        let apps = [app("a", None), app("b", Some(7)), app("c", Some(0)), app("d", Some(3))];
        let (total, biggest) = size_figures(&apps);
        assert_eq!((total, biggest.map(|(a, s)| (a.name.as_str(), s))), (Some(10), Some(("b", 7))));
        let none = [app("a", None), app("b", None)];
        assert_eq!(size_figures(&none).0, None, "no app with a size: no total, never 0 B");
        assert!(size_figures(&none).1.is_none(), "an app without a size is never the largest");
        assert_eq!(size_text(size_figures(&none).0), NONE_TEXT);
        assert_eq!(size_figures(&[app("z", Some(0))]), (Some(0), Some((&app("z", Some(0)), 0))), "sizes of 0 that were given add up to 0");
        assert_eq!(size_figures(&[]).0, None);
        // Equal largest sizes: the last in the list is named.
        let tie = [app("first", Some(7)), app("middle", Some(2)), app("last", Some(7)), app("none", None)];
        assert_eq!(size_figures(&tie).1.map(|(a, s)| (a.name.as_str(), s)), Some(("last", 7)));
    }

    #[test]
    fn counts_per_source() {
        let app = |scope| InstalledApp { scope, ..Default::default() };
        assert_eq!(source_counts(&[]), "");
        assert_eq!(source_counts(&[app("Snap"), app("dpkg"), app("dpkg"), app("Flatpak"), app("Flatpak (user)")]), "2 dpkg, 1 Flatpak, 1 Flatpak (user)");
    }
}
