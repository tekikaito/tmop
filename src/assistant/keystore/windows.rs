//! The Windows Credential Manager: one generic credential for each address, `TMOP/assistant/<id>`. It
//! stays on this PC (`CRED_PERSIST_LOCAL_MACHINE`) and does not roam with the account.

use super::super::provider::{wipe, Secret};
use super::{checked, raw, stored, KeyError, KeyId, KeyStore, StoreKind};
use windows::core::{Error, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

/// The four system calls, so that a test can stand in for them. An error is the HRESULT.
pub trait Calls: Send + Sync {
    /// # Safety
    /// `target` ends with a zero.
    unsafe fn read(&self, target: &[u16]) -> Result<*mut CREDENTIALW, i32>;
    /// # Safety
    /// Every pointer in `credential` is null or valid through the call: a name with a zero at its end, and a
    /// blob of the length given with it.
    unsafe fn write(&self, credential: &CREDENTIALW) -> Result<(), i32>;
    /// # Safety
    /// `target` ends with a zero.
    unsafe fn delete(&self, target: &[u16]) -> Result<(), i32>;
    /// # Safety
    /// `credential` is from `read` and is not used or freed again.
    unsafe fn free(&self, credential: *mut CREDENTIALW);
}

/// Windows itself.
pub struct Api;

fn code(e: Error) -> i32 {
    e.code().0
}

impl Calls for Api {
    unsafe fn read(&self, target: &[u16]) -> Result<*mut CREDENTIALW, i32> {
        let mut found = std::ptr::null_mut();
        // SAFETY: `target` ends with a zero, as the caller promises, and lives through the call; `found` takes the result.
        unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut found) }.map_err(code)?;
        Ok(found)
    }

    unsafe fn write(&self, credential: &CREDENTIALW) -> Result<(), i32> {
        // SAFETY: the caller promises that its pointers are null or valid through the call, which writes to none of them.
        unsafe { CredWriteW(credential, 0) }.map_err(code)
    }

    unsafe fn delete(&self, target: &[u16]) -> Result<(), i32> {
        // SAFETY: `target` ends with a zero, as the caller promises, and lives through the call.
        unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) }.map_err(code)
    }

    unsafe fn free(&self, credential: *mut CREDENTIALW) {
        // SAFETY: from `CredReadW`, as the caller promises.
        unsafe { CredFree(credential as *const _) };
    }
}

pub struct Store<C: Calls>(pub C);

/// The name of the entry, with a zero at the end.
fn target(id: &KeyId) -> Vec<u16> {
    format!("TMOP/assistant/{}\0", id.as_str()).encode_utf16().collect()
}

/// The entry to write. It points into `target` and `key`, which must outlive its use.
fn credential(target: &mut [u16], key: &Secret) -> CREDENTIALW {
    CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: key.expose().len() as u32,
        // Only read, so the key itself is given and no copy is made here.
        CredentialBlob: key.expose().as_ptr() as *mut u8,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    }
}

/// What `CredReadW` made, not null: ours to free, in one piece with everything it points to.
struct Found<'a, C: Calls>(*mut CREDENTIALW, &'a C);

impl<C: Calls> Found<'_, C> {
    fn blob(&mut self) -> &mut [u8] {
        // SAFETY: not null (checked where it is made) and valid until it is freed. The blob is
        // `CredentialBlobSize` bytes in the same allocation, and nothing else refers to it.
        unsafe {
            let c = &*self.0;
            if c.CredentialBlob.is_null() {
                return &mut [];
            }
            std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize)
        }
    }
}

impl<C: Calls> Drop for Found<'_, C> {
    fn drop(&mut self) {
        wipe(self.blob());
        // SAFETY: from `read`, freed only here.
        unsafe { self.1.free(self.0) };
    }
}

