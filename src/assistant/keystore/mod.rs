//! Where the key of a model service is kept (#342): the system's own store for secrets, or only the
//! memory of this TMOP, or an environment variable. [`super::connect`] asks for a key for a request, and
//! Settings, Assistant (`crate::ui::assistant`) stores, looks for and removes one.
//!
//! - `windows`: the Credential Manager (`CredReadW`, `CredWriteW`, `CredDeleteW`).
//! - `macos`: the default keychain (`SecItemCopyMatching` and its family).
//! - `linux`: the Secret Service (GNOME Keyring, KWallet, KeePassXC), through the program `secret-tool`.
//! - `raw`: what the raw codes and outputs of these three mean. Pure, and tested on every system.
//!
//! The rules (continuing the numbered list in TESTING.md):
//!
//! - **Rule 170, the key stays in its place.** It is in the store, in memory or in the environment, and
//!   nowhere else: no message, `Debug` text or error has it, and this module writes no file and no log.
//! - **Rule 171, one address, one key.** A [`KeyId`] is the scheme, the host and the port of a checked
//!   address ([`KeyId::for_address`]). The host must be written in one exact way; anything else is refused and
//!   never changed into something that fits. The scheme counts, so a key that was stored for https is never
//!   found for the same host and port over plain http. The key in [`ENV_KEY`] has no id. It belongs to no
//!   address and goes to the one in the settings, where a key may go at all (rule 164).
//! - **Rule 172, what [`KeyStore::kind`] says is true.** The environment variable wins, then the system's
//!   store. Memory is used only when TMOP cannot reach a store now ([`KeyError::NoStore`]). A store that is
//!   locked, slow or failing stays the one in use and its calls give the error ([`decide`]). On Linux a
//!   store that is not started and that nothing starts looks like none, so an older key can still be in
//!   one while [`StoreKind::UntilClosed`] is in use. The choice is made once, in [`open`].
//! - **Rule 173, the environment is read only.** [`ENV_KEY`] wins over a stored key, is never copied into a
//!   store, and `set` and `remove` answer [`KeyError::FromEnvironment`]. One that cannot be a key is
//!   an error, not a reason to use the stored key.
//! - **Rule 187, the variable is read once and does not stay.** The first thing `main` does is
//!   [`take_environment`]: the variable goes out of the environment before there is a thread or a child
//!   process, so no program TMOP starts inherits it. The key is then only in this module. The one program that
//!   still gets it is the new TMOP after an update ([`hand_on`]). The command-line modes do not keep it. This is about the environment of
//!   this process. A variable that is saved in the user's settings of Windows is given by Windows to programs
//!   whose environment it builds itself ("Run as administrator", what the running Explorer starts).
//! - **Rule 174, "no key" is not an error, and an error is not "no key".** Errors are fixed words, at
//!   most with the number the system gave.
//! - **Rule 175, `secret-tool` is under control.** It is started only from a whole path of PATH, gets
//!   the key on standard input, and is ended after a time limit. When it gives no key, a second question
//!   tells a missing key from one that cannot be read, and a key counts as removed only when it is gone.
//!   When a change was begun and its end was not seen, the error says that the result is not known.
//! - **Rule 176, TMOP overwrites the copies it owns.** These are each [`Secret`] with its spare room, the
//!   output of `secret-tool`, what `CredReadW` gave, and the `CFData` made for the Keychain. Not
//!   overwritten: the `CFData` the Keychain gives (it must not be written to), copies inside the system's
//!   libraries and in the memory where the process environment was (on Linux `/proc/<pid>/environ` still
//!   shows that), the UTF-16 copy Windows makes while the variable is read, the one in the `Command` made
//!   by [`hand_on`], the key from the environment, which is kept until TMOP ends, what a text left behind when it grew before it became a
//!   `Secret`, and the header text made by [`super::provider::HeaderValue::expose`].
//! - **Rule 177, tests keep away from the real store** unless `TMOP_TEST_REAL_KEYSTORE=1` is set.
//!
//! Every call can wait for the system, and for a person who is asked to unlock the store: never call
//! from the thread of the window. On Linux each run of `secret-tool` may take 60 seconds, so `set` takes
//! at most one minute, `get` and [`open`] two, and `remove` three. On Windows and macOS there is no limit
//! from TMOP: a dialog of the Keychain waits as long as the person does.

