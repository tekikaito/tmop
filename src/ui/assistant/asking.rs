//! The state of the two panels in which a page asks the model (rules 208 to 213). A panel has one thread, which makes the
//! request, waits for *Send* with it, and sends it ([`ask::run`]). There is at most one request at a time in the whole
//! program, that of the test included. No panel and no thread exists while the assistant is off.

use super::words::Running;
use super::*;
use crate::assistant::ask::{self, Checked, Kind, Sheet, Span, Stop, Subject, World};
use crate::snapshot::{Identity, Unreadable};
use crate::tools::live::Live;
use crate::tools::presence::Disk;
use crate::tools::Data;
use std::sync::mpsc::Sender;

type OpenDisk = Arc<dyn Fn(&Path, &Cancel) -> Box<dyn Disk> + Send + Sync>;

/// What a panel reads of this PC besides what the page has. A test has made-up ones.
#[derive(Clone)]
pub(super) struct Pc {
    pub identity: Arc<dyn Fn() -> Result<Identity, Unreadable> + Send + Sync>,
    pub disk: OpenDisk,
    pub now: fn() -> i64,
    /// The assistant's section of the settings file as it is now; `None` when the file cannot be read.
    pub file: Arc<dyn Fn() -> Option<Assistant> + Send + Sync>,
}

/// The section `assistant` of the file at `path`.
pub(super) fn in_file(path: &Path) -> Option<Assistant> {
    settings::peek(path).ok().flatten().map(|s| s.assistant)
}

/// Whether what `file` says forbids or changes what was prepared with `settings`: off, or another address, model or level.
fn overtaken(settings: &Assistant, file: &Assistant) -> bool {
    let address = |a: &Assistant| if let Effective::On(address) = a.effective() { Some(address.clone()) } else { None };
    address(settings) != address(file) || settings.model != file.model || settings.privacy != file.privacy
}

impl Pc {
    pub(super) fn this() -> Pc {
        Pc { identity: Arc::new(Identity::current), disk: Arc::new(|root, cancel| Live.disk(root, cancel)), now: crate::findings::now_secs, file: Arc::new(|| in_file(&settings::default_path())) }
    }
}

/// Why a panel has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stopped {
    Why(Stop),
    /// The settings or the key were changed before *Send*, so what was prepared is not what would be sent now.
    SettingsChanged,
    /// The page has another list than the one that was prepared.
    ListChanged,
    /// Another address or model was set while the request ran.
    Moved,
    Cancelled,
    /// The thread ended without a word.
    Lost,
}

/// Why *Send* cannot be pressed now. The panel has the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotNow {
    PageReads,
    NothingReady,
    Testing,
    KeyStoreBusy,
    Running(Running),
}

pub enum Stage {
    /// Waits for the key store. `looked`: this panel has asked for it to be opened.
    Opening { subject: Option<Subject>, looked: bool },
    Preparing,
    /// The person can look at it and press *Send*, or there is nothing to send.
    Ready(Arc<Sheet>),
    Asking { sheet: Arc<Sheet>, since: Instant },
    Answered { sheet: Arc<Sheet>, checked: Box<Checked>, took: Duration },
    /// With the sheet when something was sent.
    Stopped { sheet: Option<Arc<Sheet>>, why: Stopped },
}

enum Told {
    Ready(Arc<Sheet>),
    Done(Result<Checked, Stop>),
}

pub struct Panel {
    pub kind: Kind,
    pub span: Span,
    /// The settings it was made with. What it says of the address and the model is from here.
    pub settings: Assistant,
    /// Which list of the page it is about.
    version: u64,
    pub stage: Stage,
    /// It is drawn in place of the page's list.
    shown: bool,
    /// *What is sent?* is open.
    pub open: bool,
    cancel: Cancel,
    told: Option<Receiver<Told>>,
    /// *Send*. The thread ends without sending when this is dropped.
    go: Option<Sender<()>>,
}

impl Panel {
    pub fn cancelling(&self) -> bool {
        matches!(self.stage, Stage::Asking { .. }) && self.cancel.is_cancelled()
    }

    fn asking(&self) -> bool {
        matches!(self.stage, Stage::Asking { .. })
    }

    /// Before *Send*, with something that could still be sent.
    fn waiting(&self) -> bool {
        matches!(self.stage, Stage::Opening { .. } | Stage::Preparing | Stage::Ready(_))
    }

