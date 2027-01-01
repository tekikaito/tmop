//! The disk context menu: the disks grouped, or each one on its own.

use super::{App, FrameData};
use crate::i18n::Lang;
use crate::metrics::DiskDrive;
use crate::process::{format_bytes, format_rate};
use crate::settings;
use crate::tr;
use eframe::egui;

/// The menu is only there to be offered with more than one disk: one disk is its own group.
pub fn offers_menu(fd: &FrameData<'_>) -> bool {
    fd.snap.disk.drives.len() >= 2
}

/// Fills a context menu of the disk section. Returns whether the disks are to be shown
/// separately, once the entry is clicked.
pub fn disk_menu(ui: &mut egui::Ui, fd: &FrameData<'_>) -> Option<bool> {
    let label = if fd.disks_separated { tr!(fd.lang, menu_disks_grouped) } else { tr!(fd.lang, menu_disks_separate) };
    if ui.button(super::theme::button_text(label)).clicked() {
        ui.close();
        return Some(!fd.disks_separated);
    }
    None
}

/// The name of a disk. Windows and macOS number their disks and the backend writes "Disk 0"; Linux has names of its own ("sda").
pub fn drive_name(lang: Lang, d: &DiskDrive) -> String {
    match d.name.strip_prefix("Disk ").filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        Some(number) => tr!(lang, disk_number, number = number),
        None => d.name.clone(),
    }
}

/// The title of a disk: its name, then what the backend puts after it ("Disk 0 (C: D:)").
pub fn drive_title(lang: Lang, d: &DiskDrive) -> String {
    match d.title.strip_prefix(&d.name) {
        Some(rest) => format!("{}{rest}", drive_name(lang, d)),
        None => d.title.clone(),
    }
}

/// The line under a disk's title: its model, when the system names one.
pub fn drive_subtitle(lang: Lang, d: &DiskDrive) -> &str {
    if d.model.is_empty() {
        tr!(lang, active_time_about)
    } else {
        &d.model
    }
}

/// "used / total" of a disk's volumes, written as the Memory card writes it.
pub fn space_text((used, total): (u64, u64)) -> String {
    format!("{} / {}", format_bytes(used as f64), format_bytes(total as f64))
}

/// The line under a disk's Summary card: how full its volumes are, as the Memory card shows its
/// figure (the rates are on the Performance page), else its rates; then what tells it from the
/// other disks. Drive letters go first, as they are short and the line is cut where the card
/// ends; a model goes last.
pub fn drive_footer(lang: Lang, d: &DiskDrive) -> String {
    let rates = tr!(lang, disk_rates, read = d.read().text(format_rate), write = d.write().text(format_rate));
    if let Some(space) = d.space {
        let space = space_text(space);
        return if !d.volumes.is_empty() {
            format!("{space} \u{b7} {}", d.volumes)
        } else if !d.model.is_empty() {
            format!("{space} \u{b7} {}", d.model)
        } else {
            space
        };
    }
    if !d.volumes.is_empty() {
        format!("{} \u{b7} {rates}", d.volumes)
    } else if !d.model.is_empty() {
        format!("{rates} \u{b7} {}", d.model)
    } else {
        rates
    }
}

/// The longest text a popout tile shows beside its label without touching it.
const TILE_CHARS: usize = 10;

/// Every disk's active time in one short text, for the popout tile the disks share: "12% / 3%"
/// as separated GPUs are written, "4/23/0%" when that is too long for a tile (three disks and
/// more), and the busiest disk alone ("max 23%") when even that is. A disk without a reading is
/// "\u{2014}" with no unit after it (#243); the short form, whose one unit would follow it, is then
/// left out, and the busiest is of the disks with a reading ("\u{2014}" when none has one).
pub fn active_times(lang: Lang, drives: &[DiskDrive]) -> String {
    let spaced = drives.iter().map(|d| d.active().text(crate::metrics::reading::pct0)).collect::<Vec<_>>().join(" / ");
    if spaced.chars().count() <= TILE_CHARS {
        return spaced;
    }
    let all: Option<Vec<f32>> = drives.iter().map(|d| d.active().value()).collect();
    if let Some(all) = all {
        let tight = all.iter().map(|a| format!("{a:.0}")).collect::<Vec<_>>().join("/") + "%";
        if tight.len() <= TILE_CHARS {
            return tight;
        }
    }
    let busiest = drives.iter().filter_map(|d| d.active().value()).reduce(f32::max);
    crate::metrics::reading::Reading::measured(busiest).text(|v| tr!(lang, disk_max, share = format!("{v:.0}%")))
}

/// What the disk menu entry ("Show disks separately" or "grouped") does: the setting, to be
/// saved. Nothing else changes, the page, the device and the selected disk included.
fn apply_menu(separated: bool, window: &mut settings::Window, settings_dirty: &mut bool) {
    window.disks_separated = separated;
    *settings_dirty = true;
}

