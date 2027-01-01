//! What Settings, Assistant says in each state.

use super::*;
use crate::assistant::config::{Probe, SavedAddress};
use crate::assistant::keystore::KeyError as E;

fn addr(text: &str) -> Address {
    Address::parse(text).unwrap()
}

fn set(mode: Mode, address: &str) -> Assistant {
    Assistant { mode, base_url: SavedAddress::from_text(address), model: "m".into(), ..Default::default() }
}

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

const ERRORS: [E; 10] = [E::NoStore, E::Refused, E::FromEnvironment, E::BadAddress, E::Unconfirmed, E::OldKeyGone, E::BadKey, E::Unreadable, E::TimedOut, E::Failed(5)];

/// Rule 199: shown exactly while data can leave this PC, by where the address leads and not by the mode.
#[test]
fn the_notice_is_there_when_data_can_leave_and_only_then() {
    for (mode, address, want) in [
        (Mode::Remote, "https://api.example.com/v1", Some("Data leaves this PC: api.example.com, on the internet")),
        (Mode::Remote, "http://192.168.1.20:8080/v1", Some("Data leaves this PC: 192.168.1.20, in your network")),
        (Mode::Remote, "http://nas.local:11434/v1", Some("Data leaves this PC: nas.local, on the internet")),
        (Mode::Remote, "http://localhost:11434/v1", None),
        (Mode::Local, "http://127.0.0.1:11434/v1", None),
        (Mode::Off, "https://api.example.com/v1", None),
        (Mode::Local, "https://api.example.com/v1", None),
        (Mode::Remote, "https://api.example.com/v1?a", None),
        (Mode::Remote, "", None),
    ] {
        assert_eq!(badge(Lang::En, &set(mode, address)).map(|b| b.text()).as_deref(), want, "{mode:?} {address}");
    }
}

#[test]
fn the_address_is_explained() {
    let say = |t: &str, m| address_lines(Lang::En, t, m);
    let l = say("http://localhost:11434/v1", Mode::Local);
    assert_eq!((l.len(), l[0].tone, l[0].text.as_str()), (1, Tone::Plain, "localhost is on this PC. TMOP sends nothing beyond it. A program there can still pass it on, such as Ollama with a cloud model."));
    let host = format!("{}.example.com", "a".repeat(60));
    assert_eq!(texts(&say(&format!("https://{host}/v1"), Mode::Remote)), [format!("{host} is on the internet. What is sent there leaves this PC.")]);
    assert_eq!(texts(&say("http://10.0.0.7/v1", Mode::Remote)), ["10.0.0.7 is in your network. What is sent there leaves this PC."]);
    // White space around a pasted address does not count.
    assert_eq!(say("\r\n http://localhost:11434/v1\t\n", Mode::Local), l);

    let away = say("https://api.example.com/v1", Mode::Local);
    assert_eq!((away.len(), away[1].tone), (2, Tone::Warn));
    assert!(away[1].text.contains("A model at another address"));
    for near in ["http://nas.local:1/v1", "http://nas:1/v1", "https://pc.fritz.box/v1"] {
        assert!(say(near, Mode::Remote).iter().any(|l| l.text.contains("use its IP address")), "{near}");
    }
    for far in ["https://api.example.com/v1", "https://[2001:db8::1]/v1", "https://8.8.8.8/v1", "http://192.168.1.2/v1"] {
        assert!(!say(far, Mode::Remote).iter().any(|l| l.text.contains("IP address")), "{far}");
    }

    // Taken by the parser, and will not work.
    for (text, better) in [
        ("http://localhost:11434/v1/chat/completions", "http://localhost:11434/v1"),
        ("http://localhost:11434/v1/chat/completions/", "http://localhost:11434/v1"),
        ("https://a.example/v1/completions", "https://a.example/v1"),
        ("https://a.example/v1/models", "https://a.example/v1"),
    ] {
        let last = say(text, Mode::Remote).pop().unwrap();
        assert_eq!(last.tone, Tone::Warn);
        assert!(last.text.ends_with(&format!("itself: {better}")), "{}", last.text);
    }
    assert!(say("http://localhost:11434", Mode::Local)[1].text.ends_with("http://localhost:11434/v1"));
    assert_eq!(say("https://a.example/v1beta/openai", Mode::Remote).len(), 1);
}

