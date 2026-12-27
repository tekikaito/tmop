//! Measures how well a model on this PC does the assistant's tasks (#342). It is not part of TMOP: see
//! "Measuring a model for the assistant" in TESTING.md for how to run it, and [`eval`] for how it is built.

mod eval;

use eval::case::{load, Case};
use eval::report::{markdown, rows_json, About};
use eval::run::{run, Row};
use eval::target::{Args, USAGE};
use std::io::Write;
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tmop::assistant::net::NetTransport;
use tmop::snapshot::Text;

fn main() -> ExitCode {
    let given: Vec<String> = std::env::args().skip(1).collect();
    if given.is_empty() || given.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return if given.is_empty() { ExitCode::from(2) } else { ExitCode::SUCCESS };
    }
    match Args::parse(given).and_then(|args| measure(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

fn measure(args: &Args) -> Result<(), String> {
    let all = load(&args.cases)?;
    if let Some(name) = args.only.iter().find(|n| !all.iter().any(|c| c.name == **n)) {
        return Err(format!("There is no case {name}"));
    }
    let count = all.len();
    let cases: Vec<Case> = all.into_iter().filter(|c| args.only.is_empty() || args.only.contains(&c.name)).collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let began = Text::utc(now);
    let about = About { target: args.target.endpoint(), limits: &args.limits, timeout_secs: args.timeout.as_secs(), began_utc: began.as_str(), planned: cases.len() * args.repeat as usize, all_cases: cases.len() == count };
    // Both files are written after every request, so a run that is ended early leaves what it has.
    let rows_file = args.out.with_extension("json");
    let write = |rows: &[Row]| -> Result<(), String> {
        let failed = |e: std::io::Error| format!("The report cannot be written: {e}");
        if let Some(folder) = args.out.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        std::fs::write(&args.out, markdown(&about, rows)).map_err(failed)?;
        std::fs::write(&rows_file, format!("{:#}\n", rows_json(&about, rows))).map_err(failed)
    };
    write(&[])?;
    let start = Instant::now();
    let mut rows = Vec::new();
    let mut lost = None;
    run(&args.target, &cases, &args.limits, args.repeat, &NetTransport::new(args.timeout), &mut || start.elapsed().as_secs_f64(), &mut |row| {
        rows.push(row.clone());
        let said = if row.asked { row.error.as_deref().unwrap_or("answer") } else { "no request, as expected" };
        eprintln!("{}/{} {}: {said} ({:.1} s)", rows.len(), about.planned, row.case, row.seconds.unwrap_or(0.0));
        lost = write(&rows).err();
    })?;
    lost.map_or(Ok(()), Err)?;
    // Not println, which panics when nobody reads any more.
    let _ = writeln!(std::io::stdout(), "Report: {}\nRows:   {}", args.out.display(), rows_file.display());
    Ok(())
}
