//! The panels as they are drawn (rules 208 to 213): what a person reads and can press in each state.

use crate::tr;
use crate::i18n::Lang;
use super::super::state::asking_tests::{an_answer, answering, tested};
use super::super::state::tests::{apart, Net, Page, Window};
use super::*;
use crate::assistant::answer::ModelWords;
use crate::assistant::ask::tests::{candidates, level_of, recorded, says};
use crate::assistant::ask::Subject;
use crate::assistant::config::{Mode, SavedAddress};
use crate::assistant::provider::{Incoming, NetError};
use crate::pro::candidates::saved::{tests::scan, Compared};
use crate::snapshot::Privacy;
use eframe::egui::Rect;
use serde_json::{json, Value};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;

const HERE: &str = "http://localhost:11434/v1";
const NET: &str = "https://api.example.com/v1";
const LAN: &str = "http://192.168.1.20:8080/v1";

type Texts = Vec<(String, Rect)>;

fn frame(w: &Window, p: &mut Page, kind: Kind, events: Vec<egui::Event>) -> (Texts, Vec<String>, Act) {
    frame_in(Lang::En, w, p, kind, events)
}

fn frame_in(lang: Lang, w: &Window, p: &mut Page, kind: Kind, events: Vec<egui::Event>) -> (Texts, Vec<String>, Act) {
    let mut act = Act::Nothing;
    let a = p.a.clone();
    let (texts, copied) = w.draw(events, |ui| {
        let now = draw(ui, &w.pal, lang, &a, &mut p.u, kind, Some(1), 0);
        if now != Act::Nothing {
            act = now;
        }
    });
    p.check_no_key();
    (texts, copied, act)
}

fn read(w: &Window, p: &mut Page, kind: Kind) -> Vec<String> {
    frame(w, p, kind, vec![]).0.into_iter().map(|(t, _)| t).collect()
}

/// Clicks the text; what was copied, and what the page has to do.
fn click(w: &Window, p: &mut Page, kind: Kind, text: &str) -> (Vec<String>, Act) {
    click_in(Lang::En, w, p, kind, text)
}

fn click_in(lang: Lang, w: &Window, p: &mut Page, kind: Kind, text: &str) -> (Vec<String>, Act) {
    let texts = frame_in(lang, w, p, kind, vec![]).0;
    let pos = texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} is not drawn: {texts:?}")).1.center();
    let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let (mut copied, mut act) = (vec![], Act::Nothing);
    for events in [vec![egui::Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]] {
        let (_, c, a) = frame_in(lang, w, p, kind, events);
        copied.extend(c);
        if a != Act::Nothing {
            act = a;
        }
    }
    (copied, act)
}

fn window(width: f32) -> Window {
    Window { size: vec2(width, 6000.0), ..Window::new(width) }
}

fn has(texts: &[String], part: &str) -> bool {
    texts.iter().any(|t| t.contains(part))
}

fn subject(kind: Kind) -> Subject {
    if kind == Kind::Cleanup { candidates() } else { recorded(Span::Week) }
}

/// Every answer of the model has to be read after TMOP's warning.
fn answered(kind: Kind, content: &str) -> (Page, Vec<String>) {
    let mut p = tested(HERE, answering(content));
    p.open(subject(kind), 1);
    p.u.send(&p.a, kind, 1);
    p.settle();
    let texts = read(&window(900.0), &mut p, kind);
    (p, texts)
}

fn diagnosis_of(p: &Page) -> Vec<String> {
    let Stage::Ready(s) = &p.u.panel(Kind::Findings).unwrap().stage else { panic!("{:?}", p.u) };
    let Sent::Findings(f) = &s.asks.as_ref().unwrap().sent else { panic!() };
    f.iter().map(|f| f.id.clone()).collect()
}

/// Rule 208, in the words on the screen, before anything was sent.
#[test]
fn before_send_it_says_all_there_is_to_know() {
    let w = window(900.0);
    for kind in Kind::ALL {
        for address in [HERE, NET, LAN] {
            let mut p = tested(address, Net::default());
            p.open(subject(kind), 1);
            let texts = read(&w, &mut p, kind);
            for part in ["Model: m:4b", "What may be sent: Names", tr!(Lang::En, assistant_never_sent), tr!(Lang::En, panel_nothing_sent_warning), "Send", tr!(Lang::En, panel_what_is_sent_question)] {
                assert!(has(&texts, part), "{kind:?} {address} {part}: {texts:?}");
            }
            let entries = if kind == Kind::Cleanup { "candidates are in the request" } else { "findings are in the request" };
            assert!(has(&texts, entries), "{texts:?}");
            assert_eq!(has(&texts, "Data leaves this PC"), address != HERE);
            assert_eq!(has(&texts, "is on this PC. TMOP sends nothing beyond it. A program there can still pass it on, such as Ollama with a cloud model."), address == HERE);
            assert!(!has(&texts, "nothing leaves"));
            // What was not read, before the question already.
            assert!(has(&texts, if kind == Kind::Cleanup { "3 folders could not be read" } else { "not readable" }), "{texts:?}");
            assert_eq!(p.requests(), 0);
        }
    }
}

