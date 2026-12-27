//! The state of Settings, Assistant: the texts being typed, the key store and the running test. The key store and the
//! network can take minutes, so each piece of work has a thread and reports back; [`AssistantUi::poll`] takes in
//! what has come. No thread is started and no store is opened while the assistant is off (rule 196).

use super::words::{self, Has, StepState, Work};
use crate::assistant::address::Address;
use crate::assistant::config::{self, Assistant, Effective, Probe, SavedAddress};
use crate::assistant::connect::NotReady;
use crate::assistant::keystore::{self, KeyError, KeyId, KeyStore, MemoryStore, StoreKind};
use crate::assistant::net::NetTransport;
use crate::assistant::openai::OpenAiChat;
use crate::assistant::probe::{self, Event, Report, Step};
use crate::assistant::provider::{Secret, Transport, MASK};
use crate::mcp::Cancel;
use std::fmt;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

type OpenStore = Arc<dyn Fn() -> Box<dyn KeyStore> + Send + Sync>;
type OpenNet = Arc<dyn Fn(Duration) -> Box<dyn Transport> + Send + Sync>;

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
    /// The address of a stored key that is not the one that is set.
    elsewhere: Option<KeyId>,
    job: Option<(Work, Receiver<Answered>)>,
    pub draft: KeyDraft,
}

impl Keys {
    fn new(open: OpenStore) -> Self {
        Self { open, store: None, kind: None, id: None, has: None, trouble: None, chosen: false, elsewhere: None, job: None, draft: KeyDraft::new() }
    }

    pub fn has(&self) -> Has {
        self.has
    }
    pub fn kind(&self) -> Option<StoreKind> {
        self.kind
    }
    pub fn chosen(&self) -> bool {
        self.chosen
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

    /// Takes in an answer. Returns whether the key of the address that is set was stored or removed.
    fn answered(&mut self, a: Answered) -> bool {
        self.job = None;
        // One that was chosen meanwhile stays.
        if self.store.is_none() {
            (self.store, self.kind) = (Some(a.store), Some(a.kind));
        }
        if self.id.as_ref() != Some(&a.id) {
            // The address was changed meanwhile.
            if a.work == Work::Set && a.result == Ok(true) {
                self.elsewhere = Some(a.id);
            }
            return false;
        }
        self.has = words::known_after(a.work, a.result, self.has);
        if a.work == Work::Look {
            return false;
        }
        if a.result == Ok(true) {
            self.draft.wipe();
            self.elsewhere = None;
        }
        self.trouble = a.result.err().map(|e| (a.work, e));
        a.result.is_ok()
    }

    /// The thread ended without an answer. A change may have been made or not.
    fn lost(&mut self, work: Work) {
        self.job = None;
        let e = if work == Work::Look { KeyError::Failed(-1) } else { KeyError::Unconfirmed };
        self.has = words::known_after(work, Err(e), self.has);
        self.trouble = (work != Work::Look).then_some((work, e));
    }

    fn poll(&mut self) -> bool {
        let Some((work, told)) = &self.job else { return false };
        match told.try_recv() {
            Ok(a) => self.answered(a),
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                let work = *work;
                self.lost(work);
                false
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
            .field("chosen", &self.chosen)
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
    pub stopped: Option<String>,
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
    /// The last list of models, and whose it is.
    models: Option<(Address, Vec<String>)>,
    /// The page is not shown, and [`AssistantUi::leave`] has done its part.
    left: bool,
}

impl AssistantUi {
    /// `picture`: for a `--screenshot=` run, which has a key store of its own, empty and only in memory.
    pub fn new(picture: bool) -> Self {
        let open: OpenStore = if picture { Arc::new(keystore::open_for_picture) } else { Arc::new(keystore::open) };
        Self::with(open, Arc::new(|total| Box::new(NetTransport::new(total))))
    }

    fn with(open: OpenStore, open_net: OpenNet) -> Self {
        Self { open_net, address: String::new(), address_seen: None, model: String::new(), model_seen: String::new(), keys: Keys::new(open), test: None, models: None, left: true }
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
    pub fn leave(&mut self, settings: &mut Assistant) -> bool {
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
        self.models.as_ref().filter(|(a, _)| settings.base_url.address() == Some(a)).map(|(_, list)| list.as_slice())
    }

    pub fn testing(&self) -> bool {
        self.test.as_ref().is_some_and(Test::running)
    }

    fn free(&self, settings: &Assistant) -> bool {
        matches!(settings.effective(), Effective::On(_)) && self.keys.job.is_none() && !self.testing()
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
            keys.store = Some(Arc::new(MemoryStore::new()));
            (keys.kind, keys.chosen, keys.has) = (Some(StoreKind::UntilClosed), true, Some(Ok(false)));
            self.store_key(settings);
        }
    }

    /// Whether *Test* can be pressed, or why not.
    pub fn may_test(&self, settings: &Assistant) -> Result<(), String> {
        words::may_test(settings, self.keys.has, self.keys.job.is_some())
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

    /// Takes in what the threads have told, in each frame and also when another page is shown. Returns whether the
    /// settings changed.
    pub fn poll(&mut self, settings: &mut Assistant) -> bool {
        let mut changed = false;
        if self.keys.poll() {
            changed |= self.key_changed(settings);
        }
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
                        (t.told, t.stopped) = (None, Some("The test ended without a result.".into()));
                    }
                }
            }
        }
        changed
    }

    /// With another key the last test says nothing any more (rule 198).
    fn key_changed(&mut self, settings: &mut Assistant) -> bool {
        self.test = None;
        let id = |a: &SavedAddress| a.address().and_then(|a| KeyId::for_address(a).ok());
        let dropped = settings.probe != Probe::default() && id(&settings.probe.base_url) == id(&settings.base_url);
        if dropped {
            settings.probe = Probe::default();
        }
        dropped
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
                    Err(why) => test.stopped = Some(format!("Nothing was sent. {why}.")),
                    Ok(report) => {
                        if let Some(list) = report.models {
                            self.models = Some((test.address.clone(), list));
                        }
                        if let Some(probe) = report.probe.filter(|_| test.is_about(settings)) {
                            settings.probe = probe;
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// A thread is at work, so the page has to look again soon.
    pub fn busy(&self) -> bool {
        self.keys.job.is_some() || self.testing()
    }

    /// Waits for the threads as [`AssistantUi::poll`] would see them end.
    #[cfg(test)]
    fn settle(&mut self, settings: &mut Assistant) -> bool {
        let mut changed = false;
        if let Some((work, told)) = self.keys.job.take() {
            match told.recv() {
                Ok(a) => {
                    if self.keys.answered(a) {
                        changed |= self.key_changed(settings);
                    }
                }
                Err(_) => self.keys.lost(work),
            }
        }
        while let Some(told) = self.test.as_ref().and_then(|t| t.told.as_ref()).map(Receiver::recv) {
            changed |= self.told(told.expect("the test ends with a report"), settings);
        }
        changed
    }
}

/// Of the texts being typed only the length: a key can get into the wrong field.
impl fmt::Debug for AssistantUi {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("AssistantUi").field("address", &self.address.len()).field("address_seen", &self.address_seen).field("model", &self.model.len()).field("keys", &self.keys).field("test", &self.test).field("models", &self.models).finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
