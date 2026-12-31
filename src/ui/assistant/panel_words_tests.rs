//! The sentences of the panels in each state (rules 208 to 213).

use super::*;
use crate::assistant::answer::{ModelWords, Unsents};
use crate::assistant::ask::tests::settings;
use crate::assistant::config::Why;
use crate::assistant::connect::NotReady;
use crate::assistant::keystore::KeyError;
use crate::assistant::request::Trimmed;
use crate::findings::{SourceState, SourceReport};
use crate::pro::candidates::saved::tests::{cand, group, scan};
use crate::pro::candidates::saved::{LastScan, Saved, Scan};
use crate::pro::candidates::{Group, GroupKind, GroupState};
use crate::snapshot::{Gate, Unreadable};
use crate::tools::presence::Look;
use crate::tools::tests::{disk, id, readable, NOW};
use serde_json::json;
use std::sync::Arc;

const HERE: &str = "http://localhost:11434/v1";
const NET: &str = "https://api.example.com/v1";

fn cleanup_of(folders_not_read: u64, groups: Vec<Group>, privacy: Privacy) -> About {
    let last = LastScan::Scan(Saved::new(&Scan { folders_not_read, ..scan(1) }, &groups, None));
    let ask = cleanup::Ask::from_args(&Default::default()).unwrap();
    About::Cleanup(Box::new(cleanup::build_listed(&last, &ask, NOW, &Gate { privacy, id: &id() }, |_| disk(|_| Look::There), &Default::default()).unwrap()))
}

fn findings_of(sources: Vec<SourceReport>) -> About {
    let ask = findings::Ask::from_args(json!({"last_minutes": 1440}).as_object().unwrap(), NOW).unwrap();
    About::Findings(Box::new(findings::build_listed(sources, &ask, NOW, &Gate { privacy: Privacy::Names, id: &id() })), Span::Day)
}

fn asks(sent: usize, trimmed: Trimmed) -> Asks {
    let one = |n| SentFinding { id: format!("f{n}"), now: false, index: n, entry: Arc::new(json!({})) };
    Asks { sent: Sent::Findings((0..sent).map(one).collect()), trimmed, head: String::new(), body: String::new(), has_key: false, key_warning: None }
}

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

#[test]
fn numbers_and_times_in_words() {
    for (n, want) in [(0, "0"), (999, "999"), (1000, "1,000"), (7500, "7,500"), (12_345, "12,345"), (123_456, "123,456"), (1_234_567, "1,234,567")] {
        assert_eq!(thousands(n), want);
    }
    for (s, want) in [(0, "0 s"), (59, "59 s"), (60, "1 min"), (61, "1 min 01 s"), (300, "5 min"), (3725, "62 min 05 s")] {
        assert_eq!(elapsed(Lang::En, Duration::from_secs(s)), want);
    }
}

/// Rule 208: what is left out is said with its number.
#[test]
fn the_counts_of_a_request() {
    let some = |n: u64| cleanup_of(0, vec![group(GroupKind::OldInstallers, (0..n).map(|i| cand(&format!("d/{i}.zip"), 9 - i, Level::CheckFirst)).collect())], Privacy::Names);
    assert_eq!(texts(&counts(Lang::En, &some(1), &asks(1, Trimmed::default()))), ["The one candidate is in the request."]);
    assert_eq!(texts(&counts(Lang::En, &some(3), &asks(3, Trimmed::default()))), ["All 3 candidates are in the request."]);
    let lines = counts(Lang::En, &some(3), &asks(1, Trimmed { left_out: 2, of: 3, shortened: 1, sources_shortened: 1 }));
    assert_eq!(lines[0].tone, Tone::Warn);
    assert!(lines[0].text.starts_with("1 of 3 candidates is in the request, the largest first. 2 are left out: ") && lines[0].text.contains("7,500 characters"), "{}", lines[0].text);
    assert_eq!(texts(&lines[1..]), ["1 of them is sent without the longest texts, for the same reason.", "Why 1 source could not be read in full is too long and not in the request."]);
    // Without a longer list than the page's own limit: a longer one is counted in full.
    let many = some(9);
    assert!(counts(Lang::En, &many, &asks(8, Trimmed::default()))[0].text.starts_with("8 of 9 candidates are in the request, the largest first. 1 is left out: "));
    // Never fewer in all than were sent.
    assert_eq!(texts(&counts(Lang::En, &findings_of(vec![]), &asks(2, Trimmed::default()))), ["All 2 findings are in the request."]);
}

