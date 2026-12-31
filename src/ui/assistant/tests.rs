//! The page's state and drawing, with a key store and a network that count (rules 196 to 202). Nothing here reaches
//! the store of the system or a network. The words alone are tested in `words_tests.rs`.

use crate::i18n::Lang;
use super::super::words::{self, StepState, Work};
use super::*;
use crate::assistant::config::Mode;
use crate::assistant::keystore::KeyError as E;
use crate::assistant::probe::{Found, Outcome, Skipped};
use crate::assistant::provider::{Incoming, NetError, OutputMode, Outgoing};
use crate::settings::Settings;
use crate::ui::theme;
use eframe::egui::{self, pos2, vec2, Event as Input, Key, Modifiers, PointerButton, Pos2, Rect};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;

pub(crate) const KEY: &str = "sk-page-made-up-0123456789abcdef";
pub(crate) const HERE: &str = "http://localhost:11434/v1";
pub(crate) const NET: &str = "https://api.example.com/v1";

/// Counts every call and gives the queued errors first.
pub(crate) struct Store {
    pub(crate) inner: MemoryStore,
    pub(crate) calls: Arc<AtomicUsize>,
    pub(crate) errors: Mutex<VecDeque<Option<E>>>,
    pub(crate) kind: StoreKind,
}

impl Store {
    pub(crate) fn next(&self) -> Result<(), E> {
        self.calls.fetch_add(1, SeqCst);
        self.errors.lock().unwrap().pop_front().flatten().map_or(Ok(()), Err)
    }
}

impl KeyStore for Store {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, E> {
        self.next()?;
        if self.kind == StoreKind::Environment { Ok(Some(Secret::new(KEY))) } else { self.inner.get(id) }
    }
    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), E> {
        self.next()?;
        self.inner.set(id, key)
    }
    fn remove(&self, id: &KeyId) -> Result<(), E> {
        self.next()?;
        self.inner.remove(id)
    }
    fn kind(&self) -> StoreKind {
        self.calls.fetch_add(1, SeqCst);
        self.kind
    }
}

#[derive(Default)]
pub(crate) struct Net {
    pub(crate) queue: Mutex<VecDeque<Result<Incoming, NetError>>>,
    pub(crate) sent: Mutex<Vec<Outgoing>>,
    /// Holds each request until it is cancelled.
    pub(crate) waits: bool,
    /// Does not notice a cancel: a request goes on until this is dropped, or for a long time.
    pub(crate) stuck: Mutex<Option<Receiver<()>>>,
    /// The time limit each test was started with.
    pub(crate) limits: Mutex<Vec<Duration>>,
}

pub(crate) struct Wire(Arc<Net>);

impl Transport for Wire {
    fn send(&self, r: &Outgoing, cancel: &Cancel) -> Result<Incoming, NetError> {
        self.0.sent.lock().unwrap().push(r.clone());
        if let Some(stuck) = self.0.stuck.lock().unwrap().take() {
            let _ = stuck.recv_timeout(Duration::from_secs(30));
            self.0.limits.lock().unwrap().clear();
        }
        while self.0.waits && !cancel.is_cancelled() {
            std::thread::yield_now();
        }
        self.0.queue.lock().unwrap().pop_front().unwrap_or(Err(NetError::NoConnection))
    }
}

/// The page with its settings, as the App has them.
pub(crate) struct Page {
    pub(crate) a: Assistant,
    pub(crate) u: AssistantUi,
    pub(crate) calls: Arc<AtomicUsize>,
    pub(crate) opened: Arc<AtomicUsize>,
    pub(crate) net: Arc<Net>,
}

impl Page {
    pub(crate) fn new(mode: Mode, address: &str, kind: StoreKind, errors: Vec<Option<E>>, net: Net) -> Page {
        let (calls, opened, net) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(net));
        let store = Mutex::new(Some(Store { inner: MemoryStore::new(), calls: calls.clone(), errors: Mutex::new(errors.into()), kind }));
        let (count, wire) = (opened.clone(), net.clone());
        let open: OpenStore = Arc::new(move || {
            count.fetch_add(1, SeqCst);
            Box::new(store.lock().unwrap().take().expect("the store is opened once"))
        });
        let mut u = AssistantUi::with(open, Arc::new(move |total| {
                wire.limits.lock().unwrap().push(total);
                Box::new(Wire(wire.clone()))
            }));
        let a = Assistant { mode, base_url: SavedAddress::from_text(address), model: "m:4b".into(), ..Default::default() };
        u.sync(&a);
        Page { a, u, calls, opened, net }
    }

    pub(crate) fn simple(mode: Mode, address: &str) -> Page {
        Page::new(mode, address, StoreKind::System, vec![], Net::default())
    }

    /// After each action: the key is nowhere it can be seen.
    pub(crate) fn settle(&mut self) -> bool {
        let changed = self.u.settle(&mut self.a);
        self.check_no_key();
        changed
    }

    pub(crate) fn check_no_key(&self) {
        let saved = Settings { assistant: self.a.clone(), ..Default::default() }.to_json();
        let shown = format!("{:?}", self.u);
        assert!(!saved.contains(KEY) && !shown.contains(KEY), "the key can be seen: {saved} {shown}");
    }

    pub(crate) fn look(&mut self) {
        self.u.look(&self.a);
        self.settle();
    }

    pub(crate) fn type_key(&mut self, key: &str) {
        self.u.keys.draft.text().push_str(key);
        self.check_no_key();
    }

    pub(crate) fn store(&mut self) -> bool {
        self.u.store_key(&self.a);
        self.settle()
    }

    pub(crate) fn set_address(&mut self, text: &str) {
        self.u.address = text.into();
        self.u.commit(&mut self.a);
        self.u.sync(&self.a);
        self.check_no_key();
    }

    pub(crate) fn requests(&self) -> usize {
        self.net.sent.lock().unwrap().len()
    }
}