use super::address::Address;
use super::provider::{wipe, Secret};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

#[cfg(any(target_os = "linux", all(unix, test)))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
mod raw;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod props;
#[cfg(test)]
mod tests;

/// The environment variable with a key.
pub const ENV_KEY: &str = "TMOP_ASSISTANT_KEY";
/// The longest key. It is the most Windows takes (`CRED_MAX_CREDENTIAL_BLOB_SIZE`), less than
/// `secret-tool` reads (8192 bytes; it cuts off the rest without an error), and one write to a pipe
/// (`PIPE_BUF`), so a part of a key can never be stored.
pub const MAX_KEY_BYTES: usize = 2560;
/// The longest name of a computer in DNS.
const MAX_HOST: usize = 253;
/// The longest [`KeyId`]: `https://`, a host, a colon and a port.
pub const MAX_ID: usize = 8 + MAX_HOST + 6;

/// Which key: the scheme, the host and the port of a model's address, "https://api.example.com:443" (rule 171).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyId(String);

impl KeyId {
    /// The id for the key of this address. The path does not count: it is the same computer and program.
    pub fn for_address(address: &Address) -> Result<KeyId, KeyError> {
        KeyId::new(address.is_https(), address.host(), address.port())
    }

    /// `host` as it is in an address, in lower case: a name, an IPv4 address, or an IPv6 address in
    /// brackets. An IP address must be in its shortest usual form, since `127.1` and `[0::1]` would be
    /// second names for one computer. The port is always given, also when it is the usual one. An
    /// [`Address`] is written so already; this looks once more, as the text becomes a name in the store.
    fn new(https: bool, host: &str, port: u16) -> Result<KeyId, KeyError> {
        let six = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        let good = match six {
            Some(ip) => ip.parse::<Ipv6Addr>().is_ok_and(|a| a.to_string() == ip),
            None => name_or_ipv4(host),
        };
        if good && port != 0 {
            Ok(KeyId(format!("{}://{host}:{port}", if https { "https" } else { "http" })))
        } else {
            Err(KeyError::BadAddress)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn name_or_ipv4(host: &str) -> bool {
    let label = |l: &str| (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'));
    if host.len() > MAX_HOST || !host.split('.').all(label) {
        return false;
    }
    // A last part that is a number makes it an IPv4 address in any browser and in curl.
    let last = host.rsplit('.').next().unwrap_or_default();
    let number = last.bytes().all(|b| b.is_ascii_digit()) || last.strip_prefix("0x").is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
    !number || host.parse::<Ipv4Addr>().is_ok_and(|a| a.to_string() == host)
}

/// Why a store did not do what it was asked (rule 174).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// TMOP cannot reach a store now. On Linux there can be one that is not started.
    NoStore,
    /// The person said no, or the store is locked and nobody could be asked.
    Refused,
    /// The key is in [`ENV_KEY`], which TMOP does not change.
    FromEnvironment,
    /// The host or the port cannot be used as a [`KeyId`].
    BadAddress,
    /// A change was begun and TMOP did not see its end, for example because the time was over. The store can
    /// have made it or not.
    Unconfirmed,
    /// The new key was not stored, and an earlier one is removed (macOS). Another can still be there when
    /// several keychains had one.
    OldKeyGone,
    /// Empty, longer than [`MAX_KEY_BYTES`], or with a character no key has.
    BadKey,
    /// What is stored under this id is no key.
    Unreadable,
    /// Nothing was changed.
    TimedOut,
    /// Anything else, with the number the system gave: on Windows the Win32 error, or the whole HRESULT
    /// of another kind; on macOS the OSStatus; on Linux the exit code of `secret-tool` or the error of a
    /// system call. 0 and -1 are used where there was no number.
    Failed(i32),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            KeyError::NoStore => "TMOP cannot reach a key store on this system now",
            KeyError::Refused => "The key store is locked or did not give TMOP access",
            KeyError::FromEnvironment => "The key comes from the environment variable TMOP_ASSISTANT_KEY and can only be changed there",
            KeyError::BadAddress => "No key can be kept for this address",
            KeyError::BadKey => "This cannot be a key: it is empty, too long, or has a character that a key cannot have",
            KeyError::Unreadable => "What the key store has for this address is not a key",
            KeyError::TimedOut => "The key store did not answer in time",
            KeyError::Unconfirmed => "It is not known whether the key store made the change",
            KeyError::OldKeyGone => "The new key could not be stored, and an earlier one is already removed",
            KeyError::Failed(code) => return write!(f, "The key store reported an error (code {code})"),
        })
    }
}

