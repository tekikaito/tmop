//! The section `assistant` of the settings file, and what follows from it (#342). Rules 166 to 169.
//!
//! The file can be edited by hand, damaged or written by another program, so nothing in it is trusted
//! alone: [`Assistant::effective`] says whether there is a model to talk to, and where.

use super::address::{Address, BadAddress, Place};
use super::keystore::KeyId;
use super::provider::{Capabilities, Effort, OutputMode, TokenField};
use super::request::DEFAULT_MAX_TOKENS;
use crate::mcp::pctext::hidden;
use crate::snapshot::Privacy;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::fmt;
use std::ops::RangeInclusive;

/// How long a request may take, in seconds. Less than the time a connection may take makes no sense.
pub const TIMEOUT_SECONDS: RangeInclusive<u32> = 10..=1800;
/// The token limit of an answer ([`super::request::Limits::max_tokens`]), the model's thinking included:
/// fewer have no room for the JSON of a short answer, and a server refuses more than its model can.
pub const MAX_TOKENS: RangeInclusive<u32> = 256..=16_384;
/// The last second of the year 9999, the latest time of a test that is taken.
pub const LATEST: u64 = 253_402_300_799;
/// The most characters of a model's name.
pub const MAX_MODEL: usize = 200;
/// The most characters of the name of a preset.
pub const MAX_PRESET: usize = 64;

/// What the person switched on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    /// A model on this PC.
    Local,
    /// A model at another address.
    Remote,
}

impl Mode {
    fn from_word(s: &str) -> Mode {
        match s {
            "local" => Mode::Local,
            "remote" => Mode::Remote,
            _ => Mode::Off,
        }
    }
}

/// Whether the model may use the tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tools {
    /// When the test found that it can.
    #[default]
    Auto,
    Off,
}

/// An address in the settings. A text that is no address is not kept, only why: it could have a key in it
/// (rule 168). It is written to the file as if there were none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SavedAddress {
    #[default]
    None,
    Checked(Address),
    Refused(BadAddress),
}

impl SavedAddress {
    /// From what the file says or a person typed.
    pub fn from_text(text: &str) -> SavedAddress {
        match Address::parse(text) {
            Ok(a) => SavedAddress::Checked(a),
            Err(BadAddress::Empty) => SavedAddress::None,
            Err(why) => SavedAddress::Refused(why),
        }
    }

    pub fn address(&self) -> Option<&Address> {
        match self {
            SavedAddress::Checked(a) => Some(a),
            _ => None,
        }
    }
}

impl Serialize for SavedAddress {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.address().map_or("", Address::as_str))
    }
}

/// The section `assistant`. It has no field for a key (rule 168): that belongs in the system's credential
/// store.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assistant {
    /// What was switched on. What counts is [`Assistant::effective`].
    pub mode: Mode,
    /// The preset the address came from, for the settings page only.
    pub preset: String,
    pub base_url: SavedAddress,
    pub model: String,
    /// What of this PC the model may see, as with `--mcp --privacy=`.
    pub privacy: Privacy,
    /// In [`TIMEOUT_SECONDS`] after a load.
    pub timeout_seconds: u32,
    /// In [`MAX_TOKENS`] after a load.
    pub max_tokens: u32,
    pub tools: Tools,
    /// The last test. What counts is [`Assistant::known`].
    pub probe: Probe,
}

impl Default for Assistant {
    fn default() -> Self {
        Self { mode: Mode::Off, preset: String::new(), base_url: SavedAddress::None, model: String::new(), privacy: Privacy::Names, timeout_seconds: 180, max_tokens: DEFAULT_MAX_TOKENS, tools: Tools::Auto, probe: Probe::default() }
    }
}

/// What a test of the connection found out, and for which address and model.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub base_url: SavedAddress,
    pub model: String,
    pub answers: bool,
    /// `None`: not known, because the step had no answer of the model (rule 197). In the file `null`.
    pub tools: Option<bool>,
    /// `None`: not known. In the file `none`, `json_object`, `json_schema` or `not_known`.
    #[serde(serialize_with = "structured_word")]
    pub structured: Option<OutputMode>,
    /// When `tools` was found out, if that was an earlier test than the one at `at`; else 0.
    pub tools_at: u64,
    /// The same for `structured`.
    pub structured_at: u64,
    /// The service takes `reasoning_effort: "none"`, so it is sent: a model that thinks uses up the tokens of
    /// its answer with it.
    pub no_thinking: bool,
    /// The service took that, and the model thought all the same.
    pub thinks_anyway: bool,
    /// In the file `max_tokens` or `max_completion_tokens`.
    #[serde(serialize_with = "token_word")]
    pub token_field: TokenField,
    /// When, in seconds since 1970; 0: never. At most [`LATEST`] after a load. The file can say any time, so
    /// a page has to cope with one that is far in the future.
    pub at: u64,
}

