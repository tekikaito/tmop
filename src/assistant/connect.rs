//! The one way from the saved settings to a request (rule 186). In the window the Test of Settings,
//! Assistant ([`super::probe`]) and the questions of the pages ([`super::ask`]) use it.
//!
//! [`connect`] puts the checked parts together: the address the settings allow ([`Assistant::effective`]),
//! the key that is stored for exactly that address ([`KeyId::for_address`]), and the network. Any of them can
//! say no, and then nothing is sent. Whoever has a [`Connection`] can ask that address and no other.
//!
//! A key from the environment is different: it belongs to no address and goes to the one in the settings,
//! where a key may go at all. So one meant for https can go over plain http to a computer in the own network,
//! and [`Connection::key_warning`] says so.

use super::address::KeyRule;
use super::config::{Assistant, Effective, Why};
use super::keystore::{KeyError, KeyId, KeyStore};
use super::provider::{exchange, Adapter, BadEndpoint, Capabilities, ChatRequest, ChatResponse, Endpoint, Failure, NetError, Outgoing, Preview, Transport};
use crate::mcp::Cancel;
use std::fmt;

/// Why there is nothing to ask. Fixed words, without an address or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotReady {
    /// The settings do not allow it.
    Off(Why),
    /// The key store gave an error. Not the same as "there is no key" (rule 174).
    KeyStore(KeyError),
    /// There is no model, or the key cannot be used, for example not with this address.
    Endpoint(BadEndpoint),
}

impl fmt::Display for NotReady {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            NotReady::Off(why) => why.fmt(f),
            NotReady::KeyStore(e) => e.fmt(f),
            NotReady::Endpoint(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for NotReady {}

/// What [`Connection::key_warning`] says.
pub const KEY_IN_THE_OPEN: &str = "The key goes over plain http, so others in your network can read it on the way";

/// The service at the address of the settings, with its key, before a model is chosen. Made only by [`service`].
/// It gives the list of models, which a person may need to choose one, and a [`Connection`] for a model.
pub struct Service<'a> {
    /// Its model stands for none and is in no request: [`Adapter::models_request`] has no model.
    listing: Endpoint,
    transport: &'a dyn Transport,
}

/// Reads the key and gives the service, or why there is none. As [`connect`], but a missing model is no reason.
pub fn service<'a>(settings: &Assistant, store: &dyn KeyStore, transport: &'a dyn Transport) -> Result<Service<'a>, NotReady> {
    let address = match settings.effective() {
        Effective::On(address) => address,
        Effective::Off(why) => return Err(NotReady::Off(why)),
    };
    let key = KeyId::for_address(address).and_then(|id| store.get(&id)).map_err(NotReady::KeyStore)?;
    let listing = Endpoint::new(address, "none", key, Capabilities::default()).map_err(NotReady::Endpoint)?;
    Ok(Service { listing, transport })
}

impl<'a> Service<'a> {
    pub fn has_key(&self) -> bool {
        self.listing.key().is_some()
    }

    /// Asks for the list of models. Nothing about this PC is in the request.
    pub fn models(&self, adapter: &dyn Adapter, cancel: &Cancel) -> Result<Vec<String>, Failure> {
        let cancelled = || if cancel.is_cancelled() { Err(Failure::Net(NetError::Cancelled)) } else { Ok(()) };
        cancelled()?;
        let got = self.transport.send(&adapter.models_request(&self.listing), cancel);
        cancelled()?;
        let got = got.map_err(Failure::Net)?;
        adapter.parse_models(&self.listing, got.status, &got.body).map_err(|error| Failure::Provider { error, retry_after: got.retry_after })
    }

    pub fn connection(&self, model: &str, capabilities: Capabilities) -> Result<Connection<'a>, NotReady> {
        let endpoint = Endpoint::new(self.listing.address(), model, self.listing.key().cloned(), capabilities).map_err(NotReady::Endpoint)?;
        Ok(Connection { endpoint, transport: self.transport })
    }
}

/// An address that may be asked, with its key. It holds what the settings were: make a new one for each
/// question, so that a switch to "off" counts. Show what [`Connection::key_warning`] says.
pub struct Connection<'a> {
    endpoint: Endpoint,
    transport: &'a dyn Transport,
}

/// Reads the key and gives the connection, or why there is none. Sends nothing. The key store is asked only when
/// the assistant is on. Can block for as long as the store does (see [`super::keystore`]), so never call it
/// from the thread of the window.
pub fn connect<'a>(settings: &Assistant, capabilities: Capabilities, store: &dyn KeyStore, transport: &'a dyn Transport) -> Result<Connection<'a>, NotReady> {
    service(settings, store, transport)?.connection(&settings.model, capabilities)
}

