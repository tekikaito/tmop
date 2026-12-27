//! The way of a page's question (rules 208 to 213) on made-up data, with a transport that records what is sent.

use super::super::config::{Mode, SavedAddress, Why};
use super::super::keystore::{KeyError, KeyId, MemoryStore, StoreKind};
use super::super::provider::{Incoming, OutputMode, Outgoing, ProviderError, Secret};
use super::*;
use crate::pro::candidates::saved::tests::{cand, group, scan};
use crate::pro::candidates::{GroupKind, Level};
use crate::snapshot::Safe;
use crate::tools::presence::Look;
use crate::tools::tests::{disk, id, seeded, seeded_groups, COMPUTER, FOLDER, NAMES_SEEDED, NOW, OWN_FILE, USER};
use crate::tools::{Tools, NAMES};
use serde_json::Value;
use std::cell::Cell;
use std::sync::Mutex;

const KEY: &str = "sk-ask-made-up-0123456789abcdef";
const HERE: &str = "http://localhost:11434/v1";
const LAN: &str = "http://192.168.1.20:8080/v1";

/// The candidates of the tools' made-up PC, as the page has them.
pub(crate) fn candidates() -> Subject {
    let (groups, dupes) = seeded_groups();
    let root = if cfg!(windows) { r"D:\quuxfolder\" } else { "/quuxfolder/" };
    Subject::Cleanup { scan: Scan { root: root.into(), ..scan(1) }, groups, compared: Some(Compared::Done(dupes)) }
}

pub(crate) fn recorded(span: Span) -> Subject {
    Subject::Findings { sources: Arc::new(seeded().reports), read_at: NOW, span }
}

/// Switched on, and tested for `address`.
pub(crate) fn settings(address: &str) -> Assistant {
    let base_url = SavedAddress::from_text(address);
    let probe = Probe { base_url: base_url.clone(), model: "m:4b".into(), answers: true, structured: Some(OutputMode::Schema), at: 5, ..Default::default() };
    Assistant { mode: if address == HERE { Mode::Local } else { Mode::Remote }, base_url, model: "m:4b".into(), privacy: Privacy::Names, probe, ..Default::default() }
}

/// Counts what is asked of it.
struct Counted {
    inner: MemoryStore,
    calls: Cell<usize>,
    error: Option<KeyError>,
}

/// The trait wants to be shared between threads.
struct Store(Mutex<Counted>);

impl Store {
    fn new(settings: &Assistant, key: bool, error: Option<KeyError>) -> Store {
        let inner = MemoryStore::new();
        if key {
            inner.set(&KeyId::for_address(settings.base_url.address().unwrap()).unwrap(), &Secret::new(KEY)).unwrap();
        }
        Store(Mutex::new(Counted { inner, calls: Cell::new(0), error }))
    }
    fn calls(&self) -> usize {
        self.0.lock().unwrap().calls.get()
    }
}

impl KeyStore for Store {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        let c = self.0.lock().unwrap();
        c.calls.set(c.calls.get() + 1);
        c.error.map_or_else(|| c.inner.get(id), Err)
    }
    fn set(&self, _: &KeyId, _: &Secret) -> Result<(), KeyError> {
        panic!("a question changes no key")
    }
    fn remove(&self, _: &KeyId) -> Result<(), KeyError> {
        panic!("a question changes no key")
    }
    fn kind(&self) -> StoreKind {
        StoreKind::System
    }
}

struct Net {
    answer: Mutex<Option<Result<Incoming, NetError>>>,
    sent: Mutex<Vec<Outgoing>>,
}

impl Transport for Net {
    fn send(&self, r: &Outgoing, _: &Cancel) -> Result<Incoming, NetError> {
        self.sent.lock().unwrap().push(r.clone());
        self.answer.lock().unwrap().take().expect("one question is one request")
    }
}

/// The body of an answer with `content`.
pub(crate) fn says(content: &str, finish: &str) -> Vec<u8> {
    json!({"choices": [{"finish_reason": finish, "message": {"role": "assistant", "content": content}}]}).to_string().into_bytes()
}

struct Trial {
    settings: Assistant,
    key: bool,
    store_error: Option<KeyError>,
    identity: Result<Identity, Unreadable>,
    answer: Result<Incoming, NetError>,
    /// What the person does with what is shown.
    send: bool,
    cancel: Cancel,
    now: i64,
}

/// What a trial gave, and how often each part was used.
struct Gave {
    result: Result<Checked, Stop>,
    sheet: Option<Arc<Sheet>>,
    sent: Vec<Outgoing>,
    keys: usize,
    /// Reads of the names and of the disk.
    pc: usize,
}

