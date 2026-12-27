//! The macOS Keychain: one generic password for each address, with the service `TMOP assistant` and the
//! id as the account. It goes to the default keychain (usually "login") and is not synchronized with iCloud.
//!
//! Who releases a CF object: what a function with "Create" or "Copy" in its name gives is ours, and [`Cf`]
//! releases it. The constants (`kSec...`) are never released. A dictionary made with the
//! `kCFType...CallBacks` keeps a reference of its own to each key and value.
//!
//! `SecItemCopyMatching` and `SecItemDelete` take the first match in the person's list of keychains, and
//! `SecItemUpdate` would change that one. So `set` removes every entry with this name and adds a new one.
//! That also ends the access rights of an entry that another program made under the same name before; an
//! update would keep them.
//!
//! macOS ties an entry to the program that made it. After an update of TMOP it can ask the person whether
//! the new one may read the key.

#![allow(non_upper_case_globals, non_snake_case)]

use super::super::provider::{wipe, Secret};
use super::{checked, raw, stored, KeyError, KeyId, KeyStore, StoreKind};
use std::ffi::c_void;

type CFTypeRef = *const c_void;

const SERVICE: &str = "TMOP assistant";
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    // Structs of callbacks; only their address is used.
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFBooleanTrue: CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFDataCreateMutable(alloc: CFTypeRef, capacity: isize) -> CFTypeRef;
    fn CFDataAppendBytes(data: CFTypeRef, bytes: *const u8, length: isize);
    fn CFDataGetMutableBytePtr(data: CFTypeRef) -> *mut u8;
    fn CFDataGetLength(data: CFTypeRef) -> isize;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFStringCreateWithBytes(alloc: CFTypeRef, bytes: *const u8, length: isize, encoding: u32, external: u8) -> CFTypeRef;
    fn CFDictionaryCreate(alloc: CFTypeRef, keys: *const CFTypeRef, values: *const CFTypeRef, count: isize, key_calls: *const c_void, value_calls: *const c_void) -> CFTypeRef;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecClass: CFTypeRef;
    static kSecClassGenericPassword: CFTypeRef;
    static kSecAttrService: CFTypeRef;
    static kSecAttrAccount: CFTypeRef;
    static kSecValueData: CFTypeRef;
    static kSecReturnData: CFTypeRef;
    static kSecMatchLimit: CFTypeRef;
    static kSecMatchLimitOne: CFTypeRef;
    fn SecItemAdd(attributes: CFTypeRef, result: *mut CFTypeRef) -> i32;
    fn SecItemCopyMatching(query: CFTypeRef, result: *mut CFTypeRef) -> i32;
    fn SecItemDelete(query: CFTypeRef) -> i32;
}

/// An object that is ours, released when dropped.
struct Cf(CFTypeRef);

impl Cf {
    /// The result of a "Create" function; null when there was no memory.
    fn new(created: CFTypeRef) -> Result<Cf, KeyError> {
        if created.is_null() {
            Err(KeyError::Failed(0))
        } else {
            Ok(Cf(created))
        }
    }

    fn string(text: &str) -> Result<Cf, KeyError> {
        // SAFETY: Create: ours. The bytes are copied during the call.
        Cf::new(unsafe { CFStringCreateWithBytes(std::ptr::null(), text.as_ptr(), text.len() as isize, UTF8, 0) })
    }

    fn dictionary(pairs: &[(CFTypeRef, CFTypeRef)]) -> Result<Cf, KeyError> {
        let (keys, values): (Vec<_>, Vec<_>) = pairs.iter().copied().unzip();
        // SAFETY: Create: ours. Both lists have `pairs.len()` valid objects and are read during the call;
        // the dictionary retains each object, so the caller's references stay the caller's.
        Cf::new(unsafe {
            CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), pairs.len() as isize, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks)
        })
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: not null, and this is the one reference that is ours.
        unsafe { CFRelease(self.0) };
    }
}

/// A key as a `CFData` of our own, overwritten when dropped. It has a copy in it and does not point to the
/// key, as nothing says that the Keychain lets go of it with the end of the call.
struct KeyData(Cf);