pub(crate) fn good() -> Net {
    let say = |message| Ok(Incoming::new(200, json!({"choices": [{"finish_reason": "stop", "message": message}]}).to_string().into_bytes()));
    let queue = vec![
        Ok(Incoming::new(200, br#"{"data":[{"id":"m:4b"},{"id":"n"}]}"#.to_vec())),
        say(json!({"content": "OK"})),
        say(json!({"content": "", "tool_calls": [{"id": "1", "function": {"name": "tmop_test", "arguments": "{\"word\":\"hello\"}"}}]})),
        say(json!({"content": "{\"ok\":true,\"words\":[\"hello\"]}"})),
    ];
    Net { queue: Mutex::new(queue.into()), ..Default::default() }
}

// --- the state --------------------------------------------------------------------------------

/// Rule 196. Every action of the page, also those it does not offer then.
#[test]
fn off_asks_nobody() {
    for (mode, address) in [(Mode::Off, HERE), (Mode::Off, NET), (Mode::Local, NET), (Mode::Remote, ""), (Mode::Remote, "http://127.1:11434"), (Mode::Remote, "https://a.example/v1?api-version=1")] {
        let mut p = Page::simple(mode, address);
        p.look();
        p.u.look_again(&p.a);
        p.type_key(KEY);
        p.store();
        p.u.remove_key(&p.a);
        p.u.keep_in_memory(&p.a);
        assert!(p.u.may_test(&p.a).is_err());
        p.u.start_test(&p.a);
        assert!(!p.u.busy() && p.u.test.is_none());
        p.settle();
        assert_eq!((p.opened.load(SeqCst), p.calls.load(SeqCst), p.requests()), (0, 0, 0), "{mode:?} {address}");
    }
    // Switched on the counts move, so they mean something.
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
    p.look();
    assert_eq!((p.opened.load(SeqCst), p.u.keys.has()), (1, Some(Ok(false))));
    let calls = p.calls.load(SeqCst);
    p.look();
    assert_eq!(p.calls.load(SeqCst), calls, "one address is looked up once");
    p.u.start_test(&p.a);
    p.settle();
    assert_eq!(p.requests(), 4);
}

#[test]
fn a_test_is_saved_and_shown() {
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
    p.look();
    p.u.start_test(&p.a);
    assert!(p.u.busy() && p.settle(), "the settings have the result");
    assert_eq!(p.u.test.as_ref().unwrap().steps[3], StepState::Ended(Outcome::Passed(Found::Json(OutputMode::Schema))));
    let probe = p.a.known().expect("it is about what is set");
    assert!(probe.answers && probe.tools == Some(true) && probe.structured == Some(OutputMode::Schema) && probe.no_thinking);
    assert_eq!(p.u.models(&p.a), Some(&["m:4b".to_string(), "n".to_string()][..]));
    // Another model or address: the result does not count, and is there again with the old one.
    p.u.use_model(&mut p.a, "n");
    assert!(p.a.known().is_none());
    p.u.use_model(&mut p.a, "m:4b");
    p.set_address(NET);
    assert!(p.a.known().is_none() && p.u.models(&p.a).is_none());
    p.set_address(HERE);
    assert!(p.a.known().is_some());
}

/// Rule 198: a new or a removed key makes the last test worth nothing. One that was not changed does not.
#[test]
fn another_key_drops_the_last_test() {
    let probe = |url: &str| Probe { base_url: SavedAddress::from_text(url), model: "m:4b".into(), answers: true, at: 5, ..Default::default() };
    let mut p = Page::new(Mode::Remote, NET, StoreKind::System, vec![None, Some(E::Refused), None, None], Net::default());
    p.a.probe = probe(NET);
    p.look();
    p.type_key(KEY);
    assert!(!p.store() && p.a.known().is_some(), "not stored, nothing changed");
    assert!(p.store() && p.a.known().is_none(), "stored");
    assert_eq!(p.a.probe, Probe::default());
    p.a.probe = probe(NET);
    p.u.remove_key(&p.a);
    assert!(p.settle() && p.a.known().is_none(), "removed");
    // The result for another service stays.
    p.a.probe = probe(HERE);
    p.type_key(KEY);
    assert!(p.store());
    assert_eq!(p.a.probe, probe(HERE));
}

/// Rule 200: the typed key goes when the store has it, with the address it was meant for, and with the page.
#[test]
fn a_typed_key_does_not_stay() {
    let mut p = Page::new(Mode::Remote, NET, StoreKind::System, vec![None, Some(E::TimedOut)], Net::default());
    p.look();
    p.type_key(KEY);
    p.store();
    assert_eq!((p.u.keys.has(), p.u.keys.trouble()), (Some(Ok(false)), Some((Work::Set, E::TimedOut))));
    assert!(!p.u.keys.draft.is_empty(), "for another try");
    p.store();
    assert_eq!((p.u.keys.has(), p.u.keys.trouble(), p.u.keys.draft.is_empty()), (Some(Ok(true)), None, true));

    p.type_key(KEY);
    p.set_address("https://other.example/v1");
    assert!(p.u.keys.draft.is_empty(), "it was meant for the other address");
    p.type_key(KEY);
    p.set_address("https://other.example/v2");
    assert!(!p.u.keys.draft.is_empty(), "the same service");
    p.u.leave(&mut p.a);
    assert!(p.u.keys.draft.is_empty());
    // Switched off, and an address that does not fit the mode: the field is gone, and so is what was in it.
    for mode in [Mode::Off, Mode::Local] {
        p.a.mode = Mode::Remote;
        p.u.sync(&p.a);
        p.type_key(KEY);
        p.a.mode = mode;
        p.u.sync(&p.a);
        assert!(p.u.keys.draft.is_empty(), "{mode:?}");
    }
}

/// The key is the one of the address, and the page says so when the address goes elsewhere.
#[test]
fn a_stored_key_stays_with_its_address() {
    let mut p = Page::simple(Mode::Remote, NET);
    p.look();
    p.type_key(KEY);
    p.store();
    assert_eq!(p.u.keys.elsewhere(), None);
    p.set_address("https://api.example.com/v2");
    assert_eq!((p.u.keys.has(), p.u.keys.elsewhere()), (Some(Ok(true)), None), "the path does not count");
    for other in ["http://192.168.1.20:443/v1", "https://api.example.com:8443/v1", "https://b.example.com/v1"] {
        p.set_address(other);
        assert_eq!((p.u.keys.has(), p.u.keys.elsewhere()), (None, Some("https://api.example.com:443")), "{other}");
        p.look();
        assert_eq!((p.u.keys.has(), p.u.keys.elsewhere()), (Some(Ok(false)), Some("https://api.example.com:443")), "{other}");
    }
    p.set_address(NET);
    assert_eq!(p.u.keys.elsewhere(), None);
    p.look();
    assert_eq!(p.u.keys.has(), Some(Ok(true)));
    // The one from the environment goes to whatever address is set.
    let mut p = Page::new(Mode::Remote, NET, StoreKind::Environment, vec![], Net::default());
    p.look();
    p.set_address("https://b.example.com/v1");
    assert_eq!(p.u.keys.elsewhere(), None);
}

/// A store that was asked for one address does not speak for the next.
#[test]
fn an_answer_for_an_earlier_address_is_not_taken_for_this_one() {
    let mut p = Page::simple(Mode::Remote, NET);
    p.look();
    p.type_key(KEY);
    p.u.store_key(&p.a);
    p.set_address("https://b.example.com/v1");
    p.settle();
    assert_eq!((p.u.keys.has(), p.u.keys.elsewhere()), (None, Some("https://api.example.com:443")));
}

/// Rule 201: what is known after each answer of the store, and never "no key" from an error.
#[test]
fn an_error_of_the_store_is_never_no_key() {
    for e in [E::NoStore, E::Refused, E::TimedOut, E::Unreadable, E::Failed(5), E::Unconfirmed] {
        let mut p = Page::new(Mode::Remote, NET, StoreKind::System, vec![Some(e)], Net::default());
        p.look();
        assert_eq!(p.u.keys.has(), Some(Err(e)));
        assert!(p.u.may_test(&p.a).is_err());
        p.u.start_test(&p.a);
        assert_eq!((p.u.test.is_none(), p.requests()), (true, 0));
        p.look();
        assert_eq!(p.u.keys.has(), Some(Err(e)), "it is not asked again and again by itself");
        p.u.look_again(&p.a);
        p.settle();
        assert_eq!(p.u.keys.has(), Some(Ok(false)));
    }
}

#[test]
fn a_thread_that_ends_without_an_answer_is_not_a_yes_or_a_no() {
    for (work, has) in [(Work::Look, E::Failed(-1)), (Work::Set, E::Unconfirmed), (Work::Remove, E::Unconfirmed)] {
        let mut p = Page::simple(Mode::Remote, NET);
        p.u.keys.job = Some((work, channel().1));
        // The key may have been changed, so a result with it does not count any more.
        assert_eq!(p.u.poll(&mut p.a), work != Work::Look);
        assert_eq!((p.u.keys.has(), p.u.keys.work()), (Some(Err(has)), None), "{work:?}");
    }
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
    p.look();
    p.u.start_test(&p.a);
    p.u.test.as_mut().unwrap().told = Some(channel().1);
    assert!(!p.u.poll(&mut p.a) && !p.u.testing() && p.a.known().is_none());
    assert_eq!(p.u.test.as_ref().unwrap().stopped, Some(words::Ended::Lost));
}

#[test]
fn keeping_the_key_in_memory_is_a_choice() {
    let mut p = Page::new(Mode::Remote, NET, StoreKind::System, vec![None, Some(E::Refused)], Net::default());
    p.look();
    p.type_key(KEY);
    p.store();
    assert_eq!((p.u.keys.kind(), p.u.keys.memory()), (Some(StoreKind::System), Memory::NotChosen), "not by itself");
    let calls = p.calls.load(SeqCst);
    p.u.keep_in_memory(&p.a);
    p.settle();
    assert_eq!((p.u.keys.kind(), p.u.keys.memory(), p.u.keys.has(), p.u.keys.draft.is_empty()), (Some(StoreKind::UntilClosed), Memory::Chosen, Some(Ok(true)), true));
    assert_eq!(p.calls.load(SeqCst), calls, "the store of the system is left alone");
}

/// The store of the system may still have a key for the address when a new one is kept in memory instead.
#[test]
fn an_earlier_key_in_the_store_is_not_forgotten() {
    for (before, answer, memory) in [
        (false, E::Refused, Memory::Chosen),
        (false, E::Unconfirmed, Memory::ChosenOverAnother),
        (false, E::OldKeyGone, Memory::ChosenOverAnother),
        (true, E::Refused, Memory::ChosenOverAnother),
    ] {
        let first = if before { vec![None, None, Some(answer)] } else { vec![None, Some(answer)] };
        let mut p = Page::new(Mode::Remote, NET, StoreKind::System, first, Net::default());
        p.look();
        if before {
            p.type_key(KEY);
            p.store();
        }
        p.type_key(KEY);
        p.store();
        p.u.keep_in_memory(&p.a);
        p.settle();
        assert_eq!((p.u.keys.has(), p.u.keys.memory()), (Some(Ok(true)), memory), "{before} {answer:?}");
        p.u.remove_key(&p.a);
        p.settle();
        assert_eq!((p.u.keys.has(), p.u.keys.memory()), (Some(Ok(false)), memory), "{before} {answer:?}");
        // The store was never asked about another address.
        p.set_address("https://b.example.com/v1");
        assert_eq!(p.u.keys.memory(), Memory::ChosenOverAnother);
        p.set_address(NET);
        assert_eq!(p.u.keys.memory(), memory);
    }
}

/// While a test runs its key is not changed, and a new key takes the steps of the old one from the page.
#[test]
fn the_key_and_the_test_do_not_mix() {
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], Net { waits: true, ..good() });
    p.a.timeout_seconds = 77;
    p.look();
    p.u.start_test(&p.a);
    let calls = p.calls.load(SeqCst);
    p.type_key(KEY);
    p.u.store_key(&p.a);
    p.u.remove_key(&p.a);
    p.u.look_again(&p.a);
    p.u.keep_in_memory(&p.a);
    assert_eq!((p.u.keys.work(), p.u.keys.memory()), (None, Memory::NotChosen));
    p.u.cancel_test();
    p.settle();
    // The test itself read the key, once.
    assert!(p.calls.load(SeqCst) <= calls + 2);
    assert_eq!(*p.net.limits.lock().unwrap(), [Duration::from_secs(77)], "the limit of the settings");
    assert!(p.u.test.is_some());
    p.store();
    assert!(p.u.test.is_none(), "its steps were made without this key");
}

