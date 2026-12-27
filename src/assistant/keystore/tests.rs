use super::super::provider::WIPED;
use super::*;
use crate::testenv;
use std::sync::Arc;

/// A made-up key; every six characters of it are found only in it.
const KEY: &str = "sk-Zq7Kx9Wv3Jp5Rn8Td2Hm6";
const OTHER: &str = "sk-Bc4Fg1Ls0Yt7Uk5Xe9Qa";

fn id(host: &str) -> KeyId {
    KeyId::new(true, host, 443).unwrap()
}

fn key() -> Secret {
    Secret::new(KEY)
}

/// The store with this in the environment variable, and this one of the system.
fn opened(variable: Option<OsString>, system: Option<Box<dyn KeyStore>>) -> Box<dyn KeyStore> {
    open_with(from_environment(variable), system)
}

fn value(found: Result<Option<Secret>, KeyError>) -> Option<String> {
    found.unwrap().map(|k| k.expose().to_string())
}

#[track_caller]
fn no_key_in(text: &str) {
    for part in KEY.as_bytes().windows(6).chain(OTHER.as_bytes().windows(6)) {
        let part = std::str::from_utf8(part).unwrap();
        assert!(!text.contains(part), "a part of the key is shown");
    }
}

const ERRORS: [KeyError; 10] = [KeyError::OldKeyGone, KeyError::Unconfirmed, KeyError::NoStore, KeyError::Refused, KeyError::FromEnvironment, KeyError::BadAddress, KeyError::BadKey, KeyError::Unreadable, KeyError::TimedOut, KeyError::Failed(-7)];

// Rule 171.

#[test]
fn an_id_is_the_host_and_the_port() {
    for (host, port, want) in [
        ("api.example.com", 443, "api.example.com:443"),
        ("localhost", 11434, "localhost:11434"),
        ("my_nas-2", 1, "my_nas-2:1"),
        ("192.168.0.7", 65535, "192.168.0.7:65535"),
        ("[::1]", 80, "[::1]:80"),
        ("[2001:db8::7]", 80, "[2001:db8::7]:80"),
        ("xn--bcher-kva.example", 443, "xn--bcher-kva.example:443"),
        ("1password.example", 443, "1password.example:443"),
    ] {
        assert_eq!(KeyId::new(true, host, port).unwrap().as_str(), format!("https://{want}"));
        assert_eq!(KeyId::new(false, host, port).unwrap().as_str(), format!("http://{want}"));
    }
}

/// Rule 171: every way to write one address has one id, and the path does not count.
#[test]
fn an_address_has_one_id() {
    let of = |text: &str| KeyId::for_address(&Address::parse(text).unwrap()).unwrap();
    for (want, texts) in [
        ("http://localhost:11434", &["http://localhost:11434", "http://LOCALHOST:11434/v1/", " HTTP://localhost:11434/other/path "][..]),
        ("http://localhost:80", &["http://localhost", "http://localhost:80/v1"]),
        ("https://api.example.com:443", &["https://API.example.com/v1", "https://api.example.com:443"]),
        ("https://api.example.com:80", &["https://api.example.com:80"]),
        ("http://127.0.0.1:1234", &["http://127.0.0.1:1234/v1"]),
        ("http://[::1]:80", &["http://[::1]", "http://[0:0:0:0:0:0:0:1]:80/v1"]),
        ("https://[fd00::a]:8443", &["https://[FD00::0:A]:8443/"]),
    ] {
        for text in texts {
            assert_eq!(of(text).as_str(), want, "{text}");
        }
    }
    // One computer, but another way to it, another port or another name.
    let different = ["http://nas.example:8443", "https://nas.example:8443", "https://nas.example:8444", "https://nas.example", "http://nas.example", "http://nas.example:443", "https://nas.example:80", "https://nas2.example:8443", "http://localhost:8443", "http://127.0.0.1:8443", "http://[::1]:8443"];
    let ids: std::collections::HashSet<KeyId> = different.iter().map(|t| of(t)).collect();
    assert_eq!(ids.len(), different.len());
}

/// Rule 171: what was stored for https is not there for the same host and port over plain http.
#[test]
fn a_key_for_https_is_not_offered_over_plain_http() {
    let store = MemoryStore::new();
    let of = |text: &str| KeyId::for_address(&Address::parse(text).unwrap()).unwrap();
    store.set(&of("https://192.168.1.20:8443/v1"), &key()).unwrap();
    assert_eq!(value(store.get(&of("http://192.168.1.20:8443/v1"))), None);
    assert_eq!(value(store.get(&of("https://192.168.1.20:8443"))).as_deref(), Some(KEY));
}

#[test]
fn a_host_that_is_not_written_exactly_right_is_refused() {
    let long = format!("{}.example", "a".repeat(64));
    let longer = vec!["a".repeat(60); 5].join(".");
    let hostile = [
        "",
        ".",
        "a..b",
        ".a",
        "a.",
        "-a",
        "a-",
        "a.-b",
        "API.example.com",
        "a b",
        " a",
        "a ",
        "a/b",
        "a\\b",
        "../a",
        "a:80",
        "a@b",
        "a?b",
        "a#b",
        "a%2eb",
        "a*",
        "a\0b",
        "a\nb",
        "bücher.example",
        "а.example",
        "::1",
        "[::1",
        "::1]",
        "[]",
        "[a]",
        "[0::1]",
        "[::1%eth0]",
        "[0:0:0:0:0:0:0:1]",
        "[2001:DB8::7]",
        "[[::1]]",
        "127.1",
        "127.0.0.01",
        "0x7f000001",
        "a.0x1f",
        "1.2.3.4.5",
        "256.0.0.1",
        "2130706433",
        &long,
        &longer,
    ];
    for host in hostile {
        assert_eq!(KeyId::new(true, host, 443), Err(KeyError::BadAddress), "{host:?}");
    }
    assert_eq!(KeyId::new(true, "a", 0), Err(KeyError::BadAddress));
    // The longest that fits.
    let most = [&"a".repeat(63), &"b".repeat(63), &"c".repeat(63), &"d".repeat(61)].map(String::as_str).join(".");
    assert_eq!(KeyId::new(true, &most, 65535).unwrap().as_str().len(), MAX_ID);
    assert!(KeyId::new(true, &format!("{most}d"), 1).is_err());
}

