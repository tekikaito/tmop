//! Benchmarks page: a run card with the live progress, one card per test with its latest
//! result and trend, and the result history.

use super::age_words::AgeWords as _;
use crate::i18n::{label, Lang};
use super::kit::{self, empty_state, hsplit};
use super::pro_pages::{mono_input, page_layout, toolbar};
use super::table::{self, cmp_f, Cell, Col, TableState};
use super::theme;
use super::widgets::{self, card, tracked_text, Button, Icon};
use super::{App, FrameData};
use crate::metrics::Series;
use crate::pro::bench::{BenchResult, Message, Progress, Test};
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, RichText, Sense};
use super::widgets::ScrollArea029 as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn test_color(fd: &FrameData<'_>, t: Test) -> Color32 {
    match t.group() {
        "cpu" => fd.metric("cpu"),
        "memory" => fd.metric("memory"),
        _ => fd.metric("disk"),
    }
}

pub fn format_value(t: Test, v: f64) -> String {
    match t {
        Test::MemLatency => format!("{v:.1}"),
        Test::MemBandwidth => format!("{v:.1}"),
        Test::DiskRandom => format!("{v:.0}"),
        _ => format!("{v:.0}"),
    }
}

/// Height of the run card and of a test card.
const RUN_H: f32 = 160.0;
const TEST_H: f32 = 124.0;
/// Narrowest test card (the design's `minmax(200px, 1fr)`) and the gap between cards.
const TEST_MIN_W: f32 = 200.0;
const CARD_GAP: f32 = 12.0;

#[derive(Default)]
pub struct BenchUi {
    pub folder: String,
    pub table: TableState,
    /// Tests in the run in progress (0 when idle); grows if the queue says it is longer.
    pub run_total: usize,
    /// When the run in progress was first seen.
    pub run_start: Option<Instant>,
}

/// `mm:ss` of a duration.
fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// What the header toolbar needs beside its words: the frames of the buttons, the gaps and the folder field.
const TOOLBAR_FRAME: f32 = 383.0;
/// Gaps below the run card and above the history table.
const RUN_GAP: f32 = 16.0;
const TABLE_GAP: f32 = 4.0;
/// Least height of the history table: its header and a few rows.
const TABLE_MIN_H: f32 = 164.0;

/// Height the page needs with its test cards in `cols` columns; a lower page scrolls.
fn min_content_height(cols: usize) -> f32 {
    let rows = Test::ALL.len().div_ceil(cols.max(1));
    RUN_H + RUN_GAP + rows as f32 * (TEST_H + CARD_GAP) + TABLE_GAP + TABLE_MIN_H
}

impl App {
    fn bench_dir(&self) -> PathBuf {
        let s = self.bench_ui.folder.trim();
        if s.is_empty() {
            std::env::temp_dir()
        } else {
            PathBuf::from(s)
        }
    }

