//! The "grouped | separate" switch in the head of the GPU and the Disk card (#217): the entries
//! "Show ... separately" and "Show ... grouped" of the context menus, in view.

use super::{Act, Head};
use crate::i18n::Lang;
use crate::tr;
use crate::ui::disk_drives;
use crate::ui::gpu_activity::GpuMenu;
use crate::ui::theme::{self, Palette};
use crate::ui::widgets;
use crate::ui::{kit, Device, FrameData};
use eframe::egui::{self, pos2, vec2, Rect};

/// Height of the mono [`widgets::segmented`].
const HEIGHT: f32 = 32.0;
/// Room between the title, the switch and the value.
const SPACE: f32 = 16.0;
/// The title keeps at least this much beside the switch; with less, the switch gets its own row.
const TITLE_MIN_W: f32 = 180.0;
/// Height of the title row alone, and where a switch on a row of its own starts below its top.
const HEAD_H: f32 = 48.0;
const OWN_ROW_Y: f32 = 54.0;

/// The texts of the two sides.
fn labels(lang: Lang) -> [&'static str; 2] {
    [tr!(lang, switch_grouped), tr!(lang, switch_separate)]
}

/// Whether the card of `d` has the switch, and which side is on (`true`: separate). It is there
/// from two GPUs or two disks on: one is its own group (rule 255).
pub(super) fn offered(d: Device, fd: &FrameData<'_>) -> Option<bool> {
    match d {
        Device::Gpu if fd.snap.gpu.adapters.len() >= 2 => Some(fd.gpus_separated),
        Device::Disk if disk_drives::offers_menu(fd) => Some(fd.disks_separated),
        _ => None,
    }
}

/// The longest text the card of `d` shows beside its value. The room for it is always kept, so
/// the switch stays where it is while the figures change under the pointer.
pub(super) fn widest_side(lang: Lang, d: Device) -> String {
    match d {
        Device::Disk => tr!(lang, disk_rates, read = "1023.9 MB/s", write = "1023.9 MB/s"),
        _ => String::new(),
    }
}

/// How wide the switch is, as [`widgets::segmented`] lays it out.
fn width(p: &egui::Painter, lang: Lang) -> f32 {
    labels(lang).iter().map(|l| widgets::text_width(p, l, theme::mono_medium(12.0)) + 20.0).sum::<f32>() + 4.0
}

/// Where the switch goes in a head at (`x`, `y`) that is `w` wide and whose value starts at
/// `value_left` now, and how high the head is with it.
pub(super) fn place(p: &egui::Painter, x: f32, y: f32, w: f32, value_left: f32, h: &Head<'_>, (lang, widest_side): (Lang, &str)) -> (Rect, f32) {
    let side = [h.side.as_str(), widest_side].map(|s| widgets::text_width(p, s, theme::mono(12.0))).into_iter().fold(0.0, f32::max);
    let side = if side > 0.0 { side + 10.0 } else { 0.0 };
    let value = widgets::text_width(p, "100", theme::light(40.0)) + 2.0 + widgets::text_width(p, "%", theme::ui(20.0));
    let left = value_left.min(x + w - side - value) - SPACE - width(p, lang);
    let size = vec2(width(p, lang), HEIGHT);
    if left - SPACE - x >= TITLE_MIN_W {
        (Rect::from_min_size(pos2(left, y + 6.0), size), HEAD_H)
    } else {
        (Rect::from_min_size(pos2(x, y + OWN_ROW_Y), size), OWN_ROW_Y + HEIGHT)
    }
}

/// How wide the title may be: up to the switch beside it, else up to the value.
pub(super) fn title_width(x: f32, y: f32, value_left: f32, switch: Option<Rect>) -> f32 {
    let right = switch.filter(|r| r.top() < y + HEAD_H).map_or(value_left, |r| r.left());
    (right - x - SPACE).max(80.0)
}

/// Draws the switch. A click on the side that is off asks for the same as the menu entry; the
/// side that is on does nothing. Drawn after the card's right-click area, so it gets its clicks.
pub(super) fn show(ui: &mut egui::Ui, pal: &Palette, lang: Lang, d: Device, separated: bool, at: Rect) -> Option<Act> {
    let on = kit::row_ui(ui, at, |ui| widgets::segmented(ui, &labels(lang), usize::from(separated), pal, true))? == 1;
    Some(if d == Device::Gpu { Act::GpuMenu(GpuMenu::Separated(on)) } else { Act::DisksSeparated(on) })
}