#[test]
fn a_long_list_is_cut_and_says_so() {
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
    p.look();
    for (count, shown, left_out) in [(MAX_LIST, MAX_LIST, 0), (MAX_LIST + 1, MAX_LIST, 1), (5000, MAX_LIST, 5000 - MAX_LIST)] {
        p.u.start_test(&p.a);
        let list = (0..count).map(|n| format!("m{n}")).collect();
        p.u.told(Told::Done(Ok(Report { models: Some(list), probe: None })), &mut p.a);
        assert_eq!((p.u.models(&p.a).map(<[_]>::len), p.u.models_left_out(&p.a)), (Some(shown), left_out));
    }
    let w = Window::new(900.0);
    assert!(w.frame(&mut p, vec![]).0.iter().any(|(t, _)| t.starts_with("The list has the first 300 models; 4700 more are left out.")));
    p.set_address(NET);
    assert_eq!(p.u.models_left_out(&p.a), 0);
}

/// TMOP closes while a request runs: it is cancelled, and the end is waited for.
#[test]
fn closing_ends_a_test() {
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], Net { waits: true, ..good() });
    p.look();
    p.u.start_test(&p.a);
    let mut dirty = false;
    p.u.address = "http://localhost:1/v1".into();
    p.u.end(&mut p.a, Duration::from_secs(60), &mut dirty);
    let test = p.u.test.as_ref().unwrap();
    assert!(test.cancel.is_cancelled());
    // The end was taken in, so nothing is left to come.
    assert!(test.told.as_ref().unwrap().recv().is_err());
    assert!(dirty && p.a.base_url.address().unwrap().as_str() == "http://localhost:1/v1", "what was typed is not lost");
    // Without a test there is nothing to wait for.
    Page::simple(Mode::Off, "").u.end(&mut p.a, Duration::from_secs(60), &mut dirty);
}