impl Connection<'_> {
    /// For [`super::request::explain`] and [`super::request::diagnose`], which make the [`ChatRequest`].
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// A page must show this before anything is sent: this connection has a key, and others can read it on
    /// the way ([`KeyRule::Warn`]). `None` without a key, and where nobody can read it. What has to be shown
    /// about the data itself is [`super::address::Address::notice`].
    #[must_use]
    pub fn key_warning(&self) -> Option<&'static str> {
        (self.endpoint.key().is_some() && self.endpoint.address().key_rule() != KeyRule::Allowed).then_some(KEY_IN_THE_OPEN)
    }

    /// One question, not sent yet.
    pub fn question<'q>(&'q self, adapter: &'q dyn Adapter, request: &ChatRequest) -> Question<'q> {
        Question { connection: self, adapter, request: adapter.chat_request(&self.endpoint, request) }
    }
}

/// One request that can be looked at and then sent once.
pub struct Question<'q> {
    connection: &'q Connection<'q>,
    adapter: &'q dyn Adapter,
    request: Outgoing,
}

impl Question<'_> {
    /// What [`Question::send`] sends (rule 121).
    pub fn preview(&self) -> Preview<'_> {
        self.request.preview()
    }

    /// Sends it and waits for the answer. `turn` as in [`exchange`]. This does not look at the settings again:
    /// a question that was made before the assistant was switched off is still sent. So the page must check
    /// again right before it calls this.
    pub fn send(self, turn: u32, cancel: &Cancel) -> Result<ChatResponse, Failure> {
        exchange(self.adapter, self.connection.transport, &self.connection.endpoint, turn, &self.request, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::super::address::{Address, BadAddress, Place};
    use super::super::config::{Mode, SavedAddress};
    use super::super::keystore::{MemoryStore, StoreKind};
    use super::super::openai::OpenAiChat;
    use super::super::provider::{Incoming, Message, Output, Secret, MASK};
    use super::*;
    use std::sync::Mutex;

    const KEY: &str = "sk-connect-made-up-1";
    const HERE: &str = "http://localhost:11434/v1";
    const NET: &str = "https://api.example.com/v1";

    /// Counts, and keeps what it was given.
    #[derive(Default)]
    struct Counting(Mutex<Vec<Outgoing>>);

    impl Transport for Counting {
        fn send(&self, r: &Outgoing, _: &Cancel) -> Result<Incoming, NetError> {
            self.0.lock().unwrap().push(r.clone());
            Ok(Incoming::new(200, br#"{"choices":[{"finish_reason":"stop","message":{"content":"hello"}}]}"#.to_vec()))
        }
    }

    fn settings(mode: Mode, address: &str) -> Assistant {
        Assistant { mode, base_url: SavedAddress::from_text(address), model: "m".into(), ..Default::default() }
    }

    fn with_key(address: &str, key: &str) -> MemoryStore {
        let store = MemoryStore::new();
        store.set(&KeyId::for_address(&Address::parse(address).unwrap()).unwrap(), &Secret::new(key)).unwrap();
        store
    }

    /// A store as with the environment variable: one key, whatever is asked.
    struct Always;

    impl KeyStore for Always {
        fn get(&self, _: &KeyId) -> Result<Option<Secret>, KeyError> {
            Ok(Some(Secret::new(KEY)))
        }
        fn set(&self, _: &KeyId, _: &Secret) -> Result<(), KeyError> {
            Err(KeyError::FromEnvironment)
        }
        fn remove(&self, _: &KeyId) -> Result<(), KeyError> {
            Err(KeyError::FromEnvironment)
        }
        fn kind(&self) -> StoreKind {
            StoreKind::Environment
        }
    }

    /// Counts the questions to another store.
    struct Asked<'a>(&'a dyn KeyStore, std::sync::atomic::AtomicUsize);

    impl<'a> Asked<'a> {
        fn new(store: &'a dyn KeyStore) -> Self {
            Asked(store, Default::default())
        }
        fn times(&self) -> usize {
            self.1.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn count<T>(&self, answer: T) -> T {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            answer
        }
    }

    impl KeyStore for Asked<'_> {
        fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
            self.count(self.0.get(id))
        }
        fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
            self.count(self.0.set(id, key))
        }
        fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
            self.count(self.0.remove(id))
        }
        fn kind(&self) -> StoreKind {
            self.count(self.0.kind())
        }
    }

    /// Asks as a page would: connect, look, send. Gives the outcome and what reached the network.
    fn ask(settings: &Assistant, store: &dyn KeyStore) -> (Result<String, NotReady>, Vec<Outgoing>) {
        let net = Counting::default();
        let request = ChatRequest { messages: vec![Message::User("a".into())], tools: vec![], output: Output::Text, max_tokens: 5, effort: None, temperature: None };
        let said = connect(settings, Capabilities::default(), store, &net).map(|c| {
            let q = c.question(&OpenAiChat, &request);
            let preview = format!("{:?}", q.preview());
            assert!(net.0.lock().unwrap().is_empty(), "sent before it was asked to");
            assert!(!preview.contains(KEY), "{preview}");
            q.send(1, &Cancel::new()).unwrap().content
        });
        (said, net.0.into_inner().unwrap())
    }

    fn authorization(sent: &[Outgoing]) -> Vec<Option<String>> {
        sent.iter().map(|r| r.headers().iter().find(|(n, _)| *n == "Authorization").map(|(_, v)| v.expose())).collect()
    }

    /// Off means no request, and the key store is not asked either.
    #[test]
    fn off_sends_nothing() {
        for (mode, address, why) in [
            (Mode::Off, HERE, Why::SwitchedOff),
            (Mode::Off, NET, Why::SwitchedOff),
            (Mode::Remote, "", Why::NoAddress),
            (Mode::Local, NET, Why::NotThisPc(Place::Internet)),
            (Mode::Local, "http://192.168.1.20/v1", Why::NotThisPc(Place::YourNetwork)),
            (Mode::Local, "http://127.1:11434", Why::BadAddress(BadAddress::Ipv4)),
            (Mode::Remote, "http://0.0.0.0:11434", Why::BadAddress(BadAddress::Unspecified)),
            (Mode::Remote, "http://localhost:0", Why::BadAddress(BadAddress::Port)),
            (Mode::Remote, "https://localhost@evil.example", Why::BadAddress(BadAddress::UserInfo)),
        ] {
            let broken = MemoryStore::fake(StoreKind::System, Some(KeyError::Refused));
            for store in [&Always as &dyn KeyStore, &broken] {
                let store = Asked::new(store);
                let (said, sent) = ask(&settings(mode, address), &store);
                assert_eq!((said, sent.len(), store.times()), (Err(NotReady::Off(why)), 0, 0), "{mode:?} {address}");
            }
        }
        // Switched on it is asked once, so the count means something.
        let store = Asked::new(&Always);
        assert_eq!((ask(&settings(Mode::Local, HERE), &store).1.len(), store.times()), (1, 1));
        assert!(matches!(ask(&Assistant::default(), &Always), (Err(NotReady::Off(Why::SwitchedOff)), sent) if sent.is_empty()));
    }

    #[test]
    fn a_key_that_may_not_go_there_stops_the_request() {
        for address in ["http://api.example.com/v1", "http://api.example.com:443", "http://nas.local:11434", "http://100.64.0.1"] {
            let (said, sent) = ask(&settings(Mode::Remote, address), &Always);
            assert_eq!((said, sent.len()), (Err(NotReady::Endpoint(BadEndpoint::KeyNotAllowed)), 0), "{address}");
            // Without a key there is nothing to protect.
            let (said, sent) = ask(&settings(Mode::Remote, address), &MemoryStore::new());
            assert_eq!((said, authorization(&sent)), (Ok("hello".into()), vec![None]), "{address}");
        }
        for address in [HERE, NET, "http://192.168.1.20:8080/v1", "https://nas.local"] {
            let (said, sent) = ask(&settings(Mode::Remote, address), &Always);
            assert_eq!((said, authorization(&sent)), (Ok("hello".into()), vec![Some(format!("Bearer {KEY}"))]), "{address}");
        }
    }

    /// An error is told as it is. The request does not go out without the key instead.
    #[test]
    fn an_error_of_the_key_store_stops_the_request_and_is_kept() {
        for e in [KeyError::Refused, KeyError::TimedOut, KeyError::Unreadable, KeyError::BadKey, KeyError::NoStore, KeyError::Failed(5)] {
            for address in [HERE, NET, "http://api.example.com"] {
                let (said, sent) = ask(&settings(Mode::Remote, address), &MemoryStore::fake(StoreKind::System, Some(e)));
                assert_eq!((said, sent.len()), (Err(NotReady::KeyStore(e)), 0), "{address}");
            }
        }
    }

    #[test]
    fn without_a_key_a_model_on_this_pc_is_asked_without_one() {
        for mode in [Mode::Local, Mode::Remote] {
            let (said, sent) = ask(&settings(mode, HERE), &MemoryStore::new());
            assert_eq!((said, sent.len()), (Ok("hello".into()), 1));
            assert_eq!((sent[0].url(), sent[0].place()), ("http://localhost:11434/v1/chat/completions", Place::ThisPc));
            assert_eq!(authorization(&sent), [None]);
        }
    }

    /// The request goes to the address of the settings, with the key of that address and no other's.
    #[test]
    fn each_address_gets_its_own_key() {
        let store = with_key("https://nas.example:8443/v1", KEY);
        let (_, sent) = ask(&settings(Mode::Remote, "HTTPS://NAS.example:8443/other/"), &store);
        assert_eq!(authorization(&sent), [Some(format!("Bearer {KEY}"))]);
        assert_eq!(sent[0].url(), "https://nas.example:8443/other/chat/completions");
        for other in ["https://nas.example/v1", "https://nas.example:8444/v1", "https://nas2.example:8443/v1"] {
            let (said, sent) = ask(&settings(Mode::Remote, other), &store);
            assert_eq!((said, authorization(&sent)), (Ok("hello".into()), vec![None]), "{other}");
        }
        // Over plain http in the own network a key is allowed, but not the one that was stored for https.
        let store = with_key("https://192.168.1.20:8443", KEY);
        let (said, sent) = ask(&settings(Mode::Remote, "http://192.168.1.20:8443"), &store);
        assert_eq!((said, authorization(&sent)), (Ok("hello".into()), vec![None]));
    }

    /// Also a key that is meant for https, as the one from the environment can be.
    #[test]
    fn a_key_that_others_can_read_on_the_way_has_a_warning() {
        let net = Counting::default();
        let warning = |address: &str, store: &dyn KeyStore| connect(&settings(Mode::Remote, address), Capabilities::default(), store, &net).ok().unwrap().key_warning();
        for address in ["http://192.168.1.20:8080/v1", "http://10.0.0.7", "http://[fd00::1]:8080"] {
            assert_eq!(warning(address, &Always), Some(KEY_IN_THE_OPEN), "{address}");
            assert_eq!(warning(address, &with_key(address, KEY)), Some(KEY_IN_THE_OPEN), "{address}");
            assert_eq!(warning(address, &MemoryStore::new()), None, "{address}: there is no key");
        }
        for address in [HERE, NET, "https://192.168.1.20:8443"] {
            assert_eq!(warning(address, &Always), None, "{address}");
        }
        assert!(net.0.lock().unwrap().is_empty());
    }

    #[test]
    fn no_model_is_said() {
        let (said, sent) = ask(&Assistant { model: " ".into(), ..settings(Mode::Local, HERE) }, &MemoryStore::new());
        assert_eq!((said, sent.len()), (Err(NotReady::Endpoint(BadEndpoint::Model)), 0));
    }

    #[test]
    fn the_preview_is_the_request_with_the_key_hidden() {
        let (net, store) = (Counting::default(), with_key(NET, KEY));
        let request = ChatRequest { messages: vec![Message::User("a".into())], tools: vec![], output: Output::Text, max_tokens: 5, effort: None, temperature: None };
        let c = connect(&settings(Mode::Remote, NET), Capabilities::default(), &store, &net).ok().unwrap();
        assert_eq!(c.endpoint().base(), NET);
        let q = c.question(&OpenAiChat, &request);
        let (url, body, headers) = (q.preview().url.to_string(), q.preview().body.to_vec(), q.preview().headers);
        assert!(headers.contains(&("Authorization", format!("Bearer {MASK}"))));
        q.send(1, &Cancel::new()).unwrap();
        let sent = net.0.lock().unwrap();
        assert_eq!((sent.len(), sent[0].url(), sent[0].body()), (1, url.as_str(), body.as_slice()));
    }

    #[test]
    fn the_reasons_are_the_words_of_the_part_that_said_no() {
        for (reason, words) in [(NotReady::Off(Why::SwitchedOff), Why::SwitchedOff.to_string()), (NotReady::KeyStore(KeyError::Refused), KeyError::Refused.to_string()), (NotReady::Endpoint(BadEndpoint::KeyNotAllowed), BadEndpoint::KeyNotAllowed.to_string())] {
            assert_eq!(reason.to_string(), words);
        }
    }
}