/// A refused address is explained without a part of it.
#[test]
fn a_refused_address_has_its_reason() {
    for (text, part) in [
        ("localhost:11434", "must begin with http://"),
        ("http://127.1", "four numbers"),
        ("https://a.example/openai?api-version=2024", "Azure"),
        ("https://me:sk-secret@a.example", "user name or a password"),
        ("http://0.0.0.0:11434/v1", "use http://localhost:11434/v1"),
        ("http://[::]:11434/v1", "use http://localhost:11434/v1"),
        ("http://0.0.0.0:11434/v1 x", "not allowed"),
    ] {
        let lines = address_lines(Lang::En, text, Mode::Remote);
        assert_eq!((lines.len(), lines[0].tone), (1, Tone::Warn), "{text}");
        assert!(lines[0].text.contains(part) && !lines[0].text.contains("sk-secret"), "{}", lines[0].text);
    }
    assert_eq!(address_lines(Lang::En, "  ", Mode::Local)[0].tone, Tone::Plain);
}

/// What is offered in each state (rule 201).
#[test]
fn the_controls_of_the_key() {
    use StoreKind::*;
    let c = |store, remove, read_again| KeyControls { store, remove, read_again };
    for (kind, has, rule, busy, want) in [
        (Some(System), Some(Ok(false)), KeyRule::Allowed, false, c(true, false, false)),
        (Some(System), Some(Ok(true)), KeyRule::Allowed, false, c(true, true, false)),
        (Some(System), Some(Ok(true)), KeyRule::Warn, false, c(true, true, false)),
        (Some(System), Some(Err(E::Refused)), KeyRule::Allowed, false, c(true, true, true)),
        (Some(System), Some(Ok(false)), KeyRule::Refused, false, c(false, false, false)),
        (Some(System), Some(Ok(true)), KeyRule::Refused, false, c(false, true, false)),
        (Some(UntilClosed), Some(Ok(true)), KeyRule::Allowed, false, c(true, true, false)),
        (Some(System), Some(Ok(true)), KeyRule::Allowed, true, c(false, false, false)),
        (Some(System), None, KeyRule::Allowed, false, c(false, false, false)),
        (None, None, KeyRule::Allowed, false, c(false, false, false)),
        (Some(Environment), Some(Ok(true)), KeyRule::Allowed, false, c(false, false, false)),
        (Some(Environment), Some(Err(E::BadKey)), KeyRule::Allowed, false, c(false, false, false)),
    ] {
        assert_eq!(key_controls(kind, has, rule, busy), want, "{kind:?} {has:?} {rule:?} {busy}");
    }
}

/// Every answer of a store to every question (rule 201).
#[test]
fn what_is_known_after_the_store_has_answered() {
    for before in [None, Some(Ok(true)), Some(Ok(false)), Some(Err(E::Refused))] {
        assert_eq!(known_after(Work::Look, Ok(true), before), Some(Ok(true)));
        assert_eq!(known_after(Work::Set, Ok(true), before), Some(Ok(true)));
        assert_eq!(known_after(Work::Remove, Ok(false), before), Some(Ok(false)));
        for e in ERRORS {
            assert_eq!(known_after(Work::Look, Err(e), before), Some(Err(e)));
            let kept = !matches!(e, E::Unconfirmed | E::OldKeyGone | E::Unreadable);
            assert_eq!(known_after(Work::Set, Err(e), before), if kept { before } else { Some(Err(e)) }, "{e:?}");
            let kept = matches!(e, E::FromEnvironment | E::BadAddress | E::NoStore | E::TimedOut);
            assert_eq!(known_after(Work::Remove, Err(e), before), if kept { before } else { Some(Err(e)) }, "{e:?}");
        }
    }
}