/// Rule 213: what was not read is said by TMOP.
#[test]
fn what_was_not_read_is_said() {
    assert!(gaps(Lang::En, &cleanup_of(0, vec![Group::new(GroupKind::Leftovers, GroupState::Ready), Group::new(GroupKind::OldInstallers, GroupState::Ready), Group::new(GroupKind::LargeUntouched, GroupState::Ready)], Privacy::Names)).iter().all(|l| l.text.contains("Duplicate files") && !l.text.contains("folder")));
    let lines = gaps(Lang::En, &cleanup_of(1, vec![Group::new(GroupKind::Leftovers, GroupState::NotRead("a made-up reason".into())), Group { note: "2 folders could not be read".into(), ..group(GroupKind::OldInstallers, vec![]) }], Privacy::Numbers));
    let [line] = &lines[..] else { panic!("{lines:?}") };
    assert_eq!(line.tone, Tone::Warn);
    for part in ["so there can be more candidates than these", "1 folder could not be read in this scan", "Possible leftovers: ", "Old installers and archives: not everything was looked at", "Duplicate files: "] {
        assert!(line.text.contains(part), "{part}: {}", line.text);
    }

    let system = crate::findings::eventlog::Channel::System.source();
    let app = crate::findings::eventlog::Channel::Application.source();
    assert_eq!(gaps(Lang::En, &findings_of(vec![readable(system, vec![], 7)])), []);
    let lines = gaps(Lang::En, &findings_of(vec![readable(system, vec![], 7), SourceReport::without(app, SourceState::NotReadable("access denied\u{202e}".into()), 7)]));
    assert_eq!(lines.len(), 2);
    assert!(lines[0].text.contains("could not read everything") && lines[1].text.contains(app.name) && lines[1].text.contains("access denied") && !lines[1].text.contains('\u{202e}'), "{lines:?}");
    assert_eq!((lines[0].tone, lines[1].tone), (Tone::Warn, Tone::Warn));
    // Read, but not as far back as was asked.
    let short = SourceReport { capped: true, ..readable(system, vec![], 7) };
    let lines = gaps(Lang::En, &findings_of(vec![short]));
    assert!(lines.len() == 2, "{lines:?}");
    // Read to the end, but its log begins later than the range.
    let ask = findings::Ask::from_args(&Default::default(), NOW).unwrap();
    let l = findings::build_listed(vec![readable(system, vec![], 1)], &ask, NOW, &Gate { privacy: Privacy::Names, id: &id() });
    assert!(l.result.sources[0].state.as_str() == "read" && !l.result.sources[0].covers_range, "{:?}", l.result.sources);
    let lines = gaps(Lang::En, &About::Findings(Box::new(l), Span::Week));
    assert!(lines.len() == 2 && lines[1].text.contains("does not cover the whole time range"), "{lines:?}");
}