    pub fn benchmarks_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
        self.bench.ensure_loaded();
        if self.bench.poll() {
            ui.ctx().request_repaint();
        }
        let running = self.bench.is_running();
        let prog = self.bench.progress();
        if running {
            let in_run = prog.queue.len() + usize::from(prog.running.is_some());
            if self.bench_ui.run_total == 0 {
                self.bench_ui.run_total = Test::ALL.len();
            }
            self.bench_ui.run_total = self.bench_ui.run_total.max(in_run);
            self.bench_ui.run_start.get_or_insert_with(Instant::now);
        } else {
            self.bench_ui.run_total = 0;
            self.bench_ui.run_start = None;
        }
        let total = self.bench_ui.run_total.max(1);
        let index = total.saturating_sub(prog.queue.len()).max(1);
        let subtitle = subtitle_text(lang, running, index, total, self.bench.history.len());
        let body = self.page_title(ui, &pal, tr!(lang, nav_benchmarks), &subtitle);
        if self.bench_ui.folder.is_empty() {
            self.bench_ui.folder = match self.settings.general.benchmark_folder.as_str() {
                "" => std::env::temp_dir().display().to_string(),
                f => f.to_string(),
            };
        }
        let mut run: Option<Vec<Test>> = None;
        let mut cancel = false;
        let mut clear = false;
        let (tools, area) = page_layout(body, toolbar_width(ui.painter(), lang));
        toolbar(ui, tools, |ui| {
            if running {
                cancel = Button::danger(tr!(lang, cancel)).show(ui, &pal).clicked();
            } else if Button::primary(tr!(lang, bench_run_all)).show(ui, &pal).clicked() {
                run = Some(Test::ALL.to_vec());
            }
            ui.add_enabled_ui(!running, |ui| clear = Button::ghost(tr!(lang, bench_clear)).show(ui, &pal).clicked());
            if mono_input(ui, &mut self.bench_ui.folder, tr!(lang, bench_folder_hint), 260.0, &pal).changed() {
                self.settings.general.benchmark_folder = self.bench_ui.folder.clone();
                self.settings_dirty = true;
            }
            ui.label(RichText::new(tr!(lang, bench_folder)).font(theme::ui(12.0)).color(pal.text_faint));
        });
        // Test cards: as many columns as fit. In a window too low for the run card, the test cards
        // and a few table rows, the page scrolls instead of pushing the table out of the window.
        let cols = (((area.width() + CARD_GAP) / (TEST_MIN_W + CARD_GAP)).floor() as usize).clamp(1, Test::ALL.len());
        let content_h = area.height().max(min_content_height(cols));
        ui.scope_builder(egui::UiBuilder::new().max_rect(kit::to_status_bar(area)).id_salt("bench-scroll"), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let area = kit::page_content(ui, ui.cursor().min, vec2(area.width(), content_h));
                let p = ui.painter().clone();

                // Run card.
                let run_rect = Rect::from_min_size(area.min, vec2(area.width(), RUN_H));
                self.run_card(&p, run_rect, fd, &prog, (index, total));

                let mut y = run_rect.bottom() + RUN_GAP;
                for chunk in Test::ALL.chunks(cols) {
                    let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), TEST_H));
                    let mut cells = hsplit(row, &vec![1.0; cols], CARD_GAP);
                    cells.truncate(chunk.len());
                    for (t, r) in chunk.iter().zip(cells) {
                        if let Some(start) = self.test_card(ui, r, fd, &prog, *t, running) {
                            run = Some(start);
                        }
                    }
                    y += TEST_H + CARD_GAP;
                }

                // History table.
                let table_rect = Rect::from_min_max(pos2(area.left(), y + TABLE_GAP), area.max);
                let hist = &self.bench.history;
                if hist.is_empty() {
                    card(&p, table_rect, &pal);
                    empty_state(&p, table_rect, &pal, tr!(lang, bench_no_results));
                } else {
                    let st = &self.bench_ui.table;
                    let mut order: Vec<usize> = (0..hist.len()).collect();
                    st.sort(hist, &mut order, |a, b, col| match col {
                        0 => a.when.cmp(&b.when),
                        1 => a.test.title().cmp(b.test.title()),
                        2 => cmp_f(a.value, b.value),
                        _ => a.detail.cmp(&b.detail),
                    });
                    let cols = [
                        Col::text("Finished", 170.0).titled(label::bench_finished),
                        Col::text("Test", 220.0).titled(label::bench_test),
                        Col::num("Result", 140.0).titled(label::bench_result),
                        Col::text("Details", 400.0).titled(label::bench_details),
                    ];
                    let key = |i: usize| format!("{}{}", hist[i].when, hist[i].test.id());
                    let cell = |i: usize, col: usize| -> Cell {
                        let r = &hist[i];
                        match col {
                            0 => Cell::new(&r.when).mono().color(pal.text_faint),
                            1 => Cell::new(title(lang, r.test)).csv(r.test.title()).dot(test_color(fd, r.test)),
                            2 => Cell::new(format!("{} {}", format_value(r.test, r.value), r.test.unit())),
                            _ => Cell::new(&r.detail).dim(&pal),
                        }
                    };
                    table::show(ui, table_rect, "bench-table", &pal, lang, &cols, &order, &mut self.bench_ui.table, &key, &cell, &mut self.icons);
                }
            });
        });
        if cancel {
            self.bench.cancel();
        }
        if clear {
            self.bench.clear_history();
        }
        if let Some(tests) = run {
            let dir = self.bench_dir();
            if dir.is_dir() {
                self.bench_ui.run_total = tests.len();
                self.bench_ui.run_start = Some(Instant::now());
                self.bench.start(tests, dir);
            } else {
                self.status = tr!(lang, bench_not_a_folder, path = dir.display().to_string());
            }
        }
        if running {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The run card: overall progress ring, the test in progress with its progress and queue, and
    /// the timings. Idle, it holds the hint (and the outcome of the last run).
    fn run_card(&self, p: &egui::Painter, rect: Rect, fd: &FrameData<'_>, prog: &Progress, (index, total): (usize, usize)) {
        let (pal, lang) = (fd.pal, fd.lang);
        card(p, rect, &pal);
        let Some(t) = prog.running else {
            empty_state(p, rect, &pal, tr!(lang, bench_idle));
            let message = message_text(lang, &prog.message);
            if !message.is_empty() {
                // A failure with the path of the folder is long: it wraps inside the card.
                let mut job = egui::text::LayoutJob::simple(message, theme::mono(12.0), pal.text_faint, (rect.width() - 44.0).max(120.0));
                job.halign = egui::Align::Center;
                job.wrap.max_rows = 3;
                let galley = p.layout_job(job);
                let line = galley.rows.first().map_or(0.0, |r| r.height());
                p.galley(pos2(rect.center().x, rect.center().y + 24.0 - line / 2.0), galley, pal.text_faint);
            }
            return;
        };
        let inner = rect.shrink2(vec2(22.0, 18.0));
        // Ring: progress through the whole run.
        let overall = ((index - 1) as f32 + prog.fraction) / total as f32;
        let center = pos2(inner.left() + 60.0, rect.center().y);
        widgets::ring(p, center, 52.0, 6.0, overall, pal.accent, pal.raise(0.07));
        let pct = format!("{:.0}", overall.clamp(0.0, 1.0) * 100.0);
        let r = p.text(center + vec2(-6.0, -6.0), Align2::CENTER_CENTER, &pct, theme::light(28.0), pal.text);
        p.text(pos2(r.right() + 1.0, r.bottom() - 6.0), Align2::LEFT_BOTTOM, "%", theme::ui(14.0), pal.text_faint);
        tracked_text(p, center + vec2(0.0, 18.0), Align2::CENTER_CENTER, &group(lang, t).to_uppercase(), theme::ui(10.0), pal.text_faint, 0.1);

        // Timings at the right when there is room.
        let wide = inner.width() > 640.0;
        let text_right = if wide { inner.right() - 200.0 } else { inner.right() };
        if wide {
            let elapsed = self.bench_ui.run_start.map(|s| s.elapsed()).unwrap_or_default();
            let current_left = t.budget().mul_f32((1.0 - prog.fraction).clamp(0.0, 1.0));
            let remaining = prog.queue.iter().fold(current_left, |acc, q| acc + q.budget());
            let cpu_temp = fd.age.after(lang, tr!(lang, bench_cpu_temp));
            let mut items = vec![(tr!(lang, bench_elapsed), clock(elapsed)), (tr!(lang, bench_remaining), format!("~{}", clock(remaining)))];
            // The board's readings only: a GPU's would not be the CPU's.
            if fd.taken.thermal.board_max_c().is_some() {
                items.push((cpu_temp.as_str(), fd.snap.thermal.board_max_c().map_or_else(|| crate::metrics::reading::NONE_TEXT.to_string(), |c| self.temp(c))));
            }
            let mut y = inner.top() + 6.0;
            for (k, v) in items {
                p.text(pos2(text_right + 24.0, y + 9.0), Align2::LEFT_CENTER, k, theme::ui(13.0), pal.text_faint);
                p.text(pos2(inner.right(), y + 9.0), Align2::RIGHT_CENTER, v, theme::mono(13.0), pal.text);
                y += 26.0;
            }
        }
        let left = center.x + 52.0 + 24.0;
        let col = Rect::from_min_max(pos2(left, inner.top()), pos2((text_right - 8.0).max(left + 120.0), inner.bottom()));
        let clip = p.with_clip_rect(col.expand2(vec2(0.0, 4.0)));
        let y0 = rect.center().y - 54.0;
        let heading = clip.text(pos2(col.left(), y0), Align2::LEFT_TOP, title(lang, t), theme::light(22.0), pal.text);
        clip.text(pos2(heading.right() + 10.0, y0 + 8.0), Align2::LEFT_TOP, tr!(lang, bench_test_of, index = index.to_string(), total = total.to_string()), theme::mono(14.0), pal.text_faint);
        let live = prog.live.last().map(|v| format!(" \u{b7} {}", tr!(lang, bench_so_far, value = format!("{} {}", format_value(t, *v as f64), t.unit())))).unwrap_or_default();
        let what = match &prog.message {
            Message::None | Message::Test => description(lang, t).to_string(),
            message => message_text(lang, message),
        };
        widgets::text_fit(&clip, pos2(col.left(), y0 + 34.0), Align2::LEFT_TOP, &format!("{what}{live}"), theme::ui(13.0), pal.text_dim, col.width());
        tracked_text(&clip, pos2(col.left(), y0 + 58.0), Align2::LEFT_TOP, tr!(lang, bench_progress), theme::semibold(11.0), pal.text_faint, 0.12);
        widgets::bar(&clip, Rect::from_min_size(pos2(col.left(), y0 + 76.0), vec2(col.width(), 4.0)), prog.fraction, pal.accent);
        tracked_text(&clip, pos2(col.left(), y0 + 88.0), Align2::LEFT_TOP, tr!(lang, bench_queue), theme::semibold(11.0), pal.text_faint, 0.12);
        let next = if prog.queue.is_empty() { tr!(lang, bench_last_test).to_string() } else { tr!(lang, bench_next, tests = prog.queue.iter().map(|q| title(lang, *q)).collect::<Vec<_>>().join(", ")) };
        widgets::text_fit(&clip, pos2(col.left(), y0 + 104.0), Align2::LEFT_TOP, &next, theme::ui(13.0), pal.text_table(), col.width());
    }

    /// One test's card. Returns the tests to start when its "Run" link was clicked.
    fn test_card(&self, ui: &mut egui::Ui, r: Rect, fd: &FrameData<'_>, prog: &Progress, t: Test, running: bool) -> Option<Vec<Test>> {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let c = test_color(fd, t);
        let p = ui.painter().clone();
        let is_running = prog.running == Some(t);
        let queued = prog.queue.contains(&t);
        if is_running {
            widgets::accent_card(&p, r, &pal, pal.accent, fd.bloom);
        } else {
            p.rect_filled(r, 8.0, pal.card);
            p.rect_stroke(r, 8.0, egui::Stroke::new(1.0_f32, pal.card_stroke), egui::StrokeKind::Outside);
        }
        let hist: Vec<&BenchResult> = self.bench.history.iter().filter(|h| h.test == t).collect();
        let latest = hist.last().copied();
        let clip = p.with_clip_rect(r.shrink(1.0));
        let (x, w) = (r.left() + 16.0, r.width() - 32.0);

        // Label and state.
        tracked_text(&clip, pos2(x, r.top() + 14.0), Align2::LEFT_TOP, &short(lang, t).to_uppercase(), theme::semibold(11.0), pal.text_faint, 0.14);
        let (state, state_color) = if is_running {
            (tr!(lang, bench_running), pal.accent)
        } else if queued {
            (tr!(lang, bench_queued), pal.text_faint)
        } else if latest.is_some_and(|l| l.buffered) {
            // Direct I/O was refused: the value may include the OS cache (the details say so).
            (tr!(lang, bench_buffered), st.warn)
        } else if latest.is_some() {
            (tr!(lang, bench_done), st.ok)
        } else {
            ("", pal.text_faint)
        };
        clip.text(pos2(r.right() - 16.0, r.top() + 14.0), Align2::RIGHT_TOP, state, theme::ui(11.0), state_color);

        // Value: the live reading while running, else the latest result.
        let live = if is_running { prog.live.last().map(|v| format_value(t, *v as f64)) } else { None };
        let value = live.or_else(|| latest.map(|l| format_value(t, l.value)));
        let vy = r.top() + 32.0;
        match &value {
            Some(v) => {
                let vr = clip.text(pos2(x, vy), Align2::LEFT_TOP, v, theme::light(24.0), pal.text);
                clip.text(pos2(vr.right() + 5.0, vr.bottom() - 5.0), Align2::LEFT_BOTTOM, t.unit(), theme::ui(12.0), pal.text_faint);
            }
            None => {
                clip.text(pos2(x, vy), Align2::LEFT_TOP, crate::metrics::reading::NONE_TEXT, theme::light(24.0), pal.text_faint);
            }
        }

        // Sub line: the change since the previous run, else what the test does.
        let sub = match hist.as_slice() {
            [.., prev, last] if prev.value.abs() > f64::EPSILON => {
                let pct = (last.value - prev.value) / prev.value * 100.0;
                let sign = if pct < 0.0 { "\u{2212}" } else { "+" };
                tr!(lang, bench_last_run, value = format_value(t, prev.value), change = format!("{sign}{:.1}%", pct.abs()))
            }
            _ => description(lang, t).to_string(),
        };
        // Trend: the live samples while running, else the history, oldest to newest.
        let values: Vec<f32> = if is_running { prog.live.clone() } else { hist.iter().map(|h| h.value as f32).collect() };
        // Without a trend below it, the sub line may take the trend's room as a second line.
        let sub_rows = if values.len() >= 2 { 1 } else { 2 };
        widgets::text_wrapped(&clip, pos2(x, r.top() + 66.0), &sub, theme::ui(12.0), pal.text_faint, w, sub_rows);
        if values.len() >= 2 {
            let mut s = Series::new(values.len());
            for v in &values {
                s.push(*v);
            }
            let (lo, hi) = values.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            let pad = ((hi - lo) * 0.15).max(hi.abs() * 0.02).max(1e-3);
            widgets::sparkline_static(&clip, Rect::from_min_size(pos2(x, r.bottom() - 14.0 - 24.0), vec2(w, 24.0)), &[(&s, c, (lo - pad, hi + pad))], 0.0);
        }

        // Run link next to the value.
        let btn = Rect::from_min_max(pos2(r.right() - 16.0 - 70.0, vy), pos2(r.right() - 16.0, vy + 28.0));
        let resp = ui.interact(btn, ui.scope_id().with(("bench-run", t.id())), Sense::click());
        let label_c = if running { pal.text_faint } else if resp.hovered() { pal.text } else { pal.accent };
        if is_running {
            clip.text(btn.right_center(), Align2::RIGHT_CENTER, tr!(lang, bench_running_now), theme::semibold(12.5), label_c);
        } else {
            let run = clip.text(btn.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, tr!(lang, bench_run), theme::semibold(12.5), label_c);
            widgets::draw_icon(&clip, Rect::from_center_size(pos2(run.right() + 8.0, run.center().y), vec2(9.0, 9.0)), Icon::Play, label_c);
        }
        let resp = match self.bench.best(t) {
            Some(b) if !running => {
                let mut about = tr!(lang, bench_best, value = format!("{} {}", format_value(t, b), t.unit()));
                if latest.is_some_and(|l| l.buffered) {
                    about = format!("{about}\n{}", tr!(lang, bench_latest_buffered));
                }
                resp.on_hover_text(about)
            }
            _ => resp,
        };
        if !running && resp.clicked() {
            // Disk read and random tests need the file the write test creates.
            return Some(match t {
                Test::DiskRead | Test::DiskRandom => vec![Test::DiskWrite, t],
                _ => vec![t],
            });
        }
        None
    }
}

