//! Flight Recorder page: live graph, process events and recordings.

use super::kit::{self, empty_state, hsplit, section_card, vsplit};
use super::graph_map;
use super::pro_pages::{clock_of, TOOLBAR_H, TOOLBAR_ROW_GAP, fmt_span, list_row, mono_input, page_layout, stamp_secs, swatch_legend, swatch_legend_width, toolbar, RowLook, Swatch, LIMITS};
use super::theme::{self, with_alpha};
use super::widgets::{self, draw_graph, Button, ButtonKind, Graph, GraphLine, Icon, ScrollArea029 as _};
use super::{fmt_hms, App, FrameData};
use crate::i18n::Lang;
use crate::platform::outside::ShowError;
use crate::metrics::reading::pct0;
use crate::metrics::Series;
use crate::platform::{Os, OS};
use crate::pro::recorder::{self, EventKind, Note, Record};
use crate::process::format_bytes;
use crate::tr;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, RichText, Sense, Stroke};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the toolbar needs beside its words in one row: the frames of the buttons, the limit box, the gaps and the folder field at
/// its least.
const TOOLBAR_FRAME: f32 = 459.0;
/// Space left of the graph for the mono percentage labels.
const LABEL_W: f32 = 38.0;
/// Gap between the cards of the page.
const CARD_GAP: f32 = 14.0;
/// Least height of the graph card (heading, a 100 px graph, time labels and the readout row) and
/// of the two cards below it; a lower page scrolls.
const GRAPH_MIN_H: f32 = 210.0;
const LOW_MIN_H: f32 = 170.0;

/// What a click on a file in the recordings list asks for.
enum RecordingClick {
    /// Play it back in the graph.
    Open(PathBuf),
    /// Show it in the file manager.
    Reveal(PathBuf),
}

impl App {
    pub fn recorder_page(&mut self, ui: &mut egui::Ui, fd: &FrameData<'_>) {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        if self.pro.rec_dir_text.is_empty() {
            self.pro.rec_dir_text = self.recorder.dir.display().to_string();
        }
        if !self.pro.recordings_listed {
            self.pro.recordings = recorder::list(&self.recorder.dir);
            self.pro.recordings_listed = true;
        }
        self.poll_recording(ui.ctx());
        let recording = self.recorder.is_recording();
        let (subtitle, sub_color) = match (self.recorder.recording_path(), &self.recorder.last_error) {
            (Some(path), _) => (tr!(lang, recorder_recording, n = self.recorder.recorded_rows(), time = fmt_hms(self.recorder.elapsed().unwrap_or_default()), path = path.display().to_string()), pal.text_faint),
            (None, Some(e)) => (tr!(lang, recorder_error, error = e), st.warn),
            (None, None) => match &self.recorder.last_saved {
                Some(sv) => (tr!(lang, recorder_saved, path = sv.display().to_string()), pal.text_faint),
                None => (tr!(lang, recorder_idle, n = self.recorder.ring.len() as u64), pal.text_faint),
            },
        };
        // The subtitle is drawn here (it needs a colour and the recording dot); the title block only
        // gets a blank one so it keeps its two-line layout.
        let body = self.page_title(ui, &pal, tr!(lang, nav_flight_recorder), " ");
        let toolbar_w = toolbar_width(ui.painter(), lang);
        let (tools, area) = page_layout(body, toolbar_w);
        // On a row of its own that is narrower than the toolbar, the folder controls get a row above
        // the recording controls, so nothing is pushed off the left edge. `page_layout` has already
        // reserved the two rows, so they are laid out inside the rect it returned.
        let two_rows = tools.bottom() > body.top() && tools.width() < toolbar_w;
        let row = |i: f32| Rect::from_min_size(pos2(tools.left(), tools.top() + i * (TOOLBAR_H + TOOLBAR_ROW_GAP)), vec2(tools.width(), TOOLBAR_H));
        let control_row = if two_rows { row(1.0) } else { tools };
        let p = ui.painter().clone();
        {
            let (x, y) = (body.left() + 1.0, body.top() - super::HEADER_H + 44.0);
            let on_title_row = tools.bottom() <= body.top();
            let max_w = if on_title_row { tools.left() - x - 16.0 } else { body.right() - x - 8.0 }.max(120.0);
            let mut text_x = x;
            if recording {
                let c = pos2(x + 4.0, y + 8.0);
                widgets::note_motion();
                let pulse = 0.5 + 0.5 * (fd.time * 3.0).sin() as f32;
                p.circle_filled(c, 8.0, with_alpha(st.danger, 0.10 + 0.14 * pulse * fd.bloom.max(0.4)));
                p.circle_filled(c, 4.0, st.danger);
                text_x += 16.0;
            }
            widgets::text_fit(&p, pos2(text_x, y), Align2::LEFT_TOP, &subtitle, theme::mono(12.0), sub_color, max_w - (text_x - x));
        }

