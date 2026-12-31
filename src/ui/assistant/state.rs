//! The state of Settings, Assistant: the texts being typed, the key store and the running test. The key store and the
//! network can take minutes, so each piece of work has a thread and reports back; [`AssistantUi::poll`] takes in
//! what has come. No thread is started and no store is opened while the assistant is off (rule 196).

#[path = "asking.rs"]
mod asking;

pub use asking::{NotNow, Panel, Stage, Stopped};

use super::words::{self, CannotTest, Ended, Has, Memory, StepState, Work};
use crate::assistant::address::Address;
use crate::assistant::config::{self, Assistant, Changed, Effective, Probe, SavedAddress};
use crate::assistant::connect::NotReady;
use crate::assistant::keystore::{self, KeyError, KeyId, KeyStore, MemoryStore, StoreKind};
use crate::assistant::net::NetTransport;
use crate::assistant::openai::OpenAiChat;
use crate::assistant::probe::{self, Event, Report, Step};
use crate::assistant::provider::{Secret, Transport, MASK};
use crate::mcp::Cancel;
use crate::settings::{self, Settings};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

type OpenStore = Arc<dyn Fn() -> Box<dyn KeyStore> + Send + Sync>;
type OpenNet = Arc<dyn Fn(Duration) -> Box<dyn Transport> + Send + Sync>;

/// The most models in the list to pick from; any other name can still be typed.
pub const MAX_LIST: usize = 300;

/// Which key store the page uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keystore {
    System,
    /// Empty and in memory, for a `--screenshot=` run.
    Picture,
}

fn keystore_for(picture: bool) -> Keystore {
    if picture { Keystore::Picture } else { Keystore::System }
}

impl Keystore {
    fn opener(self) -> OpenStore {
        match self {
            Keystore::System => Arc::new(keystore::open),
            Keystore::Picture => Arc::new(keystore::open_for_picture),
        }
    }
}

/// The key while it is typed (rule 200). It never prints, and its bytes are overwritten when it goes. The room is made at
/// once, so that no shorter text is left behind each time it grows.
pub struct KeyDraft(String);

impl KeyDraft {
    fn new() -> Self {
        Self(String::with_capacity(2 * keystore::MAX_KEY_BYTES))
    }

    /// For the text field.
    pub fn text(&mut self) -> &mut String {
        &mut self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    /// Overwrites it and begins again.
    fn wipe(&mut self) {
        *self = Self::new();
    }
}

impl Drop for KeyDraft {
    fn drop(&mut self) {
        // A `Secret` overwrites its text when it is dropped.
        drop(Secret::new(std::mem::take(&mut self.0)));
    }
}

impl fmt::Debug for KeyDraft {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if self.0.is_empty() { "empty" } else { MASK })
    }
}

/// What a thread did with the key store.
struct Answered {
    store: Arc<dyn KeyStore>,
    kind: StoreKind,
    id: KeyId,
    work: Work,
    result: Result<bool, KeyError>,
}

/// The key of the address that is set.
pub struct Keys {
    open: OpenStore,
    store: Option<Arc<dyn KeyStore>>,
    kind: Option<StoreKind>,
    /// The address the rest is about.
    id: Option<KeyId>,
    has: Has,
    /// The last *Store* or *Remove* that failed.
    trouble: Option<(Work, KeyError)>,
    /// The person chose to keep keys in memory.
    chosen: bool,
    /// The address for which the store of the system had said, before that choice, that it has no key.
    none_behind: Option<KeyId>,
    /// The address of a stored key that is not the one that is set.
    elsewhere: Option<KeyId>,
    job: Option<(Work, Receiver<Answered>)>,
    pub draft: KeyDraft,
}

impl Keys {
    fn new(open: OpenStore) -> Self {
        Self { open, store: None, kind: None, id: None, has: None, trouble: None, chosen: false, none_behind: None, elsewhere: None, job: None, draft: KeyDraft::new() }
    }