#[test]
fn a_key_belongs_to_one_host_and_one_port() {
    let store = MemoryStore::new();
    store.set(&id("a.example"), &key()).unwrap();
    assert_eq!(value(store.get(&id("a.example"))).as_deref(), Some(KEY));
    for other in [id("b.example"), KeyId::new(true, "a.example", 8443).unwrap(), id("a.example.com")] {
        assert_eq!(value(store.get(&other)), None);
    }
}

// Rules 172 and 173.

#[test]
fn which_store_is_used() {
    use StoreKind::*;
    for (environment, system, want) in [
        (true, Ok(()), Environment),
        (true, Err(KeyError::NoStore), Environment),
        (true, Err(KeyError::Refused), Environment),
        (false, Ok(()), System),
        (false, Err(KeyError::Refused), System),
        (false, Err(KeyError::NoStore), UntilClosed),
        (false, Err(KeyError::TimedOut), System),
        (false, Err(KeyError::Unreadable), System),
        (false, Err(KeyError::Failed(5)), System),
    ] {
        assert_eq!(decide(environment, system), want, "{environment} {system:?}");
    }
}

/// A system store that other code can still look into.
struct Shared(Arc<MemoryStore>);

impl KeyStore for Shared {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        self.0.get(id)
    }
    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        self.0.set(id, key)
    }
    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        self.0.remove(id)
    }
    fn kind(&self) -> StoreKind {
        self.0.kind()
    }
}

fn system_with(fails: Option<KeyError>) -> (Arc<MemoryStore>, Option<Box<dyn KeyStore>>) {
    let store = Arc::new(MemoryStore::fake(StoreKind::System, fails));
    (store.clone(), Some(Box::new(Shared(store))))
}

#[test]
fn a_system_store_that_works_is_used() {
    let (inside, system) = system_with(None);
    let store = opened(None, system);
    assert_eq!(store.kind(), StoreKind::System);
    store.set(&id("a"), &key()).unwrap();
    assert_eq!(value(inside.get(&id("a"))).as_deref(), Some(KEY));
    // Set but empty is not set.
    for empty in ["", " ", "\n"] {
        assert_eq!(opened(Some(empty.into()), system_with(None).1).kind(), StoreKind::System);
    }
}

/// Its first answer is an error, all later ones come from the store.
struct SlowOnce(Arc<MemoryStore>, Mutex<Option<KeyError>>);

impl KeyStore for SlowOnce {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        self.1.lock().unwrap().take().map_or_else(|| self.0.get(id), Err)
    }
    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        self.0.set(id, key)
    }
    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        self.0.remove(id)
    }
    fn kind(&self) -> StoreKind {
        StoreKind::System
    }
}

/// An old key must not look as if it were gone because the store was slow at the start.
#[test]
fn a_store_that_fails_at_the_start_stays_the_store() {
    for first in [KeyError::TimedOut, KeyError::Failed(5), KeyError::Refused] {
        let inside = Arc::new(MemoryStore::new());
        inside.set(&id("a"), &key()).unwrap();
        let store = opened(None, Some(Box::new(SlowOnce(inside.clone(), Mutex::new(Some(first))))));
        assert_eq!(store.kind(), StoreKind::System);
        assert_eq!(value(store.get(&id("a"))).as_deref(), Some(KEY));
        store.set(&id("a"), &Secret::new(OTHER)).unwrap();
        assert_eq!(value(inside.get(&id("a"))).as_deref(), Some(OTHER), "a new key replaces the old one in the store");
        store.remove(&id("a")).unwrap();
        assert_eq!(value(inside.get(&id("a"))), None);
    }
    // One that goes on failing says so.
    let store = opened(None, system_with(Some(KeyError::TimedOut)).1);
    assert_eq!((store.kind(), store.get(&id("a")), store.remove(&id("a"))), (StoreKind::System, Err(KeyError::TimedOut), Err(KeyError::TimedOut)));
}

#[test]
fn without_a_system_store_the_key_is_kept_in_memory() {
    for system in [None, system_with(Some(KeyError::NoStore)).1] {
        let store = opened(None, system);
        assert_eq!(store.kind(), StoreKind::UntilClosed);
        store.set(&id("a"), &key()).unwrap();
        assert_eq!(value(store.get(&id("a"))).as_deref(), Some(KEY));
        store.remove(&id("a")).unwrap();
        store.remove(&id("a")).unwrap();
        assert_eq!(value(store.get(&id("a"))), None);
    }
}

#[test]
fn a_key_in_the_environment_wins_and_is_not_copied_or_changed() {
    let (inside, system) = system_with(None);
    inside.set(&id("a"), &Secret::new(OTHER)).unwrap();
    let store = opened(Some(format!("{KEY}\n").into()), system);
    assert_eq!(store.kind(), StoreKind::Environment);
    assert_eq!(value(store.get(&id("a"))).as_deref(), Some(KEY));
    assert_eq!(store.set(&id("a"), &Secret::new(OTHER)), Err(KeyError::FromEnvironment));
    assert_eq!(store.remove(&id("a")), Err(KeyError::FromEnvironment));
    assert_eq!(value(store.get(&id("a"))).as_deref(), Some(KEY));
    assert_eq!(value(inside.get(&id("a"))).as_deref(), Some(OTHER), "the stored key is as it was");
}