/// A request that does not end is not waited for longer than was asked.
#[test]
fn closing_does_not_wait_for_ever() {
    let (hold, stuck) = channel();
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], Net { stuck: Mutex::new(Some(stuck)), ..good() });
    p.look();
    p.u.start_test(&p.a);
    while p.requests() == 0 {
        std::thread::yield_now();
    }
    p.u.end(&mut p.a, Duration::from_millis(20), &mut false);
    assert_eq!(p.net.limits.lock().unwrap().len(), 1, "the request has not ended yet");
    drop(hold);
}

/// Rule 202, with files: what [`AssistantUi::save`] writes after each kind of change.
#[test]
fn a_save_writes_only_what_was_changed_here() {
    let dir = crate::testenv::TempDir::new("assistant-save");
    let path = dir.path().join("settings.json");
    let read = || settings::peek(&path).unwrap().unwrap().assistant;
    let start = |net| {
        let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], net);
        p.look();
        (Settings { assistant: p.a.clone(), ..Default::default() }, p)
    };
    let off = |all: &Settings| Settings { assistant: Assistant { mode: Mode::Off, ..all.assistant.clone() }, ..all.clone() }.save(&path).unwrap();

    // Another TMOP switched it off, and here something else is saved.
    let (mut all, mut p) = start(Net::default());
    let mut dirty = false;
    off(&all);
    p.u.tick(&mut all, true, false, || path.clone(), &mut dirty);
    assert!(!dirty);
    p.u.save(&mut all, &path).unwrap();
    assert_eq!((read().mode, all.assistant.mode), (Mode::Off, Mode::Off));

    // The result of a test is saved and does not switch it on again.
    let (mut all, mut p) = start(good());
    off(&all);
    p.u.start_test(&all.assistant);
    while p.u.busy() {
        p.u.tick(&mut all, true, false, || path.clone(), &mut dirty);
        std::thread::yield_now();
    }
    assert!(!dirty, "it is saved already, and nothing else is to be");
    assert_eq!((read().mode, read().probe.tools), (Mode::Off, Some(true)));

    // What the person sets here is saved, once.
    let (mut all, mut p) = start(Net::default());
    off(&all);
    dirty = false;
    p.u.edited(&mut dirty);
    assert!(dirty);
    let nowhere = dir.path().join("settings.json").join("below a file.json");
    assert!(p.u.save(&mut all, &nowhere).is_err());
    p.u.save(&mut all, &path).unwrap();
    assert_eq!(read().mode, Mode::Local, "also after a save that failed");
    off(&all);
    p.u.save(&mut all, &path).unwrap();
    assert_eq!(read().mode, Mode::Off);

    // Typed, and then another page was shown or the window was hidden.
    for (on_page, hidden, left) in [(true, false, false), (false, false, true), (true, true, true), (false, true, true)] {
        let (mut all, mut p) = start(Net::default());
        off(&all);
        (p.u.address, dirty) = ("http://localhost:1/v1".into(), false);
        p.u.sync(&all.assistant);
        p.u.tick(&mut all, on_page, hidden, || path.clone(), &mut dirty);
        assert_eq!(dirty, left, "{on_page} {hidden}");
        p.u.save(&mut all, &path).unwrap();
        assert_eq!(read().base_url.address().unwrap().as_str(), if left { "http://localhost:1/v1" } else { HERE });
    }
}