/// Rule 213: what is gone and what could not be looked at is said too, in TMOP's words.
#[test]
fn what_is_gone_or_not_known_is_said() {
    let look = |l: fn(&std::path::Path) -> Look| {
        let last = LastScan::Scan(Saved::new(&Scan { folders_not_read: 0, ..scan(1) }, &[group(GroupKind::OldInstallers, (0..4).map(|i| cand(&format!("d/{i}.zip"), 9 - i, Level::CheckFirst)).collect())], None));
        let listed = cleanup::build_listed(&last, &cleanup::Ask::from_args(&Default::default()).unwrap(), NOW, &Gate { privacy: Privacy::Names, id: &id() }, |_| disk(l), &Default::default()).unwrap();
        gaps(Lang::En, &About::Cleanup(Box::new(listed))).into_iter().map(|l| (l.tone, l.text)).filter(|(_, t)| !t.contains("did not look at everything")).collect::<Vec<_>>()
    };
    assert_eq!(look(|_| Look::There), []);
    let lines = look(|p| if p.ends_with("1.zip") { Look::Gone } else if p.ends_with("2.zip") || p.ends_with("3.zip") { Look::CannotTell } else { Look::There });
    assert_eq!(lines, [
        (Tone::Warn, "1 candidate of the list on this page is not there any more, so TMOP left it out.".to_string()),
        (Tone::Warn, "Of 2 candidates TMOP could not find out whether they are still there.".to_string()),
    ]);
    assert_eq!(look(|p| if p.ends_with("0.zip") || p.ends_with("1.zip") { Look::Gone } else { Look::There })[0].1, "2 candidates of the list on this page are not there any more, so TMOP left them out.");
}

/// Rule 213: with nothing to ask about TMOP says what it read, and never that all is well.
#[test]
fn nothing_to_ask_about_is_said_with_care() {
    let system = crate::findings::eventlog::Channel::System.source();
    for sources in [vec![], vec![readable(system, vec![], 7)], vec![SourceReport::without(system, SourceState::NotReadable("access denied".into()), 7)]] {
        let about = findings_of(sources);
        let text = no_request(Lang::En, &about, NoRequest::Nothing).text;
        let About::Findings(l, _) = &about else { panic!() };
        assert!(text.starts_with("There is no finding to ask about. ") && text.ends_with(l.result.conclusion.as_str()));
        assert!(!text.to_lowercase().contains("no problems"), "{text}");
    }
    let one = || vec![group(GroupKind::OldInstallers, vec![cand("d/a.zip", 9, Level::CheckFirst)])];
    assert!(no_request(Lang::En, &cleanup_of(0, one(), Privacy::Numbers), NoRequest::Nothing).text.contains("Another level"));
    assert_eq!(no_request(Lang::En, &cleanup_of(0, vec![], Privacy::Names), NoRequest::Nothing).text, "There is no candidate to ask about.");
    assert!(no_request(Lang::En, &cleanup_of(0, one(), Privacy::Names), NoRequest::NoRoom).text.contains("not even one entry fits"));
}

#[test]
fn where_it_goes_and_the_key() {
    assert!(here(Lang::En, &settings(HERE)).unwrap().text.starts_with("localhost is on this PC. TMOP sends nothing beyond it."));
    assert!(here(Lang::En, &settings(NET)).is_none(), "the notice stands there instead");
    let mut a = asks(1, Trimmed::default());
    assert_eq!(key(Lang::En, &a), None);
    a.has_key = true;
    assert_eq!(key(Lang::En, &a).map(|k| k.0), Some(false));
    a.key_warning = Some(crate::assistant::connect::KEY_IN_THE_OPEN);
    let (warned, text) = key(Lang::En, &a).unwrap();
    assert!(warned && text.starts_with(&format!("{}. ", crate::assistant::connect::KEY_IN_THE_OPEN)));
    let mut s = settings(HERE);
    assert!(thinks(Lang::En, &s).is_none());
    s.probe.thinks_anyway = true;
    assert!(thinks(Lang::En, &s).unwrap().text.contains(&thousands(s.max_tokens as usize)));
}