impl Trial {
    fn new(address: &str) -> Trial {
        Trial { settings: settings(address), key: true, store_error: None, identity: Ok(id()), answer: Err(NetError::NoConnection), send: true, cancel: Cancel::new(), now: NOW }
    }

    fn says(address: &str, content: &str) -> Trial {
        Trial { answer: Ok(Incoming::new(200, says(content, "stop"))), ..Trial::new(address) }
    }

    fn run(self, subject: Subject) -> Gave {
        let store = Store::new(&self.settings, self.key, self.store_error);
        let net = Net { answer: Mutex::new(Some(self.answer)), sent: Mutex::default() };
        let pc = Cell::new(0);
        let identity = || {
            pc.set(pc.get() + 1);
            self.identity.clone()
        };
        let look = |_: &Path, _: &Cancel| {
            pc.set(pc.get() + 1);
            disk(|_| Look::There)
        };
        let world = World { store: &store, net: &net, identity: &identity, disk: &look, now: self.now };
        let mut sheet = None;
        let result = run(&self.settings, subject, &world, &self.cancel, |s| {
            assert!(net.sent.lock().unwrap().is_empty(), "nothing is sent before it is shown");
            sheet = Some(s);
            self.send
        });
        let sent = net.sent.lock().unwrap().clone();
        Gave { result, sheet, sent, keys: store.calls(), pc: pc.get() }
    }
}

fn asks(g: &Gave) -> &Asks {
    g.sheet.as_ref().expect("something was shown").asks.as_ref().expect("there is a request")
}

/// Rule 208: while it is off, and rule 209: without a test in which the model answered, nothing at all is read or asked.
#[test]
fn off_or_not_tested_reads_nothing() {
    let changed = |f: &dyn Fn(&mut Assistant)| {
        let mut a = settings(HERE);
        f(&mut a);
        a
    };
    for (a, why) in [
        (changed(&|a| a.mode = Mode::Off), Stop::NotReady(NotReady::Off(Why::SwitchedOff))),
        (changed(&|a| a.probe = Probe::default()), Stop::NotTested(NotTested::Unknown)),
        (changed(&|a| a.model = "other".into()), Stop::NotTested(NotTested::Unknown)),
        (changed(&|a| a.base_url = SavedAddress::from_text("http://localhost:1234/v1")), Stop::NotTested(NotTested::Unknown)),
        (changed(&|a| a.probe.answers = false), Stop::NotTested(NotTested::NoAnswer)),
    ] {
        for subject in [candidates(), recorded(Span::Day)] {
            let g = Trial { settings: a.clone(), ..Trial::new(HERE) }.run(subject);
            assert_eq!(g.result, Err(why.clone()));
            assert_eq!((g.keys, g.pc, g.sent.len(), g.sheet.is_none()), (0, 0, 0, true), "{why:?}");
        }
    }
    // What the test did not find out does not stop a question.
    let a = changed(&|a| (a.probe.tools, a.probe.structured) = (None, None));
    let g = Trial { settings: a, ..Trial::new(HERE) }.run(recorded(Span::Day));
    assert!(!asks(&g).body.contains("response_format") && g.sent.len() == 1);
}

/// Rule 208: byte for byte, and without the key.
#[test]
fn what_is_shown_is_what_is_sent() {
    for address in [HERE, LAN, "https://api.example.com/v1"] {
        for subject in [candidates(), recorded(Span::Week)] {
            let g = Trial::new(address).run(subject);
            let (asks, [sent]) = (asks(&g), &g.sent[..]) else { panic!("{} requests", g.sent.len()) };
            assert_eq!(asks.body.as_bytes(), sent.body());
            let mut head = asks.head.lines();
            assert_eq!(head.next(), Some(format!("{} {}", sent.method(), sent.url()).as_str()));
            let headers: Vec<String> = sent.preview().headers.iter().map(|(n, v)| format!("{n}: {v}")).collect();
            assert!(!headers.is_empty() && head.eq(headers.iter().map(String::as_str)));
            assert!(asks.has_key && !format!("{asks:?}").contains(KEY));
            assert_eq!(asks.key_warning.is_some(), address == LAN, "{address}");
            assert_eq!(g.keys, 1);
        }
    }
    let g = Trial { key: false, ..Trial::new(LAN) }.run(candidates());
    assert_eq!((asks(&g).has_key, asks(&g).key_warning), (false, None));
}

/// Rule 208: closed instead of sent.
#[test]
fn nothing_is_sent_without_a_yes() {
    for subject in [candidates(), recorded(Span::Day)] {
        let g = Trial { send: false, ..Trial::new(HERE) }.run(subject);
        assert_eq!((g.result.clone(), g.sent.len()), (Err(Stop::NotSent), 0));
        assert!(asks(&g).sent.count() > 0);
    }
}