/// A result is written into the file that is there, and only that: never over one TMOP cannot read, and never with
/// what else this TMOP has set.
#[test]
fn a_result_alone_writes_nothing_else() {
    let dir = crate::testenv::TempDir::new("assistant-result");
    let path = dir.path().join("settings.json");
    let run = |all: &mut Settings| {
        let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
        p.look();
        p.u.start_test(&all.assistant);
        let mut dirty = false;
        while p.u.busy() {
            p.u.tick(all, true, false, || path.clone(), &mut dirty);
            std::thread::yield_now();
        }
        assert!(!dirty && all.assistant.known().is_some(), "the page has it");
        p
    };
    let mine = || {
        let mut s = Settings { assistant: Page::simple(Mode::Local, HERE).a, ..Default::default() };
        s.appearance.theme = "light".into();
        s
    };
    for text in [None, Some(r#"{"version": 99, "assistant": {"mode": "off"}}"#), Some("{ damaged"), Some("")] {
        let _ = std::fs::remove_file(&path);
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap();
        }
        run(&mut mine());
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), text);
    }
    // One that can be read keeps all of its own.
    let mut there = mine();
    there.appearance.theme = "nord".into();
    there.assistant.privacy = crate::snapshot::Privacy::Numbers;
    there.save(&path).unwrap();
    let mut p = run(&mut mine());
    let now = settings::peek(&path).unwrap().unwrap();
    assert_eq!((now.appearance.theme.as_str(), now.assistant.privacy, now.assistant.probe.tools), ("nord", crate::snapshot::Privacy::Numbers, Some(true)));
    assert_eq!(p.u.changed, Changed::default());
    // A file this TMOP may not write is left alone.
    there.save(&path).unwrap();
    let before = std::fs::read_to_string(&path).unwrap();
    run(&mut Settings { read_only: true, ..mine() });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    // Beside a change of the person it waits for that save.
    let mut all = mine();
    let mut dirty = false;
    p.u.edited(&mut dirty);
    p.u.changed.test = true;
    p.u.save_result(&mut all, &path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

/// Rule 198 with two windows: a key that is changed here takes the result of the other window from the file, which
/// this one never saw, and only one that is about the same service.
#[test]
fn a_new_key_drops_a_result_of_another_window() {
    let dir = crate::testenv::TempDir::new("assistant-key");
    let path = dir.path().join("settings.json");
    let probe = |url: &str| Probe { base_url: SavedAddress::from_text(url), model: "m:4b".into(), answers: true, at: 5, ..Default::default() };
    for (about, answer, kept) in [(NET, None, false), ("https://api.example.com/v2", None, false), (HERE, None, true), (NET, Some(E::Refused), true), (NET, Some(E::Unconfirmed), false), (NET, Some(E::OldKeyGone), false)] {
        for edited in [false, true] {
            let mut p = Page::new(Mode::Remote, NET, StoreKind::System, vec![None, answer], Net::default());
            let mut all = Settings { assistant: p.a.clone(), ..Default::default() };
            Settings { assistant: Assistant { probe: probe(about), ..p.a.clone() }, ..Default::default() }.save(&path).unwrap();
            p.look();
            p.type_key(KEY);
            p.u.store_key(&p.a);
            let mut dirty = false;
            if edited {
                p.u.edited(&mut dirty);
            }
            while p.u.busy() {
                p.u.tick(&mut all, true, false, || path.clone(), &mut dirty);
                std::thread::yield_now();
            }
            if edited {
                p.u.save(&mut all, &path).unwrap();
            }
            let now = settings::peek(&path).unwrap().unwrap().assistant.probe;
            assert_eq!(now, if kept { probe(about) } else { Probe::default() }, "{about} {answer:?} {edited}");
        }
    }
}

/// The few lines of the App that nothing else runs without a window. Their parts are tested above.
#[test]
fn the_app_calls_the_page() {
    let app = include_str!("../mod.rs");
    for line in [
        "assistant::AssistantUi::new(shot, launch.assistant_test)",
        "let on_page = self.page == Page::Settings && !self.compact_shown;\n            self.assistant_ui.tick(&mut self.settings, on_page, self.tray_ui.vis.hidden, settings::default_path, &mut self.settings_dirty);",
        "self.assistant_ui.save(&mut self.settings, &path)",
        "self.assistant_ui.end(&mut self.settings.assistant,",
    ] {
        assert_eq!(app.matches(line).count(), 1, "{line}");
    }
    assert!(!app.contains("self.settings.save("), "it would go past rule 202");
    let header = include_str!("../chrome.rs");
    for line in ["let badge = super::assistant::badge(lang, &self.settings.assistant);", "            if let Some(badge) = badge {\n                let room = ", "super::assistant::header_badge(", "super::assistant::readouts_can_stay(&p, badge.as_ref(), left + 8.0, right, readouts_width(&p, &readouts), 20.0, SEARCH_MIN_W)", "super::assistant::badge_response("] {
        assert_eq!(header.matches(line).count(), 1, "{line}");
    }
    assert!(include_str!("../settings_page.rs").contains("super::assistant::rows(ui, &pal, lang, a, u, crate::update::now_secs(), &mut changed);"));
}

/// A `--screenshot=` run does not ask the store of the person whose PC it is, and only it takes `--assistant-test`.
#[test]
fn a_picture_has_its_own_store() {
    assert_eq!((keystore_for(true), keystore_for(false)), (Keystore::Picture, Keystore::System));
    let store = Keystore::Picture.opener()();
    assert_eq!(store.kind(), StoreKind::System);
    let id = KeyId::for_address(&Address::parse(NET).unwrap()).unwrap();
    assert!(store.get(&id) == Ok(None));
    for (picture, asked) in [(false, false), (false, true), (true, false), (true, true)] {
        // Neither opens a store by itself.
        assert_eq!(AssistantUi::new(picture, asked).press_test, picture && asked);
    }
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
    p.u.press_test = true;
    p.u.press_when_ready(&p.a);
    assert!(!p.u.testing(), "the key store was not asked yet");
    p.look();
    p.u.press_when_ready(&p.a);
    assert!(p.u.testing());
    p.settle();
    p.u.press_when_ready(&p.a);
    assert!(!p.u.testing(), "once");
}

/// Switched off or changed while it runs, a test sends nothing more and is not saved.
#[test]
fn a_test_ends_when_what_it_is_about_changes() {
    let changes: [fn(&mut Page); 4] = [
        |p| p.a.mode = Mode::Off,
        |p| p.set_address("http://localhost:1234/v1"),
        |p| {
            p.u.use_model(&mut p.a, "other");
        },
        |p| p.u.cancel_test(),
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], Net { waits: true, ..good() });
        p.look();
        p.u.start_test(&p.a);
        let first = p.net.clone();
        while first.sent.lock().unwrap().is_empty() {
            std::thread::yield_now();
        }
        change(&mut p);
        p.u.poll(&mut p.a);
        assert!(p.u.test.as_ref().unwrap().cancel.is_cancelled(), "{n}");
        assert!(!p.settle());
        assert_eq!((p.requests(), p.a.probe.clone()), (1, Probe::default()), "{n}");
        assert!(p.u.test.as_ref().unwrap().steps.iter().all(|s| *s == StepState::Ended(Outcome::NotRun(Skipped::Cancelled))), "{n}");
    }
}

/// The result of a test that had already ended when the model was changed.
#[test]
fn a_result_for_another_model_is_not_saved() {
    for (model, saved) in [("m:4b", true), ("other", false)] {
        let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
        p.look();
        p.u.start_test(&p.a);
        p.a.model = model.into();
        let probe = Probe { base_url: p.a.base_url.clone(), model: "m:4b".into(), answers: true, at: 5, ..Default::default() };
        assert_eq!(p.u.told(Told::Done(Ok(Report { models: None, probe: Some(probe) })), &mut p.a), saved, "{model}");
        assert_eq!(p.a.probe != Probe::default(), saved, "{model}");
    }
}

#[test]
fn a_key_that_may_not_go_there_stops_the_test() {
    let mut p = Page::new(Mode::Remote, "http://api.example.com/v1", StoreKind::Environment, vec![], good());
    p.look();
    assert!(words::cannot_test(Lang::En, &p.u.may_test(&p.a).unwrap_err()).contains("plain http"));
    p.u.start_test(&p.a);
    assert_eq!((p.u.test.is_none(), p.requests()), (true, 0));
}

/// The field takes any text; the settings get it when the field is left, and only an address that is good.
#[test]
fn typing_is_not_fought_and_nothing_bad_is_saved() {
    let mut p = Page::simple(Mode::Remote, NET);
    p.u.address = "  HTTPS://Api.Example.com:443/v1/\r\n".into();
    p.u.sync(&p.a);
    assert_eq!(p.u.address, "  HTTPS://Api.Example.com:443/v1/\r\n", "not touched while it is typed");
    assert!(!p.u.commit(&mut p.a), "it is the address that was there");
    assert_eq!(p.u.address, NET, "shown as it is asked");
    p.set_address(&format!("https://me:{KEY}@api.example.com"));
    assert!(p.u.address.contains(KEY), "still in the field, to be corrected");
    assert!(p.a.base_url.address().is_none() && matches!(p.a.effective(), Effective::Off(_)));
    p.u.model = "a\u{202e}b".into();
    p.u.commit(&mut p.a);
    assert_eq!((p.a.model.as_str(), p.u.model.as_str()), ("", "a\u{202e}b"));

    // Another page is shown before the field was left.
    let mut p = Page::simple(Mode::Remote, NET);
    p.u.address = "https://b.example/v1".into();
    assert!(p.u.leave(&mut p.a));
    assert_eq!(p.a.base_url.address().unwrap().as_str(), "https://b.example/v1");
    // What another TMOP wrote meanwhile is not gone over, and is in the field when the page comes back.
    p.a.base_url = SavedAddress::from_text(HERE);
    assert!(!p.u.leave(&mut p.a));
    p.u.sync(&p.a);
    p.a.base_url = SavedAddress::from_text(NET);
    assert!(!p.u.leave(&mut p.a), "nothing was typed");
    assert_eq!(p.a.base_url.address().unwrap().as_str(), NET);
    p.a.base_url = SavedAddress::from_text(HERE);
    p.u.sync(&p.a);
    assert_eq!((p.u.address.as_str(), p.a.base_url.address().unwrap().as_str()), (HERE, HERE));
}