/// Rule 213, and rule 205: TMOP's own line, from TMOP's own rows.
#[test]
fn tmops_own_line_counts_by_level() {
    let about = cleanup_of(0, vec![group(GroupKind::OldInstallers, vec![cand("d/setup.exe", 1024, Level::SafeToRemove), cand("d/a.zip", 2048, Level::CheckFirst), cand("d/b.zip", 1024, Level::CheckFirst)])], Privacy::Names);
    let About::Cleanup(l) = &about else { panic!() };
    let sent = |n: usize| Sent::Candidates((0..n).map(|index| crate::assistant::request::SentCandidate { id: String::new(), index, may_remove: false, entry: Arc::new(json!({})) }).collect());
    assert_eq!(own_summary(Lang::En, l, &sent(3)), format!("TMOP's own count of what was asked about: 3 candidates, {} in all (a file in two groups counts twice). By TMOP's level: 1 \u{201c}{}\u{201d}, 2 \u{201c}{}\u{201d}.", format_bytes(4096.0), Level::SafeToRemove.label(), Level::CheckFirst.label()));
    let one = own_summary(Lang::En, l, &sent(1));
    assert!(one.contains("1 candidate, ") && one.contains(&format_bytes(2048.0)), "the largest is first: {one}");
    let row = Row { warned: true, ..l.rows[0].clone() };
    assert!(own_facts(Lang::En, &row).contains("delete check warns") && !own_facts(Lang::En, &l.rows[0]).contains("warns"));
}

