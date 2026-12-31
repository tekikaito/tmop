//! Process actions (end task, end tree, efficiency mode, priority) and their confirmation dialog.

use crate::i18n::Piece;
use super::processes::{app_label, efficiency_name, key_once, priority_name};
use crate::i18n::Lang;
use crate::platform::outside::ShowError;
use crate::process::{ActionError, Done};
use crate::{tr, tr_pieces};
use super::theme::{self, Palette};
use super::widgets::Icon;
use super::{kit, App};
use crate::metrics::reading::Total;
use crate::process::actions::{self, Sys};
use crate::process::{self, format_bytes, Action, Priority, ProcCaps, ProcessRow, Signal};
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
    /// The OS refused the action, for this reason; offer it again as root (pkexec).
    Elevate(ActionError),
}

/// An action and what it acts on.
pub(super) struct Job {
    pub(super) action: Action,
    pub(super) row: ProcessRow,
    /// The processes (PID and start time) [`Action::EndTree`] ends, children first: the ones the
    /// dialog counted. It ends no others, also not one the tree got while the dialog was open, and
    /// goes on without those that have exited since.
    only: Vec<(u32, i64)>,
}

impl Job {
    fn one(action: Action, row: ProcessRow) -> Self {
        Self { action, row, only: Vec::new() }
    }

    fn run(&self, sys: &impl Sys, caps: &ProcCaps, rows: &[ProcessRow]) -> Result<Done, ActionError> {
        match self.action {
            Action::EndTree => actions::end_listed(sys, &self.only, rows),
            action => actions::run_with(sys, caps, action, &self.row, rows),
        }
    }

    /// The same as administrator (Linux).
    fn run_elevated(&self, rows: &[ProcessRow]) -> Result<Done, ActionError> {
        process::elevated::run(self.action, &self.row, &actions::still_there(&self.only, rows)).map_err(ActionError::from)
    }
}

/// A job waiting for the user's answer.
pub(super) struct Pending {
    pub(super) job: Job,
    pub(super) kind: Confirm,
}

/// The job for `action` on `row`, and what to ask before it, if anything.
fn ask(action: Action, row: ProcessRow, rows: &[ProcessRow], confirm_efficiency: bool) -> (Job, Option<Confirm>) {
    let mut job = Job::one(action, row);
    let row = &job.row;
    let kind = match action {
        Action::EndTask => Some(Confirm::EndTask),
        Action::EndTree => {
            let pids = process::tree_of(rows, row.pid);
            let members: Vec<ProcessRow> = pids.iter().filter_map(|p| rows.iter().find(|r| r.pid == *p)).cloned().collect();
            let members = if members.is_empty() { vec![row.clone()] } else { members };
            job.only = members.iter().map(|m| (m.pid, m.create_time)).collect();
            Some(Confirm::EndTree { members })
        }
        // The signals that end a process by default ask first, each with what it means.
        Action::Signal(s) => s.meaning().map(|_| Confirm::Signal(s)),
        Action::Efficiency(true) if confirm_efficiency => Some(Confirm::Efficiency),
        Action::SetPriority(Priority::Realtime) => Some(Confirm::Realtime),
        _ => None,
    };
    (job, kind)
}

/// How the user answered the dialog.
enum Answer {
    Cancel,
    /// Run the pending action.
    Confirm,
    /// End only the process itself instead of its tree.
    OnlyRoot,
}

/// The end-tree dialog's title: "End Foo and all N processes?", "1 process" for exactly one (#322); the count is highlighted.
fn end_tree_title(lang: Lang, app: &str, n: usize) -> Vec<Piece> {
    tr_pieces!(lang, end_tree_question, app = app, n = n as u64)
}

/// The end-tree dialog's red button: "End all N processes", "End all 1 process" (#322).
fn end_all_text(lang: Lang, n: usize) -> String {
    tr!(lang, end_all, n = n as u64)
}

/// The rights an action or a program can need: "administrator", or "root".
pub(super) fn elevation_name(lang: Lang) -> &'static str {
    match crate::platform::OS {
        crate::platform::Os::Windows => tr!(lang, rights_administrator),
        _ => tr!(lang, rights_root),
    }
}