impl App {
    /// Applies the disk menu entry ([`apply_menu`]).
    pub fn apply_disk_menu(&mut self, separated: bool) {
        apply_menu(separated, &mut self.settings.window, &mut self.settings_dirty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_named_in_the_language() {
        let d = |name: &str, title: &str| DiskDrive { name: name.into(), title: title.into(), ..Default::default() };
        for (name, title, de_name, de_title) in [("Disk 0", "Disk 0 (C: D:)", "Datentr\u{e4}ger 0", "Datentr\u{e4}ger 0 (C: D:)"), ("sda", "sda (/)", "sda", "sda (/)"), ("Disk Two", "Disk Two", "Disk Two", "Disk Two"), ("Disk 1", "Backup", "Datentr\u{e4}ger 1", "Backup")] {
            let d = d(name, title);
            assert_eq!((drive_name(Lang::En, &d), drive_title(Lang::En, &d)), (name.to_string(), title.to_string()));
            assert_eq!((drive_name(Lang::De, &d), drive_title(Lang::De, &d)), (de_name.to_string(), de_title.to_string()));
        }
    }

    #[test]
    fn disks_share_one_text_and_name_their_model() {
        let d = |active: f32, model: &str| DiskDrive { active_pct: Some(active), read_bps: Some(0.0), write_bps: Some(0.0), model: model.into(), ..Default::default() };
        let drives = [d(84.6, "Samsung SSD 990 PRO 2TB"), d(0.4, ""), d(12.0, "")];
        // Two disks as two GPUs; more, or two at full load, without the spaces; many, the busiest.
        assert_eq!(active_times(Lang::En, &drives[..2]), "85% / 0%");
        assert_eq!(active_times(Lang::En, &[d(100.0, ""), d(23.4, "")]), "100% / 23%");
        assert_eq!(active_times(Lang::En, &[d(100.0, ""), d(100.0, "")]), "100/100%");
        assert_eq!(active_times(Lang::En, &drives), "85/0/12%");
        assert_eq!(active_times(Lang::En, &[d(4.0, ""), d(23.0, ""), d(0.0, ""), d(12.0, "")]), "4/23/0/12%");
        assert_eq!(active_times(Lang::En, &[d(4.0, ""), d(23.0, ""), d(0.0, ""), d(12.0, ""), d(7.0, "")]), "max 23%");
        assert_eq!(active_times(Lang::En, &drives[..1]), "85%");
        assert_eq!(drive_subtitle(Lang::En, &drives[0]), "Samsung SSD 990 PRO 2TB");
        assert_eq!(drive_subtitle(Lang::En, &drives[1]), "Active time of this disk");
        let rates = format!("R {} \u{b7} W {}", format_rate(0.0), format_rate(0.0));
        assert_eq!(drive_footer(Lang::En, &drives[0]), format!("{rates} \u{b7} Samsung SSD 990 PRO 2TB"));
        assert_eq!(drive_footer(Lang::En, &DiskDrive { volumes: "C: D:".into(), ..drives[0].clone() }), format!("C: D: \u{b7} {rates}"));
        assert_eq!(drive_footer(Lang::En, &drives[1]), rates);
        let gb = 1024u64.pow(3);
        let full = DiskDrive { space: Some((gb, 4 * gb)), volumes: "C:".into(), ..drives[0].clone() };
        assert_eq!(drive_footer(Lang::En, &full), "1.0 GB / 4.0 GB \u{b7} C:");
        assert_eq!(drive_footer(Lang::En, &DiskDrive { volumes: String::new(), ..full.clone() }), "1.0 GB / 4.0 GB \u{b7} Samsung SSD 990 PRO 2TB");
        assert_eq!(drive_footer(Lang::En, &DiskDrive { volumes: String::new(), model: String::new(), ..full.clone() }), "1.0 GB / 4.0 GB");
    }

    /// A disk without a reading (the first sample, counters that could not be read) is "\u{2014}",
    /// never 0 and never "\u{2014}%" (#243, rule 39).
    #[test]
    fn a_disk_without_a_reading_is_a_dash() {
        let some = |a: f32| DiskDrive { active_pct: Some(a), ..Default::default() };
        let none = DiskDrive::default();
        assert_eq!(active_times(Lang::En, &[some(12.0), none.clone()]), "12% / \u{2014}");
        assert_eq!(active_times(Lang::En, &[none.clone(), none.clone()]), "\u{2014} / \u{2014}");
        assert_eq!(active_times(Lang::En, &[some(4.0), none.clone(), some(23.0)]), "max 23%");
        assert_eq!(active_times(Lang::En, &[none.clone(), none.clone(), none.clone(), none.clone()]), "\u{2014}");
        assert_eq!(drive_footer(Lang::En, &none), "R \u{2014} \u{b7} W \u{2014}");
        // A Windows disk PDH lists with an active time but no write rate (#244, rule 55).
        let no_write = DiskDrive { read_bps: Some(0.0), ..some(3.0) };
        assert_eq!(drive_footer(Lang::En, &no_write), format!("R {} \u{b7} W \u{2014}", format_rate(0.0)));
    }

    /// The disk menu entry changes its setting, to be saved, and no other (#301).
    #[test]
    fn disk_menu_entry() {
        for (before, on) in [(false, false), (false, true), (true, false), (true, true)] {
            for dirty0 in [false, true] {
                let window0 = settings::Window { disks_separated: before, gpus_separated: true, ..settings::Settings::default().window };
                let (mut window, mut dirty) = (window0.clone(), dirty0);
                apply_menu(on, &mut window, &mut dirty);
                assert_eq!(window, settings::Window { disks_separated: on, ..window0 });
                assert!(dirty, "{before} -> {on}");
            }
        }
    }
}
