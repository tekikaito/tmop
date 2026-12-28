//! The panels' state (rules 208, 209 and 212) with a key store, a network and a PC that count.

use super::super::tests::{Net, Page, KEY};
use super::*;
use crate::assistant::ask::tests::{candidates, recorded, says, settings};
use crate::assistant::ask::{NotTested, Sent};
use crate::assistant::config::Mode;
use crate::assistant::provider::Incoming;
use crate::settings::Settings;
use crate::snapshot::Privacy;
use crate::testenv::TempDir;
use crate::tools::presence::Look;
use crate::tools::tests::{disk, id, NOW};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;

const HERE: &str = "http://localhost:11434/v1";
const NET: &str = "https://api.example.com/v1";

/// A page whose assistant is on and tested, and which reads a made-up PC.
pub(in crate::ui::assistant) fn tested(address: &str, net: Net) -> Page {
    let a = settings(address);
    let mut p = Page::new(a.mode, address, StoreKind::System, vec![], net);
    p.a = a;
    p.u.pc = Pc { identity: Arc::new(|| Ok(id())), disk: Arc::new(|_, _| disk(|_| Look::There)), now: || NOW, file: Arc::new(|| None) };
    p
}

/// Answers `content`, once.
pub(in crate::ui::assistant) fn answering(content: &str) -> Net {
    Net { queue: Mutex::new(VecDeque::from([Ok(Incoming::new(200, says(content, "stop")))])), ..Default::default() }
}

pub(in crate::ui::assistant) fn an_answer() -> String {
    json!({"summary": "s", "items": [{"candidate_id": "c1", "explanation": "It is a film.", "suggest": "keep"}]}).to_string()
}

fn subject(kind: Kind) -> Subject {
    if kind == Kind::Cleanup { candidates() } else { recorded(Span::Day) }
}

impl Page {
    /// Presses the button of the page and waits until the panel is ready.
    pub(in crate::ui::assistant) fn open(&mut self, subject: Subject, version: u64) {
        self.u.open_panel(&self.a, subject, version);
        self.settle();
    }

    fn stage(&self, kind: Kind) -> &Stage {
        &self.u.panel(kind).expect("there is a panel").stage
    }

    /// Looks at the threads until `done`.
    pub(in crate::ui::assistant) fn until(&mut self, done: impl Fn(&Page) -> bool) {
        while !done(self) {
            std::thread::yield_now();
            self.u.poll(&mut self.a);
        }
        self.check_no_key();
    }

    /// Threads of a test or a panel so far.
    fn threads(&self) -> usize {
        self.net.limits.lock().unwrap().len()
    }

    /// Opens of the key store, threads and requests.
    fn counts(&self) -> (usize, usize, usize) {
        (self.opened.load(SeqCst), self.threads(), self.requests())
    }

    fn why(&self, kind: Kind) -> &Stopped {
        let Stage::Stopped { why, .. } = self.stage(kind) else { panic!("{:?}", self.u.panel(kind)) };
        why
    }
}

fn waiting() -> Net {
    Net { waits: true, ..answering(&an_answer()) }
}

/// Rule 208: while the assistant is off there is no panel, no thread, no key store and no request.
#[test]
fn off_has_no_panel() {
    for kind in Kind::ALL {
        let mut p = tested(HERE, Net::default());
        p.a.mode = Mode::Off;
        for _ in 0..3 {
            p.u.open_panel(&p.a, subject(kind), 1);
            assert!(p.u.panel(kind).is_none(), "not for one frame");
            p.open(subject(kind), 1);
            p.u.send(&p.a, kind, 1);
            p.settle();
        }
        assert!(p.u.panel(kind).is_none() && !p.u.panel_shown(&p.a, kind) && !p.u.busy());
        assert_eq!((p.counts(), p.calls.load(SeqCst)), ((0, 0, 0), 0));
        // Switched on the counts move, so they mean something.
        p.a.mode = Mode::Local;
        p.open(subject(kind), 1);
        assert_eq!(p.counts(), (1, 1, 0));
        assert!(p.u.panel_shown(&p.a, kind));
    }
}