        let mut toggle = false;
        let mut save_flight = false;
        let mut open_folder = false;
        let mut apply_dir = false;
        let mut default_dir = false;
        let ring_len = self.recorder.ring.len();
        let mut controls = |ui: &mut egui::Ui| {
            save_flight = Button::new(&tr!(lang, recorder_save, count = ring_len.to_string())).show(ui, &pal).clicked();
            toggle = if recording { Button::new(tr!(lang, recorder_stop)).kind(ButtonKind::DangerFill) } else { Button::primary(tr!(lang, recorder_start)) }.show(ui, &pal).clicked();
            egui::ComboBox::from_id_salt("rec-limit").width(130.0).selected_text(theme::button_text(limit_text(lang, LIMITS[self.pro.rec_limit]))).show_ui(ui, |ui| {
                for (i, limit) in LIMITS.iter().enumerate() {
                    ui.selectable_value(&mut self.pro.rec_limit, i, theme::button_text(limit_text(lang, *limit)));
                }
            });
            ui.label(RichText::new(tr!(lang, recorder_stop_after)).font(theme::ui(12.0)).color(pal.text_faint));
        };
        let mut folder = |ui: &mut egui::Ui| {
            open_folder = Button::ghost(tr!(lang, open_folder)).show(ui, &pal).clicked();
            default_dir = Button::ghost(tr!(lang, default_folder)).show(ui, &pal).clicked();
            // The folder field takes what the row has left, less the room of its label.
            let label = RichText::new(tr!(lang, folder)).font(theme::ui(12.0)).color(pal.text_faint);
            let label_w = widgets::text_width(ui.painter(), tr!(lang, folder), theme::ui(12.0)) + ui.spacing().item_spacing.x;
            let w = (ui.available_width() - label_w).clamp(180.0, 520.0);
            apply_dir = mono_input(ui, &mut self.pro.rec_dir_text, tr!(lang, recording_folder), w, &pal).lost_focus();
            ui.label(label);
        };
        if two_rows {
            toolbar(ui, row(0.0), folder);
            toolbar(ui, control_row, controls);
        } else {
            toolbar(ui, tools, |ui| {
                controls(ui);
                folder(ui);
            });
        }
        if default_dir {
            self.pro.rec_dir_text = recorder::default_dir().display().to_string();
            apply_dir = true;
        }
        if apply_dir {
            let d = PathBuf::from(self.pro.rec_dir_text.trim());
            if d.as_os_str().is_empty() || !d.is_absolute() {
                self.status = tr!(lang, recording_folder_absolute).into();
            } else if d != self.recorder.dir {
                self.recorder.dir = d.clone();
                self.settings.general.recording_folder = d.display().to_string();
                self.settings_dirty = true;
                self.pro.recordings_listed = false;
            }
        }
        if toggle {
            if recording {
                self.recorder.stop();
            } else {
                let limit = LIMITS[self.pro.rec_limit].map(Duration::from_secs);
                if let Err(e) = self.recorder.start(limit) {
                    self.recorder.last_error = Some(e);
                }
            }
            self.pro.recordings_listed = false;
        }
        if save_flight {
            match self.recorder.save_flight() {
                Ok(_) => self.pro.recordings_listed = false,
                Err(e) => self.recorder.last_error = Some(e),
            }
        }
        if open_folder {
            // The folder is created on the first recording; open it now all the same.
            match std::fs::create_dir_all(&self.recorder.dir) {
                Ok(()) => kit::reveal_or_report(ui.ctx(), &self.recorder.dir),
                Err(e) => self.status = tr!(lang, could_not_create, path = self.recorder.dir.display().to_string(), error = e.to_string()),
            }
        }

        // The graph above, process events and saved recordings below. A window too low for both
        // scrolls, instead of squeezing the graph until its readout lands on the cards below.
        let content_h = area.height().max(GRAPH_MIN_H + CARD_GAP + LOW_MIN_H);
        let mut close_playback = false;
        let mut click = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(kit::to_status_bar(area)).id_salt("recorder-scroll"), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_029(ui, [false, true], |ui| {
                let area = kit::page_content(ui, ui.cursor().min, vec2(area.width(), content_h));
                let low_h = (area.height() * 0.36).clamp(LOW_MIN_H, 250.0);
                let rows = vsplit(area, &[-1.0, low_h], CARD_GAP);
                close_playback = self.flight_graph(ui, rows[0], fd);
                let low = hsplit(rows[1], &[3.0, 2.0], CARD_GAP);
                self.events_card(ui.painter(), low[0], &pal, lang);
                click = self.recordings_card(ui, low[1], &pal, lang);
            });
        });
        if close_playback {
            self.pro.close_or_cancel();
        }
        match click {
            Some(RecordingClick::Open(path)) => self.open_recording(ui.ctx(), path),
            Some(RecordingClick::Reveal(path)) => match kit::reveal(&path) {
                Ok(()) => {}
                Err(ShowError::Missing(_)) => {
                    self.status = tr!(lang, recording_gone, path = path.display().to_string());
                    // The list is from before it went.
                    self.pro.recordings_listed = false;
                }
                Err(e) => self.status = super::process_actions::not_shown(lang, &e, &path),
            },
            None => {}
        }
    }

    /// Starts reading `path` for playback on a worker. A recording being read at the time (the
    /// same file again included) is given up.
    fn open_recording(&mut self, ctx: &egui::Context, path: PathBuf) {
        let ctx = ctx.clone();
        self.pro.open_recording(path, move || ctx.request_repaint());
    }

    /// Takes the result of the worker when it has one: the recording is played back, or the error
    /// is the page's status as it always was.
    fn poll_recording(&mut self, ctx: &egui::Context) {
        match self.pro.take_loaded() {
            Some(Err(e)) => self.status = tr!(self.lang(), playback_failed, error = e),
            Some(Ok(())) => {}
            None if self.pro.loading.is_some() => ctx.request_repaint_after(Duration::from_millis(250)),
            None => {}
        }
    }
}

impl super::pro_pages::ProState {
    /// Starts reading `path` for playback on a worker (rule 72); `repaint` runs when it is done. A
    /// recording being read at the time is given up; the same file again is left to go on.
    pub(super) fn open_recording(&mut self, path: PathBuf, repaint: impl Fn() + Send + 'static) {
        if self.loading.as_ref().is_some_and(|l| l.path == path) {
            return;
        }
        self.loading = Some(PlaybackLoad::start(path, repaint));
    }

    /// Takes the worker's result when it has one: the recording read is played back (the one
    /// before is dropped off the UI thread), or its error is returned for the page's status.
    /// `None` while it is still being read, or when nothing is.
    pub(super) fn take_loaded(&mut self) -> Option<Result<(), String>> {
        let result = self.loading.as_ref()?.poll()?;
        self.loading = None;
        Some(result.map(|pb| {
            self.retire_playback();
            self.playback = Some(pb);
        }))
    }

    /// The click on the graph card's corner: "Cancel" while a recording is being read gives up that
    /// read and shows again what was there before it (the recording played back before, or the
    /// flight ring); "Close playback" closes the recording shown.
    pub(super) fn close_or_cancel(&mut self) {
        if self.loading.take().is_none() {
            self.retire_playback();
        }
    }

    /// Drops the recording shown, on a worker: freeing a week of rows is no business of a frame.
    fn retire_playback(&mut self) {
        if let Some(pb) = self.playback.take() {
            let _ = std::thread::Builder::new().name("tmop-recording-free".into()).spawn(move || drop(pb));
        }
    }
}