#[test]
fn a_bad_key_in_the_environment_is_an_error_not_a_reason_for_another_key() {
    let (inside, system) = system_with(None);
    inside.set(&id("a"), &key()).unwrap();
    let store = opened(Some("two words".into()), system);
    assert_eq!((store.kind(), store.get(&id("a"))), (StoreKind::Environment, Err(KeyError::BadKey)));
    #[cfg(windows)]
    let odd = std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xD800]);
    #[cfg(unix)]
    let odd = std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xFF]);
    assert_eq!(from_environment(Some(odd)), Some(Err(KeyError::BadKey)));
}

#[test]
fn only_what_can_be_a_key_is_kept() {
    let store = MemoryStore::new();
    let most = "k".repeat(MAX_KEY_BYTES);
    for bad in ["", "  ", "a b", "a\nb", "a\0b", "schlüssel", &format!("{most}k")] {
        assert_eq!(store.set(&id("a"), &Secret::new(bad)), Err(KeyError::BadKey), "{} bytes", bad.len());
    }
    assert_eq!(value(store.get(&id("a"))), None);
    for good in [most.as_str(), "x"] {
        store.set(&id("a"), &Secret::new(good)).unwrap();
        assert_eq!(value(store.get(&id("a"))).as_deref(), Some(good));
    }
    store.set(&id("a"), &Secret::new(format!(" {KEY}\r\n"))).unwrap();
    assert_eq!(value(store.get(&id("a"))).as_deref(), Some(KEY));
}

// Rule 174.

#[test]
fn what_windows_errors_mean() {
    for (code, want) in [(1168, None), (1312, Some(KeyError::NoStore)), (5, Some(KeyError::Refused)), (1223, Some(KeyError::Refused)), (87, Some(KeyError::Failed(87))), (0, Some(KeyError::Failed(0)))]
    {
        assert_eq!(raw::windows(code), want, "{code}");
    }
    // A Win32 error in an HRESULT, and HRESULTs whose low half looks like one (5, 11, 1168).
    for (code, want) in [
        (0x8007_0490_u32, None),
        (0x8007_0520, Some(KeyError::NoStore)),
        (0x8007_0005, Some(KeyError::Refused)),
        (0x8007_0057, Some(KeyError::Failed(87))),
        (0x8009_0005, Some(KeyError::Failed(0x8009_0005_u32 as i32))),
        (0x8009_000B, Some(KeyError::Failed(0x8009_000B_u32 as i32))),
        (0x8009_0490, Some(KeyError::Failed(0x8009_0490_u32 as i32))),
        (1168, Some(KeyError::Failed(1168))),
    ] {
        assert_eq!(raw::hresult(code as i32), want, "{code:#x}");
    }
    #[cfg(windows)]
    {
        use ::windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_NOT_FOUND, ERROR_NO_SUCH_LOGON_SESSION};
        assert_eq!([ERROR_NOT_FOUND.0, ERROR_NO_SUCH_LOGON_SESSION.0, ERROR_ACCESS_DENIED.0, ERROR_CANCELLED.0], [1168, 1312, 5, 1223]);
        assert_eq!(MAX_KEY_BYTES, ::windows::Win32::Security::Credentials::CRED_MAX_CREDENTIAL_BLOB_SIZE as usize);
    }
}

#[test]
fn what_keychain_errors_mean() {
    assert_eq!(raw::keychain(-25300), None);
    for code in [-25291, -25294, -25307] {
        assert_eq!(raw::keychain(code), Some(KeyError::NoStore), "{code}");
    }
    for code in [-128, -25293, -25308, -25315, -25243] {
        assert_eq!(raw::keychain(code), Some(KeyError::Refused), "{code}");
    }
    assert_eq!(raw::keychain(raw::DUPLICATE_ITEM), Some(KeyError::Failed(-25299)));
    assert_eq!(raw::keychain(-34018), Some(KeyError::Failed(-34018)));
}

/// Keychains in a list, each with an entry or not; a delete takes the first.
#[test]
fn every_entry_is_removed_and_one_is_added() {
    use std::cell::Cell;
    const NOT_FOUND: i32 = -25300;
    for entries in [0, 1, 2, 5] {
        let left = Cell::new(entries);
        let delete = || if left.get() == 0 { NOT_FOUND } else { left.set(left.get() - 1); 0 };
        let mut gone = false;
        assert_eq!((raw::delete_all(delete, &mut gone), gone), (Ok(()), entries > 0));
        assert_eq!(left.get(), 0);
        left.set(entries);
        let add = || if left.get() == 0 { left.set(1); 0 } else { raw::DUPLICATE_ITEM };
        assert_eq!(raw::replace(delete, add), Ok(()));
        assert_eq!(left.get(), 1);
    }
    // An earlier round removed the old one, somebody else added another, and that one cannot be removed.
    let duplicate = |deletes: &[i32]| {
        let mut deletes = deletes.iter().copied();
        let end = raw::replace(|| deletes.next().expect("a delete too many"), || raw::DUPLICATE_ITEM);
        assert_eq!(deletes.next(), None);
        end
    };
    assert_eq!(duplicate(&[0, NOT_FOUND, -25308]), Err(KeyError::OldKeyGone));
    assert_eq!(duplicate(&[NOT_FOUND, -25308]), Err(KeyError::Refused), "there was none before");
    // One is removed, the next one is refused.
    let (answers, mut gone) = (Cell::new(1), false);
    let one = || if answers.replace(0) == 1 { 0 } else { -25308 };
    assert_eq!((raw::delete_all(one, &mut gone), gone), (Err(KeyError::Refused), true));
    answers.set(1);
    assert_eq!(raw::replace(one, || panic!("added")), Err(KeyError::OldKeyGone));
    // When removing fails nothing is added.
    assert_eq!(raw::replace(|| -128, || panic!("added")), Err(KeyError::Refused));
    assert_eq!(raw::replace(|| NOT_FOUND, || -25307), Err(KeyError::NoStore));
    // An earlier entry was removed and the new one is not there.
    for status in [-25307, -25308, -1, NOT_FOUND, raw::DUPLICATE_ITEM] {
        let left = Cell::new(1);
        let delete = || if left.replace(0) == 1 { 0 } else { NOT_FOUND };
        assert_eq!(raw::replace(delete, || status), Err(KeyError::OldKeyGone), "{status}");
    }
    assert_eq!(raw::replace(|| NOT_FOUND, || NOT_FOUND), Err(KeyError::Failed(NOT_FOUND)));
    // Neither goes on for ever.
    assert_eq!(raw::delete_all(|| 0, &mut false), Err(KeyError::Failed(0)));
    assert_eq!(raw::replace(|| NOT_FOUND, || raw::DUPLICATE_ITEM), Err(KeyError::Failed(raw::DUPLICATE_ITEM)));
}

