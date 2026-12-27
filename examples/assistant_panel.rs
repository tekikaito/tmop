//! Asks a model on this PC the two questions of the pages Candidates and Findings about made-up data, on the way the
//! pages take but without a window (#342), and prints what went out and what is left of each answer after the check.
//! It is not part of TMOP, has no key and saves nothing: `cargo run --example assistant_panel -- <address> <model>`.

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tmop::assistant::ask::{run, Span, Subject, World};
use tmop::assistant::config::{Assistant, Mode, SavedAddress};
use tmop::assistant::keystore::MemoryStore;
use tmop::assistant::net::NetTransport;
use tmop::assistant::openai::OpenAiChat;
use tmop::assistant::probe;
use tmop::findings::{drives, eventlog, Observation, Rule, Severity, SourceReport, SourceState};
use tmop::mcp::Cancel;
use tmop::pro::candidates::saved::{Compared, Scan};
use tmop::pro::candidates::{Candidate, Group, GroupKind, GroupState, Level};
use tmop::snapshot::{Identity, Privacy};
use tmop::tools::presence::{Disk, Look};

const NOW: i64 = 1_766_664_000; // 2025-12-25 12:00:00 UTC

struct AllThere;

impl Disk for AllThere {
    fn look(&mut self, _: &Path) -> Look {
        Look::There
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

fn root() -> &'static str {
    if cfg!(windows) { r"C:\made-up\" } else { "/made-up/" }
}

fn candidates() -> Subject {
    let item = |name: &str, mb: u64, days: u64, level, reason: &str| Candidate {
        path: format!("{}{name}", root()).into(),
        size: mb << 20,
        is_dir: false,
        level,
        reason: reason.into(),
        files: 1,
        newest: Some(UNIX_EPOCH + Duration::from_secs(NOW as u64 - days * 86_400)),
        node: None,
        file: None,
        warned: false,
        kept: None,
    };
    let group = |kind, items: Vec<Candidate>| Group { bytes: items.iter().map(|c| c.size).sum(), items, ..Group::new(kind, GroupState::Ready) };
    let left = Candidate { is_dir: true, ..item("Example Player", 310, 700, Level::CheckFirst, "No installed app points to it") };
    let groups = vec![
        group(GroupKind::Leftovers, vec![left]),
        group(GroupKind::OldInstallers, vec![item("Example Editor setup 2.1.exe", 240, 400, Level::SafeToRemove, "The app is installed"), item("photos.zip", 1500, 500, Level::CheckFirst, "An old archive")]),
        group(GroupKind::LargeUntouched, vec![item("holiday.mkv", 4200, 900, Level::YourDecision, "Not changed for a year")]),
    ];
    let scan = Scan { gen: 1, finished: UNIX_EPOCH + Duration::from_secs(NOW as u64 - 7200), root: root().into(), folders_not_read: 2 };
    Subject::Cleanup { scan, groups, compared: Some(Compared::Done(group(GroupKind::Duplicates, vec![]))) }
}

static BAD_BLOCK: Rule = Rule { id: "F-disk-bad-block", testing_rule: 58, severity: Severity::Error, at_next_start: false, is_state: false, describe: |s, n| format!("{s} reported a bad block {n} times") };
static CRASH: Rule = Rule { id: "F-app-crash", testing_rule: 58, severity: Severity::Warning, at_next_start: false, is_state: false, describe: |s, n| format!("The Application log records a crash of \u{201c}{s}\u{201d} {n} times") };

fn recorded() -> Subject {
    let seen = |rule, subject: &str, minutes: i64| Observation { rule, subject: subject.into(), time: NOW - 60 * minutes, data: vec![("EventID".into(), "7".into())], detail: None, severity: None, forgeable: false };
    let read = |source, observations| SourceReport { observations, examined: 400, ..SourceReport::without(source, SourceState::Readable, 7) };
    let sources = vec![
        read(eventlog::Channel::System.source(), (0..6).map(|n| seen(&BAD_BLOCK, "Disk 1", 30 + n * 45)).collect()),
        read(eventlog::Channel::Application.source(), vec![seen(&CRASH, "example-editor.exe", 50), seen(&CRASH, "example-editor.exe", 200)]),
        SourceReport::without(drives::SOURCE, SourceState::NotReadable("access denied".into()), 0),
    ];
    Subject::Findings { sources: Arc::new(sources), read_at: NOW, span: Span::Day }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [address, model] = &args[..] else {
        eprintln!("assistant_panel <address> <model>");
        return ExitCode::from(2);
    };
    // `Local` refuses every address that is not on this PC.
    let mut settings = Assistant { mode: Mode::Local, base_url: SavedAddress::from_text(address), model: model.clone(), privacy: Privacy::Names, ..Default::default() };
    let net = NetTransport::new(Duration::from_secs(settings.timeout_seconds.into()));
    let store = MemoryStore::new();
    // As in the window: first the test, whose result the questions need.
    match probe::run(&settings, &store, &net, &OpenAiChat, &Cancel::new(), &|| 1, &mut |_| {}) {
        Ok(report) => settings.probe = report.probe.unwrap_or_default(),
        Err(why) => eprintln!("The test was not sent: {why}"),
    }
    println!("Test: {:?}", settings.known());
    let id = Identity { user: "madeupuser".into(), profile: format!("{}madeupuser", root()), computer: "MADEUP-PC".into(), ignore_case: true, ..Default::default() };
    let world = World { store: &store, net: &net, identity: &|| Ok(id.clone()), disk: &|_, _| Box::new(AllThere), now: NOW };
    let mut code = ExitCode::SUCCESS;
    for subject in [candidates(), recorded()] {
        println!("\n=== {:?}", subject.kind());
        let mut start = Instant::now();
        let result = run(&settings, subject, &world, &Cancel::new(), |sheet| {
            match &sheet.asks {
                Ok(asks) => println!("{}\n{}\n\n{} entries, {:?}", asks.head, asks.body, asks.sent.count(), asks.trimmed),
                Err(why) => println!("No request: {why:?}"),
            }
            start = Instant::now();
            true
        });
        println!("\nAfter {:.1} s: {result:#?}", start.elapsed().as_secs_f32());
        if result.is_err() {
            code = ExitCode::FAILURE;
        }
    }
    code
}