/// Rule 208: opening sends nothing, however long it is open; *Send* sends once, and what was shown.
#[test]
fn only_send_sends() {
    for kind in Kind::ALL {
        for address in [HERE, NET] {
            let mut p = tested(address, answering(&an_answer()));
            p.open(subject(kind), 1);
            for _ in 0..5 {
                p.u.poll(&mut p.a);
            }
            assert_eq!(p.counts(), (1, 1, 0));
            assert!(!p.u.busy(), "a panel that waits for a person needs no frames");
            let Stage::Ready(sheet) = p.stage(kind) else { panic!("{:?}", p.u) };
            let body = sheet.asks.as_ref().unwrap().body.clone();
            p.u.send(&p.a, kind, 1);
            p.u.send(&p.a, kind, 1);
            assert!(p.u.busy());
            p.settle();
            p.u.send(&p.a, kind, 1);
            p.settle();
            assert_eq!(p.counts(), (1, 1, 1));
            assert_eq!(p.net.sent.lock().unwrap()[0].body(), body.as_bytes());
            assert_eq!(matches!(p.stage(kind), Stage::Answered { .. }), kind == Kind::Cleanup, "an answer about candidates is none about findings");
            if kind == Kind::Findings {
                assert_eq!(p.why(kind), &Stopped::Why(Stop::NotCheckable));
            }
        }
    }
}

/// The key goes with the request, and is in nothing that can be shown.
#[test]
fn the_key_is_only_in_the_request() {
    let mut p = tested(NET, answering(&an_answer()));
    p.look();
    p.type_key(KEY);
    p.store();
    // A stored key drops the last test.
    p.a = settings(NET);
    p.open(candidates(), 1);
    let Stage::Ready(sheet) = p.stage(Kind::Cleanup) else { panic!("{:?}", p.u) };
    let asks = sheet.asks.as_ref().unwrap();
    assert!(asks.has_key && !format!("{asks:?}").contains(KEY));
    let body = asks.body.clone();
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.settle();
    let sent = p.net.sent.lock().unwrap();
    assert!(!sent[0].preview().body.is_empty() && !body.contains(KEY));
    assert_eq!(p.opened.load(SeqCst), 1, "the store of the settings page");
}

/// Rule 209.
#[test]
fn a_model_that_was_not_tested_is_not_asked() {
    for (answers, at, why) in [(true, 0, NotTested::Unknown), (false, 5, NotTested::NoAnswer)] {
        for kind in Kind::ALL {
            let mut p = tested(HERE, Net::default());
            (p.a.probe.answers, p.a.probe.at) = (answers, at);
            p.open(subject(kind), 1);
            assert_eq!(p.why(kind), &Stopped::Why(Stop::NotTested(why)));
            p.u.send(&p.a, kind, 1);
            p.settle();
            assert_eq!(p.counts(), (0, 0, 0));
        }
    }
}

#[test]
fn an_error_of_the_store_is_said() {
    let mut p = Page::new(Mode::Remote, NET, StoreKind::System, vec![Some(KeyError::Refused)], Net::default());
    p.a = settings(NET);
    p.open(candidates(), 1);
    assert_eq!(p.why(Kind::Cleanup), &Stopped::Why(Stop::NotReady(NotReady::KeyStore(KeyError::Refused))));
    assert_eq!(p.counts(), (1, 0, 0));
    // And the store may have changed its mind.
    p.u.pc = tested(NET, Net::default()).u.pc.clone();
    p.open(candidates(), 1);
    assert!(matches!(p.stage(Kind::Cleanup), Stage::Ready(_)));
    assert_eq!(p.opened.load(SeqCst), 1);
}

/// Rule 212: one request at a time, whoever asks.
#[test]
fn one_request_at_a_time() {
    let mut p = tested(HERE, waiting());
    p.open(candidates(), 1);
    p.open(recorded(Span::Day), 1);
    assert_eq!((p.u.may_send(&p.a, Kind::Cleanup, 1), p.u.may_send(&p.a, Kind::Findings, 1), p.u.may_test(&p.a)), (Ok(()), Ok(()), Ok(())));
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.until(|p| p.requests() == 1);
    let running = words::Running::Question(Kind::Cleanup);
    let said = words::running_text(crate::i18n::Lang::En, running).to_string();
    assert_eq!((p.u.may_send(&p.a, Kind::Findings, 1), p.u.may_test(&p.a)), (Err(said), Err(words::CannotTest::Running(running))));
    p.u.send(&p.a, Kind::Findings, 1);
    p.u.start_test(&p.a);
    let calls = p.calls.load(SeqCst);
    p.u.look_again(&p.a);
    p.u.remove_key(&p.a);
    p.u.keep_in_memory(&p.a);
    assert_eq!((p.requests(), p.u.testing(), p.u.keys.work(), p.calls.load(SeqCst)), (1, false, None, calls), "the key is not changed meanwhile");
    // Pressed again, the page's button does not start another one.
    p.u.open_panel(&p.a, candidates(), 1);
    assert!(p.u.panel(Kind::Cleanup).unwrap().asking());
    p.u.cancel_panel(Kind::Cleanup);
    assert!(p.u.panel(Kind::Cleanup).unwrap().cancelling() && p.u.may_send(&p.a, Kind::Findings, 1).is_err(), "it has not ended yet");
    p.settle();
    assert_eq!(p.u.may_send(&p.a, Kind::Findings, 1), Ok(()));
    // The other way round: while the test runs.
    p.u.start_test(&p.a);
    assert_eq!(p.u.may_send(&p.a, Kind::Findings, 1), Err(panel_words::STILL_TESTING.into()));
    p.u.send(&p.a, Kind::Findings, 1);
    assert!(matches!(p.stage(Kind::Findings), Stage::Ready(_)));
    p.u.cancel_test();
    p.settle();
}