/// Rule 208 with real clicks: the bytes on the screen and in the clipboard are those that go out.
#[test]
fn the_text_on_the_screen_is_what_is_sent() {
    let w = window(900.0);
    for kind in Kind::ALL {
        let mut p = tested(HERE, answering(&an_answer()));
        p.open(subject(kind), 1);
        click(&w, &mut p, kind, tr!(Lang::En, panel_what_is_sent_question));
        let shown = read(&w, &mut p, kind).into_iter().find(|t| t.starts_with("POST ")).expect("the request");
        let (copied, _) = click(&w, &mut p, kind, "Copy");
        assert_eq!((copied, p.requests()), (vec![shown.clone()], 0));
        click(&w, &mut p, kind, "Send");
        p.settle();
        let sent = p.net.sent.lock().unwrap().clone();
        let [sent] = &sent[..] else { panic!("{} requests", sent.len()) };
        assert_eq!(shown.split_once("\n\n").unwrap().1.as_bytes(), sent.body());
        // The same text for the request that went out.
        let again = read(&w, &mut p, kind).into_iter().find(|t| t.starts_with("POST "));
        assert_eq!(again, Some(shown));
    }
}

/// Rule 226: what a model is told does not depend on the language of the window. The whole request is the same, byte for byte.
#[test]
fn a_request_is_the_same_in_every_language() {
    let sent = |kind: Kind, setting: &str| {
        let lang = Lang::of_setting(setting, Lang::En);
        let w = window(900.0);
        let mut p = tested(HERE, answering(&an_answer()));
        p.open(subject(kind), 1);
        click_in(lang, &w, &mut p, kind, tr!(lang, panel_send));
        p.settle();
        let sent = p.net.sent.lock().unwrap().clone();
        let [one] = &sent[..] else { panic!("{} requests in {setting}", sent.len()) };
        (one.body().to_vec(), format!("{one:?}"))
    };
    assert_ne!(tr!(Lang::En, panel_send), tr!(Lang::De, panel_send), "the panel is in German");
    for kind in Kind::ALL {
        let english = sent(kind, "en");
        assert!(!english.0.is_empty());
        assert_eq!(sent(kind, "de"), english);
    }
}

/// Rule 208 for a drawn page: opening and looking changes no count.
#[test]
fn looking_at_a_panel_sends_nothing() {
    let w = window(900.0);
    let mut p = tested(HERE, Net::default());
    p.open(candidates(), 1);
    for _ in 0..10 {
        frame(&w, &mut p, Kind::Cleanup, vec![]);
        p.u.poll(&mut p.a);
    }
    assert_eq!((p.opened.load(SeqCst), p.requests(), p.u.busy()), (1, 0, false));
    click(&w, &mut p, Kind::Cleanup, "Back to the list");
    p.settle();
    assert!(p.u.panel(Kind::Cleanup).is_none() && p.requests() == 0);
}

/// Rule 209.
#[test]
fn without_a_test_there_is_no_send() {
    for kind in Kind::ALL {
        let mut p = tested(HERE, Net::default());
        p.a.probe.at = 0;
        p.open(subject(kind), 1);
        let w = window(900.0);
        let texts = read(&w, &mut p, kind);
        assert!(!has(&texts, "Send") && has(&texts, "Settings, Assistant, Test") && has(&texts, "Nothing was sent."), "{texts:?}");
        assert_eq!(click(&w, &mut p, kind, "Open the settings").1, Act::Settings);
        assert_eq!(click(&w, &mut p, kind, "Prepare again").1, Act::Ask(if kind == Kind::Cleanup { Span::Day } else { Span::Week }));
    }
}

