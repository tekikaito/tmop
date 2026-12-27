use super::super::provider::WIPED;
use super::*;
use crate::testenv;
use std::sync::Arc;

/// A made-up key; every six characters of it are found only in it.
const KEY: &str = "sk-Zq7Kx9Wv3Jp5Rn8Td2Hm6";
const OTHER: &str = "sk-Bc4Fg1Ls0Yt7Uk5Xe9Qa";

fn id(host: &str) -> KeyId {
    KeyId::new(host, 443).unwrap()
}

fn key() -> Secret {
    Secret::new(KEY)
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

const ERRORS: [KeyError; 8] = [KeyError::NoStore, KeyError::Refused, KeyError::FromEnvironment, KeyError::BadAddress, KeyError::BadKey, KeyError::Unreadable, KeyError::TimedOut, KeyError::Failed(-7)];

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
        assert_eq!(KeyId::new(host, port).unwrap().as_str(), want);
    }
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
        assert_eq!(KeyId::new(host, 443), Err(KeyError::BadAddress), "{host:?}");
    }
    assert_eq!(KeyId::new("a", 0), Err(KeyError::BadAddress));
    // The longest that fits.
    let most = [&"a".repeat(63), &"b".repeat(63), &"c".repeat(63), &"d".repeat(61)].map(String::as_str).join(".");
    assert_eq!(KeyId::new(&most, 65535).unwrap().as_str().len(), MAX_ID);
    assert!(KeyId::new(&format!("{most}d"), 1).is_err());
}