/// Rule 212: *Cancel*. The answer was there all the time and is not shown.
#[test]
fn after_a_cancel_nothing_is_shown_and_nothing_more_is_sent() {
    let mut p = tested(HERE, waiting());
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.until(|p| p.requests() == 1);
    p.u.cancel_panel(Kind::Cleanup);
    p.settle();
    assert_eq!((p.why(Kind::Cleanup), p.requests()), (&Stopped::Cancelled, 1));
    // One that was told before the cancel was seen is dropped too.
    let mut p = tested(HERE, waiting());
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.u.cancel_panel(Kind::Cleanup);
    let panel = p.u.panel_mut(Kind::Cleanup).unwrap();
    panel.told(Told::Done(Ok(Checked::Cleanup(Default::default()))));
    assert_eq!(p.why(Kind::Cleanup), &Stopped::Cancelled);
}

/// Rule 212: an answer that comes after a change is dropped, also from a request that did not notice its cancel.
#[test]
fn a_late_answer_is_dropped() {
    for (change, moved) in [("off", None), ("address", Some(())), ("model", Some(()))] {
        let (release, stuck) = channel();
        let mut p = tested(HERE, Net { stuck: Mutex::new(Some(stuck)), ..answering(&an_answer()) });
        p.open(candidates(), 1);
        p.u.send(&p.a, Kind::Cleanup, 1);
        p.until(|p| p.requests() == 1);
        let before = p.a.clone();
        match change {
            "off" => p.a.mode = Mode::Off,
            "address" => p.a.base_url = SavedAddress::from_text("http://localhost:1234/v1"),
            _ => p.a.model = "other".into(),
        }
        p.u.poll(&mut p.a);
        match moved {
            None => assert!(p.u.panel(Kind::Cleanup).is_none(), "{change}"),
            Some(()) => assert_eq!(p.why(Kind::Cleanup), &Stopped::Moved, "{change}"),
        }
        assert!(p.u.busy(), "it is still ending");
        // Back again: the old request still counts as one, and its answer does not come back.
        p.a = before;
        assert_eq!(p.u.may_test(&p.a), Err(words::CannotTest::Running(words::Running::Ending)));
        release.send(()).unwrap();
        p.settle();
        assert!(!p.u.panel(Kind::Cleanup).is_some_and(|p| matches!(p.stage, Stage::Answered { .. })), "{change}");
        assert_eq!((p.requests(), p.u.may_test(&p.a)), (1, Ok(())));
    }
}

/// A change of what does not matter to a request that runs leaves it alone.
#[test]
fn another_setting_does_not_stop_a_request() {
    let (release, stuck) = channel();
    let mut p = tested(HERE, Net { stuck: Mutex::new(Some(stuck)), ..answering(&an_answer()) });
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.a.privacy = Privacy::Numbers;
    p.a.max_tokens += 1;
    p.u.poll(&mut p.a);
    p.u.page_has(Kind::Cleanup, 2);
    release.send(()).unwrap();
    p.settle();
    assert!(matches!(p.stage(Kind::Cleanup), Stage::Answered { .. }));
    assert!(!p.u.panel(Kind::Cleanup).unwrap().is_of(2));
}

type Change = fn(&mut Assistant);

