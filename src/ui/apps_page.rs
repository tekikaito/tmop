//! Installed Apps page.

use super::kit::{self, empty_state, stat_grid, StatTile};
use super::pro_pages::{page_layout, toolbar};
use super::table::{self, cmp_str, Cell, Col};
use super::theme;
use super::widgets::{self, Icon};
use super::{App, FrameData};
use crate::i18n::{label, Lang};
use crate::metrics::reading::NONE_TEXT;
use crate::pro::apps::App as InstalledApp;
use crate::process::format_bytes;
use crate::tr;
use eframe::egui::{self};
use std::collections::HashSet;
use std::path::PathBuf;

impl App {
    pub fn apps_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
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
        let subtitle = subtitle(lang, self.pro.apps.ok().map(|a| a.as_slice()), windows);
        let body = self.page_title(ui, &pal, tr!(lang, nav_installed_apps), &subtitle);
        let (tools, area) = page_layout(body, 360.0);
        let mut refresh = false;
        toolbar(ui, tools, |ui| {
            refresh = widgets::button(ui, tr!(lang, refresh), &pal, Some(Icon::Refresh)).clicked();
            widgets::search_box(ui, &mut self.pro.apps_table.filter, tr!(lang, apps_filter), 290.0, &pal);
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
        let mut largest = StatTile::new(tr!(lang, apps_largest), if sizing { String::new() } else { size_text(biggest.map(|b| b.1)) }, biggest.map(|b| b.0.name.clone()).unwrap_or_default());
        if let Some(b) = biggest {
            largest = largest.bar(b.1 as f32 / total.unwrap_or(0).max(1) as f32, st.warn);
        }
        let breakdown = if windows { tr!(lang, apps_breakdown, user = user.to_string(), narrow = x86.to_string()) } else { source_counts(lang, apps) };
        let tiles = [
            StatTile::new(tr!(lang, apps), apps.len().to_string(), breakdown),
            StatTile::new(tr!(lang, apps_size), if sizing { "\u{2026}".into() } else { size_text(total) }, if sizing { tr!(lang, apps_sizing) } else if windows { tr!(lang, apps_size_windows) } else { tr!(lang, apps_size_sum) }),
            StatTile::new(tr!(lang, publishers), publishers.len().to_string(), tr!(lang, publishers_about)),
            largest,
        ];
        let tiles_h = stat_grid(&p, area, &pal, &tiles, 190.0);
        let table_rect = egui::Rect::from_min_max(egui::pos2(area.left(), area.top() + tiles_h + 14.0), area.max);
        if apps.is_empty() {
            empty_state(&p, table_rect, &pal, &apps_empty_text(lang, self.pro.apps.get().map(|r| r.as_ref().map(|_| ())), windows));
            return;
        }
        let st_table = &self.pro.apps_table;
        let mut order: Vec<usize> = (0..apps.len()).filter(|i| table::matches(&st_table.filter, &[&apps[*i].name, &apps[*i].publisher, &apps[*i].version, if windows { "" } else { scope_text(lang, apps[*i].scope) }, if windows { "" } else { apps[*i].scope }])).collect();
        st_table.sort(apps, &mut order, |a, b, col| app_order(a, b, col, st_table.desc));
        let cols = [Col::text("Name", 320.0).titled(label::col_name), Col::text("Publisher", 220.0).titled(label::apps_publisher), Col::text("Version", 130.0).titled(label::apps_version), Col::text("Installed", 124.0).rigid().titled(label::apps_installed), Col::num("Size", 90.0).titled(label::size), if windows { Col::text("Scope", 130.0).titled(label::apps_scope) } else { Col::text("Source", 130.0).titled(label::apps_source) }, Col::text("Location", 300.0).titled(label::apps_location)];
        let key = |i: usize| format!("{}|{}", apps[i].key, apps[i].scope);
        let cell = |i: usize, col: usize| -> Cell {
            let a = &apps[i];
            match col {
                0 => Cell::new(&a.name),
                1 => Cell::new(&a.publisher).dim(&pal),
                2 => Cell::new(&a.version).mono(),
                3 => Cell::new(&a.install_date).mono(),
                4 => Cell::new(size_text(a.size)),
                5 => Cell::new(scope_text(lang, a.scope)).csv(a.scope).dim(&pal),
                _ => Cell::new(&a.location).mono().color(pal.text_faint),
            }
        };
        let icons = &mut self.icons;
        if let Some(i) = table::show(ui, table_rect, "apps-table", &pal, lang, &cols, &order, &mut self.pro.apps_table, &key, &cell, icons) {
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
fn apps_empty_text(lang: Lang, read: Option<Result<(), &String>>, windows: bool) -> String {
    match read {
        Some(Err(e)) => tr!(lang, read_failed, error = e.as_str()),
        Some(Ok(())) => tr!(lang, apps_none).into(),
        None if windows => tr!(lang, apps_reading_registry).into(),
        None => tr!(lang, apps_reading_packages).into(),
    }
}

/// "1890 dpkg, 12 Flatpak, 3 Snap": entries per source, the largest three.
fn source_counts(lang: Lang, apps: &[InstalledApp]) -> String {
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    for a in apps {
        match counts.iter_mut().find(|c| c.0 == a.scope) {
            Some(c) => c.1 += 1,
            None => counts.push((a.scope, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    counts.iter().take(3).map(|(s, n)| format!("{n} {}", scope_text(lang, s))).collect::<Vec<_>>().join(", ")
}

/// The page subtitle: where the list comes from and, once it is read, how many entries it has (#322).
fn subtitle(lang: Lang, apps: Option<&[InstalledApp]>, windows: bool) -> String {
    let source = match apps {
        _ if windows => tr!(lang, apps_from_registry).to_string(),
        Some(a) if !a.is_empty() => tr!(lang, apps_from, sources = listed(lang, &crate::pro::apps::sources(a))),
        _ => tr!(lang, apps_from_databases).to_string(),
    };
    match apps {
        Some(a) => format!("{source} \u{b7} {}", tr!(lang, entries_count, n = a.len() as u64)),
        None => source,
    }
}

/// "dpkg, Flatpak and Snap".
fn listed(lang: Lang, names: &[&'static str]) -> String {
    let names: Vec<&str> = names.iter().map(|n| scope_text(lang, n)).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => tr!(lang, list_and, names = rest.join(", "), last = *last),
    }
}

/// Where an entry comes from, [`InstalledApp::scope`]: the names of the package managers stay.
fn scope_text(lang: Lang, scope: &'static str) -> &'static str {
    match scope {
        "Machine (64-bit)" => tr!(lang, scope_machine_64),
        "Machine (32-bit)" => tr!(lang, scope_machine_32),
        "User" => tr!(lang, scope_user),
        "Desktop entry" => tr!(lang, scope_desktop_entry),
        "Application" => tr!(lang, scope_application),
        _ => scope,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_entries_words() {
        let app = |scope| InstalledApp { scope, ..Default::default() };
        assert_eq!([0usize, 1, 2].map(|n| subtitle(Lang::En, Some(&vec![app("User"); n]), true)), ["0 entries", "1 entry", "2 entries"].map(|e| format!("from the Uninstall registry keys \u{b7} {e}")));
        assert_eq!(subtitle(Lang::En, None, true), "from the Uninstall registry keys");
        assert_eq!([None, Some(&[][..])].map(|a| subtitle(Lang::En, a, false)), ["from the package databases", "from the package databases \u{b7} 0 entries"]);
        let linux = [app("Snap"), app("dpkg"), app("dpkg"), app("dpkg"), app("Flatpak (user)"), app("Flatpak")];
        assert_eq!(subtitle(Lang::En, Some(&linux), false), "from dpkg, Flatpak and Snap \u{b7} 6 entries");
        assert_eq!(subtitle(Lang::De, Some(&linux), false), "aus dpkg, Flatpak und Snap \u{b7} 6 Eintr\u{e4}ge");
        assert_eq!(subtitle(Lang::En, Some(&linux[..1]), false), "from Snap \u{b7} 1 entry");
    }

    /// In English a scope is called what the reader calls it; the CSV has that word in every language.
    #[test]
    fn scopes() {
        for scope in ["Machine (64-bit)", "Machine (32-bit)", "User", "Desktop entry", "Application"] {
            assert_eq!(scope_text(Lang::En, scope), scope);
            assert_ne!(scope_text(Lang::De, scope), scope);
        }
        assert_eq!(["dpkg", "Flatpak (user)"].map(|s| scope_text(Lang::De, s)), ["dpkg", "Flatpak (user)"]);
    }

    #[test]
    fn empty_table_text() {
        let err = "boom".to_string();
        assert_eq!(apps_empty_text(Lang::En, None, false), "Reading installed packages\u{2026}");
        assert_eq!(apps_empty_text(Lang::En, None, true), "Reading the Uninstall registry keys\u{2026}");
        assert_eq!(apps_empty_text(Lang::En, Some(Err(&err)), false), "boom");
        assert_eq!(apps_empty_text(Lang::En, Some(Ok(())), false), "No installed apps were found");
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
        assert_eq!(source_counts(Lang::En, &[]), "");
        assert_eq!(source_counts(Lang::En, &[app("Snap"), app("dpkg"), app("dpkg"), app("Flatpak"), app("Flatpak (user)")]), "2 dpkg, 1 Flatpak, 1 Flatpak (user)");
    }
}
