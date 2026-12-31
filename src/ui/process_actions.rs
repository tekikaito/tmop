//! Process actions (end task, end tree, efficiency mode, priority) and their confirmation dialog.

use super::processes::{app_label, key_once};
use super::theme::{self, Palette};
use super::widgets::{self, Icon};
use super::{kit, App};
use crate::metrics::reading::Total;
use crate::process::{self, format_bytes, Action, Priority, ProcessRow, Signal};
use eframe::egui::{self, Color32};
use kit::DialogButton;

/// What a confirmation is about.
pub(super) enum Confirm {
    /// The process and everything below it (the root included).
    EndTree { members: Vec<ProcessRow> },
    EndTask,
    /// A signal that ends the process.
    Signal(Signal),
    Efficiency,
    Realtime,
    /// The OS refused the action (the question holds why); offer it again as root (pkexec).
    Elevate,
}

/// An action waiting for the user's answer to `question`.
pub(super) struct Pending {
    pub(super) action: Action,
    pub(super) row: ProcessRow,
    pub(super) question: String,
    pub(super) kind: Confirm,
    /// The processes (PID and start time) the user was shown for a process tree: the action ends no
    /// others, also not one the tree got while the dialog was open ([`shown_only`]).
    pub(super) only: Option<Vec<(u32, i64)>>,
}

/// `rows` without the processes the user was not shown; all of them with no list.
fn shown_only(rows: &[ProcessRow], only: Option<&[(u32, i64)]>) -> Vec<ProcessRow> {
    rows.iter().filter(|r| only.is_none_or(|o| o.contains(&(r.pid, r.create_time)))).cloned().collect()
}

/// How the user answered the dialog.
enum Answer {
    Cancel,
    /// Run the pending action.
    Confirm,
    /// End only the process itself instead of its tree.
    OnlyRoot,
}

/// The end-tree dialog's title: "End Foo and all **N processes**?", "**1 process**" for exactly one (#322).
fn end_tree_title(app: &str, n: usize) -> String {
    format!("End {app} and all **{}**?", widgets::counted(n as u64, "process", "processes"))
}

/// The end-tree dialog's red button: "End all N processes", "End all 1 process" (#322).
fn end_all_text(n: usize) -> String {
    format!("End all {}", widgets::counted(n as u64, "process", "processes"))
}

/// "Question? rest" into the title and the paragraph below it.
fn split_question(q: &str) -> (&str, &str) {
    match q.split_once("? ") {
        Some((a, b)) => (&q[..a.len() + 1], b),
        None => (q, ""),
    }
}

impl App {
    pub fn request(&mut self, action: Action, row: ProcessRow) {
        let question = match action {
            Action::EndTask => Some((format!("Force quit {} ({})? Unsaved data will be lost.", row.name, row.pid), Confirm::EndTask)),
            Action::EndTree => {
                let rows = self.snapshot().2;
                let pids = process::tree_of(&rows, row.pid);
                let members: Vec<ProcessRow> = pids.iter().filter_map(|p| rows.iter().find(|r| r.pid == *p)).cloned().collect();
                let members = if members.is_empty() { vec![row.clone()] } else { members };
                Some((format!("End the process tree of {} ({})? All descendant processes will also be asked to end.", row.name, row.pid), Confirm::EndTree { members }))
            }
            // The signals that end a process by default ask first, each with what it means.
            Action::Signal(s) => s.meaning().map(|m| (format!("Send {} to {} ({})? {m}", s.name(), row.name, row.pid), Confirm::Signal(s))),
            Action::Efficiency(true) if self.settings.general.confirm_efficiency_mode => {
                Some((format!("Turn on {} for {}? It lowers its priority and may make it less responsive.", process::efficiency_word().to_lowercase(), row.name), Confirm::Efficiency))
            }
            Action::SetPriority(Priority::Realtime) => Some(("Realtime priority can make the system unresponsive. Continue?".into(), Confirm::Realtime)),
            _ => None,
        };
        match question {
            Some((question, kind)) => {
                let only = match &kind {
                    Confirm::EndTree { members } => Some(members.iter().map(|m| (m.pid, m.create_time)).collect()),
                    _ => None,
                };
                self.pending = Some(Pending { action, row, question, kind, only });
            }
            None => self.execute(action, &row, None),
        }
    }

    /// Runs `action`; `only`: see [`Pending`].
    fn execute(&mut self, action: Action, row: &ProcessRow, only: Option<Vec<(u32, i64)>>) {
        let rows = shown_only(&self.snapshot().2, only.as_deref());
        self.status = match process::actions::run(action, row, &rows) {
            Ok(m) => m,
            Err(e) if process::elevated::offered(action, &e) => {
                let question = format!("{}: {e}", row.name);
                self.pending = Some(Pending { action, row: row.clone(), question: question.clone(), kind: Confirm::Elevate, only });
                question
            }
            Err(e) => format!("{}: {e}", row.name),
        };
        self.sampler.refresh();
    }