impl KeyData {
    fn new(key: &Secret) -> Result<KeyData, KeyError> {
        let (bytes, length) = (key.expose().as_ptr(), key.expose().len() as isize);
        // SAFETY: Create: ours. The capacity is the exact length, so the bytes, copied in once, do not move.
        unsafe {
            let data = Cf::new(CFDataCreateMutable(std::ptr::null(), length))?;
            CFDataAppendBytes(data.0, bytes, length);
            Ok(KeyData(data))
        }
    }
}

impl Drop for KeyData {
    fn drop(&mut self) {
        // SAFETY: a mutable data object of our own. Its pointer is good for its length until it is released,
        // which happens after this.
        unsafe {
            let (bytes, length) = (CFDataGetMutableBytePtr(self.0 .0), CFDataGetLength(self.0 .0));
            if !bytes.is_null() && length > 0 {
                wipe(std::slice::from_raw_parts_mut(bytes, length as usize));
            }
        }
    }
}

/// What names the entry of `id`, and `more`.
fn entry(id: &KeyId, more: &[(CFTypeRef, CFTypeRef)]) -> Result<Cf, KeyError> {
    let (service, account) = (Cf::string(SERVICE)?, Cf::string(id.as_str())?);
    // SAFETY: constants of the framework, set when it is loaded, never released.
    let mut pairs = unsafe { vec![(kSecClass, kSecClassGenericPassword), (kSecAttrService, service.0), (kSecAttrAccount, account.0)] };
    pairs.extend_from_slice(more);
    Cf::dictionary(&pairs)
}

pub struct Store;

impl KeyStore for Store {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        // SAFETY: constants, as above.
        let query = entry(id, unsafe { &[(kSecReturnData, kCFBooleanTrue), (kSecMatchLimit, kSecMatchLimitOne)] })?;
        let mut found: CFTypeRef = std::ptr::null();
        // SAFETY: the query is only read and stays ours. Copy: the result is ours.
        let status = unsafe { SecItemCopyMatching(query.0, &mut found) };
        // Taken before the status is looked at, so it is released in any case.
        let found = Cf::new(found);
        if status != 0 {
            return raw::keychain(status).map_or(Ok(None), Err);
        }
        let found = found?;
        // SAFETY: a valid object. It is asked for its type before it is read as data. Get: the pointer
        // belongs to `found`, which lives until the bytes were read.
        unsafe {
            if CFGetTypeID(found.0) != CFDataGetTypeID() {
                return Err(KeyError::Unreadable);
            }
            let (bytes, length) = (CFDataGetBytePtr(found.0), CFDataGetLength(found.0));
            if bytes.is_null() || length <= 0 {
                return Err(KeyError::Unreadable);
            }
            stored(std::slice::from_raw_parts(bytes, length as usize)).map(Some)
        }
    }

    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        let data = KeyData::new(&checked(key.expose())?)?;
        let query = entry(id, &[])?;
        // Dropped before `data`, which is then overwritten.
        // SAFETY: a constant, as above.
        let new = entry(id, &[(unsafe { kSecValueData }, data.0 .0)])?;
        // SAFETY: both dictionaries are only read and stay ours. No result is asked for, so there is nothing
        // to release.
        raw::replace(|| unsafe { SecItemDelete(query.0) }, || unsafe { SecItemAdd(new.0, std::ptr::null_mut()) })
    }

    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        let query = entry(id, &[])?;
        // An error means that a key is still there, so whether another one is gone changes nothing.
        // SAFETY: only read and stays ours; there is no result.
        raw::delete_all(|| unsafe { SecItemDelete(query.0) }, &mut false)
    }

    fn kind(&self) -> StoreKind {
        StoreKind::System
    }
}

/// From here on the keychain gives an error where it would show a dialog, which nobody can answer in a
/// test. For the whole process.
#[cfg(test)]
pub fn never_ask() {
    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecKeychainSetUserInteractionAllowed(allowed: u8) -> i32;
    }
    // SAFETY: a plain call.
    unsafe { SecKeychainSetUserInteractionAllowed(0) };
}

#[cfg(test)]
mod tests {
    use super::super::super::provider::WIPED;
    use super::*;
    use crate::testenv;
    use std::path::Path;

    #[test]
    fn the_copy_for_the_keychain_is_overwritten() {
        let key = Secret::new("made-up");
        let data = KeyData::new(&key).unwrap();
        let before = WIPED.with(|w| w.get());
        drop(data);
        assert_eq!(WIPED.with(|w| w.get()) - before, 7);
    }

