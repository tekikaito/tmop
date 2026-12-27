//! What is asked, and the command line (rule 178).

use std::path::PathBuf;
use std::time::Duration;
use tmop::assistant::address::{Address, Place};
use tmop::assistant::config::Assistant;
use tmop::assistant::provider::{BadEndpoint, Capabilities, Effort, Endpoint};
use tmop::assistant::request::Limits;

/// The size of the messages. Ollama gives a model a context of 4,096 tokens unless it is told otherwise,
/// for the question and the answer together. At about 3 characters a token this leaves room for the answer.
pub const MAX_CHARS: usize = 7_500;
/// The most requests for one case.
const MOST_REPEATS: u32 = 100;

pub const USAGE: &str = "Measures how well a model on this PC does the assistant's two tasks, with made-up cases.

cargo run --release --example assistant_eval -- --base http://127.0.0.1:11434/v1 --model NAME

  --base ADDRESS     where the model is; only an address of this PC is taken
  --model NAME       the model's name
  --cases FOLDER     the case files (default: tests/fixtures/assistant/eval)
  --only CASE        one case, by its file name without .json; repeat it for more
  --repeat N         ask N times about each case (default 1)
  --out FILE         the report (default: target/assistant-eval/MODEL.md); the rows go beside it as .json
  --effort WORD      how much the model may think: none (default), minimal, low, medium, high, xhigh, max,
                     or default to leave the field out, for a server that refuses it
  --max-chars N      the most characters of a request's messages (default 7500)
  --max-tokens N     the most tokens of an answer, thinking included (default: TMOP's own)
  --timeout SECONDS  the most time of one answer (default: TMOP's own)

There is no option for a key, and none is ever sent.";

/// The model that is asked. It exists only for an address on this PC.
#[derive(Clone, Debug)]
pub struct Target {
    endpoint: Endpoint,
}

impl Target {
    pub fn new(base: &str, model: &str) -> Result<Target, String> {
        let address = Address::parse(base).map_err(|e| format!("The address is not taken: {e}"))?;
        if address.place() != Place::ThisPc {
            return Err("The address is not on this PC. The measurement asks only a model on this PC (127.0.0.1, [::1] or localhost), so nothing was sent.".into());
        }
        Ok(Target { endpoint: endpoint(&address, model).map_err(|e| e.to_string())? })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
}

/// The one place that makes an [`Endpoint`]. It never has a key.
fn endpoint(address: &Address, model: &str) -> Result<Endpoint, BadEndpoint> {
    Endpoint::new(address.as_str(), model, None, Capabilities::default())
}

#[derive(Clone, Debug)]
pub struct Args {
    pub target: Target,
    pub cases: PathBuf,
    pub only: Vec<String>,
    pub repeat: u32,
    pub out: PathBuf,
    pub limits: Limits,
    pub timeout: Duration,
}

impl Args {
    /// Reads the command line without the program's name. An error never quotes the value of an unknown
    /// option: it could be a key.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
        let product = Assistant::default();
        let (mut base, mut model, mut cases, mut out) = (None, None, None, None);
        let (mut only, mut repeat, mut timeout) = (Vec::new(), 1, product.timeout_seconds);
        // Temperature 0: the same question gets nearly the same answer.
        let mut limits = Limits { max_chars: MAX_CHARS, max_tokens: product.max_tokens, effort: Some(Effort::Off), temperature: Some(0.0) };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let (name, value) = arg.split_once('=').map_or((arg.as_str(), None), |(n, v)| (n, Some(v.to_string())));
            const KNOWN: [&str; 10] = ["--base", "--model", "--cases", "--only", "--repeat", "--out", "--effort", "--max-chars", "--max-tokens", "--timeout"];
            if !KNOWN.contains(&name) {
                return Err(if name.starts_with("--") { format!("Unknown option {name}") } else { "There is a word that belongs to no option".into() });
            }
            let value = value.or_else(|| args.next()).filter(|v| !v.trim().is_empty() && !v.starts_with("--")).ok_or_else(|| format!("{name} needs a value"))?;
            let number = |least: u32, most: u32| value.parse::<u32>().ok().filter(|n| (least..=most).contains(n)).ok_or_else(|| format!("{name} must be a number from {least} to {most}"));
            match name {
                "--base" => base = Some(value),
                "--model" => model = Some(value),
                "--cases" => cases = Some(PathBuf::from(value)),
                "--only" => only.push(value),
                "--repeat" => repeat = number(1, MOST_REPEATS)?,
                "--out" => out = Some(PathBuf::from(value)),
                "--effort" if value == "default" => limits.effort = None,
                "--effort" => limits.effort = Some(Effort::ALL.into_iter().find(|e| e.word() == value).ok_or("--effort must be none, minimal, low, medium, high, xhigh, max or default")?),
                "--max-chars" => limits.max_chars = number(4_000, 1_000_000)? as usize,
                "--max-tokens" => limits.max_tokens = number(256, 16_384)?,
                _ => timeout = number(10, 1_800)?,
            }
        }
        let model = model.ok_or("--model is missing")?;
        let target = Target::new(&base.ok_or("--base is missing")?, &model)?;
        let out = out.unwrap_or_else(|| PathBuf::from("target/assistant-eval").join(format!("{}.md", file_name(&model))));
        if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
            return Err("--out is the Markdown report; the rows go beside it as .json".into());
        }
        Ok(Args { target, cases: cases.unwrap_or_else(|| "tests/fixtures/assistant/eval".into()), only, repeat, out, limits, timeout: Duration::from_secs(timeout.into()) })
    }
}

/// `qwen3:4b` as a part of a file name every system takes.
fn file_name(model: &str) -> String {
    model.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '.') { c } else { '-' }).collect()
}