#[test]
fn a_preset_fills_in_its_address() {
    let mut p = Page::simple(Mode::Local, "");
    for (i, (word, _, url)) in words::PRESETS.into_iter().enumerate() {
        assert!(p.u.use_preset(&mut p.a, i));
        assert_eq!((p.a.preset.as_str(), p.a.base_url.address().unwrap().as_str(), p.u.address.as_str()), (word, url, url));
        assert!(matches!(p.a.effective(), Effective::On(_)));
    }
    p.set_address("http://localhost:9999/v1");
    assert_eq!(p.a.preset, "", "it is the address of no preset any more");
}

mod props {
    use super::*;
    use proptest::prelude::*;

    /// Texts near an address or a key, and any other.
    fn text() -> impl Strategy<Value = String> {
        prop_oneof![any::<String>(), "(https?://)?[a-z0-9.\\[\\]:@/?#%\u{e9}\u{202e} -]{0,40}", "[ -~\r\n\t]{0,60}", Just("a".repeat(5000))]
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(64))]

        /// Any text in the fields: no panic, an address is saved only when it is good, and the key is not seen.
        #[test]
        fn any_text_in_the_fields_is_safe(address in text(), model in text(), key in text(), mode in 0usize..3) {
            let mut p = Page::simple(words::MODES[mode], NET);
            let lines = words::address_lines(Lang::En, &address, p.a.mode);
            prop_assert!(!lines.is_empty());
            p.u.address = address;
            p.u.model = model;
            p.u.commit(&mut p.a);
            p.u.sync(&p.a);
            p.u.look(&p.a);
            p.u.settle(&mut p.a);
            // Marked, so that it can be found again.
            p.type_key(&key);
            p.type_key(KEY);
            p.u.store_key(&p.a);
            p.u.settle(&mut p.a);
            p.check_no_key();
            let back = Settings::from_json(&Settings { assistant: p.a.clone(), ..Default::default() }.to_json()).unwrap().settings.assistant;
            prop_assert_eq!(back.base_url.address(), p.a.base_url.address());
            prop_assert_eq!(&back.model, &p.a.model);
            let _ = words::may_test(&p.a, p.u.keys.has(), false);
        }
    }
}

// --- the page ---------------------------------------------------------------------------------

pub(crate) struct Window {
    /// Counted up by 0.4 seconds with each frame; egui keeps a text to undo only after some time.
    pub(crate) time: std::cell::Cell<f64>,
    pub(crate) ctx: egui::Context,
    pub(crate) size: egui::Vec2,
    pub(crate) pal: theme::Palette,
}

impl Window {
    pub(crate) fn new(width: f32) -> Window {
        Window::with(width, theme::DARK)
    }

    pub(crate) fn with(width: f32, pal: theme::Palette) -> Window {
        let ctx = egui::Context::default();
        pal.apply(&ctx);
        theme::install_fonts(&ctx, None);
        Window { time: Default::default(), ctx, size: vec2(width, 1400.0), pal }
    }

    /// One frame: the texts with the place of each, and whether the settings changed.
    pub(crate) fn frame(&self, p: &mut Page, events: Vec<Input>) -> (Vec<(String, Rect)>, bool) {
        let mut changed = false;
        let texts = self.draw(events, |ui| crate::ui::assistant::rows(ui, &self.pal, Lang::En, &mut p.a, &mut p.u, 100, &mut changed)).0;
        p.check_no_key();
        (texts, changed)
    }

    /// One frame of `add`: its texts, and what it copied.
    pub(crate) fn draw(&self, events: Vec<Input>, mut add: impl FnMut(&mut egui::Ui)) -> (Vec<(String, Rect)>, Vec<String>) {
        self.time.set(self.time.get() + 0.4);
        let mut out = self.ctx.run_ui(egui::RawInput { time: Some(self.time.get()), events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), ..Default::default() }, |root| {
            egui::CentralPanel::default().show(root, |ui| add(ui));
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
        assert!(!texts.iter().any(|(t, _)| t.contains(KEY)), "the key is drawn");
        let copied = out.platform_output.commands.into_iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t) } else { None });
        (texts, copied.collect())
    }

    pub(crate) fn at(&self, p: &mut Page, text: &str) -> Option<Rect> {
        self.frame(p, vec![]).0.into_iter().find(|(t, _)| t == text).map(|(_, r)| r)
    }

    pub(crate) fn click(&self, p: &mut Page, pos: Pos2) -> bool {
        let press = |pressed| Input::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        [vec![Input::PointerMoved(pos)], vec![press(true)], vec![press(false)]].into_iter().fold(false, |c, events| c | self.frame(p, events).1)
    }

    pub(crate) fn click_on(&self, p: &mut Page, text: &str) -> bool {
        let at = self.at(p, text).unwrap_or_else(|| panic!("{text} is not drawn: {:?}", self.frame(p, vec![]).0));
        self.click(p, at.center())
    }

    pub(crate) fn key(&self, p: &mut Page, key: Key, modifiers: Modifiers) {
        let press = |pressed| Input::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(p, vec![press(true)]);
        self.frame(p, vec![press(false)]);
    }
}

fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()))),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

/// Rule 196, with the page open and drawn many times.
#[test]
fn an_open_page_asks_nobody_while_it_is_off() {
    let w = Window::new(900.0);
    let mut p = Page::simple(Mode::Off, NET);
    for _ in 0..5 {
        let (texts, changed) = w.frame(&mut p, vec![]);
        assert!(!changed && !texts.iter().any(|(t, _)| t == "Key" || t == "Test"));
        assert!(!p.u.poll(&mut p.a));
    }
    assert_eq!((p.opened.load(SeqCst), p.requests(), p.u.busy()), (0, 0, false));
    assert!(w.click_on(&mut p, words::mode_name(Lang::En, words::MODES[2])), "switched on");
    assert_eq!(p.a.mode, Mode::Remote);
    w.frame(&mut p, vec![]);
    p.settle();
    assert_eq!((p.opened.load(SeqCst), p.requests()), (1, 0), "now the key is looked for, and still nothing is sent");
}