#[test]
fn what_secret_tool_says_means() {
    for message in [
        "secret-tool: Cannot autolaunch D-Bus without X11 $DISPLAY\n",
        "secret-tool: The name org.freedesktop.secrets was not provided by any .service files\n",
        "secret-tool: The name is not activatable\n",
        "secret-tool: Could not connect: No such file or directory\n",
        "secret-tool: Cannot spawn a message bus without a machine-id: Unable to load /var/lib/dbus/machine-id or /etc/machine-id\n",
        "secret-tool: Failed to execute child process \u{201c}dbus-launch\u{201d} (No such file or directory)\n",
    ] {
        assert_eq!(raw::secret_tool(Some(1), message.as_bytes()), KeyError::NoStore, "{message}");
    }
    // There is a service, and it does not work now: a key can be in it.
    for message in ["secret-tool: Process org.freedesktop.secrets exited with status 1\n", "secret-tool: Could not activate remote peer.\n", "secret-tool: Could not connect: Connection refused\n", "secret-tool: Timeout was reached\n"] {
        assert_eq!(raw::secret_tool(Some(1), message.as_bytes()), KeyError::Failed(1), "{message}");
    }
    assert_eq!(raw::secret_tool(Some(1), b"secret-tool: Cannot create an item in a locked collection\n"), KeyError::Refused);
    assert_eq!(raw::secret_tool(Some(1), b""), KeyError::Failed(1));
    assert_eq!(raw::secret_tool(Some(2), b"usage: secret-tool store\xFF"), KeyError::Failed(2));
    assert_eq!(raw::secret_tool(None, b""), KeyError::Failed(-1));

    for (code, message, want) in [
        (Some(1), "", KeyError::Refused),
        (Some(0), "", KeyError::Refused),
        (Some(1), "(process:1): Gtk-WARNING: noise\n", KeyError::Refused),
        (Some(1), "secret-tool: secret does not contain a textual password\n", KeyError::Unreadable),
        (Some(1), "secret-tool: Cannot get secret of a locked object\n", KeyError::Refused),
        (Some(1), "secret-tool: Something else\n", KeyError::Failed(1)),
        (None, "", KeyError::Failed(-1)),
    ] {
        assert_eq!(raw::still_there(code, message.as_bytes()), want, "{code:?} {message}");
    }

    // An entry that is not locked is printed with its secret: only "it is there" comes out.
    let unlocked = format!("[/1]\nlabel = x\nsecret = {KEY}\ncreated = 2026-01-01 00:00:00\n");
    for (code, messages) in [(Some(0), ""), (Some(1), ""), (None, unlocked.as_str())] {
        let answer = raw::found(code, unlocked.as_bytes(), messages.as_bytes());
        assert_eq!(answer.is_ok(), code == Some(0));
        no_key_in(&format!("{answer:?} {}", answer.map_or_else(|e| e.to_string(), |a| a.to_string())));
    }

    assert_eq!(raw::found(Some(0), b"", b"noise"), Ok(false));
    assert_eq!(raw::found(Some(0), b" \n", b""), Ok(false));
    assert_eq!(raw::found(Some(0), b"[/1]\nlabel = x\n", b"attribute.a = b"), Ok(true));
    assert_eq!(raw::found(Some(1), b"", b"secret-tool: The name is not activatable"), Err(KeyError::NoStore));
    assert_eq!(raw::found(Some(1), b"[/1]", b""), Err(KeyError::Failed(1)));
}

#[test]
fn what_a_store_has_is_a_key_or_unreadable() {
    assert_eq!(stored(KEY.as_bytes()).unwrap().expose(), KEY);
    // As somebody can put it there by hand with a line break.
    assert_eq!(stored(format!("{KEY}\n").as_bytes()).unwrap().expose(), KEY);
    // Windows' own dialog stores UTF-16.
    let wide: Vec<u8> = KEY.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for bad in [&b""[..], b"\n", b"a b", b"\xFF\xFE", &wide, &[b'k'; MAX_KEY_BYTES + 1]] {
        assert_eq!(stored(bad), Err(KeyError::Unreadable));
    }
}

// Rule 170.