impl Default for Probe {
    fn default() -> Self {
        Self { base_url: SavedAddress::None, model: String::new(), answers: false, tools: None, structured: None, tools_at: 0, structured_at: 0, no_thinking: false, thinks_anyway: false, token_field: TokenField::MaxTokens, at: 0 }
    }
}

fn structured_word<S: Serializer>(mode: &Option<OutputMode>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match mode {
        Some(OutputMode::Schema) => "json_schema",
        Some(OutputMode::JsonObject) => "json_object",
        Some(OutputMode::Described) => "none",
        None => "not_known",
    })
}

const COMPLETION: &str = "max_completion_tokens";

fn token_word<S: Serializer>(field: &TokenField, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match field {
        TokenField::MaxTokens => "max_tokens",
        TokenField::MaxCompletionTokens => COMPLETION,
    })
}

/// Whether there is a model to talk to (rule 166).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effective<'a> {
    Off(Why),
    /// Its [`Address::place`] says where, not the mode.
    On(&'a Address),
}

/// Why the assistant is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    SwitchedOff,
    NoAddress,
    BadAddress(BadAddress),
    /// The mode says "a model on this PC", and the address leads to this other place.
    NotThisPc(Place),
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Why::SwitchedOff => f.write_str("The assistant is off"),
            Why::NoAddress => BadAddress::Empty.fmt(f),
            Why::BadAddress(why) => why.fmt(f),
            Why::NotThisPc(_) => f.write_str("The address is not on this PC, but the assistant is set to a model on this PC"),
        }
    }
}

/// Rule 166: `remote` is needed for every address that is not this PC. With an address on this PC it is
/// on too, since TMOP sends nothing beyond the PC then.
pub fn effective(mode: Mode, address: &SavedAddress) -> Effective<'_> {
    if mode == Mode::Off {
        return Effective::Off(Why::SwitchedOff);
    }
    match address {
        SavedAddress::None => Effective::Off(Why::NoAddress),
        SavedAddress::Refused(why) => Effective::Off(Why::BadAddress(*why)),
        SavedAddress::Checked(a) if mode == Mode::Remote || a.place() == Place::ThisPc => Effective::On(a),
        SavedAddress::Checked(a) => Effective::Off(Why::NotThisPc(a.place())),
    }
}

impl Assistant {
    pub fn effective(&self) -> Effective<'_> {
        effective(self.mode, &self.base_url)
    }

    /// The last test, while it is about the address and the model that are set now (rule 169).
    pub fn known(&self) -> Option<&Probe> {
        Some(&self.probe).filter(|p| p.at > 0 && p.is_about(self))
    }

    /// Before a save: what the file says stays, but for what was changed in this TMOP (rule 202). So a TMOP that
    /// was open before does not switch the assistant on again, also not with the result of a test. `None`: there
    /// is no file that can be read. One without this section says that the assistant is off.
    ///
    /// The result of a test is always the one in the file, unless a test ended here. One in the file that was made
    /// before a key was changed here is dropped (rule 198), whichever TMOP made it.
    pub fn take_saved(&mut self, changed: &Changed, file: Option<Assistant>) {
        let Some(mut file) = file else { return };
        if changed.keys.iter().any(|id| file.probe.uses(id)) {
            file.probe = Probe::default();
        }
        if changed.test && self.probe.at > 0 && self.probe.is_about(if changed.section { self } else { &file }) {
            file.probe = self.probe.clone();
        }
        if changed.section {
            self.probe = file.probe;
            return;
        }
        // A refused address is not in the file, so the file cannot say why there is none.
        if file.base_url == SavedAddress::None && matches!(self.base_url, SavedAddress::Refused(_)) {
            file.base_url = self.base_url.clone();
        }
        *self = file;
    }

    /// Reads the section field by field (rule 167): what is missing or of no use is the default, and so
    /// is everything when `v` is no object.
    pub fn from_value(v: &Value) -> Assistant {
        let d = Assistant::default();
        let text = |key: &str| v.get(key).and_then(Value::as_str);
        Assistant {
            mode: text("mode").map_or(d.mode, Mode::from_word),
            preset: name(text("preset"), MAX_PRESET),
            base_url: text("baseUrl").map_or(d.base_url, SavedAddress::from_text),
            model: name(text("model"), MAX_MODEL),
            // Only a file that does not have these fields gets the default. With a value that is not known
            // the careful one holds: it could have been meant to be careful.
            privacy: v.get("privacy").map_or(d.privacy, |p| p.as_str().and_then(Privacy::from_word).unwrap_or(Privacy::Numbers)),
            timeout_seconds: number(v.get("timeoutSeconds"), TIMEOUT_SECONDS, d.timeout_seconds),
            max_tokens: number(v.get("maxTokens"), MAX_TOKENS, d.max_tokens),
            tools: v.get("tools").map_or(d.tools, |t| if t.as_str() == Some("auto") { Tools::Auto } else { Tools::Off }),
            probe: v.get("probe").map_or(d.probe, Probe::from_value),
        }
    }
}