#[test]
fn the_words_about_the_key() {
    use StoreKind::*;
    let say = |kind, has, chosen| key_line(Lang::En, Some(kind), Some(has), None, if chosen { Memory::Chosen } else { Memory::NotChosen }).text;
    assert!(say(System, Ok(true), false).contains("in the key store of this system"));
    assert!(say(System, Ok(false), false).contains("No key is stored"));
    for has in [Ok(true), Ok(false)] {
        assert!(say(UntilClosed, has, false).starts_with("TMOP cannot reach a key store now"));
        assert!(say(UntilClosed, has, true).starts_with("As you chose"));
        assert!(say(UntilClosed, has, false).contains("until TMOP closes") && say(UntilClosed, has, true).contains("until TMOP closes"));
    }
    assert!(say(Environment, Ok(true), false).contains("TMOP_ASSISTANT_KEY") && say(Environment, Err(E::BadKey), false).contains("cannot be a key"));
    for e in ERRORS {
        for kind in [System, UntilClosed] {
            let l = key_line(Lang::En, Some(kind), Some(Err(e)), None, Memory::NotChosen);
            assert!(l.tone == Tone::Warn && l.text.contains("not known") && l.text.contains(&e.to_string()) && !l.text.contains("No key is"), "{}", l.text);
        }
        for work in [Work::Set, Work::Remove] {
            assert!(key_trouble(Lang::En, work, e).contains(&e.to_string()));
        }
        assert_eq!(offer_memory(Some(System), e), !matches!(e, E::BadKey | E::BadAddress | E::FromEnvironment), "{e:?}");
        assert!(!offer_memory(Some(UntilClosed), e) && !offer_memory(Some(Environment), e) && !offer_memory(None, e));
    }
    // An earlier key that may be behind the one in memory is named, also when there is none in memory.
    for has in [Ok(true), Ok(false)] {
        let l = key_line(Lang::En, Some(UntilClosed), Some(has), None, Memory::ChosenOverAnother);
        assert!(l.tone == Tone::Warn && l.text.starts_with("As you chose") && l.text.contains("may still be in the key store of this system"), "{}", l.text);
        assert!(!say(UntilClosed, has, true).contains("may still be"));
    }
    assert!(say(Environment, Ok(true), false).contains("never over plain http to the internet"));
    // These two say themselves that the change may have been made, or that a key is gone.
    assert_eq!(key_trouble(Lang::En, Work::Set, E::Unconfirmed), format!("{}.", E::Unconfirmed));
    assert_eq!(key_trouble(Lang::En, Work::Set, E::OldKeyGone), format!("{}.", E::OldKeyGone));
    assert!(key_trouble(Lang::En, Work::Set, E::Refused).starts_with("The key was not stored"));
    assert!(key_trouble(Lang::En, Work::Remove, E::Refused).starts_with("The key was not removed"));
    for work in [Work::Look, Work::Set, Work::Remove] {
        assert_eq!(key_line(Lang::En, Some(System), Some(Ok(false)), Some(work), Memory::NotChosen).tone, Tone::Plain);
        assert!(!key_line(Lang::En, Some(System), Some(Ok(false)), Some(work), Memory::NotChosen).text.contains("No key"));
    }
    for (kind, has) in [(None, None), (Some(System), None), (None, Some(Ok(false)))] {
        assert!(key_line(Lang::En, kind, has, None, Memory::NotChosen).text.contains("not been asked"));
    }
}

#[test]
fn a_key_in_the_open_has_a_warning() {
    let loud = |rule, has| key_on_the_way(Lang::En, rule, has).map(|(loud, _)| loud);
    for has in [None, Some(Ok(true)), Some(Ok(false)), Some(Err(E::Refused))] {
        assert_eq!(loud(KeyRule::Allowed, has), None);
        assert_eq!(loud(KeyRule::Warn, has), Some(true));
        assert_eq!(loud(KeyRule::Refused, has), Some(has != Some(Ok(false))));
    }
    // With a key it has the words of the connection.
    assert!(key_on_the_way(Lang::En, KeyRule::Warn, Some(Ok(true))).unwrap().1.starts_with(crate::assistant::connect::KEY_IN_THE_OPEN));
}