impl std::error::Error for KeyError {}

/// Where a store keeps its keys (rule 172).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreKind {
    /// The system's own store. The key is still there after a restart.
    System,
    /// Only the memory of this TMOP. A page must say "TMOP cannot reach a key store now", not that the system
    /// has none or that no key is stored: an older key can be in a store that is not started.
    UntilClosed,
    /// [`ENV_KEY`].
    Environment,
}

impl fmt::Display for StoreKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            StoreKind::System => "in the key store of this system",
            StoreKind::UntilClosed => "only in memory, until TMOP closes",
            StoreKind::Environment => "in the environment variable TMOP_ASSISTANT_KEY",
        })
    }
}

pub trait KeyStore: Send + Sync {
    /// The key for `id`; `None` when there is none in the store [`KeyStore::kind`] names. On Linux at most two runs of 60 seconds.
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError>;
    /// Keeps `key` for `id` in place of an earlier one. Spaces around it are left out, as
    /// [`super::provider::Endpoint::new`] does. On Linux at most one run of 60 seconds. After an error the
    /// earlier key is still there as far as the store said, except after [`KeyError::Unconfirmed`] and
    /// [`KeyError::OldKeyGone`].
    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError>;
    /// After `Ok` there is no key for `id`; no error when there was none. After an error on macOS, of entries
    /// in several keychains some can be gone. On Linux at most three runs of
    /// 60 seconds.
    fn remove(&self, id: &KeyId) -> Result<(), KeyError>;
    fn kind(&self) -> StoreKind;
}

/// The store to use, chosen once. Asks the system's store for a key that is never there: usually a
/// moment, on Linux at most two runs of 60 seconds.
///
/// [`StoreKind::UntilClosed`] means that TMOP cannot reach a store now. One that is there and failed is
/// still [`StoreKind::System`], and its calls give the reason.
///
/// With [`ENV_KEY`] set, `get` gives that key for any id, http or https. It belongs to no address and is meant
/// for the one that is configured, so ask only with the id of that one. The rule for a key and an address
/// (164) still holds, in [`super::provider::Endpoint::new`].
///
/// The variable itself is not looked at here: [`take_environment`] has taken it.
pub fn open() -> Box<dyn KeyStore> {
    open_with(GIVEN.get().cloned(), system())
}

/// For a `--screenshot=` run, which must not ask the store of the person whose PC it is: an empty store in memory
/// that stands for the system's. [`ENV_KEY`] wins as always.
pub fn open_for_picture() -> Box<dyn KeyStore> {
    open_with(GIVEN.get().cloned(), Some(Box::new(MemoryStore { kind: StoreKind::System, ..MemoryStore::new() })))
}

/// The key TMOP was started with, or that what was in [`ENV_KEY`] cannot be one.
static GIVEN: OnceLock<Result<Secret, KeyError>> = OnceLock::new();

/// Takes [`ENV_KEY`] out of the environment of this process, so that no child inherits it, and with `keep`
/// remembers it for [`open`] and [`hand_on`] (rule 187). `main` calls it first of all: on Linux and macOS the
/// environment must not change while another thread may read it.
pub fn take_environment(keep: bool) {
    let Some(value) = std::env::var_os(ENV_KEY) else { return };
    std::env::remove_var(ENV_KEY);
    if let (Some(key), true) = (from_environment(Some(value)), keep) {
        let _ = GIVEN.set(key);
    }
}

/// Gives the key TMOP was started with to `command`. Only for the TMOP that takes the place of this one after
/// an update, which would otherwise lose it. Do not print the command: its `Debug` text has the variables.
pub fn hand_on(command: &mut Command) {
    match GIVEN.get() {
        Some(Ok(key)) => command.env(ENV_KEY, key.expose()),
        // Not a key either (it has spaces), so the new TMOP says so too and does not use a stored one.
        Some(Err(_)) => command.env(ENV_KEY, "this was not a key"),
        None => command,
    };
}