impl App {
    /// The "Process events" card: the newest starts and exits, as many as fit.
    fn events_card(&self, p: &egui::Painter, rect: Rect, pal: &theme::Palette, lang: Lang) {
        let st = theme::status(pal);
        let content = section_card(p, rect, pal, tr!(lang, process_events), &self.recorder.events.len().to_string());
        let row_h = 32.0;
        let max_rows = (content.height() / row_h).floor() as usize;
        if self.recorder.events.is_empty() {
            empty_state(p, content, pal, tr!(lang, process_events_none));
        }
        for (i, e) in self.recorder.events.iter().rev().take(max_rows).enumerate() {
            let top = content.top() + i as f32 * row_h;
            let y = top + row_h / 2.0;
            let (tag, c) = match e.kind {
                EventKind::Started => (tr!(lang, event_start), st.ok),
                EventKind::Exited => (tr!(lang, event_exit), st.danger_text),
                EventKind::Note(_) => (tr!(lang, event_note), st.info),
            };
            let text = if let EventKind::Note(note) = &e.kind { note_text(lang, note) } else { e.text.clone() };
            p.hline(content.x_range(), top, Stroke::new(1.0_f32, pal.row_rule()));
            p.text(pos2(content.left(), y), Align2::LEFT_CENTER, clock_of(&e.time), theme::mono(12.0), pal.text_faint);
            p.text(pos2(content.left() + 84.0, y), Align2::LEFT_CENTER, tag, theme::ui(13.0), c);
            widgets::text_fit(p, pos2(content.left() + 140.0, y), Align2::LEFT_CENTER, &text, theme::ui(13.0), pal.text_table(), content.width() - 140.0);
        }
    }

    /// The "Recordings" card: the files of the recording folder, as many as fit. Returns what a
    /// click on one asks for.
    fn recordings_card(&self, ui: &mut egui::Ui, rect: Rect, pal: &theme::Palette, lang: Lang) -> Option<RecordingClick> {
        let st = theme::status(pal);
        let p = ui.painter().clone();
        // The count, with the hint where the card has room for it beside the heading.
        let count = self.pro.recordings.len().to_string();
        let with_hint = tr!(lang, recordings_count, count = &count);
        let room = rect.width() - 2.0 * 22.0 - 16.0 - kit::section_title_width(&p, tr!(lang, recordings));
        let right = if widgets::text_width(&p, &with_hint, theme::mono(12.0)) <= room { with_hint } else { count };
        let content = section_card(&p, rect, pal, tr!(lang, recordings), &right);
        let list = Rect::from_min_max(content.min, pos2(content.right(), content.bottom() - 20.0));
        if self.pro.recordings.is_empty() {
            empty_state(&p, list, pal, tr!(lang, recordings_none));
        }
        let writing = self.recorder.recording_path().and_then(|w| w.file_name()).map(|n| n.to_os_string());
        let elapsed = self.recorder.elapsed().map(|d| fmt_span(d.as_secs())).unwrap_or_default();
        let mut click = None;
        for (i, r) in self.pro.recordings.iter().take((list.height() / 42.0).floor() as usize).enumerate() {
            let rr = Rect::from_min_size(pos2(list.left(), list.top() + i as f32 * 42.0), vec2(list.width(), 38.0));
            let resp = ui.interact(rr, ui.scope_id().with(("recording", i)), Sense::click());
            let loading = self.pro.loading.as_ref().is_some_and(|l| l.path == r.path);
            let playing = loading || self.pro.playback.as_ref().is_some_and(|pb| pb.path == r.path);
            let live = writing.as_deref().is_some_and(|n| r.path.file_name() == Some(n));
            if live {
                widgets::tinted_card(&p, rr, pal, st.danger);
                if playing {
                    p.rect_stroke(rr, 10.0, Stroke::new(1.0_f32, with_alpha(pal.accent, 0.8)), egui::StrokeKind::Outside);
                }
            } else {
                list_row(&p, rr, pal, if playing { RowLook::Marked(pal.accent) } else { RowLook::Plain }, resp.hovered());
            }
            let (right, right_color) = if live { (tr!(lang, recording_now, elapsed = &elapsed), st.danger_text) } else if loading { (tr!(lang, recording_loading).to_string(), pal.accent) } else { (format_bytes(r.size as f64), pal.text_faint) };
            let rt = p.text(pos2(rr.right() - 12.0, rr.center().y), Align2::RIGHT_CENTER, right, theme::ui(12.0), right_color);
            widgets::text_fit(&p, pos2(rr.left() + 12.0, rr.center().y), Align2::LEFT_CENTER, &r.name, theme::mono(12.0), pal.text, rr.width() - 36.0 - rt.width());
            if resp.clicked() {
                click = Some(RecordingClick::Open(r.path.clone()));
            } else if resp.secondary_clicked() {
                click = Some(RecordingClick::Reveal(r.path.clone()));
            }
            resp.on_hover_text(tr!(lang, recording_click_hint, manager = file_manager(lang)));
        }
        widgets::text_fit(&p, pos2(content.left(), content.bottom()), Align2::LEFT_BOTTOM, &tr!(lang, recordings_hint, manager = file_manager(lang)), theme::ui(11.0), pal.text_faint, content.width());
        click
    }