    /// The page has the list this one is about.
    pub fn is_of(&self, version: u64) -> bool {
        self.version == version
    }

    /// Ends what it does and says why. A request that runs is cancelled; its end is waited for in the receiver that comes
    /// back, and what it brings is dropped.
    fn stop(&mut self, why: Stopped) -> Option<Receiver<Told>> {
        self.cancel.cancel();
        self.go = None;
        let told = self.told.take();
        let (asked, sheet) = match std::mem::replace(&mut self.stage, Stage::Preparing) {
            Stage::Asking { sheet, .. } => (true, Some(sheet)),
            _ => (false, None),
        };
        self.stage = Stage::Stopped { sheet, why };
        told.filter(|_| asked)
    }

    fn told(&mut self, told: Told) {
        let result = match told {
            Told::Ready(sheet) => {
                if matches!(self.stage, Stage::Preparing) {
                    self.stage = Stage::Ready(sheet);
                }
                return;
            }
            Told::Done(result) => result,
        };
        (self.told, self.go) = (None, None);
        self.stage = match std::mem::replace(&mut self.stage, Stage::Preparing) {
            // There was nothing to send, and the sheet says why.
            Stage::Ready(sheet) => Stage::Ready(sheet),
            Stage::Asking { sheet, since } => match result {
                _ if self.cancel.is_cancelled() => Stage::Stopped { sheet: Some(sheet), why: Stopped::Cancelled },
                Err(Stop::Cancelled) => Stage::Stopped { sheet: Some(sheet), why: Stopped::Cancelled },
                Ok(checked) => Stage::Answered { sheet, checked: Box::new(checked), took: since.elapsed() },
                Err(why) => Stage::Stopped { sheet: Some(sheet), why: Stopped::Why(why) },
            },
            _ => Stage::Stopped { sheet: None, why: result.err().map_or(Stopped::Lost, Stopped::Why) },
        };
    }

    /// Takes in what its thread has told.
    fn poll(&mut self) {
        while let Some(told) = self.told.as_ref().map(Receiver::try_recv) {
            match told {
                Ok(told) => self.told(told),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stop(Stopped::Lost);
                }
            }
        }
    }
}

/// Its own words only: no text of the PC, of the model or of the request.
impl fmt::Debug for Panel {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let stage = match &self.stage {
            Stage::Opening { .. } => "opening",
            Stage::Preparing => "preparing",
            Stage::Ready(_) => "ready",
            Stage::Asking { .. } => "asking",
            Stage::Answered { .. } => "answered",
            Stage::Stopped { .. } => "stopped",
        };
        f.debug_struct("Panel").field("kind", &self.kind).field("stage", &stage).field("shown", &self.shown).finish_non_exhaustive()
    }
}

#[derive(Default)]
pub(super) struct Panels {
    /// At most one for each page.
    list: Vec<Panel>,
    /// Requests that were cancelled together with their panel and have not ended yet.
    ending: Vec<Receiver<Told>>,
}

impl fmt::Debug for Panels {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?} and {} ending", self.list, self.ending.len())
    }
}

impl Panels {
    /// Which request runs, or none does.
    pub(super) fn running(&self) -> Option<Running> {
        let asking = self.list.iter().find(|p| p.asking()).map(|p| Running::Question(p.kind));
        asking.or_else(|| (!self.ending.is_empty()).then_some(Running::Ending))
    }

    /// Something is going to change by itself, so the window has to look again soon.
    pub(super) fn busy(&self) -> bool {
        !self.ending.is_empty() || self.list.iter().any(|p| p.asking() || matches!(p.stage, Stage::Opening { .. } | Stage::Preparing))
    }

    fn stop_where(&mut self, which: impl Fn(&Panel) -> bool, why: Stopped) {
        for p in self.list.iter_mut().filter(|p| which(p)) {
            self.ending.extend(p.stop(why.clone()));
        }
    }

    /// What is prepared has the old key in it.
    pub(super) fn key_changed(&mut self) {
        self.stop_where(Panel::waiting, Stopped::SettingsChanged);
    }