/// Rule 202: another window has saved other settings. *Send* sees it, nothing goes out, and they hold here too.
#[test]
fn another_window_can_forbid_a_question() {
    let forbids: [Change; 4] = [|a| a.mode = Mode::Off, |a| a.base_url = SavedAddress::from_text("http://localhost:1/v1"), |a| a.model = "other".into(), |a| a.privacy = Privacy::Numbers];
    let does_not: [Change; 2] = [|_| {}, |a| a.probe.at += 1];
    let dir = TempDir::new("panel-settings");
    let cases = forbids.iter().map(|c| (c, true)).chain(does_not.iter().map(|c| (c, false)));
    for (n, (change, stops)) in cases.enumerate() {
        let path = dir.join(format!("{n}.json"));
        let mut p = tested(HERE, answering(&an_answer()));
        let on_disk = path.clone();
        p.u.pc.file = Arc::new(move || in_file(&on_disk));
        let mut file = Settings { assistant: p.a.clone(), ..Default::default() };
        file.save(&path).unwrap();
        p.open(candidates(), 1);
        change(&mut file.assistant);
        file.save(&path).unwrap();
        p.u.send(&p.a, Kind::Cleanup, 1);
        if stops {
            assert_eq!(p.why(Kind::Cleanup), &Stopped::SettingsChanged, "{n}");
        }
        p.settle();
        assert_eq!(p.requests(), usize::from(!stops), "{n}");
        assert_eq!(p.a == file.assistant, stops || n == 4, "{n}");
        assert_eq!(p.u.panel(Kind::Cleanup).is_none(), p.a.mode == Mode::Off);
    }
}

/// Without a file that can be read, and while a change made here is still to be saved, this window goes by itself.
#[test]
fn this_window_decides_when_the_file_does_not_say() {
    let dir = TempDir::new("panel-settings");
    let path = dir.join("settings.json");
    for (n, content) in [None, Some("{ damaged".to_string()), Some(Settings::default().to_json())].into_iter().enumerate() {
        if let Some(content) = content {
            std::fs::write(&path, content).unwrap();
        }
        let mut p = tested(HERE, answering(&an_answer()));
        let on_disk = path.clone();
        p.u.pc.file = Arc::new(move || in_file(&on_disk));
        if n == 2 {
            // The file says off, and here it was switched on a moment ago.
            p.u.edited(&mut false);
        }
        p.open(candidates(), 1);
        p.u.send(&p.a, Kind::Cleanup, 1);
        p.settle();
        assert_eq!((p.requests(), p.a.mode), (1, Mode::Local), "{n}");
    }
}

/// While the page reads again it is not known which list it has.
#[test]
fn nothing_is_sent_while_the_page_reads_again() {
    let mut p = tested(HERE, Net::default());
    p.open(recorded(Span::Day), 1);
    p.u.send(&p.a, Kind::Findings, None);
    assert!(p.u.may_send(&p.a, Kind::Findings, None).unwrap_err().contains("reading"));
    p.settle();
    assert!(matches!(p.stage(Kind::Findings), Stage::Ready(_)) && p.requests() == 0);
}

/// With nothing to send there is no *Send* to wait for, so the thread ends.
#[test]
fn a_thread_with_nothing_to_send_ends() {
    let mut p = tested(HERE, Net::default());
    p.open(Subject::Cleanup { scan: crate::pro::candidates::saved::tests::scan(1), groups: vec![], compared: None }, 1);
    let until = Instant::now() + Duration::from_secs(30);
    while p.u.panel(Kind::Cleanup).unwrap().told.is_some() && Instant::now() < until {
        std::thread::yield_now();
        p.u.poll(&mut p.a);
    }
    assert!(p.u.panel(Kind::Cleanup).unwrap().told.is_none() && matches!(p.stage(Kind::Cleanup), Stage::Ready(_)));
}

/// Rule 212: before *Send* any change of the settings makes what was prepared worth nothing.
#[test]
fn what_was_prepared_with_other_settings_is_not_sent() {
    let changes: [Change; 5] = [
        |a| a.privacy = Privacy::Numbers,
        |a| a.max_tokens += 1,
        |a| a.model = "other".into(),
        |a| a.base_url = SavedAddress::from_text("http://localhost:1/v1"),
        |a| a.probe.at += 1,
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let mut p = tested(HERE, Net::default());
        p.open(candidates(), 1);
        change(&mut p.a);
        // In the same frame, before the change was looked at.
        assert!(p.u.may_send(&p.a, Kind::Cleanup, 1).is_err(), "{n}");
        p.u.send(&p.a, Kind::Cleanup, 1);
        p.settle();
        assert_eq!((p.why(Kind::Cleanup), p.requests()), (&Stopped::SettingsChanged, 0), "{n}");
    }
}

#[test]
fn a_new_key_makes_a_new_question() {
    for in_memory in [false, true] {
        let mut p = tested(HERE, Net::default());
        p.open(candidates(), 1);
        p.type_key(KEY);
        if in_memory {
            p.u.keep_in_memory(&p.a);
            assert_eq!(p.why(Kind::Cleanup), &Stopped::SettingsChanged, "at once");
        } else {
            p.u.store_key(&p.a);
        }
        assert!(p.u.may_send(&p.a, Kind::Cleanup, 1).is_err());
        p.a.probe = settings(HERE).probe;
        p.settle();
        assert_eq!((p.why(Kind::Cleanup), p.requests()), (&Stopped::SettingsChanged, 0));
    }
}