fn system() -> Option<Box<dyn KeyStore>> {
    #[cfg(windows)]
    return Some(Box::new(windows::Store(windows::Api)));
    #[cfg(target_os = "macos")]
    return Some(Box::new(macos::Store));
    #[cfg(target_os = "linux")]
    return Some(Box::new(linux::Store::find()));
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    None
}

fn open_with(key: Option<Result<Secret, KeyError>>, system: Option<Box<dyn KeyStore>>) -> Box<dyn KeyStore> {
    let answer = match (&key, &system) {
        (None, Some(system)) => system.get(&KeyId("https://probe.tmop.invalid:1".into())).map(drop),
        _ => Err(KeyError::NoStore),
    };
    match (decide(key.is_some(), answer), key, system) {
        (StoreKind::Environment, Some(key), _) => Box::new(EnvironmentStore { key }),
        (StoreKind::System, _, Some(system)) => system,
        _ => Box::new(MemoryStore::new()),
    }
}

/// Rule 172: `environment` is whether [`ENV_KEY`] is set, `system` what the system's store answered to
/// a first question. Only [`KeyError::NoStore`] leads to memory. With any other error there is a store, and
/// memory in its place would say that it has no key.
pub fn decide(environment: bool, system: Result<(), KeyError>) -> StoreKind {
    match system {
        _ if environment => StoreKind::Environment,
        Err(KeyError::NoStore) => StoreKind::UntilClosed,
        Ok(()) | Err(_) => StoreKind::System,
    }
}

/// The value of [`ENV_KEY`]: `None` when it is not set, or empty.
fn from_environment(value: Option<OsString>) -> Option<Result<Secret, KeyError>> {
    match value?.into_string() {
        Ok(text) => {
            let text = Secret::new(text);
            (!text.expose().trim().is_empty()).then(|| checked(text.expose()))
        }
        Err(other) => {
            wipe(&mut other.into_encoded_bytes());
            Some(Err(KeyError::BadKey))
        }
    }
}

/// `text` as a key, by the rules of [`super::provider::Endpoint::new`] and with a longest length.
fn checked(text: &str) -> Result<Secret, KeyError> {
    let text = text.trim();
    if (1..=MAX_KEY_BYTES).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(Secret::new(text))
    } else {
        Err(KeyError::BadKey)
    }
}

/// What a store had under an id, as a key.
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
fn stored(bytes: &[u8]) -> Result<Secret, KeyError> {
    std::str::from_utf8(bytes).map_err(|_| KeyError::Unreadable).and_then(|t| checked(t).map_err(|_| KeyError::Unreadable))
}

/// Bytes read from a program that can have a key in them, overwritten when dropped (rule 176).
#[cfg(any(target_os = "linux", all(unix, test)))]
struct Wiped(Vec<u8>);

#[cfg(any(target_os = "linux", all(unix, test)))]
impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// [`ENV_KEY`] (rule 173).
struct EnvironmentStore {
    key: Result<Secret, KeyError>,
}

impl KeyStore for EnvironmentStore {
    fn get(&self, _: &KeyId) -> Result<Option<Secret>, KeyError> {
        self.key.clone().map(Some)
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

/// Keys in memory only; dropping it overwrites them, since each is a [`Secret`]. Also the store for the
/// tests of other modules: it checks keys as the real ones do.
#[derive(Debug)]
pub struct MemoryStore {
    keys: Mutex<HashMap<KeyId, Secret>>,
    kind: StoreKind,
    fails: Option<KeyError>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self { keys: Mutex::default(), kind: StoreKind::UntilClosed, fails: None }
    }

    /// A store that says it is a `kind`, and whose calls all fail with `fails`.
    #[cfg(test)]
    pub(crate) fn fake(kind: StoreKind, fails: Option<KeyError>) -> Self {
        Self { keys: Mutex::default(), kind, fails }
    }

    fn keys(&self) -> Result<MutexGuard<'_, HashMap<KeyId, Secret>>, KeyError> {
        self.fails.map_or_else(|| Ok(self.keys.lock().unwrap_or_else(PoisonError::into_inner)), Err)
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyStore for MemoryStore {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        Ok(self.keys()?.get(id).cloned())
    }

    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        let key = checked(key.expose())?;
        self.keys()?.insert(id.clone(), key);
        Ok(())
    }

    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        self.keys()?.remove(id);
        Ok(())
    }

    fn kind(&self) -> StoreKind {
        self.kind
    }
}