/// The question before efficiency mode is turned on, by its name on this system.
fn efficiency_question(lang: Lang, name: &str) -> String {
    match crate::platform::OS {
        crate::platform::Os::Linux => tr!(lang, idle_priority_question, name = name),
        crate::platform::Os::MacOs => tr!(lang, background_priority_question, name = name),
        _ => tr!(lang, efficiency_mode_question, name = name),
    }
}

/// What the status line says of an action that was done.
fn done_text(lang: Lang, action: Action, row: &ProcessRow, done: Done, as_root: bool) -> String {
    let (name, pid) = (row.name.as_str(), row.pid.to_string());
    let n = match done {
        Done::StillRunning { .. } if matches!(action, Action::EndTask) => return tr!(lang, root_still_running, name = name, pid = pid),
        Done::StillRunning { asked, left } => return tr!(lang, root_tree_still_running, left = left.to_string(), n = asked as u64),
        Done::All(n) => n as u64,
    };
    match (action, as_root) {
        (Action::EndTask, false) => tr!(lang, done_ended, name = name, pid = pid),
        (Action::EndTask, true) => tr!(lang, root_ended, name = name, pid = pid),
        (Action::EndTree, false) => tr!(lang, done_ended_tree, n = n),
        (Action::EndTree, true) => tr!(lang, root_ended_tree, n = n),
        (Action::Suspend, false) => tr!(lang, done_suspended, name = name),
        (Action::Suspend, true) => tr!(lang, root_suspended, name = name),
        (Action::Resume, false) => tr!(lang, done_resumed, name = name),
        (Action::Resume, true) => tr!(lang, root_resumed, name = name),
        (Action::SetPriority(p), false) => tr!(lang, done_priority, name = name, priority = priority_name(lang, p)),
        (Action::SetPriority(p), true) => tr!(lang, root_priority, name = name, priority = priority_name(lang, p)),
        (Action::Efficiency(true), _) => tr!(lang, done_mode_on, mode = efficiency_name(lang), name = name),
        (Action::Efficiency(false), false) => tr!(lang, done_mode_off, mode = efficiency_name(lang), name = name),
        (Action::Efficiency(false), true) => tr!(lang, root_mode_off, mode = efficiency_name(lang), name = name),
        (Action::Signal(s), false) => tr!(lang, done_signal, signal = s.name(), name = name, pid = pid),
        (Action::Signal(s), true) => tr!(lang, root_signal, signal = s.name(), name = name, pid = pid),
        (Action::OpenFileLocation | Action::Properties, _) => String::new(),
    }
}

/// What the question before `signal` says it means (`Signal::meaning`).
fn signal_meaning(lang: Lang, signal: Signal) -> &'static str {
    match signal {
        Signal::Term => tr!(lang, signal_term_warning),
        Signal::Kill => tr!(lang, signal_kill_warning),
        Signal::Int => tr!(lang, signal_int_warning),
        Signal::Hup => tr!(lang, signal_hup_warning),
        Signal::Quit => tr!(lang, signal_quit_warning),
        // Sent without a question.
        Signal::Usr1 | Signal::Usr2 | Signal::Stop | Signal::Cont => "",
    }
}

/// Why the file or folder at `path` was not shown (rule 239).
pub(super) fn not_shown(lang: Lang, e: &ShowError, path: &std::path::Path) -> String {
    match e {
        ShowError::Missing(path) => tr!(lang, nothing_at, path = path.display().to_string()),
        ShowError::Failed(e) => tr!(lang, folder_not_opened, path = path.display().to_string(), error = e.as_str()),
    }
}

/// Why an action was not done. What the system said stays English.
fn refusal(lang: Lang, e: &ActionError) -> String {
    match e {
        ActionError::NotAvailable => tr!(lang, refused_not_available, system = crate::platform::os_name()),
        ActionError::EndsTmop => tr!(lang, refused_ends_tmop).into(),
        ActionError::Exited { all: false } => tr!(lang, refused_exited).into(),
        ActionError::Exited { all: true } => tr!(lang, refused_all_exited).into(),
        ActionError::SignalsTmop(s) => tr!(lang, refused_signals_tmop, signal = s.name()),
        ActionError::NoPath => tr!(lang, refused_no_path).into(),
        ActionError::Denied => tr!(lang, access_denied).into(),
        ActionError::Missing(path) => tr!(lang, nothing_at, path = path.as_str()),
        ActionError::Each(failed) => {
            let of = |(pid, e): &(u32, ActionError)| match e {
                ActionError::System(e) => format!("{pid}: {e}"),
                e => format!("{pid}: {}", refusal(lang, e)),
            };
            tr!(lang, refused_system, error = failed.iter().map(of).collect::<Vec<_>>().join("; "))
        }
        ActionError::System(e) => tr!(lang, refused_system, error = e.as_str()),
    }
}