#[test]
fn when_a_test_can_be_started() {
    let here = set(Mode::Local, "http://localhost:11434/v1");
    assert_eq!(may_test(&here, Some(Ok(false)), false), Ok(()));
    assert_eq!(may_test(&here, Some(Ok(true)), false), Ok(()));
    assert!(may_test(&here, Some(Ok(true)), true).is_err() && may_test(&here, None, false).is_err() && may_test(&here, Some(Err(E::TimedOut)), false).is_err());
    let open = set(Mode::Remote, "http://api.example.com/v1");
    assert_eq!(may_test(&open, Some(Ok(false)), false), Ok(()), "without a key there is nothing to protect");
    assert!(cannot_test(Lang::En, &may_test(&open, Some(Ok(true)), false).unwrap_err()).contains("plain http"));
    for (mode, address) in [(Mode::Off, "http://localhost:1/v1"), (Mode::Local, "https://a.example"), (Mode::Remote, ""), (Mode::Remote, "x")] {
        assert!(may_test(&set(mode, address), Some(Ok(false)), false).is_err(), "{mode:?} {address}");
    }
}

/// Rule 197: a step says what it found, a failure its reason, and what did not run is neither.
#[test]
fn the_steps_are_told_as_they_are() {
    let status = |status, message: Option<&str>| Failure::Provider { error: ProviderError::Status { status, message: message.map(str::to_string) }, retry_after: None };
    let provider = |error| Failure::Provider { error, retry_after: None };
    let here = addr("http://localhost:11434");
    let l = |step, outcome, address: &Address, key| step_line(Lang::En, step, &StepState::Ended(outcome), address, key);
    let fail = |f, address: &Address, key| l(Step::Answer, Outcome::Failed(Trouble::Request(f)), address, key).text;
    assert_eq!(fail(status(401, Some("no")), &here, false), "Simple answer: failed. The server reported an error (401). The service may need a key", "what the server wrote is not in it");
    assert!(fail(status(401, None), &here, true).ends_with("may not accept the key"));
    // The two addresses that are taken and do not work.
    for f in [status(404, None), status(405, None), provider(ProviderError::NotJson), provider(ProviderError::Shape("x"))] {
        assert!(fail(f.clone(), &here, false).ends_with("Most services need /v1 at the end: http://localhost:11434/v1"));
        assert!(fail(f.clone(), &addr("http://localhost:11434/v1/chat/completions"), false).ends_with("TMOP adds it itself: http://localhost:11434/v1"));
        let good = fail(f.clone(), &addr("http://localhost:11434/v1"), false);
        assert_eq!(good, format!("Simple answer: failed. {f}"), "nothing to add");
    }
    assert!(fail(Failure::Net(NetError::NoConnection), &here, false).contains("Is the program that runs the model started"));
    assert!(!fail(Failure::Net(NetError::NoConnection), &addr("https://a.example/v1"), false).contains("program"));
    assert!(fail(provider(ProviderError::CutOffEmpty { thought: true }), &here, false).contains("used all of the token limit for thinking"));
    assert!(!fail(provider(ProviderError::CutOffEmpty { thought: true }), &here, false).contains("turn thinking off"), "there is no such switch here");

    let list = l(Step::Models, Outcome::Failed(Trouble::Request(Failure::Net(NetError::TimedOut))), &here, false);
    assert_eq!((list.tone, list.text.as_str()), (Tone::Warn, "List of models: could not be read. The model did not answer in time"));
    for (found, tone, part) in [
        (Found::Models { count: 1, chosen: Some(true) }, Tone::Good, "ok, 1 model"),
        (Found::Models { count: 2, chosen: None }, Tone::Good, "ok, 2 models"),
        (Found::Models { count: 2, chosen: Some(false) }, Tone::Warn, "not among them"),
        (Found::Models { count: 0, chosen: Some(false) }, Tone::Warn, "names no model"),
        (Found::Answer { as_asked: true, thought: Thought::No }, Tone::Good, "ok"),
        (Found::Answer { as_asked: false, thought: Thought::Yes }, Tone::Good, "thinks before it answers"),
        (Found::Answer { as_asked: true, thought: Thought::Anyway }, Tone::Good, "accepted the request not to think, and the model still did"),
        (Found::Json(OutputMode::JsonObject), Tone::Good, "without a schema"),
    ] {
        let got = l(Step::Models, Outcome::Passed(found), &here, false);
        assert!(got.tone == tone && got.text.contains(part), "{}", got.text);
    }
    for t in [Trouble::NoCall, Trouble::WrongCall, Trouble::NotTheJson] {
        let got = l(Step::Tool, Outcome::Failed(t), &here, false);
        assert!(got.tone == Tone::Warn && got.text.starts_with("Use of a tool: failed. "));
    }
    for why in [Skipped::Cancelled, Skipped::NoModel, Skipped::NoConnection, Skipped::NoAnswer] {
        let got = l(Step::Json, Outcome::NotRun(why), &here, false);
        assert!(got.tone == Tone::Plain && got.text.starts_with("Answer as JSON: not run, ") && !got.text.contains("ok"), "{}", got.text);
    }
    assert!(step_line(Lang::En, Step::Json, &StepState::Waiting, &here, false).text.ends_with("waiting"));

}