    /// Runs `action` as administrator on a worker thread (the system asks for the password); the
    /// outcome lands in the status line through [`App::poll_elevated`].
    fn execute_elevated(&mut self, ctx: &egui::Context, action: Action, row: ProcessRow, only: Option<Vec<(u32, i64)>>) {
        let rows = shown_only(&self.snapshot().2, only.as_deref());
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("tmop-elevated".into()).spawn(move || {
            let text = match process::elevated::run(action, &row, &rows) {
                Ok(m) => m,
                Err(e) => format!("{}: {e}", row.name),
            };
            let _ = tx.send(text);
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => {
                self.elevated_job = Some(rx);
                self.status = format!("Waiting for {} authorization\u{2026}", crate::platform::elevation_word());
            }
            Err(e) => self.status = format!("could not start the elevated action: {e}"),
        }
    }

    /// Picks up the result of [`App::execute_elevated`].
    fn poll_elevated(&mut self) {
        let Some(rx) = &self.elevated_job else { return };
        match rx.try_recv() {
            Ok(text) => {
                self.status = text;
                self.elevated_job = None;
                self.sampler.refresh();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.elevated_job = None,
        }
    }

    /// Writes a memory dump of `row` into the temp folder on a worker thread (it can take a while
    /// and several GB); [`App::dump_dialog`] reports where it went, or why it failed.
    pub(super) fn start_dump(&mut self, ctx: &egui::Context, row: &ProcessRow) {
        if self.dump_job.is_some() {
            self.status = "A memory dump is already being written".into();
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (pid, start, name, ctx) = (row.pid, row.create_time, row.name.clone(), ctx.clone());
        let spawned = std::thread::Builder::new().name("tmop-dump".into()).spawn({
            let name = name.clone();
            move || {
                let r = process::dump::create(pid, start, &name, &std::env::temp_dir());
                let _ = tx.send(r);
                ctx.request_repaint();
            }
        });
        match spawned {
            Ok(_) => {
                self.dump_job = Some((name.clone(), rx));
                self.status = format!("Writing a memory dump of {name}\u{2026}");
            }
            Err(e) => self.status = format!("{name}: could not start the dump: {e}"),
        }
    }

    /// Picks up the dump worker's result and shows a finished dump with a button to open its folder.
    pub(super) fn dump_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        if let Some((name, rx)) = &self.dump_job {
            match rx.try_recv() {
                Ok(Ok(path)) => {
                    self.status = format!("Memory dump of {name} saved to {}", path.display());
                    self.dump_done = Some((name.clone(), path));
                    self.dump_job = None;
                }
                Ok(Err(e)) => {
                    self.status = format!("{name}: {e}");
                    self.dump_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.status = format!("{name}: the dump stopped unexpectedly");
                    self.dump_job = None;
                }
            }
        }
        let Some((name, path)) = &self.dump_done else { return };
        let st = theme::status(pal);
        let mut answer = None;
        kit::dialog(ctx, "dump-done", |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            kit::dialog_header(ui, pal, Some((Icon::Check, st.ok)), &format!("Dump of **{name}** saved"), &format!("{}\n\nIt holds the whole memory of the process, so treat it as private.", path.display()));
            answer = kit::dialog_buttons(ui, pal, &[DialogButton::Secondary("Close"), DialogButton::Primary("Show in folder")]);
        });
        if answer.is_none() && key_once(ctx, egui::Key::Escape) {
            answer = Some(0);
        }
        match answer {
            Some(1) => {
                if let Err(e) = crate::platform::reveal(path) {
                    self.status = e.message(path);
                }
                self.dump_done = None;
            }
            Some(_) => self.dump_done = None,
            None => {}
        }
    }

    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        self.poll_elevated();
        let Some(p) = &self.pending else { return };
        let st = theme::status(pal);
        let logical = self.snapshot().0.cpu.logical_count;
        let mut answer = None;
        let row = &p.row;
        let app = app_label(row);
        // What ending frees, from the figures TMOP could read: a lower bound ("≥") when some
        // member has none, a dash when none has (#243, rules 46 and 47).
        let none = crate::metrics::reading::NONE_TEXT;
        let cpu_text = |t: Total| if t.value().is_some() { t.text(|pct| format!("{:.1}% CPU", self.shown_cpu(pct as f32, logical))) } else { format!("CPU {none}") };
        let mem_text = |t: Total| if t.value().is_some() { t.text(format_bytes) } else { format!("memory {none}") };
        kit::dialog(ctx, "confirm", |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            match &p.kind {
                Confirm::EndTree { members } => {
                    let n = members.len();
                    let mem: Total = members.iter().map(|m| Total::of(m.memory().value().map(|v| v as f64))).sum();
                    let cpu: Total = members.iter().map(|m| Total::of(m.cpu().value().map(f64::from))).sum();
                    let windows = members.iter().filter(|m| m.has_window).count();
                    let system = members.iter().filter(|m| process::is_system_account(m.user.as_deref())).count();
                    kit::dialog_header(
                        ui,
                        pal,
                        Some((Icon::Octagon, st.danger)),
                        &end_tree_title(&app, n),
                        &format!("Every {app} window closes at once. Unsaved data in those processes is lost."),
                    );
                    let frees = format!("{} \u{b7} {}", mem_text(mem), cpu_text(cpu));
                    let open = format!("{windows} window{}", if windows == 1 { "" } else { "s" });
                    let sys = if system == 0 { "None affected".to_string() } else { format!("{system} process{}", if system == 1 { "" } else { "es" }) };
                    kit::fact_box(ui, pal, &[("Frees about", &frees, Some(st.ok)), ("Open windows", &open, None), ("System processes", &sys, (system > 0).then_some(st.warn))]);
                    let only = format!("End only {} ({})", row.name, row.pid);
                    let all = end_all_text(n);
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Ghost("Cancel"), DialogButton::Secondary(&only), DialogButton::Danger(&all)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(1) => Some(Answer::OnlyRoot),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::EndTask => {
                    kit::dialog_header(
                        ui,
                        pal,
                        Some((Icon::Octagon, st.danger)),
                        &format!("End **{}**?", row.name),
                        &format!("{} (PID {}) is closed at once. Unsaved data in it is lost.", row.name, row.pid),
                    );
                    let frees = format!("{} \u{b7} {}", mem_text(Total::of(row.memory().value().map(|v| v as f64))), cpu_text(Total::of(row.cpu().value().map(f64::from))));
                    kit::fact_box(ui, pal, &[("Frees about", &frees, Some(st.ok))]);
                    let end = format!("End {}", row.name);
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Ghost("Cancel"), DialogButton::Danger(&end)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::Signal(s) => {
                    let title = format!("Send {} to **{}** (PID {})?", s.name(), row.name, row.pid);
                    kit::dialog_header(ui, pal, Some((Icon::Octagon, st.danger)), &title, s.meaning().unwrap_or_default());
                    let send = format!("Send {}", s.name());
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Ghost("Cancel"), DialogButton::Danger(&send)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::Elevate => {
                    let retry = format!("Retry as {}", crate::platform::elevation_word());
                    kit::dialog_header(
                        ui,
                        pal,
                        Some((Icon::Shield, st.warn)),
                        &format!("**{}** needs {} rights", row.name, crate::platform::elevation_word()),
                        &format!("{}. {retry} asks for a password (pkexec) and runs only this one action.", p.question),
                    );
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Secondary("Cancel"), DialogButton::Primary(&retry)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::Efficiency | Confirm::Realtime => {
                    let (title, body) = split_question(&p.question);
                    let warn: Color32 = st.warn;
                    kit::dialog_header(ui, pal, Some((Icon::Alert, warn)), title, body);
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Secondary("Cancel"), DialogButton::Primary("Continue")]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
            }
        });
        if answer.is_none() {
            if key_once(ctx, egui::Key::Escape) {
                answer = Some(Answer::Cancel);
            } else if key_once(ctx, egui::Key::Enter) {
                answer = Some(Answer::Confirm);
            }
        }
        if let Some(a) = answer {
            let p = self.pending.take().expect("pending");
            match a {
                Answer::Cancel => {}
                Answer::Confirm if matches!(p.kind, Confirm::Elevate) => self.execute_elevated(ctx, p.action, p.row, p.only),
                Answer::Confirm => self.execute(p.action, &p.row, p.only),
                Answer::OnlyRoot => self.execute(Action::EndTask, &p.row, None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end-tree dialog's counts (#322): one is singular, 0 and 2 plural.
    #[test]
    fn end_tree_counts_words() {
        assert_eq!([0, 1, 2].map(|n| end_tree_title("Foo", n)), ["End Foo and all **0 processes**?", "End Foo and all **1 process**?", "End Foo and all **2 processes**?"]);
        assert_eq!([0, 1, 2].map(end_all_text), ["End all 0 processes", "End all 1 process", "End all 2 processes"]);
    }

    /// A child the tree got while the dialog was open is not ended with it, nor a new process with
    /// the PID of one that has exited.
    #[test]
    fn only_what_the_dialog_showed_is_ended() {
        let row = |pid, parent_pid, create_time| ProcessRow { pid, parent_pid, create_time, ..Default::default() };
        let shown = [(900_001, 10), (900_002, 20), (900_003, 30)];
        let now = [row(900_001, 0, 10), row(900_002, 900_001, 20), row(900_003, 900_001, 99), row(900_004, 900_002, 40)];
        assert_eq!(process::tree_of(&now, 900_001).len(), 4);
        assert_eq!(process::tree_of(&shown_only(&now, Some(&shown)), 900_001), [900_002, 900_001]);
        assert_eq!(shown_only(&now, None).len(), 4);
    }

    #[test]
    fn questions_split_into_title_and_body() {
        assert_eq!(split_question("Turn on efficiency mode for x? It lowers its priority."), ("Turn on efficiency mode for x?", "It lowers its priority."));
        assert_eq!(split_question("Realtime priority can make the system unresponsive. Continue?"), ("Realtime priority can make the system unresponsive. Continue?", ""));
    }
}