    pub fn has(&self) -> Has {
        self.has
    }
    pub fn kind(&self) -> Option<StoreKind> {
        self.kind
    }
    pub fn memory(&self) -> Memory {
        match self.chosen {
            false => Memory::NotChosen,
            true if self.none_behind.is_some() && self.none_behind == self.id => Memory::Chosen,
            true => Memory::ChosenOverAnother,
        }
    }
    pub fn trouble(&self) -> Option<(Work, KeyError)> {
        self.trouble
    }
    pub fn elsewhere(&self) -> Option<&str> {
        self.elsewhere.as_ref().map(KeyId::as_str)
    }
    pub fn work(&self) -> Option<Work> {
        self.job.as_ref().map(|(w, _)| *w)
    }

    /// The address that is set now. With another scheme, host or port nothing is known of its key, and what was typed
    /// was meant for the other one.
    fn address_is(&mut self, address: Option<&Address>) {
        let id = address.and_then(|a| KeyId::for_address(a).ok());
        if id == self.id {
            return;
        }
        // The key from the environment belongs to no address.
        if self.has == Some(Ok(true)) && self.kind != Some(StoreKind::Environment) {
            self.elsewhere = self.id.take();
        }
        if self.elsewhere == id {
            self.elsewhere = None;
        }
        (self.id, self.has, self.trouble) = (id, None, None);
        self.draft.wipe();
    }

    fn start(&mut self, work: Work, key: Option<Secret>) {
        let (Some(id), None) = (self.id.clone(), &self.job) else { return };
        self.trouble = None;
        let (tell, told) = channel();
        let (open, store) = (self.open.clone(), self.store.clone());
        let run = move || {
            let store = store.unwrap_or_else(|| open().into());
            let result = match (work, key) {
                (Work::Look, _) => store.get(&id).map(|k| k.is_some()),
                (Work::Set, Some(key)) => store.set(&id, &key).map(|()| true),
                (Work::Set, None) => Err(KeyError::BadKey),
                (Work::Remove, _) => store.remove(&id).map(|()| false),
            };
            let _ = tell.send(Answered { kind: store.kind(), store, id, work, result });
        };
        // When it does not start, `tell` is dropped, which `lost` takes in.
        let _ = std::thread::Builder::new().name("tmop-keystore".into()).spawn(run);
        self.job = Some((work, told));
    }

    /// Takes in an answer. Returns whose key was stored or removed, or may have been.
    fn answered(&mut self, a: Answered) -> Option<KeyId> {
        self.job = None;
        let changed = matches!((a.work, a.result), (Work::Set | Work::Remove, Ok(_) | Err(KeyError::Unconfirmed | KeyError::OldKeyGone))).then(|| a.id.clone());
        // One that was chosen meanwhile stays.
        if self.store.is_none() {
            (self.store, self.kind) = (Some(a.store), Some(a.kind));
        }
        if self.id.as_ref() != Some(&a.id) {
            // The address was changed meanwhile.
            if a.work == Work::Set && a.result == Ok(true) {
                self.elsewhere = Some(a.id);
            }
            return changed;
        }
        self.has = words::known_after(a.work, a.result, self.has);
        if a.work == Work::Look {
            return None;
        }
        if a.result == Ok(true) {
            self.draft.wipe();
            self.elsewhere = None;
        }
        self.trouble = a.result.err().map(|e| (a.work, e));
        changed
    }

    /// The thread ended without an answer. A change may have been made or not.
    fn lost(&mut self, work: Work) -> Option<KeyId> {
        self.job = None;
        let e = if work == Work::Look { KeyError::Failed(-1) } else { KeyError::Unconfirmed };
        self.has = words::known_after(work, Err(e), self.has);
        self.trouble = (work != Work::Look).then_some((work, e));
        self.id.clone().filter(|_| work != Work::Look)
    }

    fn poll(&mut self) -> Option<KeyId> {
        let (work, told) = self.job.as_ref()?;
        match told.try_recv() {
            Ok(a) => self.answered(a),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                let work = *work;
                self.lost(work)
            }
        }
    }
}