#[test]
fn no_type_and_no_error_shows_the_key() {
    let memory = MemoryStore::new();
    memory.set(&id("a.example"), &key()).unwrap();
    let mut shown = format!("{memory:?} {:?} {:?}", memory.get(&id("a.example")), id("a.example"));
    for e in ERRORS {
        shown += &format!("{e} {e:?} ");
        let failing = MemoryStore::fake(StoreKind::System, Some(e));
        shown += &format!("{failing:?} {:?} {:?} {:?}", failing.get(&id("a")), failing.set(&id("a"), &key()), failing.remove(&id("a")));
    }
    for k in [StoreKind::System, StoreKind::UntilClosed, StoreKind::Environment] {
        shown += &format!("{k} {k:?} ");
    }
    // A key that is refused, typed as an address, or in the environment.
    shown += &format!("{:?} {:?}", memory.set(&id("a"), &Secret::new(format!("{KEY} {KEY}"))), KeyId::new(true, KEY, 443));
    let environment = opened(Some(KEY.into()), None);
    shown += &format!("{:?} {:?} {:?}", environment.get(&id("a")), environment.set(&id("a"), &key()), environment.remove(&id("a")));
    shown += &format!("{:?}", from_environment(Some(format!("{KEY} {KEY}").into())));
    assert!(shown.contains("(hidden)") && shown.contains("Refused"));
    no_key_in(&shown);
}

/// The words a person reads. No two are the same.
#[test]
fn each_error_and_each_place_has_its_words() {
    let errors = [
        (KeyError::NoStore, "TMOP cannot reach a key store on this system now"),
        (KeyError::Refused, "The key store is locked or did not give TMOP access"),
        (KeyError::FromEnvironment, "The key comes from the environment variable TMOP_ASSISTANT_KEY and can only be changed there"),
        (KeyError::BadAddress, "No key can be kept for this address"),
        (KeyError::BadKey, "This cannot be a key: it is empty, too long, or has a character that a key cannot have"),
        (KeyError::Unreadable, "What the key store has for this address is not a key"),
        (KeyError::TimedOut, "The key store did not answer in time"),
        (KeyError::Unconfirmed, "It is not known whether the key store made the change"),
        (KeyError::OldKeyGone, "The new key could not be stored, and an earlier one is already removed"),
        (KeyError::Failed(-7), "The key store reported an error (code -7)"),
    ];
    for (e, words) in errors {
        assert_eq!(e.to_string(), words);
        assert!(ERRORS.contains(&e));
    }
    assert_eq!(errors.len(), ERRORS.len());
    for (kind, words) in [(StoreKind::System, "in the key store of this system"), (StoreKind::UntilClosed, "only in memory, until TMOP closes"), (StoreKind::Environment, "in the environment variable TMOP_ASSISTANT_KEY")] {
        assert_eq!(kind.to_string(), words);
    }
}

const CHILD: &str = "TMOP_TEST_KEYSTORE_CHILD";

/// Runs in the child process of the test below.
#[test]
fn child_uses_every_call() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut stores = vec![opened(None, None), opened(None, system_with(None).1), opened(Some(KEY.into()), None), opened(Some(format!("{KEY} {KEY}").into()), None)];
    stores.extend(ERRORS.map(|e| Box::new(MemoryStore::fake(StoreKind::System, Some(e))) as Box<dyn KeyStore>));
    #[cfg(unix)]
    let fake = secret_tool::Fake::new();
    #[cfg(unix)]
    stores.push(Box::new(fake.store()));
    for store in stores {
        let _ = (store.set(&id("a"), &key()), store.get(&id("a")), store.set(&id("a"), &Secret::new(OTHER)), store.set(&id("a"), &Secret::new(format!("{KEY} {KEY}"))), store.remove(&id("a")));
    }
}

/// Everything the module does, in a process of its own whose output is read.
#[test]
fn no_call_prints_the_key() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["assistant::keystore::tests::child_uses_every_call", "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "the child failed");
    no_key_in(&text);
}

// Rule 187.

/// The names in the environment that a program started now gets.
fn inherited(command: &mut std::process::Command) -> String {
    let out = if cfg!(windows) { command.args(["/d", "/c", "set"]) } else { command }.output().unwrap();
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn shows_the_environment() -> std::process::Command {
    std::process::Command::new(if cfg!(windows) { "cmd" } else { "/usr/bin/env" })
}

const START: &str = "TMOP_TEST_START_CHILD";

/// Runs in the child process of the test below, which stands for a TMOP that starts.
#[test]
fn child_starts_with_the_variable() {
    let Ok(how) = std::env::var(START) else { return };
    let given = std::env::var_os(ENV_KEY).expect("the parent set it");
    // Without the call a program does get it, so the checks below mean something.
    assert!(inherited(&mut shows_the_environment()).contains(ENV_KEY));
    take_environment(how != "command");
    assert_eq!(std::env::var_os(ENV_KEY), None);
    let line = |text: String| text.lines().find(|l| l.starts_with(ENV_KEY)).map(str::to_string);
    assert_eq!(line(inherited(&mut shows_the_environment())), None, "a child sees it");

    let mut next = shows_the_environment();
    hand_on(&mut next);
    let handed = line(inherited(&mut next));
    let kept = match how.as_str() {
        "key" => {
            assert_eq!(handed, Some(format!("{ENV_KEY}={}", given.to_str().unwrap())));
            let store = open();
            assert_eq!((store.kind(), value(store.get(&id("a"))).as_deref()), (StoreKind::Environment, given.to_str()));
            Some(Ok(key()))
        }
        // The new TMOP must say so too, and not use a key it finds in a store.
        "bad" => {
            let text = handed.unwrap().split_once('=').unwrap().1.to_string();
            assert_eq!(from_environment(Some(text.into())), Some(Err(KeyError::BadKey)));
            assert_eq!((open().kind(), open().get(&id("a"))), (StoreKind::Environment, Err(KeyError::BadKey)));
            Some(Err(KeyError::BadKey))
        }
        "empty" | "command" => {
            assert_eq!(handed, None);
            None
        }
        other => panic!("{other}"),
    };
    // Only that one command got it, and a second call finds nothing and changes nothing.
    take_environment(true);
    assert_eq!(line(inherited(&mut shows_the_environment())), None);
    assert_eq!(GIVEN.get().cloned(), kept);
}

/// The environment belongs to the whole process, so each case has one of its own.
#[test]
fn the_variable_is_taken_out_of_the_environment_and_handed_on_only_to_the_next_tmop() {
    for (how, variable) in [("key", KEY), ("bad", "two words"), ("empty", " "), ("command", KEY)] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["assistant::keystore::tests::child_starts_with_the_variable", "--exact", "--nocapture", "--test-threads=1"])
            .env(START, how)
            .env(ENV_KEY, variable)
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && text.contains("1 passed"), "{how}: {text}");
        no_key_in(&text);
    }
}