impl App {
    pub fn request(&mut self, action: Action, row: ProcessRow) {
        let confirm_efficiency = self.settings.general.confirm_efficiency_mode;
        match ask(action, row, &self.snapshot().2, confirm_efficiency) {
            (job, Some(kind)) => self.pending = Some(Pending { job, kind }),
            (job, None) => self.execute(job),
        }
    }

    fn execute(&mut self, job: Job) {
        let lang = self.lang();
        let done = job.run(&actions::Native, &process::caps(), &self.snapshot().2);
        self.status = match done {
            Ok(done) => done_text(lang, job.action, &job.row, done, false),
            Err(e) => {
                let said = format!("{}: {}", job.row.name, refusal(lang, &e));
                if process::elevated::offered(job.action, &e.to_string()) {
                    self.pending = Some(Pending { job, kind: Confirm::Elevate(e) });
                }
                said
            }
        };
        self.sampler.refresh();
    }

    /// Runs `job` as administrator on a worker thread (the system asks for the password); the
    /// outcome lands in the status line through [`App::poll_elevated`].
    fn execute_elevated(&mut self, ctx: &egui::Context, job: Job) {
        let (rows, lang) = (self.snapshot().2, self.lang());
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("tmop-elevated".into()).spawn(move || {
            let text = match job.run_elevated(&rows) {
                Ok(done) => done_text(lang, job.action, &job.row, done, true),
                Err(e) => format!("{}: {}", job.row.name, refusal(lang, &e)),
            };
            let _ = tx.send(text);
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => {
                self.elevated_job = Some(rx);
                self.status = tr!(lang, elevated_waiting, who = elevation_name(lang));
            }
            Err(e) => self.status = tr!(lang, elevated_not_started, error = e.to_string()),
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
        let lang = self.lang();
        if self.dump_job.is_some() {
            self.status = tr!(lang, dump_already).into();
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
                self.status = tr!(lang, dump_writing, name = name.to_string());
            }
            Err(e) => self.status = tr!(lang, dump_not_started, name = name.to_string(), error = e.to_string()),
        }
    }

    /// Shows the dialog of a finished dump; the tests draw it.
    #[doc(hidden)]
    pub fn show_dump_done(&mut self, name: String, path: std::path::PathBuf) {
        self.dump_done = Some((name, path));
    }

    /// Offers `action` again with more rights after a refusal, as Linux does; the tests draw it.
    #[doc(hidden)]
    pub fn show_elevation(&mut self, action: Action, row: ProcessRow, why: ActionError) {
        self.pending = Some(Pending { job: Job::one(action, row), kind: Confirm::Elevate(why) });
    }

    /// Picks up the dump worker's result and shows a finished dump with a button to open its folder.
    pub(super) fn dump_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        let lang = self.lang();
        if let Some((name, rx)) = &self.dump_job {
            match rx.try_recv() {
                Ok(Ok(path)) => {
                    self.status = tr!(lang, dump_saved, name = name.to_string(), path = path.display().to_string());
                    self.dump_done = Some((name.clone(), path));
                    self.dump_job = None;
                }
                Ok(Err(e)) => {
                    self.status = format!("{name}: {}", tr!(lang, refused_system, error = e));
                    self.dump_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.status = tr!(lang, dump_stopped, name = name.to_string());
                    self.dump_job = None;
                }
            }
        }
        let Some((name, path)) = &self.dump_done else { return };
        let st = theme::status(pal);
        let mut answer = None;
        kit::dialog(ctx, "dump-done", |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            kit::dialog_header(ui, pal, Some((Icon::Check, st.ok)), &tr_pieces!(lang, dump_saved_title, name = name.as_str()), &format!("{}\n\n{}", path.display(), tr!(lang, dump_private_warning)));
            answer = kit::dialog_buttons(ui, pal, &[DialogButton::Secondary(tr!(lang, close)), DialogButton::Primary(tr!(lang, show_in_folder))]);
        });
        if answer.is_none() && key_once(ctx, egui::Key::Escape) {
            answer = Some(0);
        }
        match answer {
            Some(1) => {
                if let Err(e) = crate::platform::reveal(path) {
                    self.status = not_shown(lang, &e, path);
                }
                self.dump_done = None;
            }
            Some(_) => self.dump_done = None,
            None => {}
        }
    }

    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context, pal: &Palette) {
        self.poll_elevated();
        let lang = self.lang();
        let Some(p) = &self.pending else { return };
        let st = theme::status(pal);
        let logical = self.snapshot().0.cpu.logical_count;
        let mut answer = None;
        let row = &p.job.row;
        let app = app_label(row);
        // What ending frees, from the figures TMOP could read: a lower bound ("≥") when some
        // member has none, a dash when none has (#243, rules 46 and 47).
        let none = crate::metrics::reading::NONE_TEXT;
        let cpu_text = |t: Total| if t.value().is_some() { t.text(|pct| format!("{:.1}% CPU", self.shown_cpu(pct as f32, logical))) } else { format!("CPU {none}") };
        let mem_text = |t: Total| if t.value().is_some() { t.text(format_bytes) } else { tr!(lang, selection_no_memory, none = none) };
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
                        &end_tree_title(lang, &app, n),
                        &tr!(lang, end_tree_warning, app = app.as_str()),
                    );
                    let frees = format!("{} \u{b7} {}", mem_text(mem), cpu_text(cpu));
                    let open = tr!(lang, window_count, n = windows as u64);
                    let sys = if system == 0 { tr!(lang, none_affected).to_string() } else { tr!(lang, processes, n = system as u64) };
                    kit::fact_box(ui, pal, &[(tr!(lang, frees_about), &frees, Some(st.ok)), (tr!(lang, open_windows), &open, None), (tr!(lang, system_processes), &sys, (system > 0).then_some(st.warn))]);
                    let only = tr!(lang, end_only, name = row.name.as_str(), pid = row.pid.to_string());
                    let all = end_all_text(lang, n);
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Ghost(tr!(lang, cancel)), DialogButton::Secondary(&only), DialogButton::Danger(&all)]) {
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
                        &tr_pieces!(lang, end_task_question, name = row.name.as_str()),
                        &tr!(lang, end_task_warning, name = row.name.as_str(), pid = row.pid.to_string()),
                    );
                    let frees = format!("{} \u{b7} {}", mem_text(Total::of(row.memory().value().map(|v| v as f64))), cpu_text(Total::of(row.cpu().value().map(f64::from))));
                    kit::fact_box(ui, pal, &[(tr!(lang, frees_about), &frees, Some(st.ok))]);
                    let end = tr!(lang, end_process, name = row.name.as_str());
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Ghost(tr!(lang, cancel)), DialogButton::Danger(&end)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::Signal(s) => {
                    let title = tr_pieces!(lang, send_signal_question, signal = s.name(), name = row.name.as_str(), pid = row.pid.to_string());
                    kit::dialog_header(ui, pal, Some((Icon::Octagon, st.danger)), &title, signal_meaning(lang, *s));
                    let send = tr!(lang, send_this_signal, signal = s.name());
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Ghost(tr!(lang, cancel)), DialogButton::Danger(&send)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::Elevate(why) => {
                    let retry = tr!(lang, retry_as, who = elevation_name(lang));
                    kit::dialog_header(
                        ui,
                        pal,
                        Some((Icon::Shield, st.warn)),
                        &tr_pieces!(lang, needs_rights, name = row.name.as_str(), who = elevation_name(lang)),
                        &tr!(lang, retry_as_hint, reason = format!("{}: {}", row.name, refusal(lang, why)), button = retry.as_str()),
                    );
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Secondary(tr!(lang, cancel)), DialogButton::Primary(&retry)]) {
                        Some(0) => Some(Answer::Cancel),
                        Some(_) => Some(Answer::Confirm),
                        None => None,
                    };
                }
                Confirm::Efficiency | Confirm::Realtime => {
                    let (title, body) = if matches!(p.kind, Confirm::Efficiency) { (efficiency_question(lang, &row.name), tr!(lang, efficiency_warning)) } else { (tr!(lang, realtime_question).into(), "") };
                    let warn: Color32 = st.warn;
                    kit::dialog_header(ui, pal, Some((Icon::Alert, warn)), &[Piece::words(title)], body);
                    answer = match kit::dialog_buttons(ui, pal, &[DialogButton::Secondary(tr!(lang, cancel)), DialogButton::Primary(tr!(lang, continue_))]) {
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
                Answer::Confirm if matches!(p.kind, Confirm::Elevate(_)) => self.execute_elevated(ctx, p.job),
                Answer::Confirm => self.execute(p.job),
                Answer::OnlyRoot => self.execute(Job::one(Action::EndTask, p.job.row)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::with_mark;
    use crate::process::fake::FakeSys;

    /// The end-tree dialog's counts (#322): one is singular, 0 and 2 plural.
    #[test]
    fn end_tree_counts_words() {
        assert_eq!([0, 1, 2].map(|n| with_mark(end_tree_title(Lang::En, "Foo*", n))), ["0 processes", "1 process", "2 processes"].map(|c| (format!("End Foo* and all {c}?"), c.to_string())));
        assert_eq!([0, 1, 2].map(|n| end_all_text(Lang::En, n)), ["End all 0 processes", "End all 1 process", "End all 2 processes"]);
    }

    /// "End all" ends the processes the dialog counted and still finds, whatever has become of the
    /// tree: no child that came while it was open, no new process with a PID of one that is gone,
    /// and also those below a process that has exited.
    #[test]
    fn end_all_ends_what_the_dialog_counted() {
        let row = |pid, parent_pid, create_time| ProcessRow { pid, parent_pid, create_time, name: "a.made".into(), ..Default::default() };
        let before = [row(900_001, 7, 10), row(900_002, 900_001, 20), row(900_003, 900_002, 30), row(900_004, 900_001, 40)];
        let run = |now: &[ProcessRow]| {
            let (job, asked) = ask(Action::EndTree, before[0].clone(), &before, false);
            assert!(matches!(asked, Some(Confirm::EndTree { members }) if members.len() == 4));
            let sys = FakeSys::default();
            let said = job.run(&sys, &process::caps(), now);
            let elevated: Vec<u32> = actions::still_there(&job.only, now).iter().map(|r| r.pid).collect();
            assert_eq!(elevated.len(), sys.calls().len());
            (said, sys.calls())
        };
        let all = ["terminate 900003@30", "terminate 900002@20", "terminate 900004@40", "terminate 900001@10"];
        assert_eq!(run(&before), (Ok(Done::All(4)), all.map(String::from).to_vec()));
        // The root has exited, then one in the middle.
        assert_eq!(run(&before[1..]), (Ok(Done::All(3)), all[..3].iter().map(|s| s.to_string()).collect()));
        let now = [before[0].clone(), before[2].clone(), before[3].clone()];
        assert_eq!(run(&now), (Ok(Done::All(3)), vec![all[0].into(), all[2].into(), all[3].into()]));
        // One came, and one PID is another process now.
        let now = [before[0].clone(), row(900_002, 900_001, 99), row(900_005, 900_001, 50)];
        assert_eq!(run(&now), (Ok(Done::All(1)), vec![all[3].into()]));
        assert_eq!(run(&[row(900_005, 7, 50)]), (Err(ActionError::Exited { all: true }), vec![]));
        // A refusal is said, and the others are still asked.
        let (job, _) = ask(Action::EndTree, before[0].clone(), &before, false);
        let sys = FakeSys { fail: vec![900_002], ..Default::default() };
        assert_eq!(job.run(&sys, &process::caps(), &before), Err(ActionError::Each(vec![(900_002, ActionError::Denied)])));
        assert_eq!(sys.calls().len(), 4);
    }

    fn a_row() -> ProcessRow {
        ProcessRow { pid: 42, name: "a.exe".into(), ..Default::default() }
    }

    /// The status line names what was done, to what, and whether it was done as root.
    #[test]
    fn what_was_done_in_words() {
        let said = |a, n, root| done_text(Lang::En, a, &a_row(), Done::All(n), root);
        assert_eq!((said(Action::EndTask, 1, false), said(Action::EndTask, 1, true)), ("Ended a.exe (42)".into(), "Ended a.exe (42) as root".into()));
        assert_eq!((said(Action::EndTree, 3, false), said(Action::EndTree, 1, true)), ("Ended 3 process(es)".into(), "Ended 1 process(es) as root".into()));
        assert_eq!((said(Action::Suspend, 1, false), said(Action::Resume, 1, true)), ("Suspended a.exe".into(), "Resumed a.exe as root".into()));
        assert_eq!((said(Action::Resume, 1, false), said(Action::Suspend, 1, true)), ("Resumed a.exe".into(), "Suspended a.exe as root".into()));
        assert_eq!((said(Action::SetPriority(Priority::High), 1, false), said(Action::SetPriority(Priority::Idle), 1, true)), ("a.exe priority: High".into(), "a.exe priority: Low (as root)".into()));
        let mode = process::efficiency_word();
        assert_eq!((said(Action::Efficiency(true), 1, false), said(Action::Efficiency(false), 1, false), said(Action::Efficiency(false), 1, true)), (format!("{mode} on for a.exe"), format!("{mode} off for a.exe"), format!("{mode} off for a.exe (as root)")));
        assert_eq!((said(Action::Signal(Signal::Hup), 1, false), said(Action::Signal(Signal::Hup), 1, true)), ("Sent SIGHUP to a.exe (42)".into(), "Sent SIGHUP to a.exe (42) as root".into()));
        assert_eq!(said(Action::Properties, 1, false), "");
        let left = |a| done_text(Lang::En, a, &a_row(), Done::StillRunning { asked: 3, left: 2 }, true);
        assert_eq!(left(Action::EndTask), "Asked a.exe (42) to end as root; it is still running (stopped, or it ignores the request)");
        assert_eq!(left(Action::EndTree), "Asked 3 process(es) to end as root; 2 still running (stopped, or ignoring the request)");
    }

    /// A refusal has the words of the code in English. In German, what the system said follows a German word.
    #[test]
    fn refusals_in_words() {
        for e in [ActionError::NotAvailable, ActionError::EndsTmop, ActionError::Exited { all: false }, ActionError::Exited { all: true }, ActionError::SignalsTmop(Signal::Term), ActionError::NoPath, ActionError::Missing("made/up".into()), ActionError::Denied, ActionError::System("code 5".into())] {
            assert_eq!(refusal(Lang::En, &e), e.to_string());
            assert_ne!(refusal(Lang::De, &e), e.to_string());
        }
        assert_eq!(refusal(Lang::De, &ActionError::System("code 5".into())), "Fehler: code 5");
        // Of several processes: TMOP's own reasons are in the language, the system's stay.
        let each = ActionError::Each(vec![(900_001, ActionError::Denied), (900_002, ActionError::EndsTmop), (900_003, ActionError::System("code 5".into()))]);
        assert_eq!(each.to_string(), "900001: Access denied; 900002: refusing to terminate TMOP itself; 900003: code 5");
        assert_eq!(refusal(Lang::En, &each), each.to_string());
        assert_eq!(refusal(Lang::De, &each), format!("Fehler: 900001: {}; 900002: {}; 900003: code 5", tr!(Lang::De, access_denied), tr!(Lang::De, refused_ends_tmop)));
        assert_eq!(ActionError::from(process::ACCESS_DENIED.to_string()), ActionError::Denied);
    }

    /// The words for a signal and for a path that is gone are those of the code in English, and others in German.
    #[test]
    fn signals_and_missing_files_in_words() {
        for s in Signal::ALL {
            assert_eq!(signal_meaning(Lang::En, s), s.meaning().unwrap_or_default());
            assert_eq!(signal_meaning(Lang::De, s) == signal_meaning(Lang::En, s), s.meaning().is_none(), "{}", s.name());
        }
        let path = std::path::Path::new("made/up");
        for e in [ShowError::Missing(path.into()), ShowError::Failed("made up".into())] {
            assert_eq!(not_shown(Lang::En, &e, path), e.message(path));
            assert_ne!(not_shown(Lang::De, &e, path), e.message(path));
        }
    }

    /// The question names the mode as this system calls it.
    #[test]
    fn the_question_names_the_mode() {
        assert_eq!(efficiency_question(Lang::En, "a.exe"), format!("Turn on {} for a.exe?", process::efficiency_word().to_lowercase()));
        assert_eq!(elevation_name(Lang::En), crate::platform::elevation_word());
    }
}
