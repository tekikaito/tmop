//! The section `assistant` of the settings file, and what follows from it (#342). Rules 166 to 169.
//!
//! The file can be edited by hand, damaged or written by another program, so nothing in it is trusted
//! alone: [`Assistant::effective`] says whether there is a model to talk to, and where.

use super::address::{Address, BadAddress, Place};
use super::provider::OutputMode;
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
        Self { mode: Mode::Off, preset: String::new(), base_url: SavedAddress::None, model: String::new(), privacy: Privacy::Names, timeout_seconds: 180, max_tokens: 1500, tools: Tools::Auto, probe: Probe::default() }
    }
}

/// What a test of the connection found out, and for which address and model.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub base_url: SavedAddress,
    pub model: String,
    pub answers: bool,
    pub tools: bool,
    /// In the file `none`, `json_object` or `json_schema`.
    #[serde(serialize_with = "structured_word")]
    pub structured: OutputMode,
    /// When, in seconds since 1970; 0: never.
    pub at: u64,
}

impl Default for Probe {
    fn default() -> Self {
        Self { base_url: SavedAddress::None, model: String::new(), answers: false, tools: false, structured: OutputMode::Described, at: 0 }
    }
}

fn structured_word<S: Serializer>(mode: &OutputMode, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match mode {
        OutputMode::Schema => "json_schema",
        OutputMode::JsonObject => "json_object",
        OutputMode::Described => "none",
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
/// on too, since nothing leaves the PC then.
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
        let p = &self.probe;
        let same = self.base_url.address().is_some_and(|a| p.base_url.address() == Some(a)) && !self.model.is_empty() && p.model == self.model;
        (p.at > 0 && same).then_some(p)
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

impl Probe {
    fn from_value(v: &Value) -> Probe {
        let text = |key: &str| v.get(key).and_then(Value::as_str);
        let yes = |key: &str| v.get(key) == Some(&Value::Bool(true));
        Probe {
            base_url: text("baseUrl").map_or(SavedAddress::None, SavedAddress::from_text),
            model: name(text("model"), MAX_MODEL),
            answers: yes("answers"),
            tools: yes("tools"),
            structured: match text("structured") {
                Some("json_schema") => OutputMode::Schema,
                Some("json_object") => OutputMode::JsonObject,
                _ => OutputMode::Described,
            },
            at: v.get("at").and_then(Value::as_u64).unwrap_or(0),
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
    text.map(str::trim).filter(|t| t.chars().nth(max).is_none() && !t.chars().any(hidden)).unwrap_or_default().to_string()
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
            probe: Probe { base_url: saved("https://api.example.com/v1"), model: "some/model:8b".into(), answers: true, tools: true, structured: OutputMode::Schema, at: 1_700_000_000 },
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
            "mode": "off", "preset": "", "baseUrl": "", "model": "", "privacy": "names", "timeoutSeconds": 180, "maxTokens": 1500, "tools": "auto",
            "probe": {"baseUrl": "", "model": "", "answers": false, "tools": false, "structured": "none", "at": 0},
        });
        assert_eq!((&out["version"], &out["assistant"]), (&json!(1), &section));
        assert_eq!(read(section), Assistant::default());
        let old = Settings::from_json(r#"{"version":1,"tray":{"keepRunning":true}}"#).unwrap();
        assert!(old.unknown_keys.is_empty() && old.settings.assistant == Assistant::default());

        for structured in [OutputMode::Schema, OutputMode::JsonObject, OutputMode::Described] {
            for mode in [Mode::Off, Mode::Local, Mode::Remote] {
                let mut s = Settings { assistant: full(), ..Default::default() };
                (s.assistant.mode, s.assistant.probe.structured) = (mode, structured);
                let back = Settings::from_json(&s.to_json()).unwrap();
                assert!(back.unknown_keys.is_empty(), "{:?}", back.unknown_keys);
                assert_eq!(back.settings, s);
            }
        }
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

    /// Rule 167: one bad field costs that field only, and never the file.
    #[test]
    fn a_damaged_section_falls_back_field_by_field() {
        let good = serde_json::to_value(full()).unwrap();
        for key in good.as_object().unwrap().keys() {
            for bad in [json!(null), json!(true), json!([1]), json!({"a": 1}), json!("\u{202e}?"), json!(-1.5)] {
                let mut section = good.clone();
                section[key] = bad.clone();
                let mut got = serde_json::to_value(read(section)).unwrap();
                got[key] = good[key].clone();
                assert_eq!(got, good, "{key} = {bad}");
            }
        }
        for key in good["probe"].as_object().unwrap().keys() {
            for bad in [json!(null), json!("yes"), json!([1]), json!(-1)] {
                let mut section = good.clone();
                section["probe"][key] = bad.clone();
                let got = read(section);
                let mut probe = serde_json::to_value(&got.probe).unwrap();
                probe[key] = good["probe"][key].clone();
                assert_eq!((&probe, got.mode, got.max_tokens), (&good["probe"], Mode::Remote, 4000), "{key} = {bad}");
            }
        }
        for section in ["null", "true", "\"remote\"", "[]", "7", "{}", r#"{"probe":[]}"#] {
            assert_eq!(load(section).settings.assistant, Assistant::default(), "{section}");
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
            (json!("60"), 180, 1500),
            (json!(null), 180, 1500),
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
        assert!(MAX_TOKENS.contains(&crate::assistant::request::DEFAULT_MAX_TOKENS));
    }

    /// Rule 168: a key has no place in the settings.
    #[test]
    fn a_key_is_never_in_the_settings() {
        // These are all the fields there are. A new one that can hold a key must not be added here.
        let section = serde_json::to_value(Settings { assistant: full(), ..Default::default() }).unwrap()["assistant"].take();
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&section), ["mode", "preset", "baseUrl", "model", "privacy", "timeoutSeconds", "maxTokens", "tools", "probe"]);
        assert_eq!(keys(&section["probe"]), ["baseUrl", "model", "answers", "tools", "structured", "at"]);

        const KEY: &str = "sk-made-up-0123456789";
        let l = load(&json!({"mode": "remote", "apiKey": KEY, "key": KEY, "probe": {"at": 5, "authorization": KEY}}).to_string());
        assert_eq!(l.unknown_keys, ["assistant.apiKey", "assistant.key", "assistant.probe.authorization"]);
        assert_eq!((l.settings.assistant.mode, l.settings.assistant.probe.at), (Mode::Remote, 5));
        assert!(!format!("{} {l:?}", l.settings.to_json()).contains(KEY));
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
