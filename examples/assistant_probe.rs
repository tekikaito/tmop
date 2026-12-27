//! Runs the Test of Settings, Assistant once against a model on this PC and prints each step (#342). It is not part
//! of TMOP, has no key and saves nothing: `cargo run --example assistant_probe -- <address> <model>`.

use std::process::ExitCode;
use std::time::{Duration, Instant};
use tmop::assistant::config::{Assistant, Mode, SavedAddress};
use tmop::assistant::keystore::MemoryStore;
use tmop::assistant::net::NetTransport;
use tmop::assistant::openai::OpenAiChat;
use tmop::assistant::probe::run;
use tmop::mcp::Cancel;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [address, model] = &args[..] else {
        eprintln!("assistant_probe <address> <model>");
        return ExitCode::from(2);
    };
    // `Local` refuses every address that is not on this PC.
    let settings = Assistant { mode: Mode::Local, base_url: SavedAddress::from_text(address), model: model.clone(), ..Default::default() };
    let net = NetTransport::new(Duration::from_secs(settings.timeout_seconds.into()));
    let start = Instant::now();
    let mut tell = |event| println!("{:>6.1} s  {event:?}", start.elapsed().as_secs_f32());
    match run(&settings, &MemoryStore::new(), &net, &OpenAiChat, &Cancel::new(), &|| 0, &mut tell) {
        Ok(report) => {
            println!("{report:#?}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("Nothing was sent: {why}");
            ExitCode::FAILURE
        }
    }
}