/// The width the toolbar needs, in the language of the page.
fn toolbar_width(p: &egui::Painter, lang: Lang) -> f32 {
    let width = |text: &str| widgets::text_width(p, text, theme::ui(13.0));
    width(tr!(lang, cancel)).max(width(tr!(lang, bench_run_all))) + width(tr!(lang, bench_clear)) + width(tr!(lang, bench_folder)) + TOOLBAR_FRAME
}

/// What [`Test::title`] is on the page.
fn title(lang: Lang, t: Test) -> &'static str {
    match t {
        Test::CpuSingle => tr!(lang, bench_cpu_single),
        Test::CpuMulti => tr!(lang, bench_cpu_multi),
        Test::MemBandwidth => tr!(lang, bench_mem_bandwidth),
        Test::MemLatency => tr!(lang, bench_mem_latency),
        Test::DiskWrite => tr!(lang, bench_disk_write),
        Test::DiskRead => tr!(lang, bench_disk_read),
        Test::DiskRandom => tr!(lang, bench_disk_random),
    }
}

/// What [`Test::short`] is on the page.
fn short(lang: Lang, t: Test) -> &'static str {
    match t {
        Test::CpuSingle => tr!(lang, bench_short_cpu_single),
        Test::CpuMulti => tr!(lang, bench_short_cpu_multi),
        Test::MemBandwidth => tr!(lang, bench_short_mem_bandwidth),
        Test::MemLatency => tr!(lang, bench_short_mem_latency),
        Test::DiskWrite => tr!(lang, bench_short_disk_write),
        Test::DiskRead => tr!(lang, bench_short_disk_read),
        Test::DiskRandom => tr!(lang, bench_short_disk_random),
    }
}