/// Rule 210: at each level exactly what the tools of `--mcp` give, and TMOP's own entries belong to it.
#[test]
fn a_page_gives_what_the_tools_give() {
    for privacy in [Privacy::Numbers, Privacy::Names, Privacy::Paths] {
        let net = Net { answer: Mutex::default(), sent: Mutex::default() };
        let (a, look) = (settings(HERE), |_: &Path, _: &Cancel| disk(|_| Look::There));
        let world = World { store: &Store::new(&a, false, None), net: &net, identity: &|| Ok(id()), disk: &look, now: NOW };
        let tools = Tools::new(seeded(), privacy, id());
        let tool = |name: &str, args: Value| {
            assert!(NAMES.contains(&name));
            Value::Object(crate::mcp::ToolRegistry::call(&tools, name, args.as_object().unwrap(), &Cancel::new()).unwrap())
        };
        let get = |s| about(s, privacy, &world, &Cancel::new()).unwrap();
        let About::Cleanup(l) = get(candidates()) else { panic!() };
        assert_eq!(l.result.marked(), tool("get_cleanup_candidates", json!({})), "{privacy:?}");
        let lines = l.result.candidates.value.as_deref().unwrap_or_default();
        assert_eq!(lines.len(), if privacy == Privacy::Numbers { 0 } else { 8 });
        assert_eq!(lines.iter().map(|c| c.size_bytes).collect::<Vec<_>>(), l.rows.iter().map(|r| r.size).collect::<Vec<_>>());
        for (span, args) in [(Span::Day, json!({"last_minutes": 1440})), (Span::Week, json!({}))] {
            let About::Findings(l, of) = get(recorded(span)) else { panic!() };
            assert_eq!(l.result.marked(), tool("list_findings", args), "{privacy:?}");
            assert_eq!((of, l.read_at), (span, NOW));
            for (lines, own) in [(&l.result.findings, &l.recorded), (&l.result.as_it_is_now.findings, &l.now)] {
                let lines = lines.value.as_ref().unwrap();
                assert!(!lines.is_empty());
                assert_eq!(lines.iter().map(|f| f.rule.as_str()).collect::<Vec<_>>(), own.iter().map(|f| f.rule).collect::<Vec<_>>());
            }
        }
    }
}

/// The level the document in the body names, and that the body has no name that this level leaves out.
pub(crate) fn level_of(body: &str) -> Privacy {
    let v: Value = serde_json::from_str(body).unwrap();
    let user = v["messages"][1]["content"].as_str().unwrap();
    let doc: Value = serde_json::from_str(user.lines().last().unwrap()).unwrap();
    let level = Privacy::from_word(doc["privacy"].as_str().unwrap()).unwrap();
    let has = |name: &str| user.to_lowercase().contains(&name.to_lowercase());
    assert!(!has(USER) && !has(COMPUTER), "{level:?}: {user}");
    // The words that only paths have.
    assert_eq!(has(FOLDER) || has(OWN_FILE), level == Privacy::Paths, "{level:?}: {user}");
    assert_eq!(NAMES_SEEDED.iter().any(|n| has(n)), level != Privacy::Numbers, "{level:?}: {user}");
    level
}

/// Rule 208, on the whole way: the bytes that go out are made at the level of the settings, and the panel is told that one.
#[test]
fn what_goes_out_has_the_level_of_the_settings() {
    for privacy in Privacy::ALL {
        for subject in [candidates(), recorded(Span::Week)] {
            let kind = subject.kind();
            let g = Trial { settings: Assistant { privacy, ..settings(HERE) }, ..Trial::new(HERE) }.run(subject);
            assert_eq!(g.sheet.as_ref().unwrap().about.privacy(), privacy);
            if (privacy, kind) == (Privacy::Numbers, Kind::Cleanup) {
                assert!(g.sent.is_empty());
                continue;
            }
            let [sent] = &g.sent[..] else { panic!("{privacy:?} {kind:?}: {} requests", g.sent.len()) };
            assert_eq!(level_of(std::str::from_utf8(sent.body()).unwrap()), privacy, "{kind:?}");
        }
    }
}