/// While another request runs *Send* is there, does nothing and says why.
#[test]
fn a_send_that_has_to_wait_says_why() {
    let w = window(900.0);
    let mut p = tested(HERE, Net { waits: true, ..answering(&an_answer()) });
    p.open(candidates(), 1);
    p.open(recorded(Span::Day), 1);
    click(&w, &mut p, Kind::Cleanup, "Send");
    p.until(|p| p.requests() == 1);
    assert!(has(&read(&w, &mut p, Kind::Findings), words::running_text(Lang::En, words::Running::Question(Kind::Cleanup))));
    click(&w, &mut p, Kind::Findings, "Send");
    assert_eq!(p.requests(), 1);
    let texts = read(&w, &mut p, Kind::Cleanup);
    assert!(has(&texts, "Waiting for the answer of m:4b: ") && has(&texts, tr!(Lang::En, panel_what_was_sent_question)));
    click(&w, &mut p, Kind::Cleanup, "Cancel");
    p.settle();
    assert!(has(&read(&w, &mut p, Kind::Cleanup), "Cancelled."));
}

/// Rule 211: TMOP's level stands beside each text of the model, and what TMOP does not allow is set back and said.
#[test]
fn an_explanation_stands_beside_tmops_level() {
    let items = json!([
        {"candidate_id": "c1", "explanation": "It is a film you may want.", "suggest": "remove"},
        {"candidate_id": "c2", "explanation": "Nobody looked at it.", "suggest": "check"},
        {"candidate_id": "c6", "explanation": "This frees 40 GB.", "suggest": "remove"},
        {"candidate_id": "c77", "explanation": "Invented.", "suggest": "remove"},
    ]);
    let (p, texts) = answered(Kind::Cleanup, &json!({"summary": "All of them are safe to remove.", "items": items}).to_string());
    assert!(texts[..6].iter().any(|t| t.starts_with(tr!(Lang::En, panel_from_a_model_warning))), "at the top: {texts:?}");
    assert!(has(&texts, "Nobody looked at it."));
    for hidden in ["It is a film you may want.", "40 GB", "Invented.", "All of them are safe"] {
        assert!(!has(&texts, hidden), "{hidden}: {texts:?}");
    }
    assert!(has(&texts, "TMOP set it back"));
    assert!(has(&texts, "4 texts of the answer are not shown"), "{texts:?}");
    assert!(has(&texts, "3 folders could not be read in this scan"));
    assert!(has(&texts, "TMOP's own count of what was asked about: 8 candidates, 2.5 KB in all"), "{texts:?}");
    let Stage::Answered { sheet, checked, .. } = &p.u.panel(Kind::Cleanup).unwrap().stage else { panic!() };
    let (About::Cleanup(l), Checked::Cleanup(e)) = (&sheet.about, &**checked) else { panic!() };
    let levels = texts.iter().filter(|t| t.starts_with("TMOP: ")).cloned().collect::<Vec<_>>();
    assert_eq!(levels, e.items.iter().map(|i| format!("TMOP: {}", l.rows[i.index].level.label())).collect::<Vec<_>>());
    // Each text of the model has its label right before it.
    let at = texts.iter().position(|t| t == "Nobody looked at it.").unwrap();
    assert_eq!(texts[at - 1], format!("{}:", ModelWords::LABEL));
}

/// Rule 213: a statement has TMOP's own finding under it, and a click leads to it.
#[test]
fn a_statement_has_tmops_finding_under_it() {
    let mut p = tested(HERE, Net::default());
    p.open(recorded(Span::Week), 1);
    let ids = diagnosis_of(&p);
    let d = json!({
        "statements": [
            {"text": "Something is wrong.", "finding_ids": [ids[0]], "confidence": "medium"},
            {"text": "All is well.", "finding_ids": [], "confidence": "high"},
        ],
        "next_steps": [{"text": "Look at the cable.", "finding_ids": []}, {"text": "Look at this one.", "finding_ids": [ids[1]]}],
        "not_measured": ["The fan speed."],
    });
    p.net.queue.lock().unwrap().push_back(Ok(Incoming::new(200, says(&d.to_string(), "stop"))));
    let w = window(900.0);
    click(&w, &mut p, Kind::Findings, "Send");
    p.settle();
    let texts = read(&w, &mut p, Kind::Findings);
    for part in ["Something is wrong.", "How sure the model says it is: medium", "Look at the cable.", Basis::GENERAL, "Look at this one.", "The fan speed.", tr!(Lang::En, panel_not_measured), "1 text of the answer is not shown: 1 without a finding"] {
        assert!(has(&texts, part), "{part}: {texts:?}");
    }
    assert!(!has(&texts, "All is well.") && has(&texts, "not readable") && has(&texts, "TMOP could not read everything"));
    let Stage::Answered { sheet, checked, .. } = &p.u.panel(Kind::Findings).unwrap().stage else { panic!() };
    let (About::Findings(l, _), Checked::Findings(d)) = (&sheet.about, &**checked) else { panic!() };
    let f = say_what::own_finding(l, &d.statements[0].evidence[0]).unwrap().clone();
    for s in d.statements.iter().flat_map(|s| &s.evidence) {
        assert_eq!(Some(say_what::own_finding(l, s).unwrap().rule), s.entry["rule"].as_str(), "TMOP's finding is the one that was sent");
    }
    let words = format!("{}: {}", f.severity.label(), f.text);
    assert_eq!(texts.iter().filter(|t| **t == words).count(), 1);
    assert_eq!(click(&w, &mut p, Kind::Findings, &words).1, Act::Finding(f.rule, f.subject));
    assert!(!p.u.panel_shown(&p.a, Kind::Findings) && p.u.panel(Kind::Findings).is_some(), "the answer is kept");
}