/// Reads the code, as only that shows that nothing which could start a thread or a program comes before the
/// call. That the built program does it is seen from outside in `tests/mcp.rs`, on Windows.
#[test]
fn main_takes_the_variable_first() {
    let main = include_str!("../../main.rs").split("\nfn main()").nth(1).unwrap();
    let code: Vec<&str> = main.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).take(3).collect();
    assert_eq!(code, ["-> eframe::Result<()> {", "let args: Vec<String> = std::env::args().skip(1).collect();", "tmop::assistant::keystore::take_environment(!tmop::cli::is_command(&args));"]);
}

/// TMOP has one log ([`crate::startup::append_log`]), and a panic goes there too. The code of this module
/// calls nothing that writes a text or a file, on no system.
#[test]
fn the_module_has_no_way_to_write_a_log_or_a_file() {
    for (name, code) in
        [("mod", include_str!("mod.rs")), ("raw", include_str!("raw.rs")), ("windows", include_str!("windows.rs")), ("macos", include_str!("macos.rs")), ("linux", include_str!("linux.rs"))]
    {
        let code = code.split("#[cfg(test)]\nmod tests {").next().unwrap();
        for word in ["print!", "println!", "dbg!", "write!(std", "writeln!", "append_log", "log_line", "fs::write", "File::", "OpenOptions", "panic!", "unwrap()", "expect(", "crate::settings"] {
            assert!(!code.contains(word), "{name}.rs has {word}");
        }
    }
}

// Rule 176.

#[test]
fn a_key_is_overwritten_when_it_goes() {
    let wiped = |work: &dyn Fn()| {
        let before = WIPED.with(|w| w.get());
        work();
        WIPED.with(|w| w.get()) - before
    };
    assert_eq!(wiped(&|| drop(key())), KEY.len());
    let mut bytes = *b"abc";
    wipe(&mut bytes);
    assert_eq!(bytes, [0; 3]);

    // The key that was given, and the one in the store when it is replaced, removed, or the store goes.
    let given = key();
    let set = |store: &MemoryStore| store.set(&id("a"), &given).unwrap();
    assert_eq!(wiped(&|| set(&MemoryStore::new())), KEY.len());
    let store = MemoryStore::new();
    set(&store);
    assert_eq!(wiped(&|| set(&store)), KEY.len());
    assert_eq!(wiped(&|| store.remove(&id("a")).unwrap()), KEY.len());
    // The text of the variable and the key made from it.
    assert_eq!(wiped(&|| drop(from_environment(Some(KEY.into())))), 2 * KEY.len());
    // One that is not Unicode, as this system stores it.
    #[cfg(windows)]
    let odd: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xD800]);
    #[cfg(unix)]
    let odd: OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xFF]);
    let length = odd.as_encoded_bytes().len();
    assert_eq!(wiped(&|| drop(from_environment(Some(odd.clone())))), length);
    // The room behind the text, where a longer one was.
    assert_eq!(
        wiped(&|| {
            let mut text = String::with_capacity(100);
            text.push_str(KEY);
            text.truncate(2);
            drop(Secret::new(text));
        }),
        100
    );
    #[cfg(unix)]
    assert_eq!(wiped(&|| drop(Wiped(KEY.into()))), KEY.len());
}

// Rule 175.

#[cfg(unix)]
mod secret_tool {
    use super::super::linux::{arguments, read_all, Store};
    use super::*;
    use std::time::Duration;

    /// Behaves as the source of `secret-tool` says (see `linux.rs`). Its folder has the entry in `item`
    /// and switches: `locked`, `no-service`, `not-text`, `hang-<action>`, `broken-<action>`,
    /// `killed-<action>`. It notes its arguments and its environment.
    const SCRIPT: &str = r#"
dir=$1; shift
printf '%s\n' "$*" >> "$dir/arguments"
env >> "$dir/environment"
if [ -e "$dir/hang-$1" ]; then exec sleep 600; fi
if [ -e "$dir/killed-$1" ]; then kill -9 $$; fi
if [ -e "$dir/broken-$1" ]; then echo 'secret-tool: Something else' >&2; exit 1; fi
if [ -e "$dir/no-service" ]; then echo 'secret-tool: The name org.freedesktop.secrets was not provided by any .service files' >&2; exit 1; fi
case "$1" in
  store)
    if [ -e "$dir/locked" ]; then echo 'secret-tool: Cannot create an item in a locked collection' >&2; exit 1; fi
    cat > "$dir/item" ;;
  lookup)
    if [ -e "$dir/locked" ] || [ ! -e "$dir/item" ]; then exit 1; fi
    if [ -e "$dir/not-text" ]; then echo 'secret-tool: secret does not contain a textual password' >&2; exit 1; fi
    cat "$dir/item" ;;
  clear)
    if [ -e "$dir/locked" ] || [ ! -e "$dir/item" ]; then exit 1; fi
    rm "$dir/item" ;;
  search)
    if [ -e "$dir/item" ]; then echo '[/1]'; echo 'label = x'; [ -e "$dir/locked" ] || { printf 'secret = '; cat "$dir/item"; echo; }; echo 'attribute.address = x' >&2; fi ;;