impl<C: Calls> KeyStore for Store<C> {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        // SAFETY: `target` puts a zero at the end.
        match unsafe { self.0.read(&target(id)) } {
            Ok(found) if found.is_null() => Err(KeyError::Failed(0)),
            Ok(found) => stored(Found(found, &self.0).blob()).map(Some),
            Err(code) => raw::hresult(code).map_or(Ok(None), Err),
        }
    }

    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        let key = checked(key.expose())?;
        let mut target = target(id);
        // SAFETY: `credential` points into `target`, which ends with a zero, and `key`. Both live through the call.
        let written = unsafe { self.0.write(&credential(&mut target, &key)) };
        // "Not found" makes no sense here, so it is an error like others, with its Win32 number.
        written.map_err(|code| raw::hresult(code).unwrap_or(KeyError::Failed(code & 0xFFFF)))
    }

    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        // SAFETY: `target` puts a zero at the end.
        unsafe { self.0.delete(&target(id)) }.or_else(|code| raw::hresult(code).map_or(Ok(()), Err))
    }

    fn kind(&self) -> StoreKind {
        StoreKind::System
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Win32 "not found", "access denied" and "no such logon session", and an HRESULT of its own kind.
    const NOT_FOUND: i32 = 0x8007_0490_u32 as i32;
    const DENIED: i32 = 0x8007_0005_u32 as i32;
    const NO_SESSION: i32 = 0x8007_0520_u32 as i32;
    const BAD_DATA: i32 = 0x8009_0005_u32 as i32;

    /// Answers with `answer`, and notes each call. `read` gives an entry with the blob in it, or null.
    struct Fake {
        null: bool,
        answer: Result<Vec<u8>, i32>,
        calls: Mutex<Vec<String>>,
    }

    fn fake(answer: Result<&[u8], i32>) -> Store<Fake> {
        Store(Fake { null: false, answer: answer.map(<[u8]>::to_vec), calls: Mutex::default() })
    }

    impl Fake {
        fn note(&self, call: String) {
            self.calls.lock().unwrap().push(call);
        }

        fn name(target: &[u16]) -> String {
            String::from_utf16(target).unwrap().replace('\0', "$")
        }
    }

    impl Calls for Fake {
        unsafe fn read(&self, target: &[u16]) -> Result<*mut CREDENTIALW, i32> {
            self.note(format!("read {}", Self::name(target)));
            if self.null {
                return Ok(std::ptr::null_mut());
            }
            let blob = Box::leak(self.answer.clone()?.into_boxed_slice());
            Ok(Box::into_raw(Box::new(CREDENTIALW { CredentialBlobSize: blob.len() as u32, CredentialBlob: blob.as_mut_ptr(), ..Default::default() })))
        }

        unsafe fn write(&self, c: &CREDENTIALW) -> Result<(), i32> {
            // SAFETY: the name ends with a zero, the blob has the length given with it.
            let (name, blob) = unsafe { (c.TargetName.to_string().unwrap(), std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)) };
            self.note(format!("write {name} {} {} {}", c.Type.0, c.Persist.0, blob.len()));
            assert!(c.UserName.is_null() && c.Comment.is_null() && c.Attributes.is_null());
            self.answer.clone().map(drop)
        }

        unsafe fn delete(&self, target: &[u16]) -> Result<(), i32> {
            self.note(format!("delete {}", Self::name(target)));
            self.answer.clone().map(drop)
        }

        unsafe fn free(&self, c: *mut CREDENTIALW) {
            // SAFETY: made in `read` from these two boxes.
            let blob = unsafe {
                let c = Box::from_raw(c);
                Box::from_raw(std::ptr::slice_from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize))
            };
            self.note(format!("free {} bytes, {} not overwritten", blob.len(), blob.iter().filter(|b| **b != 0).count()));
        }
    }

    fn id() -> KeyId {
        KeyId::new(true, "a.example", 443).unwrap()
    }

    fn calls(store: Store<Fake>) -> Vec<String> {
        store.0.calls.into_inner().unwrap()
    }

    #[test]
    fn what_is_read_is_overwritten_and_freed_once() {
        for (blob, want) in [(&b"made-up"[..], Ok(Some(Secret::new("made-up")))), (b"two words", Err(KeyError::Unreadable)), (b"", Err(KeyError::Unreadable))] {
            let store = fake(Ok(blob));
            assert_eq!(store.get(&id()), want);
            assert_eq!(calls(store), ["read TMOP/assistant/https://a.example:443$".to_string(), format!("free {} bytes, 0 not overwritten", blob.len())]);
        }
    }

    #[test]
    fn no_entry_without_an_error_is_an_error() {
        let mut store = fake(Ok(b"made-up"));
        store.0.null = true;
        assert_eq!(store.get(&id()), Err(KeyError::Failed(0)));
        assert_eq!(calls(store), ["read TMOP/assistant/https://a.example:443$"], "null is not freed");
    }

    #[test]
    fn a_key_is_written_as_one_that_stays_on_this_pc() {
        let store = fake(Ok(b""));
        store.set(&id(), &Secret::new("made-up")).unwrap();
        // Generic (1), local machine (2).
        assert_eq!(calls(store), ["write TMOP/assistant/https://a.example:443 1 2 7"]);
    }

    #[test]
    fn what_cannot_be_a_key_is_not_written() {
        let store = fake(Ok(b""));
        for bad in ["", "two words", &"k".repeat(super::super::MAX_KEY_BYTES + 1)] {
            assert_eq!(store.set(&id(), &Secret::new(bad)), Err(KeyError::BadKey));
        }
        assert!(calls(store).is_empty());
    }

    #[test]
    fn each_call_passes_its_error_on() {
        for (code, error) in [(DENIED, KeyError::Refused), (NO_SESSION, KeyError::NoStore), (BAD_DATA, KeyError::Failed(BAD_DATA))] {
            let store = fake(Err(code));
            assert_eq!(store.get(&id()), Err(error));
            assert_eq!(store.set(&id(), &Secret::new("made-up")), Err(error));
            assert_eq!(store.remove(&id()), Err(error));
        }
        let store = fake(Err(NOT_FOUND));
        assert_eq!((store.get(&id()), store.remove(&id())), (Ok(None), Ok(())));
        assert_eq!(store.set(&id(), &Secret::new("made-up")), Err(KeyError::Failed(1168)), "nothing was kept");
        assert_eq!(calls(store)[1], "delete TMOP/assistant/https://a.example:443$");
        assert_eq!(fake(Ok(b"")).remove(&id()), Ok(()));
    }

    #[test]
    fn the_code_of_an_error_of_the_crate_is_the_whole_hresult() {
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        assert_eq!(code(Error::from(ERROR_NOT_FOUND)), NOT_FOUND);
    }
}