    fn security(args: &[&str]) -> (bool, String) {
        let out = std::process::Command::new("/usr/bin/security").args(args).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// A second keychain, first in the list of this user. The list, which is never empty here, is put back
    /// when dropped.
    struct Second(Vec<String>, String);

    impl Second {
        fn new(dir: &Path) -> Second {
            let path = dir.join("second.keychain-db").to_str().unwrap().to_string();
            let (read, list) = security(&["list-keychains", "-d", "user"]);
            let list: Vec<String> = list.lines().map(|l| l.trim().trim_matches('"').to_string()).filter(|l| !l.is_empty()).collect();
            // Before anything is changed: `list-keychains -s` without a name would leave an empty list.
            assert!(read && !list.is_empty(), "the list of keychains cannot be read");
            let second = Second(list, path);
            assert!(security(&["create-keychain", "-p", "made-up", &second.1]).0);
            assert!(second.list(true));
            second
        }

        fn list(&self, with_second: bool) -> bool {
            let mut args = vec!["list-keychains", "-d", "user", "-s"];
            args.extend(with_second.then_some(self.1.as_str()));
            args.extend(self.0.iter().map(String::as_str));
            security(&args).0
        }

        fn add(&self, id: &KeyId) {
            assert!(security(&["add-generic-password", "-A", "-s", SERVICE, "-a", id.as_str(), "-w", "old-made-up", &self.1]).0);
        }

        fn has(&self, id: &KeyId) -> bool {
            security(&["find-generic-password", "-s", SERVICE, "-a", id.as_str(), &self.1]).0
        }
    }

    impl Drop for Second {
        fn drop(&mut self) {
            self.list(false);
            security(&["delete-keychain", &self.1]);
        }
    }

    /// Removes the entries of its id also when the test fails.
    struct Entry(KeyId);

    impl Drop for Entry {
        fn drop(&mut self) {
            let _ = Store.remove(&self.0);
        }
    }

    const CHILD: &str = "TMOP_TEST_KEYCHAIN_CHILD";

    /// Meant for CI. On your own Mac it puts a new keychain first in your list of keychains, writes an entry to
    /// your default keychain, and undoes both at the end, also when it fails. When it is killed, the list
    /// keeps a keychain that no longer matters (`security list-keychains -d user -s ...` with your own ones
    /// puts it right), and an entry with "tmop-test-second" in its name can stay.
    ///
    /// Runs in a process of its own: one that has used the Keychain before seems to keep the list it read then.
    #[test]
    fn an_entry_in_a_second_keychain_is_replaced_and_removed_too() {
        if ["TMOP_TEST_REAL_KEYSTORE", "TMOP_TEST_SECOND_KEYCHAIN"].iter().any(|n| std::env::var(n).as_deref() != Ok("1")) {
            return testenv::skipped(testenv::KEYSTORE, "TMOP_TEST_REAL_KEYSTORE and TMOP_TEST_SECOND_KEYCHAIN are not 1");
        }
        if std::env::var_os(CHILD).is_none() {
            let name = "assistant::keystore::macos::tests::an_entry_in_a_second_keychain_is_replaced_and_removed_too";
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args([name, "--exact", "--nocapture"]).env(CHILD, "1").output().unwrap();
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && text.contains("1 passed"), "{text}");
            return testenv::ran(testenv::KEYSTORE);
        }
        let dir = testenv::TempDir::new("keychain");
        let second = Second::new(&dir);
        never_ask();
        // Dropped before `second`, so while both keychains are in the list.
        let entry = Entry(KeyId::new(true, &format!("tmop-test-second-{}.invalid", std::process::id()), 1).unwrap());
        let id = &entry.0;
        let read = || Store.get(id).unwrap().map(|k| k.expose().to_string());
        second.add(id);
        assert_eq!(read().as_deref(), Some("old-made-up"));
        let set = Store.set(id, &Secret::new("new-made-up"));
        let (after_set, left) = (read(), second.has(id));
        if !left {
            second.add(id);
        }
        let removed = Store.remove(id);
        assert_eq!((set, after_set.as_deref(), left), (Ok(()), Some("new-made-up"), false));
        assert_eq!((removed, read(), second.has(id)), (Ok(()), None, false));
    }
}