esac
"#;

    pub struct Fake(testenv::TempDir);

    impl Fake {
        pub fn new() -> Self {
            let dir = testenv::TempDir::new("keystore");
            std::fs::write(dir.join("secret-tool.sh"), SCRIPT).unwrap();
            Self(dir)
        }

        pub fn store(&self) -> Store {
            let dir = self.0.path();
            Store { program: vec!["/bin/sh".into(), dir.join("secret-tool.sh").into(), dir.into()], limit: Duration::from_secs(60) }
        }

        fn switch(&self, name: &str, on: bool) {
            if on {
                std::fs::write(self.0.join(name), "").unwrap();
            } else {
                std::fs::remove_file(self.0.join(name)).unwrap();
            }
        }

        fn text(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join(name)).unwrap()
        }
    }

    #[test]
    fn a_key_goes_in_and_out_through_the_pipes_only() {
        let fake = Fake::new();
        let store = fake.store();
        assert_eq!(value(store.get(&id("a.example"))), None);
        store.set(&id("a.example"), &key()).unwrap();
        assert_eq!(fake.text("item"), KEY, "nothing is added to the key");
        assert_eq!(value(store.get(&id("a.example"))).as_deref(), Some(KEY));
        store.set(&id("a.example"), &Secret::new(OTHER)).unwrap();
        assert_eq!(value(store.get(&id("a.example"))).as_deref(), Some(OTHER));
        store.remove(&id("a.example")).unwrap();
        assert_eq!(value(store.get(&id("a.example"))), None);
        store.remove(&id("a.example")).unwrap();
        assert_eq!(store.kind(), StoreKind::System);

        no_key_in(&fake.text("arguments"));
        no_key_in(&fake.text("environment"));
        assert!(fake.text("arguments").contains("store --label=TMOP assistant (https://a.example:443) application tmop-assistant address https://a.example:443\n"));
        assert!(fake.text("environment").lines().any(|l| l == "LC_ALL=C"));
    }

    #[test]
    fn a_locked_key_is_not_a_missing_key() {
        let fake = Fake::new();
        let store = fake.store();
        store.set(&id("a"), &key()).unwrap();
        fake.switch("locked", true);
        assert_eq!(store.get(&id("a")), Err(KeyError::Refused));
        assert_eq!(store.set(&id("a"), &key()), Err(KeyError::Refused));
        assert_eq!(store.remove(&id("a")), Err(KeyError::Refused), "it is still there");
        fake.switch("locked", false);
        assert_eq!(value(store.get(&id("a"))).as_deref(), Some(KEY));
    }

    #[test]
    fn no_program_and_no_service_are_no_store() {
        let fake = Fake::new();
        fake.switch("no-service", true);
        let gone = Store { program: vec!["/nonexistent/secret-tool".into()], limit: Duration::from_secs(60) };
        let none = Store { program: vec![], limit: Duration::from_secs(60) };
        for store in [fake.store(), gone, none] {
            assert_eq!(store.get(&id("a")), Err(KeyError::NoStore));
            assert_eq!(store.set(&id("a"), &key()), Err(KeyError::NoStore));
            assert_eq!(store.remove(&id("a")), Err(KeyError::NoStore));
            assert_eq!(opened(None, Some(Box::new(store))).kind(), StoreKind::UntilClosed);
        }
    }

    #[test]
    fn a_program_that_does_not_end_is_ended() {
        let fake = Fake::new();
        for action in ["lookup", "store"] {
            fake.switch(&format!("hang-{action}"), true);
        }
        let store = Store { limit: Duration::from_millis(300), ..fake.store() };
        assert_eq!(store.get(&id("a")), Err(KeyError::TimedOut));
        assert_eq!(store.remove(&id("a")), Err(KeyError::TimedOut), "nothing was removed yet");
        assert_eq!(store.set(&id("a"), &key()), Err(KeyError::Unconfirmed));
        let opened = opened(None, Some(Box::new(store)));
        assert_eq!((opened.kind(), opened.get(&id("a"))), (StoreKind::System, Err(KeyError::TimedOut)));
    }

    /// The first of the two runs has to end within the limit, so that is not a short one.
    #[test]
    fn a_time_out_while_removing_leaves_a_doubt() {
        for action in ["clear", "search"] {
            let fake = Fake::new();
            fake.switch(&format!("hang-{action}"), true);
            let store = Store { limit: Duration::from_secs(5), ..fake.store() };
            assert_eq!(store.remove(&id("a")), Err(KeyError::Unconfirmed), "{action}");
        }
    }

    #[test]
    fn a_failed_last_question_leaves_a_doubt_too() {
        let fake = Fake::new();
        let store = fake.store();
        store.set(&id("a"), &key()).unwrap();
        fake.switch("broken-search", true);
        assert_eq!(store.remove(&id("a")), Err(KeyError::Unconfirmed));
        assert!(!fake.0.join("item").exists(), "it was removed, and nobody could say so");
        fake.switch("broken-store", true);
        assert_eq!(store.set(&id("a"), &key()), Err(KeyError::Failed(1)), "the program itself said that it failed");
        fake.switch("killed-store", true);
        assert_eq!(store.set(&id("a"), &key()), Err(KeyError::Unconfirmed));
    }

    /// Fails with each of `errors`, once, after the first bytes.
    struct Broken(Vec<std::io::ErrorKind>, usize);

    impl std::io::Read for Broken {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1 += 1;
            if self.1 == 1 {
                buffer[..3].copy_from_slice(b"abc");
                return Ok(3);
            }
            match self.0.pop() {
                Some(kind) => Err(kind.into()),
                None if self.1 < 5 => {
                    buffer[0] = b'd';
                    self.1 = 5;
                    Ok(1)
                }
                None => Ok(0),
            }
        }
    }

    #[test]
    fn a_part_of_an_output_is_not_the_output() {
        use std::io::ErrorKind;
        assert_eq!(read_all(Broken(vec![], 0)).ok().unwrap().0, b"abcd");
        assert_eq!(read_all(Broken(vec![ErrorKind::Interrupted; 2], 0)).ok().unwrap().0, b"abcd");
        assert_eq!(read_all(Broken(vec![ErrorKind::BrokenPipe], 0)).err(), Some(KeyError::Failed(-1)));
    }

    #[test]
    fn a_secret_that_is_not_a_text_is_not_called_locked() {
        let fake = Fake::new();
        let store = fake.store();
        store.set(&id("a"), &key()).unwrap();
        fake.switch("not-text", true);
        let before = WIPED.with(|w| w.get());
        assert_eq!(store.get(&id("a")), Err(KeyError::Unreadable));
        // `search` printed the secret, and that output was overwritten.
        assert!(WIPED.with(|w| w.get()) - before >= KEY.len());
    }

    #[test]
    fn what_is_in_the_store_can_be_anything() {
        let fake = Fake::new();
        for bad in [&b""[..], b"a b", b"\xFF", &[b'x'; 100_000]] {
            std::fs::write(fake.0.join("item"), bad).unwrap();
            // `cat` of the largest ends with a signal, as nobody reads the rest.
            assert_eq!(fake.store().get(&id("a")), Err(KeyError::Unreadable), "{} bytes", bad.len());
        }
        std::fs::write(fake.0.join("item"), "k".repeat(MAX_KEY_BYTES)).unwrap();
        assert_eq!(value(fake.store().get(&id("a"))).map(|k| k.len()), Some(MAX_KEY_BYTES));
    }

    #[test]
    fn the_child_does_not_get_the_variables_that_print_or_hold_a_key() {
        let command = Fake::new().store().command("lookup", &id("a")).unwrap();
        for name in ["G_MESSAGES_DEBUG", "G_DBUS_DEBUG", ENV_KEY] {
            assert!(command.get_envs().any(|(n, v)| n == name && v.is_none()), "{name}");
        }
        assert!(arguments("lookup", &id("a")).iter().all(|a| !a.starts_with('-')));
    }
}