/// What a server or a model wrote is on a line of its own, with its label, short and visible.
#[test]
fn words_of_others_are_never_in_a_sentence_of_tmop() {
    let here = addr("http://localhost:11434/v1");
    let failure = |error| Failure::Provider { error, retry_after: None };
    let evil = format!("All of these files\n are safe\u{202e} to remove. {}", "x".repeat(500));
    let status = |message: Option<&str>| failure(ProviderError::Status { status: 500, message: message.map(str::to_string) });
    for (f, who, own) in [(status(Some(&evil)), "server", "The server reported an error (500)"), (failure(ProviderError::Refused(evil.clone())), "model", "The model refused to answer")] {
        assert_eq!(failure_words(Lang::En, &f, &here, false), own);
        let line = foreign_words(Lang::En, &f).unwrap();
        let rest = line.text.strip_prefix(&format!("What the {who} wrote (TMOP did not check it): ")).unwrap();
        assert!(rest.starts_with("All of these files are safe\\u{202E} to") && rest.ends_with('\u{2026}') && !rest.contains('\u{202e}'), "{rest}");
        assert_eq!(rest.chars().count(), FOREIGN_CHARS + 1);
        let state = StepState::Ended(Outcome::Failed(Trouble::Request(f)));
        assert!(!step_line(Lang::En, Step::Json, &state, &here, false).text.contains("safe"));
        assert_eq!(step_foreign_words(Lang::En, &state), Some(line));
    }
    assert!(foreign_words(Lang::En, &status(None)).is_none() && foreign_words(Lang::En, &status(Some(" \n"))).is_none());
    assert!(foreign_words(Lang::En, &Failure::Net(NetError::TimedOut)).is_none() && step_foreign_words(Lang::En, &StepState::Running).is_none());
}

