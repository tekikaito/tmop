//! The macOS Keychain: one generic password for each address, with the service `TMOP assistant` and the
//! id as the account. It goes to the login keychain and is not synchronized with iCloud.
//!
//! Who releases a CF object: what a function with "Create" or "Copy" in its name gives is ours, and [`Cf`]
//! releases it. The constants (`kSec...`) are never released. A dictionary made with the
//! `kCFType...CallBacks` keeps a reference of its own to each key and value.
//!
//! macOS ties an entry to the program that made it. After an update of TMOP it can ask the person whether
//! the new one may read the key.

#![allow(non_upper_case_globals, non_snake_case)]

use super::super::provider::Secret;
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
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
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
    fn SecItemUpdate(query: CFTypeRef, changes: CFTypeRef) -> i32;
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

    /// The copy in it cannot be overwritten; it is freed with the object.
    fn data(key: &Secret) -> Result<Cf, KeyError> {
        // SAFETY: Create: ours. The bytes are copied during the call.
        Cf::new(unsafe { CFDataCreate(std::ptr::null(), key.expose().as_ptr(), key.expose().len() as isize) })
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

/// What names the entry of `id`, and `more`.
fn entry(id: &KeyId, more: &[(CFTypeRef, CFTypeRef)]) -> Result<Cf, KeyError> {
    let (service, account) = (Cf::string(SERVICE)?, Cf::string(id.as_str())?);
    // SAFETY: constants of the framework, set when it is loaded, never released.
    let mut pairs = unsafe { vec![(kSecClass, kSecClassGenericPassword), (kSecAttrService, service.0), (kSecAttrAccount, account.0)] };
    pairs.extend_from_slice(more);
    Cf::dictionary(&pairs)
}

fn done(status: i32) -> Result<(), KeyError> {
    if status == 0 {
        Ok(())
    } else {
        Err(raw::keychain(status).unwrap_or(KeyError::Failed(status)))
    }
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
        let data = Cf::data(&checked(key.expose())?)?;
        // SAFETY: a constant, as above.
        let value = [(unsafe { kSecValueData }, data.0)];
        let new = entry(id, &value)?;
        // SAFETY: the dictionary is only read and stays ours. No result is asked for, so there is nothing
        // to release.
        let status = unsafe { SecItemAdd(new.0, std::ptr::null_mut()) };
        if status != raw::DUPLICATE_ITEM {
            return done(status);
        }
        let (query, changes) = (entry(id, &[])?, Cf::dictionary(&value)?);
        // SAFETY: both are only read and stay ours; there is no result.
        done(unsafe { SecItemUpdate(query.0, changes.0) })
    }

    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        let query = entry(id, &[])?;
        // SAFETY: only read and stays ours; there is no result.
        match unsafe { SecItemDelete(query.0) } {
            0 => Ok(()),
            status => raw::keychain(status).map_or(Ok(()), Err),
        }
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