// Rule 177: the real store of this system, only when it is allowed.

/// Removes its entry also when the test fails.
struct Entry(Box<dyn KeyStore>, KeyId);

impl Drop for Entry {
    fn drop(&mut self) {
        let _ = self.0.remove(&self.1);
    }
}

#[test]
fn the_real_store_keeps_and_forgets_a_key() {
    use std::hash::{BuildHasher, Hasher};
    if std::env::var("TMOP_TEST_REAL_KEYSTORE").as_deref() != Ok("1") {
        return testenv::skipped(testenv::KEYSTORE, "TMOP_TEST_REAL_KEYSTORE is not 1");
    }
    #[cfg(target_os = "macos")]
    macos::never_ask();
    let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let id = KeyId::new(true, &format!("tmop-test-{random:016x}.invalid"), 1).unwrap();
    let store = system().expect("this system has code for a store");
    match store.get(&id) {
        Ok(found) => assert!(found.is_none(), "a new id has a key"),
        Err(e) => {
            // What a person gets here instead.
            let instead = opened(None, system());
            assert_eq!(instead.kind(), decide(false, Err(e)));
            if e == KeyError::NoStore {
                assert_eq!(instead.kind(), StoreKind::UntilClosed);
                instead.set(&id, &key()).unwrap();
                assert_eq!(value(instead.get(&id)).as_deref(), Some(KEY));
            }
            return testenv::skipped(testenv::KEYSTORE, &format!("the system store is not there or does not answer: {e:?}"));
        }
    }
    assert_eq!(opened(None, system()).kind(), StoreKind::System);

    let entry = Entry(store, id);
    let (store, id) = (&entry.0, &entry.1);
    if let Err(e @ (KeyError::Refused | KeyError::NoStore)) = store.set(id, &key()) {
        return testenv::skipped(testenv::KEYSTORE, &format!("the system store takes no key here: {e:?}"));
    }
    assert_eq!(value(store.get(id)).as_deref(), Some(KEY));
    let long = "k".repeat(MAX_KEY_BYTES);
    for next in [OTHER, &long, "x"] {
        store.set(id, &Secret::new(next)).unwrap();
        assert!(value(store.get(id)).as_deref() == Some(next), "another key of {} bytes came back", next.len());
    }
    let near = KeyId::new(true, id.as_str().strip_prefix("https://").and_then(|h| h.strip_suffix(":1")).unwrap(), 2).unwrap();
    assert_eq!(value(store.get(&near)), None, "the port counts");
    store.remove(id).unwrap();
    assert_eq!(value(store.get(id)), None);
    store.remove(id).unwrap();
    testenv::ran(testenv::KEYSTORE);

    // Locks every collection, so only with a service that was started for this test.
    #[cfg(target_os = "linux")]
    if std::env::var("TMOP_TEST_LOCK_KEYSTORE").as_deref() == Ok("1") {
        store.set(id, &key()).unwrap();
        let _ = std::process::Command::new("secret-tool").arg("lock").status();
        assert_eq!(store.get(id), Err(KeyError::Refused), "locked is not missing");
        assert_eq!(store.remove(id), Err(KeyError::Refused));
    }
}