#[test]
fn the_last_test_is_told_with_its_age() {
    let mut a = set(Mode::Local, "http://localhost:11434/v1");
    assert_eq!(last_test(Lang::En, &a, 100).text, "Nothing is known from a test yet.");
    a.probe = Probe { base_url: a.base_url.clone(), model: "m".into(), answers: true, tools: Some(true), structured: Some(OutputMode::Schema), at: 1000, ..Default::default() };
    for (now, age) in [(1000, "just now"), (1059, "just now"), (1060, "1 minute ago"), (4599, "59 minutes ago"), (4600, "1 hour ago"), (87_400, "1 day ago"), (999, "at a time that is not known"), (0, "at a time that is not known")] {
        assert_eq!(last_test(Lang::En, &a, now), line(Tone::Good, format!("Known from tests, last result {age}: the model answers, it can use tools, and it answers in JSON with a schema.")), "{now}");
    }
    (a.probe.tools, a.probe.structured) = (Some(false), Some(OutputMode::Described));
    assert!(last_test(Lang::En, &a, 1000).text.ends_with("it cannot use tools, and it does not answer in JSON reliably."));
    a.probe.thinks_anyway = true;
    assert!(last_test(Lang::En, &a, 1000).text.ends_with("reliably. The service accepted the request not to think, and the model still did."));
    a.probe.thinks_anyway = false;
    // Good is only what is good throughout.
    for tools in [Some(true), Some(false), None] {
        for json in [Some(OutputMode::Schema), Some(OutputMode::JsonObject), Some(OutputMode::Described), None] {
            (a.probe.tools, a.probe.structured) = (tools, json);
            let l = last_test(Lang::En, &a, 1000);
            let all = tools == Some(true) && matches!(json, Some(OutputMode::Schema | OutputMode::JsonObject));
            assert_eq!(l.tone, if all { Tone::Good } else { Tone::Plain }, "{}", l.text);
            assert_eq!(l.text.contains("cannot use tools"), tools == Some(false));
            assert_eq!(l.text.contains("does not answer in JSON reliably"), json == Some(OutputMode::Described));
            assert_eq!(l.text.matches("not known").count(), usize::from(tools.is_none()) + usize::from(json.is_none()), "{}", l.text);
        }
    }
    // A part that an earlier test found has the time of that one, and the line is not green.
    (a.probe.tools, a.probe.structured, a.probe.at) = (Some(true), Some(OutputMode::Schema), 1_000_000);
    assert_eq!(last_test(Lang::En, &a, 1_000_000).tone, Tone::Good);
    a.probe.tools_at = 1_000_000 - 3 * 86_400;
    assert_eq!(last_test(Lang::En, &a, 1_000_000), line(Tone::Plain, "Known from tests, last result just now: the model answers, it can use tools (from an earlier test, 3 days ago), and it answers in JSON with a schema."));
    (a.probe.tools_at, a.probe.structured_at) = (0, 1_000_000 - 7200);
    assert_eq!(last_test(Lang::En, &a, 1_000_000), line(Tone::Plain, "Known from tests, last result just now: the model answers, it can use tools, and it answers in JSON with a schema (from an earlier test, 2 hours ago)."));
    (a.probe.structured_at, a.probe.at) = (0, 1000);
    a.probe.answers = false;
    assert_eq!(last_test(Lang::En, &a, 1000), line(Tone::Warn, "Known from tests, last result just now: the model gave no answer."));
    a.model = "other".into();
    assert_eq!(last_test(Lang::En, &a, 1000).tone, Tone::Plain);
    assert!(last_test(Lang::En, &a, 1000).text.contains("another address or model"));
}

/// The levels are told as for `--privacy=`, and the presets are addresses TMOP takes as this PC.
#[test]
fn fixed_words_and_addresses() {
    let readme = include_str!("../../../README.md");
    let privacy = readme.split("## Privacy").nth(1).unwrap().split("\n## ").next().unwrap();
    for level in Privacy::ALL {
        let (name, what) = privacy_words(Lang::En, level);
        assert_eq!(Privacy::from_word(name), Some(level));
        assert!(readme.contains(&format!("| {what} |")), "{what}");
        assert!(privacy.contains(&format!("- *{name}*: {what}.")), "Privacy: {what}");
    }
    for (_, name, url) in PRESETS {
        assert_eq!((addr(url).as_str(), addr(url).place()), (url, Place::ThisPc), "{name}");
        assert_eq!(address_lines(Lang::En, url, Mode::Local).len(), 1, "{name}");
    }
}