/// What [`Test::description`] is on the page.
fn description(lang: Lang, t: Test) -> &'static str {
    match t {
        Test::CpuSingle => tr!(lang, bench_about_cpu_single),
        Test::CpuMulti => tr!(lang, bench_about_cpu_multi),
        Test::MemBandwidth => tr!(lang, bench_about_mem_bandwidth),
        Test::MemLatency => tr!(lang, bench_about_mem_latency),
        Test::DiskWrite => tr!(lang, bench_about_disk_write),
        Test::DiskRead => tr!(lang, bench_about_disk_read),
        Test::DiskRandom => tr!(lang, bench_about_disk_random),
    }
}

/// The part of the computer a test is about, in the ring of the run card.
fn group(lang: Lang, t: Test) -> &'static str {
    match t.group() {
        "cpu" => "cpu",
        "memory" => tr!(lang, bench_group_memory),
        _ => tr!(lang, bench_group_disk),
    }
}

fn message_text(lang: Lang, message: &Message) -> String {
    match message {
        Message::None | Message::Test => String::new(),
        Message::Starting => tr!(lang, bench_starting).into(),
        Message::Failed(Some(t), error) => tr!(lang, bench_test_failed, test = title(lang, *t), error = error),
        Message::Failed(None, error) => tr!(lang, bench_failed, error = error),
        Message::Cancelled => tr!(lang, bench_cancelled).into(),
        Message::Finished => tr!(lang, bench_run_finished).into(),
    }
}