/// Rule 211: how many texts are missing, and why.
#[test]
fn texts_that_are_not_shown_are_counted() {
    assert_eq!(not_shown(Lang::En, &Checked::Cleanup(Explained::default())), None);
    let item = |set_back, explanation: Option<ModelWords>| ExplainedItem { index: 0, explanation, suggestion: Suggestion::Check, set_back };
    let e = Explained { summary_not_shown: true, items: vec![item(true, None), item(false, None)], entries_dropped: 2, explanations_dropped: Unsents { figure: 1, number: 3 }, not_explained: 1 };
    let text = not_shown(Lang::En, &Checked::Cleanup(e.clone())).unwrap().text;
    assert!(text.starts_with("8 texts of the answer are not shown: 2 about a candidate that was not sent"), "{text}");
    for part in ["1 with a suggestion that TMOP does not allow", "1 with a figure", "3 with a number", "1 the model's summary"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(not_explained(Lang::En, &e).unwrap().text.contains("1 candidate of"));
    assert_eq!(not_explained(Lang::En, &Explained::default()), None);

    let none = Diagnosis { statements: vec![], next_steps: vec![], model_says_not_measured: vec![], statements_dropped: 0, without_evidence: 0, with_other_number: Unsents::default(), others_dropped: 0, others_too_many: 0 };
    assert_eq!(not_shown(Lang::En, &Checked::Findings(none.clone())), None);
    let d = Diagnosis { statements_dropped: 7, without_evidence: 2, with_other_number: Unsents { figure: 1, number: 1 }, others_dropped: 4, ..none.clone() };
    let text = not_shown(Lang::En, &Checked::Findings(d)).unwrap().text;
    assert!(text.starts_with("11 texts of the answer are not shown: 2 without a finding that was sent as evidence; 1 with a figure") && text.contains("3 without words"), "{text}");
    let one = Diagnosis { others_dropped: 1, ..none.clone() };
    assert!(not_shown(Lang::En, &Checked::Findings(one)).unwrap().text.starts_with("1 text of the answer is not shown: 1 next steps"));
    let many = Diagnosis { others_too_many: 5, ..none.clone() };
    assert_eq!(not_shown(Lang::En, &Checked::Findings(many)).unwrap().text, "5 texts of the answer are not shown: 5 next steps or notes more than TMOP asks for.");
    assert!(no_statement(Lang::En, &none).is_some());
}

#[test]
fn a_suggestion_that_was_set_back_is_marked() {
    for (suggestion_, word) in [(Suggestion::Remove, "remove it"), (Suggestion::Check, "check it first"), (Suggestion::Keep, "keep it")] {
        for set_back in [false, true] {
            let i = ExplainedItem { index: 0, explanation: None, suggestion: suggestion_, set_back };
            let line = suggestion(Lang::En, &i);
            assert!(line.text.ends_with(&format!("{word}.")));
            assert_eq!((line.tone == Tone::Warn, line.text.contains("not one that TMOP allows")), (set_back, set_back));
            assert_eq!(no_explanation(Lang::En, &i).contains("goes with that suggestion"), set_back);
        }
    }
}

/// Every way to have no answer: whole sentences in plain words, no debug text, no words of the model, and whether
/// anything was sent.
#[test]
fn every_end_without_an_answer_is_said_in_words() {
    use NetError::*;
    let provider = |error| Stop::Failed(Failure::Provider { error, retry_after: None });
    let stops = vec![
        Stop::NotReady(NotReady::Off(Why::SwitchedOff)),
        Stop::NotReady(NotReady::KeyStore(KeyError::Refused)),
        Stop::NotReady(NotReady::KeyStore(KeyError::Failed(5))),
        Stop::NotTested(NotTested::Unknown),
        Stop::NotTested(NotTested::NoAnswer),
        Stop::Identity(Unreadable { user: true, computer: true }),
        Stop::List,
        Stop::NotSent,
        Stop::Cancelled,
        Stop::CutOff { thought: true },
        Stop::CutOff { thought: false },
        Stop::Filtered,
        Stop::NotCheckable,
        Stop::Failed(Failure::Net(NoConnection)),
        Stop::Failed(Failure::Net(TimedOut)),
        Stop::Failed(Failure::Net(TooLarge)),
        Stop::Failed(Failure::Net(Interrupted)),
        Stop::Failed(Failure::Net(NotHttp)),
        Stop::Failed(Failure::Net(NoCurl)),
        Stop::Failed(Failure::Net(NetError::NotSent)),
        provider(ProviderError::Status { status: 500, message: Some("made up".into()) }),
        provider(ProviderError::Status { status: 401, message: None }),
        provider(ProviderError::NotJson),
        provider(ProviderError::Shape("no choices")),
        provider(ProviderError::CutOffEmpty { thought: true }),
        provider(ProviderError::Empty),
        provider(ProviderError::Refused("I will not, <b>because</b>".into())),
    ];
    for address in [HERE, NET] {
        let a = settings(address);
        for stop in &stops {
            let text = why_stopped(Lang::En, &a, stop, false);
            assert!(text.ends_with(['.', '?']) && !text.ends_with("..") && text.chars().next().unwrap().is_uppercase(), "{stop:?}: {text}");
            assert!(!text.contains("because</b>") && !text.contains("Some(") && !text.contains("::"), "{text}");
        }
        for why in [Stopped::SettingsChanged, Stopped::ListChanged, Stopped::Moved, Stopped::Cancelled, Stopped::Lost] {
            let lines = stopped(Lang::En, &a, None, &why);
            assert_eq!((lines.len(), lines[1].text.as_str()), (2, "Nothing was sent."));
        }
    }
    let a = settings(HERE);
    for thought in [false, true] {
        for stop in [Stop::CutOff { thought }, provider(ProviderError::CutOffEmpty { thought })] {
            let text = why_stopped(Lang::En, &a, &stop, false);
            assert!(text.contains("maxTokens in the settings file") && text.contains(&thousands(a.max_tokens as usize)));
            assert_eq!(text.contains("thought before it answered"), thought);
        }
    }
    let busy = Stop::Failed(Failure::Provider { error: ProviderError::Status { status: 429, message: None }, retry_after: Some(90) });
    assert!(why_stopped(Lang::En, &a, &busy, false).contains("wait 1 min 30 s"));
}

/// TMOP says "sent" only of what it knows went out.
#[test]
fn whether_it_was_sent() {
    let net = |e| Stopped::Why(Stop::Failed(Failure::Net(e)));
    for (pressed, why, said) in [
        (false, Stopped::Cancelled, "Nothing was sent."),
        (true, net(NetError::NoConnection), "The question was not sent."),
        (true, net(NetError::NotSent), "The question was not sent."),
        (true, net(NetError::NoCurl), "The question was not sent."),
        (true, net(NetError::TimedOut), "The question may have reached the model already."),
        (true, Stopped::Cancelled, "The question may have reached the model already."),
        (true, Stopped::Why(Stop::Cancelled), "The question may have reached the model already."),
        (true, Stopped::Moved, "The question may have reached the model already."),
        (true, Stopped::Why(Stop::NotCheckable), "The question had been sent."),
        (true, Stopped::Why(Stop::CutOff { thought: true }), "The question had been sent."),
    ] {
        let (line, button) = reach(pressed, &why);
        assert_eq!(line.show(Lang::En), said, "{why:?}");
        assert_eq!(button == label::panel_what_is_sent_question, said.contains("Nothing") || said.contains("was not sent"));
    }
}

#[test]
fn the_buttons_of_the_pages() {
    assert_eq!(button(Lang::En, Kind::Cleanup, false, false), "Explain with the assistant");
    assert_eq!(button(Lang::En, Kind::Findings, false, false), "Diagnose with the assistant");
    for kind in Kind::ALL {
        assert_eq!((button(Lang::En, kind, true, false), button(Lang::En, kind, false, true)), ("Assistant is answering\u{2026}", "Show the model's answer"));
    }
    assert_ne!(words::running_text(Lang::En, words::Running::Question(Kind::Cleanup)), words::running_text(Lang::En, words::Running::Question(Kind::Findings)));
    assert!(range(Lang::En, Span::Day, 0, 0).contains("24 hours"));
    assert!(range(Lang::En, Span::Week, 0, 3600).contains("7 days") && range(Lang::En, Span::Week, 0, 3600).contains(&clock(Lang::En, 0, 3600)));
}

/// What TMOP says to programs of a read without a finding, and of a group, has its own text on the page (rule 265).
#[test]
fn sentences_for_programs_are_known() {
    let marked = |t: &str| t.starts_with('\u{ab}') && t.ends_with('\u{bb}');
    let (system, app) = (crate::findings::eventlog::Channel::System.source(), crate::findings::eventlog::Channel::Application.source());
    let no = |id| SourceReport::without(id, SourceState::NotReadable("access denied".into()), 7);
    let lists = [vec![], vec![no(system)], vec![readable(system, vec![], 7)], vec![readable(system, vec![], 7), no(app)], vec![SourceReport { capped: true, ..readable(system, vec![], 7) }], vec![SourceReport { days: 0, ..readable(system, vec![], 7) }]];
    for sources in lists {
        let About::Findings(l, _) = findings_of(sources) else { panic!() };
        let english = l.result.conclusion.as_str().to_string();
        assert!(marked(&conclusion(Lang::Marked, &english)), "{english}");
        assert_eq!(conclusion(Lang::En, &english), english);
    }
    assert_eq!(conclusion(Lang::Marked, "Nothing was found in what was read, which does not mean that there are no problems. Something new."), "Nothing was found in what was read, which does not mean that there are no problems. Something new.");
    // The states a group can have, from the match that gives them.
    let source = include_str!("../../tools/cleanup.rs");
    let states: Vec<&str> = source.split_once("state: Text::fixed(match c.state {").unwrap().1.split_once("}),").unwrap().0.split('"').skip(1).step_by(2).collect();
    assert!(states.len() == 6 && states.contains(&"worked out"), "{states:?}");
    for state in states {
        assert_eq!(group_state(Lang::En, state), state);
        assert_eq!(marked(group_state(Lang::Marked, state)), state != "worked out", "{state}");
    }
}