/// What of the section was changed in this TMOP and is not saved yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// What the person set: all but [`Assistant::probe`].
    pub section: bool,
    /// A test has ended with a result.
    pub test: bool,
    /// The services whose key was stored or removed, or may have been.
    pub keys: Vec<KeyId>,
}

impl Probe {
    /// Whether the address and the model are the ones of `settings`.
    fn is_about(&self, settings: &Assistant) -> bool {
        settings.base_url.address().is_some_and(|a| self.base_url.address() == Some(a)) && !settings.model.is_empty() && self.model == settings.model
    }

    /// Whether the test was made with the key of `id`, or without one where that key would go.
    pub fn uses(&self, id: &KeyId) -> bool {
        self.base_url.address().and_then(|a| KeyId::for_address(a).ok()).as_ref() == Some(id)
    }

    /// What a request may use, as this test found out. What is not known is not used. This does not look at
    /// `answers`: whether the model answers at all is for the caller to check.
    pub fn capabilities(&self) -> Capabilities {
        Capabilities { tools: self.tools == Some(true), output: self.structured.unwrap_or(OutputMode::Described), token_field: self.token_field }
    }

    /// How much the model may think: not at all, where the service takes that.
    pub fn effort(&self) -> Option<Effort> {
        self.no_thinking.then_some(Effort::Off)
    }

    fn from_value(v: &Value) -> Probe {
        let text = |key: &str| v.get(key).and_then(Value::as_str);
        let yes = |key: &str| v.get(key) == Some(&Value::Bool(true));
        let time = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0).min(LATEST);
        Probe {
            base_url: text("baseUrl").map_or(SavedAddress::None, SavedAddress::from_text),
            model: name(text("model"), MAX_MODEL),
            answers: yes("answers"),
            tools: v.get("tools").and_then(Value::as_bool),
            structured: match text("structured") {
                Some("json_schema") => Some(OutputMode::Schema),
                Some("json_object") => Some(OutputMode::JsonObject),
                Some("none") => Some(OutputMode::Described),
                _ => None,
            },
            tools_at: time("toolsAt"),
            structured_at: time("structuredAt"),
            no_thinking: yes("noThinking"),
            thinks_anyway: yes("thinksAnyway"),
            token_field: if text("tokenField") == Some(COMPLETION) { TokenField::MaxCompletionTokens } else { TokenField::MaxTokens },
            at: time("at"),
        }
    }
}

impl<'de> Deserialize<'de> for Assistant {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Assistant::from_value(&Value::deserialize(d)?))
    }
}

/// A name without spaces around it. One that is too long or has a character that cannot be seen is no
/// name: with a part taken out it would be another one.
fn name(text: Option<&str>, max: usize) -> String {
    text.and_then(|t| plain_name(t, max)).unwrap_or_default().to_string()
}

fn plain_name(text: &str, max: usize) -> Option<&str> {
    Some(text.trim()).filter(|t| t.chars().nth(max).is_none() && !t.chars().any(hidden))
}

/// The name of a model as a person typed it, by the same rules as one from the file. Empty: none.
/// `None`: it is too long or has a character that cannot be seen.
pub fn model_name(text: &str) -> Option<&str> {
    plain_name(text, MAX_MODEL)
}