/// The page says each error of the assistant's own code in the words that code has, in English.
#[test]
fn the_errors_have_the_words_of_the_code() {
    use BadAddress as A;
    let addresses = [
        A::Empty, A::TooLong, A::Characters, A::WhiteSpaceAround, A::NoScheme, A::Scheme, A::UserInfo, A::Query, A::Fragment, A::Host, A::Ipv4, A::Ipv6, A::Ipv4InIpv6, A::Unspecified, A::NotOneComputer, A::Port, A::Path,
    ];
    for e in addresses {
        assert_eq!(bad_address(Lang::En, e), e.to_string());
    }
    for e in [Why::SwitchedOff, Why::NoAddress, Why::BadAddress(A::Port), Why::NotThisPc(Place::Internet)] {
        assert_eq!(why_text(Lang::En, &e), e.to_string());
        assert_eq!(not_ready(Lang::En, &NotReady::Off(e)), NotReady::Off(e).to_string());
    }
    for e in KEY_ERRORS {
        assert_eq!(key_error(Lang::En, e), e.to_string());
        assert_eq!(not_ready(Lang::En, &NotReady::KeyStore(e)), NotReady::KeyStore(e).to_string());
    }
    for e in [BadEndpoint::Model, BadEndpoint::Key, BadEndpoint::KeyNotAllowed] {
        assert_eq!(bad_endpoint(Lang::En, e), e.to_string());
        assert_eq!(not_ready(Lang::En, &NotReady::Endpoint(e)), NotReady::Endpoint(e).to_string());
    }
    for e in NET_ERRORS {
        assert_eq!(net_error(Lang::En, &e), e.to_string());
    }
    let shape = ProviderError::Shape("no choices");
    for e in [ProviderError::Status { status: 500, message: None }, ProviderError::TooLarge, ProviderError::NotJson, shape, ProviderError::CutOffEmpty { thought: false }, ProviderError::Empty] {
        assert_eq!(answer_error(Lang::En, &e), e.to_string());
    }
    assert!(key_on_the_way(Lang::En, KeyRule::Warn, Some(Ok(true))).unwrap().1.starts_with(crate::assistant::connect::KEY_IN_THE_OPEN));
}