    /// TMOP closes: nothing more is sent, and a request is cancelled. Waits until `until` for its end.
    pub(super) fn end(&mut self, until: Instant) {
        self.stop_where(|_| true, Stopped::Cancelled);
        for told in self.ending.drain(..) {
            while let Ok(Told::Ready(_)) = told.recv_timeout(until.saturating_duration_since(Instant::now())) {}
        }
    }
}

impl AssistantUi {
    pub fn panel(&self, kind: Kind) -> Option<&Panel> {
        self.panels.list.iter().find(|p| p.kind == kind)
    }

    pub fn panel_mut(&mut self, kind: Kind) -> Option<&mut Panel> {
        self.panels.list.iter_mut().find(|p| p.kind == kind)
    }

    /// The panel is drawn in place of the page's list. Never while the assistant is off (rule 208).
    pub fn panel_shown(&self, settings: &Assistant, kind: Kind) -> bool {
        matches!(settings.effective(), Effective::On(_)) && self.panel(kind).is_some_and(|p| p.shown)
    }

    pub fn show_panel(&mut self, kind: Kind) {
        if let Some(p) = self.panel_mut(kind) {
            p.shown = true;
        }
    }

    /// *Close*. A request goes on and an answer stays; what was only prepared goes, with its thread.
    pub fn close_panel(&mut self, kind: Kind) {
        let Some(at) = self.panels.list.iter().position(|p| p.kind == kind) else { return };
        let p = &mut self.panels.list[at];
        if p.asking() || matches!(p.stage, Stage::Answered { .. }) {
            p.shown = false;
        } else {
            self.remove_panel(at);
        }
    }

    fn remove_panel(&mut self, at: usize) {
        let mut p = self.panels.list.remove(at);
        self.panels.ending.extend(p.stop(Stopped::Cancelled));
    }

    /// Opens a new panel for `subject`; `version` says which list of the page that is. Nothing is sent by it (rule 208).
    /// While the page's own request runs, that one stays.
    pub fn open_panel(&mut self, settings: &Assistant, subject: Subject, version: u64) {
        let kind = subject.kind();
        if !matches!(settings.effective(), Effective::On(_)) {
            return;
        }
        if self.panel(kind).is_some_and(Panel::asking) {
            return self.show_panel(kind);
        }
        if let Some(at) = self.panels.list.iter().position(|p| p.kind == kind) {
            self.remove_panel(at);
        }
        let span = if let Subject::Findings { span, .. } = &subject { *span } else { Span::default() };
        let stage = match ask::tested(settings) {
            Ok(_) => Stage::Opening { subject: Some(subject), looked: false },
            Err(why) => Stage::Stopped { sheet: None, why: Stopped::Why(Stop::NotTested(why)) },
        };
        self.panels.list.push(Panel { kind, span, settings: settings.clone(), version, stage, shown: true, open: false, cancel: Cancel::new(), told: None, go: None });
        self.start_panels();
    }

    /// Starts the threads of new panels. The key store is the one of the settings page, and is opened as there.
    fn start_panels(&mut self) {
        for p in &mut self.panels.list {
            let Stage::Opening { subject, looked } = &mut p.stage else { continue };
            if self.keys.job.is_some() {
                continue;
            }
            let Effective::On(address) = p.settings.effective() else { continue };
            let error = |e| Stage::Stopped { sheet: None, why: Stopped::Why(Stop::NotReady(NotReady::KeyStore(e))) };
            let answer = self.keys.has;
            match (&self.keys.store, *looked) {
                (None, false) => {
                    self.keys.address_is(Some(address));
                    *looked = true;
                    self.keys.start(Work::Look, None);
                    if self.keys.job.is_none() {
                        p.stage = error(KeyError::BadAddress);
                    }
                }
                // It was just asked for this key, and is not asked a second time.
                (_, true) if matches!(answer, Some(Err(_))) => p.stage = error(answer.and_then(Result::err).unwrap_or(KeyError::NoStore)),
                (None, true) => p.stage = error(KeyError::NoStore),
                (Some(store), _) => {
                    let Some(subject) = subject.take() else { continue };
                    let (tell, told) = channel();
                    let (go, went) = channel::<()>();
                    let (settings, store, open_net, pc, cancel) = (p.settings.clone(), store.clone(), self.open_net.clone(), self.pc.clone(), p.cancel.clone());
                    let run = move || {
                        let net = open_net(Duration::from_secs(settings.timeout_seconds.into()));
                        let world = World { store: &*store, net: &*net, identity: &*pc.identity, disk: &*pc.disk, now: (pc.now)() };
                        let ready = |sheet: Arc<Sheet>| {
                            let something = sheet.asks.is_ok();
                            // An error of `recv`: the panel is gone, so nothing is sent.
                            tell.send(Told::Ready(sheet)).is_ok() && something && went.recv().is_ok()
                        };
                        let done = ask::run(&settings, subject, &world, &cancel, ready);
                        let _ = tell.send(Told::Done(done));
                    };
                    let _ = std::thread::Builder::new().name("tmop-assistant-ask".into()).spawn(run);
                    (p.told, p.go, p.stage) = (Some(told), Some(go), Stage::Preparing);
                }
            }
        }
    }