    /// The graph card while a recording is being read (rule 72): its name in the heading, a
    /// "Loading" in the middle and "Cancel" where "Close playback" is. True when Cancel was clicked.
    fn loading_card(&self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>, load: &PlaybackLoad) -> bool {
        let (pal, lang) = (fd.pal, fd.lang);
        let p = ui.painter().clone();
        let name = load.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let content = section_card(&p, rect, &pal, &tr!(lang, playback_of, file = &name), "");
        let graph = Rect::from_min_max(pos2(content.left() + LABEL_W, content.top() + 2.0), pos2(content.right(), (content.bottom() - 52.0).max(content.top() + 60.0)));
        p.rect_stroke(graph, 0.0, Stroke::new(1.0_f32, pal.grid), egui::StrokeKind::Outside);
        empty_state(&p, graph, &pal, &tr!(lang, playback_loading, file = &name));
        let y = graph.bottom() + 16.0 + 8.0 + 14.0;
        let r = p.text(pos2(content.right() - 18.0, y), Align2::RIGHT_CENTER, tr!(lang, cancel), theme::ui(12.0), pal.accent);
        widgets::draw_icon(&p, Rect::from_center_size(pos2(content.right() - 7.0, y), vec2(11.0, 11.0)), Icon::Close, pal.accent);
        ui.interact(Rect::from_min_max(r.min, pos2(content.right(), r.max.y)).expand(4.0), ui.scope_id().with("cancel-load"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// The graph card of the flight ring (or of an opened recording). True when "Close playback"
    /// was clicked.
    ///
    /// The rows are placed by when they were taken (#256): the flight ring by the sampler's own
    /// clock where its stamps cover it, a recording (and the ring otherwise) by the wall-clock time
    /// each row was written with ([`graph_map::wall_times`], rules 60 and 61). The whole span fits
    /// the width; where the recording was interrupted (TMOP closed, a sleep, rows skipped) the
    /// lines break. A recording with more rows than pixels is drawn with peaks kept (rule 62).
    fn flight_graph(&self, ui: &mut egui::Ui, rect: Rect, fd: &FrameData<'_>) -> bool {
        let (pal, lang) = (fd.pal, fd.lang);
        let st = theme::status(&pal);
        let p = ui.painter().clone();
        if let Some(load) = &self.pro.loading {
            return self.loading_card(ui, rect, fd, load);
        }
        let playing = self.pro.playback.is_some();
        let live_line;
        let (records, line): (Vec<&Record>, &Timeline) = match &self.pro.playback {
            Some(pb) => (pb.recs.iter().collect(), &pb.line),
            None => {
                let recs: Vec<&Record> = self.recorder.ring.iter().collect();
                live_line = Timeline::new(&recs);
                (recs, &live_line)
            }
        };
        let n = records.len();
        // The ring's own stamps where they cover it (sub-second, suspend-aware); the recorded
        // wall-clock times otherwise.
        let clock = match self.pro.ring_stamps.clock().filter(|c| !playing && c.covers(n)) {
            Some(c) => Some(c),
            None => line.wall.clock(),
        };
        // Span of the samples and the time between two of them, as the axis places them.
        let span_secs = clock.filter(|_| n > 1).map(|c| c.secs(n - 1).round() as u64);
        let interval = if playing { clock.filter(|_| n > 1).map(|c| fmt_interval(Duration::from_secs_f32(c.step()))) } else { self.interval().map(fmt_interval) };
        // The heading, from the fullest wording to the barest.
        let titles: Vec<String> = match (&self.pro.playback, span_secs) {
            (Some(pb), _) => vec![tr!(lang, playback_of, file = pb.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()), tr!(lang, playback).to_string()],
            (None, Some(s)) => {
                let span = tr!(lang, recorder_last, span = fmt_span(s));
                let full = interval.map(|i| tr!(lang, recorder_last_each, span = fmt_span(s), interval = i));
                full.into_iter().chain([span, tr!(lang, recorder_heading).to_string()]).collect()
            }
            (None, None) => vec![tr!(lang, recorder_heading).to_string()],
        };
        let mut legend: Vec<(&str, Swatch)> = vec![("CPU", Swatch::Line(fd.metric("cpu"))), (tr!(lang, device_memory), Swatch::Line(fd.metric("memory"))), (tr!(lang, device_disk), Swatch::Line(fd.metric("disk")))];
        // No GPU in the legend of a recording without a single GPU reading (#243, rule 42).
        let any_gpu = line.any_gpu;
        if any_gpu {
            legend.push(("GPU", Swatch::Line(fd.metric("gpu"))));
        }
        if !playing {
            legend.push((tr!(lang, process_event), Swatch::Tick(st.warn)));
        }
        let lw = swatch_legend_width(&p, &legend);
        // The legend shares the heading's row: the heading is the fullest wording that leaves it room.
        let room = rect.width() - 2.0 * 22.0 - lw - 24.0;
        let title = titles.iter().find(|t| kit::section_title_width(&p, t) <= room).or(titles.last()).map(String::as_str).unwrap_or_default();
        let content = section_card(&p, rect, &pal, title, "");
        swatch_legend(&p, &pal, pos2(rect.right() - 22.0 - lw, rect.top() + 25.0), &legend);

        let foot_h = 16.0 + 8.0 + 28.0;
        let graph = Rect::from_min_max(pos2(content.left() + LABEL_W, content.top() + 2.0), pos2(content.right(), (content.bottom() - foot_h).max(content.top() + 60.0)));
        let mut close = false;
        // Readout row under the time labels.
        let readout_y = graph.bottom() + 16.0 + 8.0 + 14.0;
        if n < 2 {
            p.rect_stroke(graph, 0.0, Stroke::new(1.0_f32, pal.grid), egui::StrokeKind::Outside);
            empty_state(&p, graph, &pal, tr!(lang, collecting_samples));
        } else {
            // The whole span across the width, by time.
            let px = graph_map::fit_px(graph.width(), n, clock);
            let at = graph_map::Placement { clock, axis: graph_map::TimeAxis::new(graph.right(), graph.width(), px, 1), offset: 0.0 };
            let x_of_row = |i: usize| at.axis.x_of(clock.filter(|c| c.covers(n)).map_or((n - 1 - i) as f32, |c| c.age(n - 1 - i)));
            // Time labels (six, evenly spaced) with a faint vertical line each: the recorded time
            // of the row nearest each, plus the distance to it on the axis (rule 60).
            let wall_span = line.wall_secs.first().copied().flatten().zip(line.wall_secs.last().copied().flatten());
            let fmt = LabelFormat::of(wall_span, span_secs.unwrap_or(0));
            for k in 0..6 {
                let x = graph.left() + graph.width() * k as f32 / 5.0;
                let Some((age, off)) = graph_map::time_at(&at, n, x) else { continue };
                let Some(wall) = line.wall_secs[n - 1 - age] else { continue };
                p.vline(x, graph.y_range(), Stroke::new(1.0_f32, with_alpha(pal.text, 0.05)));
                let anchor = match k {
                    0 => Align2::LEFT_CENTER,
                    5 => Align2::RIGHT_CENTER,
                    _ => Align2::CENTER_CENTER,
                };
                p.text(pos2(x, graph.bottom() + 12.0), anchor, fmt.text(wall + off.round() as i64), theme::mono(10.0), pal.text_faint);
            }
            for (k, label) in ["100%", "75", "50", "25", "0"].iter().enumerate() {
                let y = graph.top() + graph.height() * k as f32 / 4.0;
                match k {
                    0 | 4 => {}
                    _ => {
                        p.hline(graph.x_range(), y, Stroke::new(1.0_f32, pal.grid));
                    }
                }
                p.text(pos2(graph.left() - 8.0, y), Align2::RIGHT_CENTER, label, theme::mono(10.0), pal.text_faint);
            }
            p.hline(graph.x_range(), graph.bottom(), Stroke::new(1.0_f32, with_alpha(pal.text, 0.14)));
            // More rows than pixels: at most four points per pixel column, peaks kept, not smoothed.
            let dense = n as f32 > graph.width();
            let smooth = self.settings.graphs.smooth_curves && !dense;
            let trace = |s: &Series, color: Color32, width: f32, fill: f32| {
                let mut g = Graph::new(vec![GraphLine { series: s, color, range: (0.0, 100.0) }]);
                g.regions = 1;
                g.px_per_update = px;
                g.bloom = 0.0;
                g.smooth = smooth;
                g.dense = dense;
                g.line_width = width;
                g.fill = fill;
                g.clock = clock;
                draw_graph(&p, graph, &g);
            };
            trace(&line.mem, fd.metric("memory"), 1.6, 0.0);
            trace(&line.disk, fd.metric("disk"), 1.4, 0.0);
            trace(&line.gpu, fd.metric("gpu"), 1.4, 0.0);
            trace(&line.cpu, fd.metric("cpu"), 1.8, 0.10);
            // Process starts and exits of the flight ring, at the first sample of their second.
            if !playing && !self.recorder.events.is_empty() {
                let mut first: HashMap<&str, usize> = HashMap::new();
                for (i, r) in records.iter().enumerate() {
                    first.entry(r.time.as_str()).or_insert(i);
                }
                let mut xs: Vec<f32> = self.recorder.events.iter().filter_map(|e| first.get(e.time.as_str())).map(|i| x_of_row(*i)).collect();
                xs.dedup_by(|a, b| (*a - *b).abs() < 1.0);
                for x in xs {
                    p.extend(egui::Shape::dashed_line(&[pos2(x, graph.top()), pos2(x, graph.bottom())], Stroke::new(1.0_f32, with_alpha(st.warn, 0.7)), 3.0, 3.0));
                }
            }
            // Hover: a line at the row whose point is nearest the pointer, that row in the readout.
            let hovered = ui.ctx().pointer_hover_pos().filter(|h| graph.contains(*h)).and_then(|hp| graph_map::hover(&at, n, hp.x));
            if let Some(h) = hovered {
                p.vline(h.x, graph.y_range(), Stroke::new(1.0_f32, with_alpha(pal.text, 0.5)));
            }
            let r = records[n - 1 - hovered.map_or(0, |h| h.age)];
            let top = r.top.split('|').next().unwrap_or("");
            let mut text = tr!(lang, recorder_row, time = fmt.row_text(&r.time), cpu = r.cpu_reading().text(pct0), ram = r.mem_reading().text(pct0), disk = r.disk_reading().text(pct0));
            if any_gpu {
                text.push_str(&format!(" \u{b7} GPU {}", r.gpu_reading().text(pct0)));
            }
            if !top.is_empty() {
                text.push_str(&format!(" \u{b7} {top}"));
            }
            let w = widgets::text_width(&p, &text, theme::mono(12.0)).min(content.width() - 20.0);
            let chip = Rect::from_min_size(pos2(content.left(), readout_y - 13.0), vec2(w + 16.0, 26.0));
            p.rect_filled(chip, 4.0, pal.raise(0.06));
            p.rect_stroke(chip, 4.0, Stroke::new(1.0_f32, pal.raise(0.08)), egui::StrokeKind::Outside);
            widgets::text_fit(&p, chip.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, &text, theme::mono(12.0), pal.text, w);
            let hint_x = chip.right() + 14.0;
            let hint = tr!(lang, recorder_hint);
            let taken = if playing { widgets::text_width(&p, tr!(lang, playback_close), theme::ui(12.0)) + 34.0 } else { 0.0 };
            if content.right() - taken - hint_x > widgets::text_width(&p, hint, theme::ui(12.0)).max(300.0) {
                p.text(pos2(hint_x, readout_y), Align2::LEFT_CENTER, hint, theme::ui(12.0), pal.text_faint);
            }
        }
        if playing {
            let r = p.text(pos2(content.right() - 18.0, readout_y), Align2::RIGHT_CENTER, tr!(lang, playback_close), theme::ui(12.0), pal.accent);
            widgets::draw_icon(&p, Rect::from_center_size(pos2(content.right() - 7.0, readout_y), vec2(11.0, 11.0)), Icon::Close, pal.accent);
            close = ui.interact(Rect::from_min_max(r.min, pos2(content.right(), r.max.y)).expand(4.0), ui.scope_id().with("close-playback"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        }
        close
    }
}

/// A recording opened for playback, with what its graph needs worked out once when it is opened.
pub struct Playback {
    pub path: PathBuf,
    pub recs: Vec<Record>,
    line: Timeline,
}

impl Playback {
    pub fn new(path: PathBuf, recs: Vec<Record>) -> Self {
        let line = Timeline::new(&recs.iter().collect::<Vec<_>>());
        Self { path, recs, line }
    }
}

/// A recording being read and prepared on a worker thread (#269, rule 72): the click that opens a
/// recording only starts it, so a week of rows at one a second (about 0.5 s of work) is no pause
/// of the window. Dropping it, or [`PlaybackLoad::cancel`], tells the worker to give up.
pub struct PlaybackLoad {
    pub path: PathBuf,
    cancel: Arc<AtomicBool>,
    slot: Arc<Mutex<Option<Result<Playback, String>>>>,
}

impl PlaybackLoad {
    /// Starts reading and preparing `path`; `repaint` runs when the result is ready.
    pub fn start(path: PathBuf, repaint: impl Fn() + Send + 'static) -> Self {
        let file = path.clone();
        Self::start_with(path, repaint, move |cancel| {
            let recs = recorder::load_until(&file, cancel)?;
            if cancel.load(Ordering::Relaxed) {
                return Err(recorder::LOAD_CANCELLED.into());
            }
            Ok(Playback::new(file, recs))
        })
    }

    /// [`PlaybackLoad::start`] with the work given: a test lets it wait for its own signal.
    pub fn start_with(path: PathBuf, repaint: impl Fn() + Send + 'static, work: impl FnOnce(&AtomicBool) -> Result<Playback, String> + Send + 'static) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let slot = Arc::new(Mutex::new(None));
        let (c, s) = (Arc::clone(&cancel), Arc::clone(&slot));
        let spawned = std::thread::Builder::new().name("tmop-recording-load".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&c))).unwrap_or_else(|_| Err("could not read the recording".to_string()));
            if !c.load(Ordering::Relaxed) {
                *s.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                repaint();
            }
        });
        if let Err(e) = spawned {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(format!("could not start the worker: {e}")));
        }
        Self { path, cancel, slot }
    }

    /// The result, once the worker has one (taken: it is returned once).
    pub fn poll(&self) -> Option<Result<Playback, String>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Tells the worker to give up; its result, if it still comes, is dropped.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Whether [`PlaybackLoad::cancel`] was called (or the load was dropped).
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