/// The key row is far down the page: a store is not asked, and does not ask to be unlocked, before it is seen.
#[test]
fn a_page_that_is_not_scrolled_to_asks_no_store() {
    let mut p = Page::simple(Mode::Remote, NET);
    let w = Window { size: vec2(900.0, 120.0), ..Window::new(900.0) };
    w.frame(&mut p, vec![]);
    w.frame(&mut p, vec![]);
    assert_eq!((p.opened.load(SeqCst), p.u.busy()), (0, false));
}

/// Rules 200 and 201 with real clicks and keys: type, store, undo, remove.
#[test]
fn a_key_is_typed_stored_and_gone_from_the_field() {
    let w = Window::new(900.0);
    let mut p = Page::simple(Mode::Remote, NET);
    w.frame(&mut p, vec![]);
    p.settle();
    let row = w.at(&mut p, "Store").expect("there is a store to use");
    let in_field = pos2(row.left() - 60.0, row.center().y);
    w.click(&mut p, in_field);
    // In two parts, with time between them, so that there would be something to undo.
    w.frame(&mut p, vec![Input::Text(KEY[..10].into())]);
    w.frame(&mut p, vec![Input::Text(KEY[10..].into())]);
    assert_eq!(p.u.keys.draft.text().as_str(), KEY);
    w.click_on(&mut p, "Store");
    p.settle();
    assert_eq!((p.u.keys.has(), p.u.keys.draft.is_empty()), (Some(Ok(true)), true));
    assert!(w.at(&mut p, &words::key_line(Lang::En, Some(StoreKind::System), Some(Ok(true)), None, Memory::NotChosen).text).is_some());
    w.click(&mut p, in_field);
    for _ in 0..3 {
        w.key(&mut p, Key::Z, Modifiers::COMMAND);
    }
    assert!(p.u.keys.draft.is_empty(), "an undo brings nothing back");
    w.click_on(&mut p, "Remove");
    p.settle();
    assert_eq!(p.u.keys.has(), Some(Ok(false)));
}

/// Off, by a click: the key in the field is gone with the same click.
#[test]
fn switching_off_takes_the_typed_key_away() {
    let w = Window::new(900.0);
    let mut p = Page::simple(Mode::Remote, NET);
    w.frame(&mut p, vec![]);
    p.settle();
    p.type_key(KEY);
    assert!(w.click_on(&mut p, "Off"));
    assert!(p.a.mode == Mode::Off && p.u.keys.draft.is_empty());
}

/// Without a mouse: Tab goes from the model to the key and then to *Store*, and Enter in the field stores.
#[test]
fn the_key_can_be_stored_with_the_keyboard() {
    let w = Window::new(900.0);
    let mut p = Page::simple(Mode::Remote, NET);
    w.frame(&mut p, vec![]);
    p.settle();
    let model = w.at(&mut p, "m:4b").unwrap();
    w.click(&mut p, model.center());
    w.key(&mut p, Key::Tab, Modifiers::NONE);
    w.frame(&mut p, vec![Input::Text(KEY.into())]);
    assert_eq!(p.u.keys.draft.text().as_str(), KEY, "the field has the focus");
    w.key(&mut p, Key::Tab, Modifiers::NONE);
    w.frame(&mut p, vec![Input::Text("x".into())]);
    assert_eq!(p.u.keys.draft.text().as_str(), KEY, "it has not any more");
    w.key(&mut p, Key::Space, Modifiers::NONE);
    p.settle();
    assert_eq!(p.u.keys.has(), Some(Ok(true)), "Store was pressed");
    p.u.remove_key(&p.a);
    p.settle();

    let row = w.at(&mut p, "Store").unwrap();
    w.click(&mut p, pos2(row.left() - 60.0, row.center().y));
    w.frame(&mut p, vec![Input::Text(KEY.into())]);
    w.key(&mut p, Key::Enter, Modifiers::NONE);
    p.settle();
    assert_eq!((p.u.keys.has(), p.u.keys.draft.is_empty()), (Some(Ok(true)), true));
}

/// The undo that the key field must not have, in a field that has it: so the test for the key means something. The
/// typed key itself is brought back by an undo only while it is in the field.
#[test]
fn an_undo_works_in_the_other_fields_and_not_for_the_key() {
    let w = Window::new(900.0);
    let mut p = Page::simple(Mode::Remote, NET);
    w.frame(&mut p, vec![]);
    p.settle();
    let type_and_undo = |p: &mut Page, at: Pos2| {
        w.click(p, at);
        for part in ["abc", "def"] {
            w.frame(p, vec![Input::Text(part.into())]);
            for _ in 0..5 {
                w.frame(p, vec![]);
            }
        }
        w.key(p, Key::Z, Modifiers::COMMAND);
    };
    let model = w.at(&mut p, "m:4b").unwrap();
    type_and_undo(&mut p, model.right_center() - vec2(1.0, 0.0));
    assert!(!p.u.model.contains("abcdef"), "{}", p.u.model);
    let row = w.at(&mut p, "Store").unwrap();
    type_and_undo(&mut p, pos2(row.left() - 60.0, row.center().y));
    assert_eq!(p.u.keys.draft.text().as_str(), "abcdef");
}

/// A click on a button takes what is still in a field first.
#[test]
fn a_click_elsewhere_ends_the_typing() {
    let w = Window::new(900.0);
    let mut p = Page::simple(Mode::Remote, NET);
    w.frame(&mut p, vec![]);
    p.settle();
    let at = w.at(&mut p, NET).unwrap();
    w.click(&mut p, at.right_center() - vec2(2.0, 0.0));
    w.key(&mut p, Key::End, Modifiers::NONE);
    w.frame(&mut p, vec![Input::Text("beta".into())]);
    assert_eq!((p.u.address.as_str(), p.a.base_url.address().unwrap().as_str()), ("https://api.example.com/v1beta", NET));
    assert!(w.click_on(&mut p, "Paths"));
    assert_eq!((p.a.base_url.address().unwrap().as_str(), p.a.privacy), ("https://api.example.com/v1beta", crate::snapshot::Privacy::Paths));
}