    /// Whether *Send* can be pressed, or why not. Looked at again by [`AssistantUi::send`].
    /// `version`: the list the page has, `None` while it is made again.
    pub fn may_send(&self, settings: &Assistant, kind: Kind, version: impl Into<Option<u64>>) -> Result<(), NotNow> {
        let Some(version) = version.into() else { return Err(NotNow::PageReads) };
        let ready = |p: &&Panel| matches!(&p.stage, Stage::Ready(s) if s.asks.is_ok()) && p.settings == *settings && p.is_of(version);
        if !matches!(settings.effective(), Effective::On(_)) || self.panel(kind).filter(ready).is_none() {
            return Err(NotNow::NothingReady);
        }
        if self.testing() {
            return Err(NotNow::Testing);
        }
        if self.keys.job.is_some() {
            return Err(NotNow::KeyStoreBusy);
        }
        self.panels.running().map_or(Ok(()), |r| Err(NotNow::Running(r)))
    }

    /// Sends what the panel shows, when the settings and the list are still those it was made with (rule 212).
    /// Another window can have changed the settings in the file, so that is looked at once more, unless a change made in
    /// this window is still to be saved there.
    pub fn send(&mut self, settings: &Assistant, kind: Kind, version: impl Into<Option<u64>>) {
        if self.may_send(settings, kind, version).is_err() {
            return;
        }
        let file = if self.changed.section { None } else { (self.pc.file)() };
        if let Some(file) = file.filter(|f| overtaken(settings, f)) {
            self.newer = Some(file);
            return self.panels.stop_where(Panel::waiting, Stopped::SettingsChanged);
        }
        let Some(p) = self.panel_mut(kind) else { return };
        let Some(go) = p.go.take() else { return };
        if let Stage::Ready(sheet) = &p.stage {
            p.stage = Stage::Asking { sheet: sheet.clone(), since: Instant::now() };
            let _ = go.send(());
        }
    }

    pub fn cancel_panel(&mut self, kind: Kind) {
        if let Some(p) = self.panel(kind).filter(|p| p.asking()) {
            p.cancel.cancel();
        }
    }

    /// The page has another list now: what was prepared from the old one is not sent.
    pub fn page_has(&mut self, kind: Kind, version: u64) {
        self.panels.stop_where(|p| p.kind == kind && p.waiting() && !p.is_of(version), Stopped::ListChanged);
    }

    /// Once a frame. First what the settings say now, then what the threads have told: so an answer that comes after
    /// a change is dropped.
    pub(super) fn poll_panels(&mut self, settings: &Assistant) {
        match settings.effective() {
            Effective::Off(_) => {
                while !self.panels.list.is_empty() {
                    self.remove_panel(0);
                }
            }
            Effective::On(address) => {
                self.panels.stop_where(|p| p.waiting() && p.settings != *settings, Stopped::SettingsChanged);
                self.panels.stop_where(|p| p.asking() && (p.settings.base_url.address() != Some(address) || p.settings.model != settings.model), Stopped::Moved);
            }
        }
        self.panels.ending.retain(|told| loop {
            match told.try_recv() {
                Ok(Told::Ready(_)) => {}
                Err(TryRecvError::Empty) => break true,
                Ok(Told::Done(_)) | Err(TryRecvError::Disconnected) => break false,
            }
        });
        self.start_panels();
        self.panels.list.iter_mut().for_each(Panel::poll);
    }
}

#[cfg(test)]
#[path = "asking_tests.rs"]
pub(in crate::ui::assistant) mod tests;