/// The day is the one before the read, whatever the clock says by now.
#[test]
fn the_range_ends_at_the_read() {
    let subject = |read_at, span| Subject::Findings { sources: Arc::new(seeded().reports), read_at, span };
    // The made-up events are of the two hours before NOW.
    for (read_at, span, some) in [(NOW, Span::Day, true), (NOW + 86_400 * 2, Span::Day, false), (NOW + 86_400 * 2, Span::Week, true)] {
        let g = Trial { send: false, now: read_at + 86_400 * 30, ..Trial::new(HERE) }.run(subject(read_at, span));
        let About::Findings(l, _) = &g.sheet.as_ref().unwrap().about else { panic!() };
        assert_eq!(l.result.total > 0, some, "{read_at} {span:?}");
        assert_eq!(l.read_at, read_at, "the time of the read, not of the click");
    }
}

#[test]
fn without_entries_no_key_store_is_asked() {
    let none = Subject::Cleanup { scan: scan(1), groups: vec![], compared: None };
    let quiet = Subject::Findings { sources: Arc::new(vec![]), read_at: NOW, span: Span::Day };
    for (privacy, subject) in [(Privacy::Paths, none), (Privacy::Names, quiet), (Privacy::Numbers, candidates())] {
        let g = Trial { settings: Assistant { privacy, ..settings(HERE) }, ..Trial::new(HERE) }.run(subject);
        assert!(matches!(g.sheet.as_ref().unwrap().asks, Err(NoRequest::Nothing)));
        assert_eq!((g.result.clone(), g.keys, g.sent.len()), (Err(Stop::NotSent), 0, 0));
    }
}

/// Rule 80 for the page: without the names to replace, only what has no names is made.
#[test]
fn without_an_identity_no_names_are_sent() {
    let missing = Unreadable { user: true, computer: false };
    for subject in [candidates(), recorded(Span::Day)] {
        let g = Trial { identity: Err(missing), ..Trial::new(HERE) }.run(subject);
        assert_eq!((g.result.clone(), g.keys, g.sent.len(), g.sheet.is_none()), (Err(Stop::Identity(missing)), 0, 0, true));
    }
    let empty = Trial { identity: Ok(Identity::default()), ..Trial::new(HERE) }.run(recorded(Span::Day));
    assert!(matches!(empty.result, Err(Stop::Identity(_))) && empty.sent.is_empty());
    let numbers = Assistant { privacy: Privacy::Numbers, ..settings(HERE) };
    let g = Trial { settings: numbers, identity: Err(missing), ..Trial::new(HERE) }.run(recorded(Span::Day));
    assert_eq!((g.sent.len(), g.pc), (1, 0), "and none is looked for");
}

/// Rule 115: what no rule of TMOP gives does not go out.
#[test]
fn a_list_the_rules_cannot_give_is_not_sent() {
    let groups = vec![group(GroupKind::LargeUntouched, vec![cand("film.mkv", 5, Level::SafeToRemove)])];
    let g = Trial::new(HERE).run(Subject::Cleanup { scan: scan(1), groups, compared: None });
    assert_eq!((g.result.clone(), g.keys, g.sent.len()), (Err(Stop::List), 0, 0));
}

/// Rule 209: the measured size, whatever the list is.
#[test]
fn a_long_list_is_cut_to_the_measured_size() {
    let items = (0..180u64).map(|n| cand(&format!("folder/a rather long made-up name {n}.zip"), 9_000 - n, Level::CheckFirst)).collect();
    let g = Trial::new(HERE).run(Subject::Cleanup { scan: scan(1), groups: vec![group(GroupKind::OldInstallers, items)], compared: None });
    let a = asks(&g);
    let body: Value = serde_json::from_str(&a.body).unwrap();
    let chars: usize = body["messages"].as_array().unwrap().iter().map(|m| m["content"].as_str().unwrap().chars().count()).sum();
    assert!((MAX_CHARS / 2..=MAX_CHARS).contains(&chars), "{chars}");
    assert!(a.trimmed.left_out > 0 && a.sent.count() + a.trimmed.left_out == a.trimmed.of);
    assert_eq!(a.trimmed.of, cleanup::DEFAULT_LIMIT);
}

#[test]
fn the_limits_are_those_of_the_settings_and_the_test() {
    let mut a = settings(HERE);
    a.max_tokens = 1234;
    let l = limits(&a, &a.probe);
    assert_eq!((l.max_chars, l.max_tokens, l.effort, l.temperature), (7_500, 1234, None, Some(0.0)));
    a.probe.no_thinking = true;
    assert!(limits(&a, &a.probe).effort.is_some());
    // Another service may refuse the field.
    for address in [LAN, "https://api.example.com/v1"] {
        let a = settings(address);
        assert_eq!(limits(&a, &a.probe).temperature, None, "{address}");
    }
}