/// A number, rounded and held to `range`; anything else is `default`.
fn number(v: Option<&Value>, range: RangeInclusive<u32>, default: u32) -> u32 {
    match v.and_then(Value::as_f64) {
        Some(n) if n.is_finite() => n.round().clamp(f64::from(*range.start()), f64::from(*range.end())) as u32,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use serde_json::json;

    fn saved(text: &str) -> SavedAddress {
        SavedAddress::from_text(text)
    }

    /// Every field set to something that is not the default.
    fn full() -> Assistant {
        Assistant {
            mode: Mode::Remote,
            preset: "example".into(),
            base_url: saved("https://api.example.com/v1"),
            model: "some/model:8b".into(),
            privacy: Privacy::Paths,
            timeout_seconds: 60,
            max_tokens: 4000,
            tools: Tools::Off,
            probe: Probe { base_url: saved("https://api.example.com/v1"), model: "some/model:8b".into(), answers: true, tools: Some(true), structured: Some(OutputMode::Schema), tools_at: 1_600_000_000, structured_at: 1_500_000_000, no_thinking: true, thinks_anyway: true, token_field: TokenField::MaxCompletionTokens, at: 1_700_000_000 },
        }
    }

    /// A settings file with this section, and another setting that must not be lost.
    fn load(section: &str) -> crate::settings::Load {
        let load = Settings::from_json(&format!(r#"{{"version":1,"assistant":{section},"appearance":{{"theme":"nord"}}}}"#)).unwrap();
        assert_eq!(load.settings.appearance.theme, "nord");
        load
    }

    fn read(section: Value) -> Assistant {
        load(&section.to_string()).settings.assistant
    }

    #[test]
    fn off_by_default_and_every_field_is_kept() {
        let s = Settings::default();
        assert_eq!(s.assistant.effective(), Effective::Off(Why::SwitchedOff));
        let out: Value = serde_json::from_str(&s.to_json()).unwrap();
        let section = json!({
            "mode": "off", "preset": "", "baseUrl": "", "model": "", "privacy": "names", "timeoutSeconds": 180, "maxTokens": 2000, "tools": "auto",
            "probe": {"baseUrl": "", "model": "", "answers": false, "tools": null, "structured": "not_known", "toolsAt": 0, "structuredAt": 0, "noThinking": false, "thinksAnyway": false, "tokenField": "max_tokens", "at": 0},
        });
        assert_eq!((&out["version"], &out["assistant"]), (&json!(1), &section));
        assert_eq!(read(section), Assistant::default());
        let old = Settings::from_json(r#"{"version":1,"tray":{"keepRunning":true}}"#).unwrap();
        assert!(old.unknown_keys.is_empty() && old.settings.assistant == Assistant::default());

        for (structured, tools) in [(Some(OutputMode::Schema), Some(true)), (Some(OutputMode::JsonObject), Some(false)), (Some(OutputMode::Described), None), (None, None)] {
            for mode in [Mode::Off, Mode::Local, Mode::Remote] {
                let mut s = Settings { assistant: full(), ..Default::default() };
                (s.assistant.mode, s.assistant.probe.structured, s.assistant.probe.tools) = (mode, structured, tools);
                let back = Settings::from_json(&s.to_json()).unwrap();
                assert!(back.unknown_keys.is_empty(), "{:?}", back.unknown_keys);
                assert_eq!(back.settings, s);
            }
        }
    }

    /// Rule 202: only a change made here goes over what another TMOP has written.
    #[test]
    fn a_save_keeps_what_another_tmop_has_set() {
        let change = |section, test, keys: &[&str]| Changed { section, test, keys: keys.iter().map(|a| KeyId::for_address(&Address::parse(a).unwrap()).unwrap()).collect() };
        let (no, test, section) = (|| change(false, false, &[]), || change(false, true, &[]), || change(true, false, &[]));
        let old = |a: Assistant| Assistant { probe: Probe { at: 5, answers: false, ..full().probe }, ..a };
        let off = Assistant { mode: Mode::Off, timeout_seconds: 99, ..old(full()) };
        let tested = Assistant { probe: full().probe, ..off.clone() };
        // Another model was set there: a result for the old one is not wanted.
        let other = Assistant { model: "other".into(), ..off.clone() };
        for (changed, file, after) in [
            (no(), Some(off.clone()), off.clone()),
            (test(), Some(off.clone()), tested),
            (test(), Some(other.clone()), other.clone()),
            // The result stays the one of the file, unless a test ended here.
            (section(), Some(off.clone()), old(full())),
            (change(true, true, &[]), Some(other), full()),
            (no(), None, full()),
            (test(), None, full()),
            (section(), None, full()),
            // Rule 198: a result in the file that was made before the key was changed here.
            (change(false, false, &["https://api.example.com/other"]), Some(off.clone()), Assistant { probe: Probe::default(), ..off.clone() }),
            (change(true, false, &["https://api.example.com"]), Some(off.clone()), Assistant { probe: Probe::default(), ..full() }),
            (change(false, true, &["https://api.example.com"]), Some(off.clone()), Assistant { probe: full().probe, ..off.clone() }),
            // One about another service is still good.
            (change(false, false, &["https://api.example.com:8443", "http://api.example.com:443"]), Some(off.clone()), off),
        ] {
            let mut a = full();
            a.take_saved(&changed, file);
            assert_eq!(a, after, "{changed:?}");
        }
    }

    /// The file has no place for a refused address, and the reason is still the right one after a save.
    #[test]
    fn a_save_keeps_why_an_address_was_refused() {
        for changed in [(false, false), (false, true), (true, false)].map(|(section, test)| Changed { section, test, keys: Vec::new() }) {
            let mut a = Assistant { base_url: saved("http://127.1"), ..full() };
            let file = Settings::from_json(&Settings { assistant: a.clone(), ..Default::default() }.to_json()).unwrap().settings.assistant;
            assert_eq!(file.base_url, SavedAddress::None);
            a.take_saved(&changed, Some(file));
            assert_eq!(a.effective(), Effective::Off(Why::BadAddress(BadAddress::Ipv4)), "{changed:?}");
            // An address that was set elsewhere wins.
            a.take_saved(&Changed::default(), Some(full()));
            assert_eq!(a, full());
        }
    }

    /// A file from before "not known" was a value, and one with a value nobody knows.
    #[test]
    fn what_a_file_says_of_the_model_is_read() {
        for (tools, structured, want) in [
            (json!(true), json!("json_schema"), (Some(true), Some(OutputMode::Schema))),
            (json!(false), json!("none"), (Some(false), Some(OutputMode::Described))),
            (json!(null), json!("not_known"), (None, None)),
            (json!("yes"), json!("xml"), (None, None)),
        ] {
            let p = read(json!({"probe": {"tools": tools, "structured": structured, "at": 5}})).probe;
            assert_eq!((p.tools, p.structured, p.thinks_anyway, p.tools_at, p.structured_at), (want.0, want.1, false, 0, 0));
        }
    }

    #[test]
    fn a_test_says_what_a_request_may_use() {
        let p = full().probe;
        assert_eq!((p.capabilities(), p.effort()), (Capabilities { tools: true, output: OutputMode::Schema, token_field: TokenField::MaxCompletionTokens }, Some(Effort::Off)));
        let none = Probe::default();
        assert_eq!((none.capabilities(), none.effort()), (Capabilities { tools: false, output: OutputMode::Described, token_field: TokenField::MaxTokens }, None));
    }

    /// Rule 166.
    #[test]
    fn the_mode_alone_never_switches_it_on() {
        use Mode::*;
        use Place::*;
        let (here, home, net) = ("http://localhost:11434/v1", "http://192.168.1.20/v1", "https://api.example.com/v1");
        for (mode, text, want) in [
            (Off, here, Err(Why::SwitchedOff)),
            (Off, net, Err(Why::SwitchedOff)),
            (Off, "nonsense", Err(Why::SwitchedOff)),
            (Local, here, Ok(ThisPc)),
            (Local, home, Err(Why::NotThisPc(YourNetwork))),
            (Local, net, Err(Why::NotThisPc(Internet))),
            (Local, "http://localhost.evil.example", Err(Why::NotThisPc(Internet))),
            (Local, "http://127.1", Err(Why::BadAddress(BadAddress::Ipv4))),
            (Local, "", Err(Why::NoAddress)),
            (Remote, here, Ok(ThisPc)),
            (Remote, home, Ok(YourNetwork)),
            (Remote, net, Ok(Internet)),
            (Remote, "", Err(Why::NoAddress)),
            (Remote, "http://localhost@evil.example", Err(Why::BadAddress(BadAddress::UserInfo))),
        ] {
            let word = serde_json::to_value(mode).unwrap();
            let a = read(json!({"mode": word, "baseUrl": text}));
            assert_eq!(a.mode, mode);
            match (a.effective(), want) {
                (Effective::On(address), Ok(place)) => {
                    assert_eq!((address.as_str(), address.place()), (text, place))
                }
                (Effective::Off(why), Err(want)) => assert_eq!(why, want, "{word} {text}"),
                (got, want) => panic!("{word} {text}: {got:?}, not {want:?}"),
            }
        }
        for word in [json!("Remote"), json!("remote "), json!("on"), json!(""), json!(true), json!(2), json!(null), json!(["remote"])] {
            assert_eq!(read(json!({"mode": word, "baseUrl": net})).effective(), Effective::Off(Why::SwitchedOff), "{word}");
        }
        assert_eq!(Why::NoAddress.to_string(), BadAddress::Empty.to_string());
        assert_ne!(Why::NotThisPc(Internet).to_string(), Why::SwitchedOff.to_string());
    }

    /// Rule 167: one bad field costs that field only.
    #[test]
    fn a_damaged_section_falls_back_field_by_field() {
        let good = serde_json::to_value(full()).unwrap();
        let bad = [json!(null), json!(true), json!([true]), json!({"a": 1}), json!("\u{202e}?"), json!(-1.5)];
        // What each field is after any of these: never what stood there, and never more than was asked for.
        let fields = [("mode", json!("off")), ("preset", json!("")), ("baseUrl", json!("")), ("model", json!("")), ("privacy", json!("numbers")), ("tools", json!("off")), ("probe", serde_json::to_value(Probe::default()).unwrap())];
        let numbers = [("timeoutSeconds", json!(180), json!(10)), ("maxTokens", json!(2000), json!(256))];
        assert_eq!(fields.len() + numbers.len(), good.as_object().unwrap().len());
        let check = |key: &str, bad: &Value, after: &Value| {
            let (mut section, mut want) = (good.clone(), good.clone());
            (section[key], want[key]) = (bad.clone(), after.clone());
            assert_eq!(serde_json::to_value(read(section)).unwrap(), want, "{key} = {bad}");
        };
        for b in &bad {
            fields.iter().for_each(|(key, after)| check(key, b, after));
            // A number below the limit is held to it, anything else is the default.
            numbers.iter().for_each(|(key, default, least)| check(key, b, if b.is_number() { least } else { default }));
        }
        let fields = [("baseUrl", json!("")), ("model", json!("")), ("answers", json!(false)), ("tools", json!(null)), ("structured", json!("not_known")), ("toolsAt", json!(0)), ("structuredAt", json!(0)), ("noThinking", json!(false)), ("thinksAnyway", json!(false)), ("tokenField", json!("max_tokens")), ("at", json!(0))];
        assert_eq!(fields.len(), good["probe"].as_object().unwrap().len());
        for (key, after) in &fields {
            // Words and numbers that could be taken for a yes; as a model's name a word is good.
            let yes = [json!("yes"), json!("true"), json!(1), json!(1.0)];
            let more = if matches!(*key, "answers" | "tools" | "noThinking" | "thinksAnyway") { &yes[..] } else { &[] };
            // `true` is a good value for these two.
            for b in bad.iter().chain(more).filter(|b| more.is_empty() || !b.is_boolean()) {
                let (mut probe, mut want) = (good["probe"].clone(), good["probe"].clone());
                (probe[key], want[key]) = (b.clone(), after.clone());
                check("probe", &probe, &want);
            }
        }
        for section in ["null", "true", "\"remote\"", "[]", "7", "{}", r#"{"probe":[]}"#] {
            assert_eq!(load(section).settings.assistant, Assistant::default(), "{section}");
        }
    }

    /// Rule 167 ends where the JSON does: what the parser cannot read costs the whole file, as in every other
    /// section. The file is set aside as it is, also with a key that somebody wrote into it.
    #[test]
    fn what_is_no_json_costs_the_whole_file() {
        let deep = format!(r#"{{"x":{}1{}}}"#, "[".repeat(200), "]".repeat(200));
        for section in [r#"{"maxTokens":1e999}"#, r#"{"model":"\ud800"}"#, &deep] {
            let text = format!(r#"{{"version":1,"general":{{"updateRepo":"sk-made-up-0123456789"}},"assistant":{section}}}"#);
            let error = Settings::from_json(&text).unwrap_err();
            assert!(!error.contains("sk-made-up"), "{error}");
            let dir = crate::testenv::TempDir::new("assistant-corrupt");
            let path = dir.join("settings.json");
            std::fs::write(&path, &text).unwrap();
            let load = Settings::load(&path);
            assert!(matches!(load.outcome, crate::settings::LoadOutcome::Corrupt(_)) && load.settings == Settings::default(), "{section}");
            let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().path()).collect();
            assert_eq!(left.len(), 1);
            assert!(left[0].file_name().unwrap().to_string_lossy().starts_with("settings.json.corrupt."));
            assert_eq!(std::fs::read_to_string(&left[0]).unwrap(), text);
        }
    }

    /// Rule 167: with a level that is not known, the most careful one holds.
    #[test]
    fn an_unknown_level_is_the_careful_one() {
        for (v, want) in [(json!("numbers"), Privacy::Numbers), (json!("names"), Privacy::Names), (json!("paths"), Privacy::Paths), (json!("Paths"), Privacy::Paths), (json!("all"), Privacy::Numbers), (json!(""), Privacy::Numbers), (json!(3), Privacy::Numbers), (json!(null), Privacy::Numbers)] {
            assert_eq!(read(json!({"privacy": v})).privacy, want, "{v}");
        }
        for (v, want) in [(json!("auto"), Tools::Auto), (json!("off"), Tools::Off), (json!("never"), Tools::Off), (json!(false), Tools::Off)] {
            assert_eq!(read(json!({"tools": v})).tools, want, "{v}");
        }
    }

    #[test]
    fn limits_and_names_are_held() {
        for (v, seconds, tokens) in [
            (json!(0), 10, 256),
            (json!(-5), 10, 256),
            (json!(10), 10, 256),
            (json!(255), 255, 256),
            (json!(257), 257, 257),
            (json!(1800), 1800, 1800),
            (json!(1801), 1800, 1801),
            (json!(16_384), 1800, 16_384),
            (json!(16_385), 1800, 16_384),
            (json!(1e300), 1800, 16_384),
            (json!(u64::MAX), 1800, 16_384),
            (json!(299.6), 300, 300),
            (json!("60"), 180, 2000),
            (json!(null), 180, 2000),
        ] {
            let a = read(json!({"timeoutSeconds": v, "maxTokens": v}));
            assert_eq!((a.timeout_seconds, a.max_tokens), (seconds, tokens), "{v}");
        }
        let long = |n: usize| "\u{e9}".repeat(n);
        for (v, model, preset) in [
            (json!("  a:8b "), "a:8b".into(), "a:8b".into()),
            (json!(long(64)), long(64), long(64)),
            (json!(long(200)), long(200), String::new()),
            (json!(long(201)), String::new(), String::new()),
            (json!("a\u{202e}b"), String::new(), String::new()),
            (json!("a\nb"), String::new(), String::new()),
            (json!(5), String::new(), String::new()),
        ] {
            let a = read(json!({"model": v, "preset": v, "probe": {"model": v}}));
            assert_eq!((&a.model, &a.preset, &a.probe.model), (&model, &preset, &model), "{v}");
        }
        assert!(TIMEOUT_SECONDS.contains(&Assistant::default().timeout_seconds) && MAX_TOKENS.contains(&Assistant::default().max_tokens));
        for (v, at) in [(json!(1_700_000_000), 1_700_000_000), (json!(LATEST), LATEST), (json!(LATEST + 1), LATEST), (json!(u64::MAX), LATEST)] {
            assert_eq!(read(json!({"probe": {"at": v}})).probe.at, at, "{v}");
        }
    }

    /// Rule 168: a key has no place in the settings.
    #[test]
    fn a_key_is_never_in_the_settings() {
        // These are all the fields there are. A new one that can hold a key must not be added here.
        let section = serde_json::to_value(Settings { assistant: full(), ..Default::default() }).unwrap()["assistant"].take();
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&section), ["mode", "preset", "baseUrl", "model", "privacy", "timeoutSeconds", "maxTokens", "tools", "probe"]);
        assert_eq!(keys(&section["probe"]), ["baseUrl", "model", "answers", "tools", "structured", "toolsAt", "structuredAt", "noThinking", "thinksAnyway", "tokenField", "at"]);

        const KEY: &str = "sk-made-up-0123456789";
        let l = load(&json!({"mode": "remote", "apiKey": KEY, "key": KEY, "probe": {"at": 5, "authorization": KEY}}).to_string());
        assert_eq!(l.unknown_keys, ["assistant.(name not shown)", "assistant.(name not shown)", "assistant.probe.(name not shown)"]);
        assert_eq!((l.settings.assistant.mode, l.settings.assistant.probe.at), (Mode::Remote, 5));
        assert!(!format!("{} {l:?}", l.settings.to_json()).contains(KEY));
        // The name of an unknown field can be one too: it is counted, not printed.
        let l = Settings::from_json(&json!({"version": 1, "assistantX": 1, "assistant": {KEY: 1, "probe": {KEY: {KEY: 2}}}}).to_string()).unwrap();
        assert_eq!(l.unknown_keys, ["assistantX", "assistant.(name not shown)", "assistant.probe.(name not shown)"]);
        assert!(!format!("{} {} {l:?}", l.settings.to_json(), l.describe("settings")).contains(KEY));
        // One in an address that is refused is not kept either.
        for url in [format!("https://me:{KEY}@api.example.com"), format!("https://api.example.com/v1?key={KEY}"), KEY.to_string()] {
            let l = load(&json!({"mode": "remote", "baseUrl": url, "probe": {"baseUrl": url}}).to_string());
            assert!(matches!(l.settings.assistant.effective(), Effective::Off(Why::BadAddress(_))), "{url}");
            assert!(!format!("{} {l:?}", l.settings.to_json()).contains(KEY), "{url}");
        }
    }

    /// Rule 169.
    #[test]
    fn a_test_counts_only_for_what_was_tested() {
        let known = |change: &dyn Fn(&mut Assistant)| {
            let mut a = full();
            change(&mut a);
            a.known().is_some()
        };
        assert_eq!(full().known(), Some(&full().probe));
        assert!(known(&|a| a.base_url = saved("HTTPS://API.example.com:443/v1/")), "the same address in other words");
        assert!(known(&|a| (a.mode, a.max_tokens) = (Mode::Off, 300)));
        assert!(!known(&|a| a.base_url = saved("https://api.example.com/v2")));
        assert!(!known(&|a| a.base_url = saved("http://api.example.com/v1")));
        assert!(!known(&|a| a.model = "some/model:4b".into()));
        assert!(!known(&|a| a.model = "Some/Model:8b".into()));
        assert!(!known(&|a| a.probe.at = 0));
        // Two that are both missing or both refused are not the same address.
        for text in ["", "http://127.1"] {
            assert!(!known(&|a| (a.base_url, a.probe.base_url) = (saved(text), saved(text))), "{text}");
        }
        assert!(!known(&|a| (a.model, a.probe.model) = (String::new(), String::new())));
    }
}

#[cfg(test)]
mod props {
    //! Rules 166 to 168 for any section: the file always loads, and data leaves this PC only with the mode
    //! `remote` in the file. Run by `scripts/property-tests.sh` with the other `props` modules.

    use super::*;
    use crate::settings::Settings;
    use proptest::prelude::*;
    use serde_json::json;

    fn value() -> impl Strategy<Value = Value> {
        let word = prop::sample::select(vec!["off", "local", "remote", "Remote", "names", "auto", "json_schema", "http://localhost:1/v1", "http://127.0.0.1", "http://127.1", "http://192.168.1.20", "https://api.example.com/v1", "http://localhost@evil.example", "m"]);
        prop_oneof![8 => word.prop_map(Value::from), 1 => any::<String>().prop_map(Value::from), 1 => any::<i64>().prop_map(Value::from), 1 => any::<f64>().prop_map(Value::from), 1 => any::<bool>().prop_map(Value::from), 1 => Just(Value::Null), 1 => Just(json!({"mode": "remote"}))]
    }

    fn section() -> impl Strategy<Value = Value> {
        let key = prop::sample::select(vec!["mode", "mode", "baseUrl", "baseUrl", "preset", "model", "privacy", "timeoutSeconds", "maxTokens", "tools", "probe", "apiKey"]);
        prop_oneof![9 => prop::collection::vec((key.prop_map(String::from), value()), 0..10).prop_map(|p| p.into_iter().collect()), 1 => value()]
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(512))]

        #[test]
        fn any_section_loads_and_sends_nothing_unasked(v in section()) {
            let text = json!({"version": 1, "assistant": v, "appearance": {"theme": "nord"}}).to_string();
            let s = Settings::from_json(&text).unwrap().settings;
            prop_assert_eq!(&s.appearance.theme, "nord");
            let a = &s.assistant;
            if let Effective::On(address) = a.effective() {
                let mode = v["mode"].as_str();
                prop_assert!(mode == Some("remote") || (mode == Some("local") && address.place() == Place::ThisPc));
            }
            prop_assert!(TIMEOUT_SECONDS.contains(&a.timeout_seconds) && MAX_TOKENS.contains(&a.max_tokens));
            // What is written reads back the same, but for the reason of a refused address.
            let mut want = s.clone();
            if want.assistant.base_url.address().is_none() {
                want.assistant.base_url = SavedAddress::None;
            }
            prop_assert_eq!(Settings::from_json(&s.to_json()).unwrap().settings, want);
        }
    }
}