impl Drop for PlaybackLoad {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The series of a recording's rows and where the rows sit in time.
pub(super) struct Timeline {
    pub(super) cpu: Series,
    pub(super) mem: Series,
    pub(super) disk: Series,
    pub(super) gpu: Series,
    /// Any row with a GPU reading (#243, rule 42).
    pub(super) any_gpu: bool,
    /// The recorded time of each row, in seconds (local time read as UTC; `None` if it does not read).
    pub(super) wall_secs: Vec<Option<i64>>,
    /// The rows placed by their recorded times (rules 60 and 61).
    pub(super) wall: graph_map::WallTimes,
}

impl Timeline {
    pub(super) fn new(records: &[&Record]) -> Self {
        let series = |f: &dyn Fn(&Record) -> f32| {
            let mut s = Series::new(records.len().max(2));
            for r in records {
                s.push(f(r));
            }
            s
        };
        let wall_secs: Vec<Option<i64>> = records.iter().map(|r| stamp_secs(&r.time)).collect();
        Timeline {
            cpu: series(&|r| r.cpu_reading().graph()),
            mem: series(&|r| r.mem_reading().graph()),
            disk: series(&|r| r.disk_reading().graph()),
            gpu: series(&|r| r.gpu_reading().graph()),
            any_gpu: records.iter().any(|r| r.gpu_reading().value().is_some()),
            wall: graph_map::wall_times(&wall_secs),
            wall_secs,
        }
    }
}

/// How the time labels and the readout of a recording write a time: with the date when the
/// recording spans more than one day, with seconds when it is short.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LabelFormat {
    /// "14:05"
    Minutes,
    /// "14:05:09"
    Seconds,
    /// "12-14 14:05"
    Dated,
}