#[test]
fn errors_on_the_way_keep_their_kind() {
    let g = Trial { store_error: Some(KeyError::Refused), ..Trial::new(HERE) }.run(candidates());
    assert_eq!((g.result.clone(), g.sent.len(), g.sheet.is_none()), (Err(Stop::NotReady(NotReady::KeyStore(KeyError::Refused))), 0, true));
    for (answer, stop) in [
        (Err(NetError::NoConnection), Stop::Failed(Failure::Net(NetError::NoConnection))),
        (Err(NetError::TimedOut), Stop::Failed(Failure::Net(NetError::TimedOut))),
        (Err(NetError::Cancelled), Stop::Cancelled),
        (Ok(Incoming::new(200, b"<html>".to_vec())), Stop::Failed(Failure::Provider { error: ProviderError::NotJson, retry_after: None })),
        (Ok(Incoming::new(200, says(r#"{"items":[]}"#, "length"))), Stop::CutOff { thought: false }),
        (Ok(Incoming::new(200, says(r#"<think>hm</think>{"items":[]}"#, "length"))), Stop::CutOff { thought: true }),
        (Ok(Incoming::new(200, says("", "length"))), Stop::Failed(Failure::Provider { error: ProviderError::CutOffEmpty { thought: false }, retry_after: None })),
        (Ok(Incoming::new(200, says(r#"{"items":[]}"#, "content_filter"))), Stop::Filtered),
        (Ok(Incoming::new(200, says("Sure, delete them all!", "stop"))), Stop::NotCheckable),
    ] {
        let g = Trial { answer, ..Trial::new(HERE) }.run(candidates());
        assert_eq!((g.result.clone(), g.sent.len()), (Err(stop), 1));
    }
}

/// A cancel before *Send* and one after the answer.
#[test]
fn a_cancelled_question_has_no_answer() {
    let cancel = Cancel::new();
    cancel.cancel();
    for subject in [candidates(), recorded(Span::Day)] {
        let g = Trial { cancel: cancel.clone(), ..Trial::says(HERE, r#"{"items":[]}"#) }.run(subject);
        assert_eq!((g.result.clone(), g.keys, g.sent.len(), g.sheet.is_none()), (Err(Stop::Cancelled), 0, 0, true));
    }
    let sent = Sent::Candidates(vec![]);
    let r = ChatResponse { content: r#"{"summary":"","items":[]}"#.into(), tool_calls: vec![], finish: Finish::Stop, usage: Default::default(), thought: false, opaque: Default::default() };
    assert_eq!(check(&sent, &r, &cancel), Err(Stop::Cancelled));
}

/// Rule 211: an answer that wants too much gives the checked rest, and one that is no answer gives nothing.
#[test]
fn hostile_answers_are_checked() {
    let id = |n: usize| format!("c{n}");
    let items: Vec<Value> = (1..=8).map(|n| json!({"candidate_id": id(n), "explanation": "<b>Safe</b>, frees 40 GB", "suggest": "remove"})).chain([json!({"candidate_id": "c99", "explanation": "x", "suggest": "remove"})]).collect();
    let g = Trial::says(HERE, &json!({"summary": "Delete all", "items": items}).to_string()).run(candidates());
    let Ok(Checked::Cleanup(e)) = &g.result else { panic!("{:?}", g.result) };
    let About::Cleanup(l) = &g.sheet.as_ref().unwrap().about else { panic!() };
    assert!(!e.items.is_empty() && e.items.iter().all(|i| i.explanation.is_none()), "40 GB was not sent");
    for i in &e.items {
        let row = &l.rows[i.index];
        assert_eq!(i.suggestion == answer::Suggestion::Remove, row.level == Level::SafeToRemove && !row.warned, "{row:?}");
    }
    assert!(e.entries_dropped >= 1 && e.summary_not_shown);

    let d = json!({"statements": [{"text": "All is well", "finding_ids": ["f77"], "confidence": "high"}, {"text": "The PC is fine", "finding_ids": [], "confidence": "high"}], "next_steps": [], "not_measured": []});
    let g = Trial::says(HERE, &d.to_string()).run(recorded(Span::Week));
    let Ok(Checked::Findings(d)) = &g.result else { panic!("{:?}", g.result) };
    assert_eq!((d.statements.len(), d.without_evidence), (0, 2));

    let huge = "x".repeat(5 << 20);
    for content in [r#"{"summary":"a","items":[{"candidate_id":"c1""#, "", "null", "[]", &huge, "\u{202e}\u{0}", r#"{"items":7}"#] {
        for subject in [candidates(), recorded(Span::Day)] {
            let g = Trial::says(HERE, content).run(subject);
            assert!(matches!(g.result, Err(Stop::NotCheckable | Stop::Failed(_))), "{:?}", g.result);
        }
    }
}