#[test]
fn a_key_belongs_to_one_host_and_one_port() {
    let store = MemoryStore::new();
    store.set(&id("a.example"), &key()).unwrap();
    assert_eq!(value(store.get(&id("a.example"))).as_deref(), Some(KEY));
    for other in [id("b.example"), KeyId::new("a.example", 8443).unwrap(), id("a.example.com")] {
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
        (false, Err(KeyError::TimedOut), UntilClosed),
        (false, Err(KeyError::Failed(5)), UntilClosed),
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
    let store = open_with(None, system);
    assert_eq!(store.kind(), StoreKind::System);
    store.set(&id("a"), &key()).unwrap();
    assert_eq!(value(inside.get(&id("a"))).as_deref(), Some(KEY));
    // Set but empty is not set.
    for empty in ["", " ", "\n"] {
        assert_eq!(open_with(Some(empty.into()), system_with(None).1).kind(), StoreKind::System);
    }
}

#[test]
fn without_a_system_store_the_key_is_kept_in_memory() {
    for system in [None, system_with(Some(KeyError::NoStore)).1] {
        let store = open_with(None, system);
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
    let store = open_with(Some(format!("{KEY}\n").into()), system);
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
    let store = open_with(Some("two words".into()), system);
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

#[test]
fn what_secret_tool_says_means() {
    for message in [
        "secret-tool: Cannot autolaunch D-Bus without X11 $DISPLAY\n",
        "secret-tool: The name org.freedesktop.secrets was not provided by any .service files\n",
        "secret-tool: The name is not activatable\n",
        "secret-tool: Could not connect: No such file or directory\n",
        "secret-tool: Failed to execute child process \u{201c}dbus-launch\u{201d} (No such file or directory)\n",
        "secret-tool: Process org.freedesktop.secrets exited with status 1\n",
    ] {
        assert_eq!(raw::secret_tool(Some(1), message.as_bytes()), KeyError::NoStore, "{message}");
    }
    assert_eq!(raw::secret_tool(Some(1), b"secret-tool: Cannot create an item in a locked collection\n"), KeyError::Refused);
    assert_eq!(raw::secret_tool(Some(1), b""), KeyError::Failed(1));
    assert_eq!(raw::secret_tool(Some(2), b"usage: secret-tool store\xFF"), KeyError::Failed(2));
    assert_eq!(raw::secret_tool(None, b""), KeyError::Failed(-1));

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
    shown += &format!("{:?} {:?}", memory.set(&id("a"), &Secret::new(format!("{KEY} {KEY}"))), KeyId::new(KEY, 443));
    let environment = open_with(Some(KEY.into()), None);
    shown += &format!("{:?} {:?} {:?}", environment.get(&id("a")), environment.set(&id("a"), &key()), environment.remove(&id("a")));
    shown += &format!("{:?}", from_environment(Some(format!("{KEY} {KEY}").into())));
    assert!(shown.contains("(hidden)") && shown.contains("Refused"));
    no_key_in(&shown);
}

const CHILD: &str = "TMOP_TEST_KEYSTORE_CHILD";

/// Runs in the child process of the test below.
#[test]
fn child_uses_every_call() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut stores = vec![open_with(None, None), open_with(None, system_with(None).1), open_with(Some(KEY.into()), None), open_with(Some(format!("{KEY} {KEY}").into()), None)];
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
    #[cfg(unix)]
    assert_eq!(wiped(&|| drop(Wiped(KEY.into()))), KEY.len());
}

// Rule 175.

#[cfg(unix)]
mod secret_tool {
    use super::super::linux::{arguments, find, Store};
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    /// Behaves as the source of `secret-tool` says (see `linux.rs`). Its folder has the entry in `item`
    /// and switches: `locked`, `no-service`, `hang`. It notes its arguments and its environment.
    const SCRIPT: &str = r#"
dir=$1; shift
printf '%s\n' "$*" >> "$dir/arguments"
env >> "$dir/environment"
if [ -e "$dir/hang" ]; then exec sleep 600; fi
if [ -e "$dir/no-service" ]; then echo 'secret-tool: The name org.freedesktop.secrets was not provided by any .service files' >&2; exit 1; fi
case "$1" in
  store)
    if [ -e "$dir/locked" ]; then echo 'secret-tool: Cannot create an item in a locked collection' >&2; exit 1; fi
    cat > "$dir/item" ;;
  lookup)
    if [ -e "$dir/locked" ] || [ ! -e "$dir/item" ]; then exit 1; fi
    cat "$dir/item" ;;
  clear)
    if [ -e "$dir/locked" ] || [ ! -e "$dir/item" ]; then exit 1; fi
    rm "$dir/item" ;;
  search)
    if [ -e "$dir/item" ]; then echo '[/1]'; echo 'label = x'; echo 'attribute.address = x' >&2; fi ;;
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
        assert!(fake.text("arguments").contains("store --label=TMOP assistant (a.example:443) application tmop-assistant address a.example:443\n"));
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
            assert_eq!(open_with(None, Some(Box::new(store))).kind(), StoreKind::UntilClosed);
        }
    }

    #[test]
    fn a_program_that_does_not_end_is_ended() {
        let fake = Fake::new();
        fake.switch("hang", true);
        let store = Store { limit: Duration::from_millis(300), ..fake.store() };
        assert_eq!(store.get(&id("a")), Err(KeyError::TimedOut));
        assert_eq!(store.set(&id("a"), &key()), Err(KeyError::TimedOut));
    }

    #[test]
    fn what_is_in_the_store_can_be_anything() {
        let fake = Fake::new();
        for bad in [&b""[..], b"a b", b"\xFF", &[b'x'; 100_000]] {
            std::fs::write(fake.0.join("item"), bad).unwrap();
            // `cat` of the largest ends with a signal, as nobody reads the rest.
            assert!(matches!(fake.store().get(&id("a")), Err(KeyError::Unreadable | KeyError::Refused)), "{} bytes", bad.len());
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

    #[test]
    fn only_a_program_in_a_whole_path_is_found() {
        let dir = testenv::TempDir::new("keystore-path");
        for name in ["plain", "folder", "good"] {
            std::fs::create_dir(dir.join(name)).unwrap();
        }
        std::fs::write(dir.join("plain/secret-tool"), "").unwrap();
        std::fs::set_permissions(dir.join("plain/secret-tool"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::create_dir(dir.join("folder/secret-tool")).unwrap();
        std::fs::write(dir.join("good/secret-tool"), "").unwrap();
        std::fs::set_permissions(dir.join("good/secret-tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::join_paths(["".into(), ".".into(), "bin".into(), dir.join("plain"), dir.join("folder"), dir.join("good")]).unwrap();
        assert_eq!(find(&path), Some(dir.join("good/secret-tool")));

        // The same program by a relative path, from the current folder up to the root and down again.
        let up: PathBuf = std::env::current_dir().unwrap().components().skip(1).map(|_| "..").collect();
        let relative = up.join(dir.join("good").strip_prefix("/").unwrap());
        assert!(relative.join("secret-tool").exists());
        assert_eq!(find(relative.as_os_str()), None);
    }

    use std::path::PathBuf;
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
    let id = KeyId::new(&format!("tmop-test-{random:016x}.invalid"), 1).unwrap();
    let store = system().expect("this system has code for a store");
    match store.get(&id) {
        Ok(found) => assert!(found.is_none(), "a new id has a key"),
        Err(e) => {
            // What a person gets here instead.
            let instead = open_with(None, system());
            assert_eq!(instead.kind(), decide(false, Err(e)));
            if instead.kind() == StoreKind::UntilClosed {
                instead.set(&id, &key()).unwrap();
                assert_eq!(value(instead.get(&id)).as_deref(), Some(KEY));
            }
            return testenv::skipped(testenv::KEYSTORE, &format!("no system store here: {e:?}"));
        }
    }
    assert_eq!(open_with(None, system()).kind(), StoreKind::System);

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
    let near = KeyId::new(id.as_str().strip_suffix(":1").unwrap(), 2).unwrap();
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