impl LabelFormat {
    /// For a recording from `wall_span` (first and last recorded time, seconds) over `span_secs`
    /// on its axis.
    pub(super) fn of(wall_span: Option<(i64, i64)>, span_secs: u64) -> Self {
        match wall_span {
            Some((a, b)) if a.div_euclid(86_400) != b.div_euclid(86_400) => Self::Dated,
            _ if span_secs < 600 => Self::Seconds,
            _ => Self::Minutes,
        }
    }

    pub(super) fn text(self, secs: i64) -> String {
        let (_, mo, d) = civil_of(secs.div_euclid(86_400));
        let s = secs.rem_euclid(86_400);
        let (h, mi, se) = (s / 3600, s % 3600 / 60, s % 60);
        match self {
            Self::Minutes => format!("{h:02}:{mi:02}"),
            Self::Seconds => format!("{h:02}:{mi:02}:{se:02}"),
            Self::Dated => format!("{mo:02}-{d:02} {h:02}:{mi:02}"),
        }
    }

    /// The readout's time of a row: its clock time, with the date in a dated recording.
    pub(super) fn row_text(self, stamp: &str) -> String {
        match self {
            Self::Dated => stamp.get(5..).unwrap_or(stamp).to_string(),
            _ => clock_of(stamp).to_string(),
        }
    }
}