/// Everything the page says for a key that comes from the environment: there is nothing to store or remove.
#[test]
fn a_key_from_the_environment_cannot_be_changed_here() {
    let w = Window::new(900.0);
    let mut p = Page::new(Mode::Remote, "http://192.168.1.20:8080/v1", StoreKind::Environment, vec![], Net::default());
    w.frame(&mut p, vec![]);
    p.settle();
    let texts: Vec<_> = w.frame(&mut p, vec![]).0.into_iter().map(|(t, _)| t).collect();
    for no in ["Store", "Remove", "Read again"] {
        assert!(!texts.iter().any(|t| t == no), "{no}");
    }
    assert!(texts.iter().any(|t| t.starts_with(crate::assistant::connect::KEY_IN_THE_OPEN)), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Data leaves this PC: 192.168.1.20, in your network."), "{texts:?}");
}

/// The narrowest column the page gets: no control reaches over its label.
#[test]
fn the_rows_fit_the_narrowest_window() {
    // 900 px less the rail, the margins, the section list and those of the card; and some wider ones.
    for width in [500.0, 640.0, 760.0, 900.0] {
        rows_fit(width);
    }
}

fn rows_fit(width: f32) {
    let w = Window::new(width);
    let mut p = Page::new(Mode::Local, HERE, StoreKind::System, vec![], good());
    w.frame(&mut p, vec![]);
    p.settle();
    p.u.start_test(&p.a);
    p.settle();
    let texts = w.frame(&mut p, vec![]).0;
    let find = |t: &str| texts.iter().find(|(x, _)| x == t).unwrap_or_else(|| panic!("{t}: {texts:?}")).1;
    for (label, control) in [("Use", "Off"), ("Program", "Ollama"), ("Address", HERE), ("Model", "Pick from list"), ("What may be sent", "Numbers")] {
        assert!(find(label).right() + 4.0 < find(control).left(), "{label}: {:?} {:?}", find(label), find(control));
    }
    apart(&texts, width);
}

/// No text is over another one or out of the window.
pub(crate) fn apart(texts: &[(String, Rect)], width: f32) {
    for (t, r) in texts {
        assert!(r.left() >= 0.0 && r.right() <= width, "{t}: {r:?}");
    }
    for (i, (a, ra)) in texts.iter().enumerate() {
        for (b, rb) in &texts[..i] {
            let both = ra.shrink(1.0).intersect(rb.shrink(1.0));
            assert!(!both.is_positive() || a.is_empty() || b.is_empty(), "{width}: {a:?} {ra:?} is over {b:?} {rb:?}");
        }
    }
}

// --- the notice in the header -----------------------------------------------------------------

/// Rule 199: in every built-in theme the notice can be read, and in the smallest window it leaves the search its room
/// and always shows the end of the host.
#[test]
fn the_notice_fits_the_header_and_can_be_read() {
    use crate::ui::assistant::{badge_room, header_badge, wash, Badge, BADGE_WIDTH};
    let hosts = ["192.168.178.100", "api.example.com", "generativelanguage.a-rather-long-name.example.com", &"a".repeat(253), "[2001:db8:1111:2222:3333:4444:5555:6666]"];
    let themes = crate::palette::built_in();
    assert_eq!(themes.len(), 7);
    for theme in themes {
        let pal = theme.palette;
        let wash = wash(&pal);
        assert_eq!(wash.a(), 255, "{}", theme.id);
        assert!(theme::contrast(pal.text, wash) >= theme::MIN_CONTRAST, "{}: {}", theme.id, theme::contrast(pal.text, wash));
        let w = Window::with(900.0, pal);
        for host in hosts {
            // `right`: where the buttons begin in a window of 900 px, with TMOP's own title bar and without.
            for (left, right) in [(100.0, 588.0), (100.0, 730.0)] {
                let room = badge_room(left, right, 20.0, 140.0);
                let mut rect = Rect::NOTHING;
                let badge = Badge { host: host.into(), place: "on the internet", lead: "Data leaves this PC:" };
                let mut out = w.ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 72.0))), ..Default::default() }, |root| rect = header_badge(root.painter(), right, 36.0, room, &badge, &pal));
                out.textures_delta.clear();
                let mut texts = Vec::new();
                out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
                assert!(rect.left() - left - 20.0 >= 140.0, "{host}: the search keeps its place ({rect:?})");
                assert!(rect.width() <= *BADGE_WIDTH.end());
                assert_eq!(texts.len(), 2);
                for (t, r) in &texts {
                    assert!(rect.contains_rect(*r), "{t}: {r:?} in {rect:?}");
                }
                let shown = texts[0].0.strip_prefix("Data leaves this PC: ").expect("it begins as it should");
                let end = shown.strip_prefix('\u{2026}').unwrap_or(shown);
                assert!(end.chars().count() >= host.chars().count().min(14) && host.ends_with(end), "{shown}");
                assert_eq!(texts[1].0, "on the internet");
            }
        }
    }
}

/// Rule 199: at every width of the window, with and without TMOP's own title bar and with all readouts at 100 %, a
/// host of a usual length is there in full. The readouts go before it is shortened.
#[test]
fn the_host_comes_before_the_readouts() {
    use crate::ui::assistant::{badge_room, header_badge, readouts_can_stay, Badge};
    use crate::ui::chrome::{readouts_width, SEARCH_MIN_W};
    let full = || "100%".to_string();
    let readouts = [("CPU", full(), false), ("RAM", full(), false), ("DISK", full(), false), ("GPU", full(), false)];
    let w = Window::new(900.0);
    let (mut stayed, mut went) = (0, 0);
    for width in (900..=1500).step_by(10) {
        for buttons in [170.0, 312.0] {
            for host in ["192.168.178.100", "api.example.com", "nas.local"] {
                let (left, badge) = (100.0, Badge { host: host.into(), place: "in your network", lead: "Data leaves this PC:" });
                let mut out = w.ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width as f32, 72.0))), ..Default::default() }, |root| {
                    let p = root.painter();
                    let (mut right, taken) = (width as f32 - buttons, readouts_width(p, &readouts));
                    assert!(readouts_can_stay(p, None, left, right, 9000.0, 20.0, SEARCH_MIN_W), "nothing changes without the notice");
                    assert!(taken > 200.0);
                    if readouts_can_stay(p, Some(&badge), left, right, taken, 20.0, SEARCH_MIN_W) {
                        right -= taken;
                        stayed += 1;
                    } else {
                        went += 1;
                    }
                    let rect = header_badge(p, right, 36.0, badge_room(left, right, 20.0, SEARCH_MIN_W), &badge, &w.pal);
                    assert!(rect.left() - left - 20.0 >= SEARCH_MIN_W, "{width} {buttons} {host}");
                });
                out.textures_delta.clear();
                let mut texts = Vec::new();
                out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
                assert_eq!(texts[0].0, format!("Data leaves this PC: {host}"), "{width} {buttons}");
            }
        }
    }
    assert!(stayed > 0 && went > 0);
}