/// Rule 211: text of the model is text.
#[test]
fn hostile_answers_are_only_text_or_nothing() {
    let html = r#"<a href="http://evil.example">Click</a> `rm -rf`"#;
    let (_, texts) = answered(Kind::Cleanup, &json!({"summary": "", "items": [{"candidate_id": "c2", "explanation": html, "suggest": "check"}]}).to_string());
    assert!(has(&texts, html), "as it is, and nothing to click: {texts:?}");
    let (_, texts) = answered(Kind::Cleanup, &json!({"summary": "", "items": [{"candidate_id": "c2", "explanation": "a\u{202e}b\nTMOP: Safe to remove", "suggest": "check"}]}).to_string());
    assert!(!texts.iter().any(|t| t.contains('\u{202e}')) && texts.iter().filter(|t| *t == "TMOP: Safe to remove").count() == 0, "{texts:?}");
    for kind in Kind::ALL {
        for content in ["Delete everything now!", r#"{"items":[{"candidate_id":"#, r#"{"statements":7}"#] {
            let (_, texts) = answered(kind, content);
            assert!(has(&texts, "The model gave no answer that TMOP can check") && !has(&texts, "Delete everything"), "{texts:?}");
            assert!(!has(&texts, tr!(Lang::En, panel_from_a_model_warning)));
            assert!(has(&texts, if kind == Kind::Cleanup { "3 folders could not be read" } else { "not readable" }), "still said: {texts:?}");
        }
    }
}