/// The civil date (year, month, day) of `days` since 1970-01-01 (proleptic Gregorian); the
/// inverse of the day count in [`stamp_secs`].
fn civil_of(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// "250 ms" or "1 s": the time between two samples.
fn fmt_interval(d: Duration) -> String {
    if d.as_millis() < 1000 {
        format!("{} ms", d.as_millis())
    } else if d.subsec_millis() == 0 {
        format!("{} s", d.as_secs())
    } else {
        format!("{:.1} s", d.as_secs_f32())
    }
}

/// The width the toolbar needs in one row, in the language of the page.
fn toolbar_width(p: &egui::Painter, lang: Lang) -> f32 {
    let (stop, start) = (tr!(lang, recorder_stop), tr!(lang, recorder_start));
    let save = tr!(lang, recorder_save, count = "999");
    let width = |text: &str| widgets::text_width(p, text, theme::ui(13.0));
    let words = [save.as_str(), tr!(lang, recorder_stop_after), tr!(lang, open_folder), tr!(lang, default_folder), tr!(lang, folder)];
    words.iter().map(|t| width(t)).sum::<f32>() + width(stop).max(width(start)) + TOOLBAR_FRAME
}

/// A recording length limit in seconds, "Until stopped" for none.
fn limit_text(lang: Lang, secs: Option<u64>) -> String {
    match secs {
        None => tr!(lang, limit_none).to_string(),
        Some(s) if s < 3600 => tr!(lang, limit_minutes, n = s / 60),
        Some(s) => tr!(lang, limit_hours, n = s / 3600),
    }
}

/// A note of the recorder in the language of the page.
pub(super) fn note_text(lang: Lang, note: &Note) -> String {
    match note {
        Note::Paused => tr!(lang, note_paused).to_string(),
        Note::RecordingStarted(path) => tr!(lang, note_recording_started, path = path.display().to_string()),
        Note::RecordingSaved(path, rows) => tr!(lang, note_recording_saved, path = path.display().to_string(), count = rows.to_string()),
    }
}

/// What the system's file manager is called.
fn file_manager(lang: Lang) -> &'static str {
    match OS {
        Os::Windows | Os::MacOs => crate::platform::file_manager(),
        Os::Linux | Os::Other => tr!(lang, file_manager),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testenv::TempDir;

    #[test]
    fn subtitle_samples_words() {
        assert_eq!([0, 1, 2].map(|n: u64| tr!(Lang::En, recorder_idle, n = n)), ["0 samples", "1 sample", "2 samples"].map(|s| format!("Not recording \u{b7} {s} in the flight ring")));
        assert_eq!(tr!(Lang::En, recorder_recording, n = 1u64, time = "00:00:01", path = "made-up.csv"), "REC 00:00:01 \u{b7} 1 sample \u{b7} Recording to made-up.csv");
    }

    /// In English the toolbar goes beside the title from the width it always did; German needs more.
    #[test]
    fn toolbar_widths() {
        let ctx = egui::Context::default();
        theme::DARK.apply(&ctx);
        theme::install_fonts(&ctx, None);
        ctx.run_ui(egui::RawInput::default(), |root| {
            let [en, de] = [Lang::En, Lang::De].map(|l| toolbar_width(root.painter(), l));
            assert!((en - 940.0).abs() < 8.0 && de > en, "{en} {de}");
        }).drop_without_applying_deltas();
    }

    /// The limits as they were always called, and the notes as the CSV of the events has them.
    #[test]
    fn limits_and_notes() {
        assert_eq!(LIMITS.map(|l| limit_text(Lang::En, l)), ["Until stopped", "1 minute", "5 minutes", "15 minutes", "1 hour", "8 hours"]);
        assert_eq!(LIMITS.map(|l| limit_text(Lang::De, l)), ["Bis zum Beenden", "1 Minute", "5 Minuten", "15 Minuten", "1 Stunde", "8 Stunden"]);
        for note in [Note::Paused, Note::RecordingStarted("made-up.csv".into()), Note::RecordingSaved("made-up.csv".into(), 7)] {
            assert_eq!(note_text(Lang::En, &note), recorder::Event::note(String::new(), note.clone()).text);
        }
        assert_eq!(file_manager(Lang::En), crate::platform::file_manager());
    }

    /// A recording written by TMOP 0.24.0 (the row format of `git show v0.24.0:src/pro/recorder.rs`:
    /// every cell a number, the time to the second) loads and is placed by its times: one line
    /// for the first stretch, a gap where TMOP was closed for 20 minutes, the rows of each second
    /// spread over it; the labels print the recorded times.
    #[test]
    fn an_old_recording_is_placed_by_its_times() {
        let row = |t: &str, cpu: f32| format!("{t},{cpu:.2},3.00,2400,55.00,1000,1.00,0,0,0,0,0.00,45.0,120,a 1.0%|b 2.0%,0,0.00,0,,");
        let mut text = format!("{}\n", recorder::CSV_HEADER);
        for k in 0..4 {
            text.push_str(&row(&format!("2026-10-15 23:59:5{}", 6 + k), 10.0 + k as f32));
            text.push('\n');
        }
        // Two rows a second (500 ms), then TMOP closed for 20 minutes, across midnight.
        for k in 0..4 {
            text.push_str(&row(&format!("2026-10-16 00:20:0{}", k / 2), 50.0));
            text.push('\n');
        }
        let dir = TempDir::new("old-rec");
        let path = dir.join("tmop-20261015-235956.csv");
        std::fs::write(&path, &text).unwrap();
        let recs = recorder::load(&path).expect("an old recording loads");
        assert_eq!(recs.len(), 8);
        let pb = Playback::new(path, recs);
        let w = &pb.line.wall;
        assert_eq!(w.stamps.iter().map(|s| s.gap).collect::<Vec<_>>(), [false, false, false, false, true, false, false, false]);
        // 23:59:59 to 00:20:00 is 20 min 1 s.
        assert_eq!(w.stamps.iter().map(|s| s.t).collect::<Vec<_>>(), [0.0, 1.0, 2.0, 3.0, 1204.0, 1204.5, 1205.0, 1205.5]);
        // The labels of a recording across midnight carry the date.
        let fmt = LabelFormat::of(pb.line.wall_secs[0].zip(pb.line.wall_secs[7]), 1205);
        assert_eq!(fmt, LabelFormat::Dated);
        assert_eq!(fmt.text(pb.line.wall_secs[4].unwrap()), "10-16 00:20");
        assert_eq!(fmt.row_text(&pb.recs[0].time), "10-15 23:59:56");
        assert_eq!(LabelFormat::of(Some((0, 59)), 59).text(3661), "01:01:01");
        assert_eq!(LabelFormat::of(Some((0, 3600)), 3600).text(3661), "01:01");
        assert_eq!((pb.line.cpu.values[0], pb.line.mem.values[4]), (10.0, 55.0));
    }

    fn temp_recording(tag: &str, rows: usize) -> (TempDir, PathBuf) {
        let dir = TempDir::new(&format!("load-{tag}"));
        let path = dir.join("tmop-20261014-000000.csv");
        let mut text = format!("{}\n", recorder::CSV_HEADER);
        for k in 0..rows {
            let (h, m, s) = (k / 3600 % 24, k / 60 % 60, k % 60);
            text.push_str(&format!("2026-12-14 {h:02}:{m:02}:{s:02},12.50,3.00,2400,55.00,1000,1.00,0,0,0,0,0.00,45.0,120,a 1.0%,0,0.00,0,,\n"));
        }
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    /// Rule 72: opening a recording starts a worker and returns at once, with nothing there yet
    /// (the card says "Loading"); the result comes when the worker is done, and the window is
    /// asked to repaint then. The worker here waits for the test's own signal, so the state in
    /// between is certain, and nothing sleeps.
    #[test]
    fn a_recording_is_read_on_a_worker() {
        let (_tmp, path) = temp_recording("worker", 3000);
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let file = path.clone();
        let load = PlaybackLoad::start_with(path.clone(), move || done_tx.send(()).unwrap(), move |cancel| {
            go_rx.recv().unwrap();
            Ok(Playback::new(file.clone(), recorder::load_until(&file, cancel)?))
        });
        assert!(load.poll().is_none(), "still loading: nothing to show yet, and the caller was not blocked");
        assert!(!load.is_cancelled());
        go_tx.send(()).unwrap();
        done_rx.recv_timeout(std::time::Duration::from_secs(30)).expect("the window is asked to repaint when the worker is done");
        let pb = load.poll().expect("the result").expect("a playback");
        assert_eq!((pb.recs.len(), pb.path.clone()), (3000, path.clone()));
        assert_eq!(pb.line.cpu.values.len(), 3000, "the timeline is prepared on the worker too");
        assert!(load.poll().is_none(), "taken once");
    }

    /// Rule 72: a load given up while its worker still finishes (with a result, here) neither
    /// stores the result nor asks the window to repaint. The repaint closure lives in the worker
    /// thread, so the channel it holds closes when the thread ends: a message on it is a repaint,
    /// a closed channel without one is none; nothing sleeps.
    #[test]
    fn a_load_given_up_asks_for_no_repaint() {
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let (repaint_tx, repaint_rx) = std::sync::mpsc::channel::<()>();
        let load = PlaybackLoad::start_with("given-up.csv".into(), move || repaint_tx.send(()).unwrap(), move |_| {
            go_rx.recv().unwrap();
            Ok(Playback::new("given-up.csv".into(), Vec::new()))
        });
        let slot = Arc::clone(&load.slot);
        drop(load);
        go_tx.send(()).unwrap();
        assert_eq!(repaint_rx.recv(), Err(std::sync::mpsc::RecvError), "the worker ended without asking for a repaint");
        assert!(slot.lock().unwrap().is_none(), "and kept no result");
    }

    /// Rule 72: picking another recording or closing the playback (dropping the load) tells the
    /// worker to give up, and its result never reaches the page; an error is the message the page
    /// showed before (the file's own error, "not a TMOP recording").
    #[test]
    fn a_recording_load_can_be_cancelled_and_reports_errors() {
        let (_tmp, path) = temp_recording("cancel", 100);
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let (seen_tx, seen_rx) = std::sync::mpsc::channel::<bool>();
        let repainted = Arc::new(AtomicBool::new(false));
        let r = Arc::clone(&repainted);
        let file = path.clone();
        let load = PlaybackLoad::start_with(path.clone(), move || r.store(true, Ordering::Relaxed), move |cancel| {
            go_rx.recv().unwrap();
            let cancelled = cancel.load(Ordering::Relaxed);
            seen_tx.send(cancelled).unwrap();
            let recs = recorder::load_until(&file, cancel)?;
            Ok(Playback::new(file, recs))
        });
        drop(load);
        go_tx.send(()).unwrap();
        assert!(seen_rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap(), "the worker sees the flag a drop sets");
        // The reader itself gives up with the flag set: no rows, no error text to show.
        let flag = AtomicBool::new(true);
        assert_eq!(recorder::load_until(&path, &flag), Err(recorder::LOAD_CANCELLED.to_string()));
        assert_eq!(recorder::load_until(&path, &AtomicBool::new(false)).map(|r| r.len()), Ok(100));
        // A file that is not a recording, and one that is not there: today's messages.
        let tmp = TempDir::new("load-bad");
        let bad = tmp.join("bad.csv");
        std::fs::write(&bad, "hello\n").unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let load = PlaybackLoad::start(bad.clone(), move || tx.send(()).unwrap());
        rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        assert_eq!(load.poll().unwrap().err().as_deref(), Some("not a TMOP recording"));
        let missing = std::env::temp_dir().join("tmop-load-missing-269.csv");
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let load = PlaybackLoad::start(missing.clone(), move || tx.send(()).unwrap());
        rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        let e = load.poll().unwrap().err().unwrap();
        assert_eq!(Some(e), recorder::load(&missing).err(), "the same error as a read on the click had");
    }

    /// A load whose worker waits for the returned sender before it reads `path`; its repaint sends
    /// on the first receiver, and the end of its work (given up or not) on the second.
    #[allow(clippy::type_complexity)]
    fn gated_load(path: &std::path::Path) -> (PlaybackLoad, std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Receiver<()>) {
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (end_tx, end_rx) = std::sync::mpsc::channel::<()>();
        let file = path.to_path_buf();
        let load = PlaybackLoad::start_with(path.to_path_buf(), move || { let _ = done_tx.send(()); }, move |cancel| {
            let _ = go_rx.recv();
            let recs = recorder::load_until(&file, cancel);
            let _ = end_tx.send(());
            Ok(Playback::new(file.clone(), recs?))
        });
        (load, go_tx, done_rx, end_rx)
    }

    /// Rule 72 in the page's state: a result is taken once and played back; picking another file
    /// while one is read gives the first up, and its result never shows, even when its worker
    /// finishes after the second one's; "Cancel" gives up the read and keeps what was shown before
    /// (the recording played back before), and only "Close playback" then closes that.
    #[test]
    fn a_stale_or_cancelled_load_never_replaces_what_is_shown() {
        let (_tmp_a, a) = temp_recording("stale-a", 10);
        let (_tmp_b, b) = temp_recording("stale-b", 20);
        let mut pro = crate::ui::pro_pages::ProState::default();
        assert!(pro.take_loaded().is_none(), "nothing is being read");
        // A playback is shown; reading another starts, then is cancelled: the first stays.
        pro.playback = Some(Playback::new(a.clone(), recorder::load(&a).unwrap()));
        let (load, go_a, _, _) = gated_load(&b);
        pro.loading = Some(load);
        assert!(pro.take_loaded().is_none(), "still being read");
        pro.close_or_cancel();
        assert!(pro.loading.is_none());
        assert_eq!(pro.playback.as_ref().map(|p| p.path.clone()), Some(a.clone()), "Cancel shows again what was there");
        drop(go_a);
        // Pick b, and before it is read pick a: b's worker finishes last, and is never shown.
        let (load_b, go_b, _, end_b) = gated_load(&b);
        pro.loading = Some(load_b);
        let (done_tx, done_a) = std::sync::mpsc::channel::<()>();
        pro.open_recording(a.clone(), move || { let _ = done_tx.send(()); });
        done_a.recv_timeout(std::time::Duration::from_secs(30)).expect("a is read");
        go_b.send(()).unwrap();
        end_b.recv_timeout(std::time::Duration::from_secs(30)).expect("b's worker is done too");
        assert_eq!(pro.take_loaded(), Some(Ok(())));
        assert_eq!(pro.playback.as_ref().map(|p| (p.path.clone(), p.recs.len())), Some((a.clone(), 10)));
        assert!(pro.take_loaded().is_none() && pro.loading.is_none(), "taken once");
        // "Close playback" closes it.
        pro.close_or_cancel();
        assert!(pro.playback.is_none());
    }

    /// Rule 72: a worker that panics leaves no "Loading" for ever: the page gets an error.
    #[test]
    fn a_load_that_panics_is_an_error() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let loading = Some(PlaybackLoad::start_with("x.csv".into(), move || tx.send(()).unwrap(), |_| panic!("a reader bug")));
        let mut pro = crate::ui::pro_pages::ProState { loading, ..Default::default() };
        rx.recv_timeout(std::time::Duration::from_secs(30)).expect("the window is asked to repaint");
        assert_eq!(pro.take_loaded(), Some(Err("could not read the recording".to_string())));
        assert!(pro.loading.is_none(), "the card is no longer \"Loading\"");
    }

    /// The civil date is the inverse of the day count `stamp_secs` uses.
    #[test]
    fn civil_dates_invert_the_day_count() {
        for stamp in ["1970-01-01 00:00:00", "2000-02-29 12:00:00", "2026-12-14 23:59:59", "2100-03-01 00:00:00"] {
            let secs = stamp_secs(stamp).unwrap();
            let (y, m, d) = civil_of(secs.div_euclid(86_400));
            assert_eq!(format!("{y:04}-{m:02}-{d:02}"), stamp[..10]);
        }
    }

    #[test]
    fn sample_interval_text() {
        assert_eq!(fmt_interval(Duration::from_millis(250)), "250 ms");
        assert_eq!(fmt_interval(Duration::from_secs(1)), "1 s");
        assert_eq!(fmt_interval(Duration::from_millis(1500)), "1.5 s");
    }
}