/// Also when the saved test stays as it is.
#[test]
fn a_changed_key_alone_is_enough() {
    let mut p = tested(HERE, Net::default());
    p.open(candidates(), 1);
    p.u.panels.key_changed();
    assert_eq!(p.why(Kind::Cleanup), &Stopped::SettingsChanged);
}

/// Rule 212: what the page shows and what is sent are one list.
#[test]
fn an_older_list_is_not_sent() {
    for kind in Kind::ALL {
        let mut p = tested(HERE, Net::default());
        p.open(subject(kind), 1);
        assert!(p.u.may_send(&p.a, kind, 2).is_err());
        p.u.send(&p.a, kind, 2);
        p.u.page_has(kind, 1);
        assert!(matches!(p.stage(kind), Stage::Ready(_)));
        let other = if kind == Kind::Cleanup { Kind::Findings } else { Kind::Cleanup };
        p.open(subject(other), 7);
        p.u.page_has(kind, 2);
        p.settle();
        assert_eq!((p.why(kind), p.requests()), (&Stopped::ListChanged, 0));
        assert!(matches!(p.stage(other), Stage::Ready(_)), "the list of the other page is another one");
    }
}

#[test]
fn closing_keeps_a_request_and_an_answer_and_nothing_else() {
    let mut p = tested(HERE, answering(&an_answer()));
    p.open(candidates(), 1);
    p.u.close_panel(Kind::Cleanup);
    assert!(p.u.panel(Kind::Cleanup).is_none());
    p.settle();
    assert_eq!(p.requests(), 0);
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.u.close_panel(Kind::Cleanup);
    assert!(!p.u.panel_shown(&p.a, Kind::Cleanup) && p.u.panel(Kind::Cleanup).is_some());
    p.settle();
    assert!(matches!(p.stage(Kind::Cleanup), Stage::Answered { .. }));
    p.u.show_panel(Kind::Cleanup);
    assert!(p.u.panel_shown(&p.a, Kind::Cleanup));
    p.u.close_panel(Kind::Cleanup);
    assert!(p.u.panel(Kind::Cleanup).is_some());
    // An answer goes with the assistant.
    p.a.mode = Mode::Off;
    p.settle();
    assert!(p.u.panel(Kind::Cleanup).is_none());
}

/// Rule 212: TMOP closes. A thread that waits for *Send* ends at once; a request that does not end is not waited for
/// longer than the test would be.
#[test]
fn closing_tmop_cancels() {
    let mut p = tested(HERE, waiting());
    p.open(candidates(), 1);
    p.open(recorded(Span::Day), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.until(|p| p.requests() == 1);
    p.u.end(&mut p.a, Duration::from_secs(600), &mut false);
    assert_eq!((p.why(Kind::Cleanup), p.why(Kind::Findings), p.requests()), (&Stopped::Cancelled, &Stopped::Cancelled, 1));

    let (_hold, stuck) = channel();
    let mut p = tested(HERE, Net { stuck: Mutex::new(Some(stuck)), ..Net::default() });
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.until(|p| p.requests() == 1);
    p.u.end(&mut p.a, Duration::from_millis(20), &mut false);
    assert_eq!(p.threads(), 1, "the request has not ended: its end clears this");
}

#[test]
fn a_thread_that_ends_without_a_word_is_said() {
    let mut p = tested(HERE, waiting());
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.u.panel_mut(Kind::Cleanup).unwrap().told = Some(channel().1);
    p.u.poll(&mut p.a);
    assert_eq!(p.why(Kind::Cleanup), &Stopped::Lost);
    p.settle();
}

/// The time limit of the settings, and only counts and names of stages in a debug text.
#[test]
fn a_debug_text_has_no_text_of_the_pc() {
    let mut p = tested(HERE, answering(&an_answer()));
    p.a.timeout_seconds = 77;
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.settle();
    let Stage::Answered { sheet, .. } = p.stage(Kind::Cleanup) else { panic!() };
    assert!(matches!(&sheet.asks.as_ref().unwrap().sent, Sent::Candidates(s) if s.len() == 8));
    let shown = format!("{:?}", p.u);
    assert!(shown.contains("answered") && !shown.contains("film") && !shown.contains("Quux"), "{shown}");
    assert_eq!(*p.net.limits.lock().unwrap(), [Duration::from_secs(77)]);
}