/// `open`, `store` and `job` have nothing to show.
impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Keys")
            .field("kind", &self.kind)
            .field("id", &self.id)
            .field("has", &self.has)
            .field("trouble", &self.trouble)
            .field("memory", &self.memory())
            .field("elsewhere", &self.elsewhere)
            .field("work", &self.work())
            .field("draft", &self.draft)
            .finish_non_exhaustive()
    }
}

enum Told {
    Event(Event),
    Done(Result<Report, NotReady>),
}

/// A test that runs or has ended.
#[derive(Debug)]
pub struct Test {
    pub address: Address,
    model: String,
    pub steps: [StepState; 4],
    pub has_key: bool,
    /// Why no step ran.
    pub stopped: Option<Ended>,
    cancel: Cancel,
    told: Option<Receiver<Told>>,
}

impl Test {
    pub fn running(&self) -> bool {
        self.told.is_some()
    }
    pub fn cancelling(&self) -> bool {
        self.running() && self.cancel.is_cancelled()
    }
    /// Whether it is about what is set now.
    fn is_about(&self, settings: &Assistant) -> bool {
        matches!(settings.effective(), Effective::On(a) if *a == self.address) && settings.model == self.model
    }
}

pub struct AssistantUi {
    open_net: OpenNet,
    /// The text in the address field. The settings get it when the field is left ([`AssistantUi::commit`]).
    pub address: String,
    /// The address of the settings when `address` was last made from it.
    address_seen: Option<Address>,
    pub model: String,
    model_seen: String,
    pub keys: Keys,
    pub test: Option<Test>,
    /// The last list of models, whose it is, and how many of it were left out.
    models: Option<(Address, Vec<String>, usize)>,
    /// What [`AssistantUi::save`] has to write.
    changed: Changed,
    /// `--assistant-test`: *Test* is pressed once, as soon as it can be.
    press_test: bool,
    pc: asking::Pc,
    panels: asking::Panels,
    /// What another TMOP has saved, found by *Send*: from the next frame on it holds here too.
    newer: Option<Assistant>,
    /// The page is not shown, and [`AssistantUi::leave`] has done its part.
    left: bool,
}

impl AssistantUi {
    /// `picture`: for a `--screenshot=` run, which has a key store of its own, empty and only in memory.
    /// `press_test`: `--assistant-test`, which counts only in such a run.
    pub fn new(picture: bool, press_test: bool) -> Self {
        let u = Self::with(keystore_for(picture).opener(), Arc::new(|total| Box::new(NetTransport::new(total))));
        Self { press_test: press_test && picture, ..u }
    }

    /// The person changed something on the page.
    pub fn edited(&mut self, dirty: &mut bool) {
        (self.changed.section, *dirty) = (true, true);
    }

    /// Saves all settings; of the section `assistant` only what was changed in this TMOP (rule 202).
    pub fn save(&mut self, all: &mut Settings, path: &Path) -> std::io::Result<()> {
        all.assistant.take_saved(&self.changed, settings::peek(path).ok().flatten().map(|s| s.assistant));
        // After a failure the change is still to be saved.
        all.save(path).inspect(|()| self.changed = Changed::default())
    }

    /// Writes the result of a test, or that a changed key made one worth nothing, into the file as it is now, and
    /// nothing else of this TMOP. A file that is missing, damaged or from a newer TMOP is left alone: the result is
    /// then only on the page.
    fn save_result(&mut self, all: &mut Settings, path: &Path) {
        // With a change of the person all is saved soon, and the result with it.
        if self.changed.section || all.read_only {
            return;
        }
        let Ok(Some(mut file)) = settings::peek(path) else { return };
        let before = file.assistant.clone();
        all.assistant.take_saved(&self.changed, Some(before.clone()));
        file.assistant = all.assistant.clone();
        if file.assistant == before || file.save(path).is_ok() {
            self.changed = Changed::default();
        }
    }