/// The page subtitle: the progress of a run, else the number of results ("1 result", #322).
fn subtitle_text(lang: Lang, running: bool, index: usize, total: usize, results: usize) -> String {
    if running {
        tr!(lang, bench_running_of, index = index.to_string(), total = total.to_string())
    } else {
        tr!(lang, bench_results, n = results as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In English the toolbar goes beside the title from the width it always did.
    #[test]
    fn toolbar_widths() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        ctx.run_ui(egui::RawInput::default(), |root| {
            let en = toolbar_width(root.painter(), Lang::En);
            assert!((en - 600.0).abs() < 8.0, "{en}");
        }).drop_without_applying_deltas();
    }

    /// The page's English is what the command line calls the tests.
    #[test]
    fn the_english_of_the_tests() {
        for t in Test::ALL {
            assert_eq!((title(Lang::En, t), short(Lang::En, t), description(Lang::En, t), group(Lang::En, t)), (t.title(), t.short(), t.description(), t.group()));
        }
        assert_eq!(tr!(Lang::En, bench_latest_buffered), format!("Latest: {}", crate::pro::bench::BUFFERED_NOTE));
        let failed = |t| message_text(Lang::En, &Message::Failed(t, "made up".into()));
        assert_eq!([failed(None), failed(Some(Test::DiskRead))], ["made up", "Disk sequential read: made up"]);
    }

    #[test]
    fn subtitle_words() {
        assert_eq!([0, 1, 2].map(|n| subtitle_text(Lang::En, false, 1, 1, n)), ["0 results \u{b7} Ctrl+9", "1 result \u{b7} Ctrl+9", "2 results \u{b7} Ctrl+9"]);
        assert_eq!(subtitle_text(Lang::En, true, 1, 3, 1), "running 1 of 3 \u{b7} Ctrl+9", "a run in progress shows no count");
    }
}