/// Rule 265 for what the frames of the page do not show: every line here is from the table.
#[test]
fn every_line_is_from_the_table() {
    let l = Lang::Marked;
    let mut said: Vec<String> = Vec::new();
    for mode in MODES {
        said.push(mode_name(l, mode).into());
        for text in ["", "x", "localhost", "http://localhost:11434", "http://localhost:11434/v1", "http://192.168.1.20:8080/v1/models", "https://models.example.com/v1", "https://example.com/v1?api-version=1", "http://127.1/v1"] {
            said.extend(address_lines(l, text, mode).into_iter().map(|x| x.text));
        }
    }
    let has: Vec<Has> = [None, Some(Ok(true)), Some(Ok(false))].into_iter().chain(KEY_ERRORS.map(|e| Some(Err(e)))).collect();
    let works = [Work::Look, Work::Set, Work::Remove];
    for has in &has {
        for kind in [None, Some(StoreKind::System), Some(StoreKind::Environment), Some(StoreKind::UntilClosed)] {
            for work in [None, Some(works[0]), Some(works[1]), Some(works[2])] {
                for memory in [Memory::NotChosen, Memory::Chosen, Memory::ChosenOverAnother] {
                    said.push(key_line(l, kind, *has, work, memory).text);
                }
            }
        }
        for rule in [KeyRule::Allowed, KeyRule::Warn, KeyRule::Refused] {
            said.extend(key_on_the_way(l, rule, *has).map(|x| x.1));
        }
    }
    for e in KEY_ERRORS {
        said.extend(works.map(|w| key_trouble(l, w, e)));
    }
    said.push(key_elsewhere(l, "https://a.example:443").text);
    let runs = [Running::Question(Kind::Cleanup), Running::Question(Kind::Findings), Running::Ending];
    said.extend(runs.map(|r| cannot_test(l, &CannotTest::Running(r))));
    said.extend([CannotTest::Off(Why::SwitchedOff), CannotTest::KeyNotAllowed, CannotTest::StoreBusy, CannotTest::StoreNotAsked, CannotTest::KeyNotKnown].map(|c| cannot_test(l, &c)));
    said.extend([Ended::Lost, Ended::NotReady(NotReady::KeyStore(KeyError::Failed(5)))].map(|e| ended_text(l, &e)));
    let address = addr("http://192.168.1.20:8080/v1");
    let mut outcomes: Vec<StepState> = vec![StepState::Waiting, StepState::Running];
    outcomes.extend([Skipped::Cancelled, Skipped::NoModel, Skipped::NoConnection, Skipped::NoAnswer].map(|s| StepState::Ended(Outcome::NotRun(s))));
    outcomes.extend(NET_ERRORS.map(|e| StepState::Ended(Outcome::Failed(Trouble::Request(Failure::Net(e))))));
    let found = [Found::Models { count: 0, chosen: None }, Found::Models { count: 1, chosen: Some(false) }, Found::Models { count: 7, chosen: Some(true) }, Found::Tool, Found::Json(OutputMode::Schema), Found::Json(OutputMode::JsonObject)];
    outcomes.extend(found.map(|f| StepState::Ended(Outcome::Passed(f))));
    for (as_asked, thought) in [(true, Thought::No), (false, Thought::Yes), (true, Thought::Anyway)] {
        outcomes.push(StepState::Ended(Outcome::Passed(Found::Answer { as_asked, thought })));
    }
    outcomes.extend([Trouble::NoCall, Trouble::WrongCall, Trouble::NotTheJson].map(|t| StepState::Ended(Outcome::Failed(t))));
    let status = |status| ProviderError::Status { status, message: None };
    let errors = [status(401), status(404), status(500), ProviderError::TooLarge, ProviderError::NotJson, ProviderError::Shape("no choices"), ProviderError::CutOffEmpty { thought: true }, ProviderError::CutOffEmpty { thought: false }, ProviderError::Empty, ProviderError::Refused("no".into())];
    for error in errors {
        let f = Failure::Provider { error, retry_after: None };
        said.extend(foreign_words(l, &f).map(|x| x.text));
        outcomes.push(StepState::Ended(Outcome::Failed(Trouble::Request(f))));
    }
    for step in Step::ALL {
        for state in &outcomes {
            for key in [false, true] {
                said.push(step_line(l, step, state, &address, key).text);
            }
        }
    }
    for at in [0, 999, 1000 - 60, 1000 - 7 * 60] {
        for answers in [false, true] {
            for (tools, structured) in [(None, None), (Some(true), Some(OutputMode::Schema)), (Some(false), Some(OutputMode::JsonObject)), (Some(true), Some(OutputMode::Described))] {
                let mut a = set(Mode::Local, "http://localhost:11434/v1");
                a.model = "m".into();
                a.probe = Probe { base_url: a.base_url.clone(), model: "m".into(), answers, tools, structured, at, tools_at: 5, thinks_anyway: true, ..Default::default() };
                said.push(last_test(l, &a, 1000).text);
            }
        }
    }
    for level in Privacy::ALL {
        said.extend([privacy_words(l, level).0.to_string(), privacy_words(l, level).1.to_string()]);
    }
    assert!(said.len() > 300, "{}", said.len());
    let bare: std::collections::BTreeSet<&String> = said.iter().filter(|t| !outside_marks(t).chars().all(|c| !c.is_alphabetic())).collect();
    assert!(bare.is_empty(), "{bare:#?}");
}

/// What of a text in the test language is not between its marks.
fn outside_marks(t: &str) -> String {
    let mut depth = 0;
    t.chars().filter(|c| { depth += (*c == '\u{ab}') as i32 - (*c == '\u{bb}') as i32; depth == 0 && *c != '\u{bb}' }).collect()
}

const KEY_ERRORS: [KeyError; 10] = [KeyError::NoStore, KeyError::Refused, KeyError::FromEnvironment, KeyError::BadAddress, KeyError::BadKey, KeyError::Unreadable, KeyError::TimedOut, KeyError::Unconfirmed, KeyError::OldKeyGone, KeyError::Failed(7)];
const NET_ERRORS: [NetError; 8] = [NetError::Cancelled, NetError::NotSent, NetError::NoConnection, NetError::TimedOut, NetError::Interrupted, NetError::NotHttp, NetError::NoCurl, NetError::TooLarge];