    /// Once a frame, also when another page is shown: takes in what the threads have told, and ends the typing
    /// when the page is not shown: another one is (`on_page`), or the window is `hidden`. A result is saved at once in
    /// the file at `path`; `dirty` is set when the person changed something.
    pub fn tick(&mut self, all: &mut Settings, on_page: bool, hidden: bool, path: impl FnOnce() -> PathBuf, dirty: &mut bool) {
        if self.poll(&mut all.assistant) {
            self.save_result(all, &path());
        }
        if (!on_page || hidden) && self.leave(&mut all.assistant) {
            self.edited(dirty);
        }
    }

    /// TMOP closes. A test and a question of a page are cancelled, and for at most `wait` in all this waits until the
    /// request has ended, so that no `curl` is left behind.
    pub fn end(&mut self, a: &mut Assistant, wait: Duration, dirty: &mut bool) {
        self.cancel_test();
        let until = Instant::now() + wait;
        while let Some(told) = self.test.as_ref().and_then(|t| t.told.as_ref()) {
            match told.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Told::Event(_)) => {}
                Ok(Told::Done(_)) | Err(_) => break,
            }
        }
        self.panels.end(until);
        if self.leave(a) {
            self.edited(dirty);
        }
    }

    fn with(open: OpenStore, open_net: OpenNet) -> Self {
        Self { open_net, address: String::new(), address_seen: None, model: String::new(), model_seen: String::new(), keys: Keys::new(open), test: None, models: None, changed: Changed::default(), press_test: false, pc: asking::Pc::this(), panels: asking::Panels::default(), newer: None, left: true }
    }

    /// Before the page is drawn: takes over what the settings say when they were changed elsewhere (loaded, or
    /// written by another TMOP).
    pub fn sync(&mut self, settings: &Assistant) {
        self.left = false;
        let address = settings.base_url.address();
        if address != self.address_seen.as_ref() {
            self.address = address.map(|a| a.as_str().to_string()).unwrap_or_default();
            self.address_seen = address.cloned();
        }
        if settings.model != self.model_seen {
            self.model.clone_from(&settings.model);
            self.model_seen.clone_from(&settings.model);
        }
        self.keys.address_is(address);
        // The field for the key is not on the page then.
        if !matches!(settings.effective(), Effective::On(_)) && !self.keys.draft.0.is_empty() {
            self.keys.draft.wipe();
        }
    }

    /// Gives the settings what was typed. Called when a field is left, not at each letter: `https://api.exam` is an
    /// address too. Returns whether the settings changed.
    pub fn commit(&mut self, settings: &mut Assistant) -> bool {
        let before = (settings.base_url.clone(), settings.preset.clone(), settings.model.clone());
        let address = SavedAddress::from_text(self.address.trim());
        if let Some(a) = address.address() {
            // The form that is asked, so the field shows no other.
            self.address = a.as_str().to_string();
        }
        self.address_seen = address.address().cloned();
        settings.base_url = address;
        if !words::PRESETS.iter().any(|(word, _, url)| *word == settings.preset && *url == self.address) {
            settings.preset.clear();
        }
        // One that is no name is not kept; the page says so while it is in the field.
        settings.model = config::model_name(&self.model).unwrap_or_default().to_string();
        self.model_seen.clone_from(&settings.model);
        if !settings.model.is_empty() {
            self.model.clone_from(&settings.model);
        }
        self.keys.address_is(settings.base_url.address());
        before != (settings.base_url.clone(), settings.preset.clone(), settings.model.clone())
    }

    pub fn use_preset(&mut self, settings: &mut Assistant, preset: usize) -> bool {
        let (word, _, url) = words::PRESETS[preset];
        self.address = url.into();
        settings.preset = word.into();
        self.commit(settings);
        true
    }

    pub fn use_model(&mut self, settings: &mut Assistant, name: &str) -> bool {
        self.model = name.into();
        self.commit(settings)
    }

    /// In each frame without the page. The first time nothing typed is lost but a key, which does not wait in a field nobody sees.
    fn leave(&mut self, settings: &mut Assistant) -> bool {
        if std::mem::replace(&mut self.left, true) {
            return false;
        }
        self.keys.draft.wipe();
        // Without a change in a field there is nothing to give: the settings may be the newer ones.
        let typed = self.address.trim() != self.address_seen.as_ref().map_or("", Address::as_str) || self.model != self.model_seen;
        typed && self.commit(settings)
    }

    /// The list of models for the address that is set. `None`: not read.
    pub fn models(&self, settings: &Assistant) -> Option<&[String]> {
        self.models.as_ref().filter(|(a, ..)| settings.base_url.address() == Some(a)).map(|(_, list, _)| list.as_slice())
    }

    /// How many models of that list are left out ([`MAX_LIST`]).
    pub fn models_left_out(&self, settings: &Assistant) -> usize {
        self.models(settings).and(self.models.as_ref()).map_or(0, |m| m.2)
    }

    /// See [`AssistantUi::new`].
    pub fn press_when_ready(&mut self, settings: &Assistant) {
        if self.press_test && self.may_test(settings).is_ok() {
            self.press_test = false;
            self.start_test(settings);
        }
    }

    pub fn testing(&self) -> bool {
        self.test.as_ref().is_some_and(Test::running)
    }

    fn free(&self, settings: &Assistant) -> bool {
        matches!(settings.effective(), Effective::On(_)) && !self.occupied()
    }

    /// The key part of the page is in view: asks once for each address whether there is a key.
    pub fn look(&mut self, settings: &Assistant) {
        if self.keys.has.is_none() && self.free(settings) {
            self.keys.start(Work::Look, None);
        }
    }

    pub fn look_again(&mut self, settings: &Assistant) {
        if self.free(settings) {
            self.keys.start(Work::Look, None);
        }
    }

    /// Stores what was typed. The field keeps it until the store has taken it, for another try.
    pub fn store_key(&mut self, settings: &Assistant) {
        if self.free(settings) && !self.keys.draft.is_empty() {
            let key = Secret::new(self.keys.draft.0.trim());
            self.keys.start(Work::Set, Some(key));
        }
    }

    pub fn remove_key(&mut self, settings: &Assistant) {
        if self.free(settings) {
            self.keys.start(Work::Remove, None);
        }
    }

    /// The person chose "Keep it until TMOP closes": from now on this TMOP has its keys in memory.
    pub fn keep_in_memory(&mut self, settings: &Assistant) {
        if self.free(settings) {
            let keys = &mut self.keys;
            if !keys.chosen {
                keys.none_behind = keys.id.clone().filter(|_| keys.has == Some(Ok(false)));
            }
            keys.store = Some(Arc::new(MemoryStore::new()));
            self.panels.key_changed();
            let keys = &mut self.keys;
            (keys.kind, keys.chosen, keys.has) = (Some(StoreKind::UntilClosed), true, Some(Ok(false)));
            self.store_key(settings);
        }
    }

    /// Whether *Test* can be pressed, or why not.
    pub fn may_test(&self, settings: &Assistant) -> Result<(), CannotTest> {
        words::may_test(settings, self.keys.has, self.keys.job.is_some())?;
        // One request at a time, whoever asks.
        self.panels.running().map_or(Ok(()), |r| Err(CannotTest::Running(r)))
    }

    pub fn start_test(&mut self, settings: &Assistant) {
        let (Effective::On(address), Ok(()), Some(store), false) = (settings.effective(), self.may_test(settings), self.keys.store.clone(), self.testing()) else { return };
        let (tell, told) = channel();
        let cancel = Cancel::new();
        self.test = Some(Test { address: address.clone(), model: settings.model.clone(), steps: [const { StepState::Waiting }; 4], has_key: false, stopped: None, cancel: cancel.clone(), told: Some(told) });
        let (settings, open_net) = (settings.clone(), self.open_net.clone());
        let run = move || {
            let net = open_net(Duration::from_secs(settings.timeout_seconds.into()));
            let mut event = |e| {
                let _ = tell.send(Told::Event(e));
            };
            let done = probe::run(&settings, &*store, &*net, &OpenAiChat, &cancel, &crate::update::now_secs, &mut event);
            let _ = tell.send(Told::Done(done));
        };
        let _ = std::thread::Builder::new().name("tmop-assistant-test".into()).spawn(run);
    }

    pub fn cancel_test(&self) {
        if let Some(t) = &self.test {
            t.cancel.cancel();
        }
    }

    /// Takes in what the threads have told. Returns whether the saved test changed.
    pub(super) fn poll(&mut self, settings: &mut Assistant) -> bool {
        if let Some(newer) = self.newer.take().filter(|_| !self.changed.section) {
            *settings = newer;
        }
        let mut changed = false;
        if let Some(id) = self.keys.poll() {
            self.key_changed(settings, id);
            changed = true;
        }
        self.poll_panels(settings);
        let Some(test) = &self.test else { return changed };
        // Switched off, or another address or model: the rest is not sent.
        if test.running() && !test.is_about(settings) {
            test.cancel.cancel();
        }
        while let Some(told) = self.test.as_ref().and_then(|t| t.told.as_ref()).map(Receiver::try_recv) {
            match told {
                Ok(told) => changed |= self.told(told, settings),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if let Some(t) = &mut self.test {
                        (t.told, t.stopped) = (None, Some(Ended::Lost));
                    }
                }
            }
        }
        changed
    }

    /// With another key the last test says nothing any more (rule 198).
    /// The file can have one that this TMOP does not know, so it is looked at too ([`Assistant::take_saved`]).
    fn key_changed(&mut self, settings: &mut Assistant, id: KeyId) {
        if self.keys.id.as_ref() == Some(&id) {
            self.test = None;
        }
        if settings.probe.uses(&id) {
            settings.probe = Probe::default();
        }
        self.changed.keys.push(id);
        self.panels.key_changed();
    }

    fn told(&mut self, told: Told, settings: &mut Assistant) -> bool {
        let Some(test) = &mut self.test else { return false };
        let mut set = |step: Step, state| {
            if let Some(at) = Step::ALL.iter().position(|s| *s == step) {
                test.steps[at] = state;
            }
        };
        match told {
            Told::Event(Event::Ready { has_key }) => test.has_key = has_key,
            Told::Event(Event::Began(step)) => set(step, StepState::Running),
            Told::Event(Event::Ended(step, outcome)) => set(step, StepState::Ended(outcome)),
            Told::Done(done) => {
                test.told = None;
                match done {
                    Err(why) => test.stopped = Some(Ended::NotReady(why)),
                    Ok(report) => {
                        if let Some(mut list) = report.models {
                            let left_out = list.len().saturating_sub(MAX_LIST);
                            list.truncate(MAX_LIST);
                            self.models = Some((test.address.clone(), list, left_out));
                        }
                        if let Some(probe) = report.probe.filter(|_| test.is_about(settings)) {
                            settings.probe = probe;
                            self.changed.test = true;
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// The key store is at work or a request runs, so the settings page has to wait with what it offers.
    pub fn occupied(&self) -> bool {
        self.keys.job.is_some() || self.testing() || self.panels.running().is_some()
    }

    /// A thread is at work, so the window has to look again soon.
    pub fn busy(&self) -> bool {
        self.occupied() || self.panels.busy()
    }

    /// Polls until the threads have ended.
    #[cfg(test)]
    fn settle(&mut self, settings: &mut Assistant) -> bool {
        let mut changed = self.poll(settings);
        while self.busy() {
            std::thread::yield_now();
            changed |= self.poll(settings);
        }
        changed
    }
}

/// Of the texts being typed only the length: a key can get into the wrong field.
impl fmt::Debug for AssistantUi {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("AssistantUi").field("address", &self.address.len()).field("address_seen", &self.address_seen).field("model", &self.model.len()).field("keys", &self.keys).field("test", &self.test).field("models", &self.models).field("panels", &self.panels).finish_non_exhaustive()
    }
}

#[cfg(test)]
pub(super) use asking::tests as asking_tests;

#[cfg(test)]
#[path = "tests.rs"]
pub(super) mod tests;