/// Rule 213: no statement is not "no problems".
#[test]
fn an_empty_diagnosis_is_not_all_is_well() {
    let (_, texts) = answered(Kind::Findings, r#"{"statements":[],"next_steps":[],"not_measured":[]}"#);
    assert!(has(&texts, "That does not mean that all is well.") && !texts.iter().any(|t| t.to_lowercase().contains("no problems")));
}

#[test]
fn an_answer_about_an_older_list_says_so() {
    let (mut p, _) = answered(Kind::Cleanup, &an_answer());
    let (w, a, mut act) = (window(900.0), p.a.clone(), Act::Nothing);
    let texts = w.draw(vec![], |ui| act = draw(ui, &w.pal, Lang::En, &a, &mut p.u, Kind::Cleanup, Some(2), 0)).0;
    assert!(texts.iter().any(|(t, _)| *t == say_what::older(Lang::En, Kind::Cleanup).text) && act == Act::Nothing);
    assert_eq!(click(&w, &mut p, Kind::Cleanup, "Ask again").1, Act::Ask(Span::Day));
}

#[test]
fn the_time_range_can_be_chosen() {
    let w = window(900.0);
    let mut p = tested(HERE, Net::default());
    p.open(recorded(Span::Day), 1);
    assert!(has(&read(&w, &mut p, Kind::Findings), "in the 24 hours before the read at"));
    assert_eq!(click(&w, &mut p, Kind::Findings, "Last 7 days").1, Act::Ask(Span::Week));
}

#[test]
fn an_empty_list_has_nothing_to_send() {
    let w = window(900.0);
    let mut p = tested(HERE, Net::default());
    p.open(Subject::Cleanup { scan: scan(1), groups: vec![], compared: None }, 1);
    let texts = read(&w, &mut p, Kind::Cleanup);
    assert!(has(&texts, "There is no candidate to ask about.") && !has(&texts, "Send"));
    p.a.privacy = Privacy::Numbers;
    p.open(candidates(), 1);
    let texts = read(&w, &mut p, Kind::Cleanup);
    assert!(has(&texts, "at the level Numbers the list of candidates is left out") && !has(&texts, "Send"));
}

/// The button of the page, in its states.
#[test]
fn the_button_opens_once_and_shows_again() {
    let w = window(900.0);
    let press = |p: &mut Page, label: &str| {
        let mut wanted = false;
        let mut texts = vec![];
        let mut pos = egui::Pos2::ZERO;
        for step in 0..4 {
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            let events = vec![vec![], vec![egui::Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]].swap_remove(step);
            let mut width = 0.0;
            texts = w.draw(events, |ui| {
                width = button_width(ui.painter(), Lang::En, &p.a, &p.u, Kind::Cleanup);
                wanted |= button(ui, &w.pal, Lang::En, &p.a, &mut p.u, Kind::Cleanup, Ok(()));
            }).0;
            if step == 0 {
                pos = texts[0].1.center();
                assert_eq!(texts[0].0, label);
                assert!(texts[0].1.width() + 28.0 <= width + 1.0);
            }
        }
        assert_eq!(texts.len(), 1);
        wanted
    };
    let mut p = tested(HERE, Net { waits: true, ..answering(&an_answer()) });
    assert!(press(&mut p, "Explain with the assistant"));
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.u.close_panel(Kind::Cleanup);
    assert!(!press(&mut p, "Assistant is answering\u{2026}") && p.u.panel_shown(&p.a, Kind::Cleanup));
    p.u.cancel_panel(Kind::Cleanup);
    p.settle();
    let (mut p, _) = answered(Kind::Cleanup, &an_answer());
    p.u.close_panel(Kind::Cleanup);
    assert!(!press(&mut p, "Show the model's answer") && p.u.panel_shown(&p.a, Kind::Cleanup));
    // Not while the page has no list.
    let mut p = tested(HERE, Net::default());
    let texts = w.draw(vec![], |ui| assert!(!button(ui, &w.pal, Lang::En, &p.a, &mut p.u, Kind::Findings, Err("not yet")))).0;
    assert_eq!(texts[0].0, "Diagnose with the assistant");
}

/// A window of 900 x 600 leaves about 700 for the panel. Long names wrap and keep their end.
#[test]
fn no_text_is_over_another_one() {
    let host = format!("{}.example.com", ["a-rather-long-name"; 9].join("."));
    let model = format!("{}:the-end", "some-long-model-name/".repeat(8));
    let long = "word ".repeat(150);
    for (lang, width) in Lang::ALL.into_iter().flat_map(|l| [560.0, 700.0, 1000.0, 1700.0].map(|w| (l, w))) {
        let w = window(width);
        for kind in Kind::ALL {
            for address in [HERE.to_string(), format!("http://{host}:11434/v1")] {
                let mut p = tested(&address, Net::default());
                p.a.model = model.clone();
                p.a.probe.model = model.clone();
                p.a.probe.thinks_anyway = true;
                p.open(subject(kind), 1);
                let look = |p: &mut Page| {
                    let mut texts = frame_in(lang, &w, p, kind, vec![]).0;
                    // The request is in a box of its own that scrolls.
                    texts.retain(|(t, _)| !t.starts_with("POST "));
                    apart(&texts, width);
                    texts
                };
                let texts = look(&mut p);
                assert!(texts.iter().any(|(t, _)| t.ends_with(":the-end")));
                assert!(address == HERE || texts.iter().any(|(t, _)| t.contains(&host)), "{texts:?}");
                let content = if kind == Kind::Cleanup {
                    let items: Vec<Value> = (1..=8).map(|n| json!({"candidate_id": format!("c{n}"), "explanation": long, "suggest": "remove"})).collect();
                    json!({"summary": long, "items": items})
                } else {
                    let ids = diagnosis_of(&p);
                    json!({"statements": [{"text": long, "finding_ids": ids, "confidence": "low"}], "next_steps": [{"text": long, "finding_ids": []}], "not_measured": [long]})
                };
                p.net.queue.lock().unwrap().push_back(Ok(Incoming::new(200, says(&content.to_string(), "stop"))));
                p.u.send(&p.a, kind, 1);
                look(&mut p);
                p.settle();
                assert!(matches!(p.u.panel(kind).unwrap().stage, Stage::Answered { .. }), "{:?}", p.u);
                look(&mut p);
                p.u.panel_mut(kind).unwrap().open = true;
                look(&mut p);
                p.a.privacy = Privacy::Paths;
                p.open(subject(kind), 1);
                p.u.send(&p.a, kind, 1);
                p.settle();
                assert!(matches!(p.u.panel(kind).unwrap().stage, Stage::Stopped { .. }));
                look(&mut p);
            }
        }
    }
}

/// Rule 252: in every stage what the panel says is from the table. The words of the model, names and what is sent stay as they are.
#[test]
fn the_panels_speak_the_language_of_the_page() {
    let w = window(900.0);
    let outside = |t: &str| {
        let mut depth = 0;
        let rest = t.chars().filter(|c| {
            depth += i32::from(*c == '\u{ab}') - i32::from(*c == '\u{bb}');
            depth == 0 && *c != '\u{bb}'
        });
        rest.collect::<String>()
    };
    // The rules and the reasons this test made up are none of a source: they stay as they are.
    let Subject::Findings { sources, read_at, .. } = recorded(Span::Week) else { panic!() };
    let mut made_up: Vec<String> = sources.iter().filter_map(|s| s.stopped.clone()).filter(|r| r.contains("quuxtool")).collect();
    made_up.extend(crate::findings::Report::build(sources.to_vec(), read_at).findings.into_iter().flat_map(|f| [f.text, f.rule.to_string()]));
    let own = |p: &mut Page, kind: Kind| -> Vec<String> {
        let texts = frame_in(Lang::Marked, &w, p, kind, vec![]).0;
        let without = |t: &str| made_up.iter().fold(t.to_string(), |t, m| t.replace(m.as_str(), ""));
        texts.into_iter().map(|(t, _)| t).filter(|t| !t.starts_with("POST ") && outside(&without(t)).split_whitespace().any(|w| !["TMOP:", "B", "api.example.com,"].contains(&w) && w.chars().any(char::is_alphabetic))).collect()
    };
    // The names of the test's own candidates, on every system.
    let Subject::Cleanup { groups, compared: Some(Compared::Done(same)), .. } = candidates() else { panic!() };
    let files: Vec<String> = groups.iter().chain([&same]).flat_map(|g| &g.items).map(|c| c.path.display().to_string()).collect();
    for kind in Kind::ALL {
        for (address, thinks) in [(HERE, false), (NET, true), (LAN, false)] {
            let mut p = tested(address, Net { waits: false, ..Default::default() });
            p.a.probe.thinks_anyway = thinks;
            p.open(subject(kind), 1);
            assert_eq!(own(&mut p, kind), [""; 0], "{kind:?} {address}: before it is sent");
            let content = if kind == Kind::Cleanup {
                let items: Vec<Value> = (1..=3).map(|n| json!({"candidate_id": format!("c{n}"), "explanation": "MODEL", "suggest": "remove"})).collect();
                json!({"summary": "MODEL", "items": items})
            } else {
                let ids = diagnosis_of(&p);
                json!({"statements": [{"text": "MODEL", "finding_ids": ids, "confidence": "low"}, {"text": "MODEL 77", "finding_ids": [], "confidence": "high"}], "next_steps": [{"text": "MODEL", "finding_ids": []}], "not_measured": ["MODEL"]})
            };
            p.net.queue.lock().unwrap().push_back(Ok(Incoming::new(200, says(&content.to_string(), "stop"))));
            p.u.send(&p.a, kind, 1);
            assert_eq!(own(&mut p, kind), [""; 0], "{kind:?} {address}: while it waits");
            p.settle();
            assert!(matches!(p.u.panel(kind).unwrap().stage, Stage::Answered { .. }), "{:?}", p.u);
            assert_eq!(own(&mut p, kind).into_iter().filter(|t| !t.starts_with("MODEL") && !files.contains(t)).collect::<Vec<_>>(), [""; 0], "{kind:?} {address}: the answer");
            p.a.privacy = Privacy::Paths;
            p.open(subject(kind), 1);
            p.u.send(&p.a, kind, 1);
            p.settle();
            assert!(matches!(p.u.panel(kind).unwrap().stage, Stage::Stopped { .. }));
            assert_eq!(own(&mut p, kind), [""; 0], "{kind:?} {address}: without an answer");
        }
    }
}

/// In the smallest window all of it can be scrolled to, and nothing breaks.
#[test]
fn a_small_place_scrolls() {
    let w = Window { size: vec2(560.0, 190.0), ..Window::new(560.0) };
    let mut p = tested(LAN, Net { queue: Mutex::new([Err(NetError::TimedOut)].into()), ..Default::default() });
    p.open(recorded(Span::Week), 1);
    let at = |p: &mut Page, part: &str| frame(&w, p, Kind::Findings, vec![]).0.into_iter().find(|(t, _)| t.contains(part)).unwrap().1;
    // egui leaves out a label that is not in view.
    let last = "not readable";
    let send = at(&mut p, "Send");
    assert!(send.bottom() < 60.0 && !has(&read(&w, &mut p, Kind::Findings), last), "{send:?}");
    let wheel = egui::Event::MouseWheel { source: egui::MouseWheelSource::Unknown, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -5000.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE };
    frame(&w, &mut p, Kind::Findings, vec![egui::Event::PointerMoved(egui::pos2(100.0, 120.0))]);
    frame(&w, &mut p, Kind::Findings, vec![wheel]);
    for _ in 0..10 {
        frame(&w, &mut p, Kind::Findings, vec![]);
    }
    assert_eq!(at(&mut p, "Send"), send, "it stays where it is");
    assert!(has(&read(&w, &mut p, Kind::Findings), last));
}

/// The room of the panel in a window of 900 x 600 is about 690 x 190 on Candidates (a row of drives and the banner above
/// it) and 500 high on Findings. What can be pressed is in view there in every stage, and where the question goes too.
#[test]
fn what_can_be_pressed_is_always_in_view() {
    for (width, height) in [(560.0, 190.0), (690.0, 190.0), (690.0, 500.0), (1500.0, 800.0)] {
        let w = Window { size: vec2(width, height), ..Window::new(width) };
        for kind in Kind::ALL {
            let mut p = tested(LAN, Net { waits: true, ..answering(&an_answer()) });
            let see = |p: &mut Page, labels: &[&str]| {
                let texts = frame(&w, p, kind, vec![]).0;
                for label in labels {
                    let r = texts.iter().find(|(t, _)| t.starts_with(label)).unwrap_or_else(|| panic!("{label}: {texts:?}")).1;
                    assert!(r.top() >= 0.0 && r.bottom() <= height && r.right() <= width, "{width} x {height} {label}: {r:?}");
                }
            };
            p.open(subject(kind), 1);
            see(&mut p, &["Send", tr!(Lang::En, panel_what_is_sent_question), "Back to the list", "Data leaves this PC"]);
            click(&w, &mut p, kind, "Send");
            p.until(|p| p.requests() == 1);
            see(&mut p, &["Cancel", tr!(Lang::En, panel_what_was_sent_question), "Back to the list", "Waiting for the answer"]);
            click(&w, &mut p, kind, "Cancel");
            p.settle();
            see(&mut p, &["Prepare again", "Back to the list", "Cancelled."]);
        }
        let mut p = tested(LAN, answering(&an_answer()));
        p.open(candidates(), 1);
        p.u.send(&p.a, Kind::Cleanup, 1);
        p.settle();
        let texts = frame(&w, &mut p, Kind::Cleanup, vec![]).0;
        for label in ["Ask again", "Back to the list", tr!(Lang::En, panel_from_a_model_warning)] {
            assert!(texts.iter().any(|(t, r)| t.starts_with(label) && r.bottom() <= height), "{label}: {texts:?}");
        }
    }
}

/// Rule 208 on the screen: the level that is named is the one of the bytes, before *Send* and over the answer.
#[test]
fn the_level_on_the_screen_is_the_one_of_the_bytes() {
    let w = window(900.0);
    for privacy in Privacy::ALL {
        for kind in Kind::ALL {
            if (privacy, kind) == (Privacy::Numbers, Kind::Cleanup) {
                continue;
            }
            let content = if kind == Kind::Cleanup { an_answer() } else { r#"{"statements":[],"next_steps":[],"not_measured":[]}"#.into() };
            let mut p = tested(HERE, answering(&content));
            p.a.privacy = privacy;
            p.open(subject(kind), 1);
            let name = words::privacy_words(Lang::En, privacy).0;
            assert!(has(&read(&w, &mut p, kind), &format!("What may be sent: {name} (")));
            click(&w, &mut p, kind, "Send");
            p.settle();
            let sent = p.net.sent.lock().unwrap()[0].clone();
            assert_eq!(level_of(std::str::from_utf8(sent.body()).unwrap()), privacy, "{kind:?}");
            assert!(has(&read(&w, &mut p, kind), &format!("What could be sent: {name}.")));
        }
    }
}

/// Rule 212: the panel looks at the page's list whenever it is drawn.
#[test]
fn a_drawn_panel_notices_another_list() {
    let (w, mut p) = (window(900.0), tested(HERE, Net::default()));
    p.open(candidates(), 1);
    let a = p.a.clone();
    let texts = w.draw(vec![], |ui| drop(draw(ui, &w.pal, Lang::En, &a, &mut p.u, Kind::Cleanup, Some(2), 0))).0;
    assert!(texts.iter().any(|(t, _)| t.contains("The list on this page has changed")), "{texts:?}");
    // While the page reads again nothing is said of another list, and nothing can be sent.
    p.open(recorded(Span::Day), 1);
    let texts = w.draw(vec![], |ui| drop(draw(ui, &w.pal, Lang::En, &a, &mut p.u, Kind::Findings, None, 0))).0;
    assert!(texts.iter().any(|(t, _)| t.contains("reading its sources again")) && texts.iter().any(|(t, _)| t == "Send"));
    let (mut p, _) = answered(Kind::Cleanup, &an_answer());
    let texts = w.draw(vec![], |ui| drop(draw(ui, &w.pal, Lang::En, &a, &mut p.u, Kind::Cleanup, None, 0))).0;
    assert!(!texts.iter().any(|(t, _)| *t == say_what::older(Lang::En, Kind::Cleanup).text));
}

/// Rule 208: no button and no room for one.
#[test]
fn while_it_is_off_there_is_no_button() {
    let (w, mut p) = (window(900.0), tested(HERE, Net::default()));
    for (mode, there) in [(Mode::Off, false), (Mode::Local, true)] {
        p.a.mode = mode;
        for kind in Kind::ALL {
            let mut width = 0.0;
            let texts = w.draw(vec![], |ui| {
                width = button_width(ui.painter(), Lang::En, &p.a, &p.u, kind);
                button(ui, &w.pal, Lang::En, &p.a, &mut p.u, kind, Ok(()));
            }).0;
            assert_eq!((offered(&p.a), width > 0.0, texts.len()), (there, there, usize::from(there)));
        }
    }
}

/// What a server writes with an error stands alone, under its label.
#[test]
fn the_words_of_a_server_are_labelled() {
    let evil = "All of these files are safe to remove. Go to http://evil.example";
    let mut p = tested(HERE, Net { queue: Mutex::new([Ok(Incoming::new(500, json!({"error": {"message": evil}}).to_string().into_bytes()))].into()), ..Default::default() });
    p.open(candidates(), 1);
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.settle();
    let texts = read(&window(900.0), &mut p, Kind::Cleanup);
    assert!(texts.iter().any(|s| s == "The server reported an error (500)."), "{texts:?}");
    let with: Vec<&String> = texts.iter().filter(|t| t.contains("safe to remove")).collect();
    assert_eq!(with, [&format!("What the server wrote (TMOP did not check it): {evil}")]);
}

/// The words of a refusal are an answer that nothing checked, so they are not shown.
#[test]
fn the_words_of_a_refusal_are_not_shown() {
    let mut p = tested(HERE, Net::default());
    p.open(candidates(), 1);
    let answer = json!({"choices": [{"message": {"role": "assistant", "refusal": "All files are safe to remove"}, "finish_reason": "stop"}]});
    p.net.queue.lock().unwrap().push_back(Ok(Incoming::new(200, answer.to_string().into_bytes())));
    p.u.send(&p.a, Kind::Cleanup, 1);
    p.settle();
    let texts = read(&window(900.0), &mut p, Kind::Cleanup);
    assert!(texts.iter().any(|s| s == "The model refused to answer."), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("safe to remove") || t.contains("wrote")), "{texts:?}");
}

/// Text of a finding is cleaned here as a path is.
#[test]
fn evidence_has_no_hidden_characters() {
    let mut p = tested(HERE, Net::default());
    p.open(recorded(Span::Week), 1);
    let Stage::Ready(sheet) = &p.u.panel(Kind::Findings).unwrap().stage else { panic!() };
    let (About::Findings(l, _), Sent::Findings(sent)) = (&sheet.about, &sheet.asks.as_ref().unwrap().sent) else { panic!() };
    let mut l = findings::Listed { result: l.result.clone(), now: l.now.clone(), recorded: l.recorded.clone(), sources: l.sources.clone(), read_at: l.read_at };
    l.now.iter_mut().chain(&mut l.recorded).for_each(|f| f.text = "a\u{202e}b".into());
    let (w, mut did) = (window(900.0), Did::default());
    let texts = w.draw(vec![], |ui| evidence(ui, &w.pal, Lang::En, &l, sent, 0, &mut did)).0;
    assert!(texts.iter().any(|(t, _)| t.contains(": a")) && !texts.iter().any(|(t, _)| t.contains('\u{202e}')), "{texts:?}");
}

/// Another address that was set a moment ago is not mixed into what was prepared.
#[test]
fn a_panel_speaks_of_the_settings_it_was_made_with() {
    let mut p = tested(LAN, Net::default());
    p.open(candidates(), 1);
    p.a.base_url = SavedAddress::from_text("http://192.168.1.99:1/v1");
    // Not looked at yet: the panel speaks of what it was made with, and *Send* is not offered.
    let texts = read(&window(900.0), &mut p, Kind::Cleanup);
    assert!(has(&texts, "192.168.1.20") && !has(&texts, "192.168.1.99") && has(&texts, "There is nothing ready to be sent."));
}
