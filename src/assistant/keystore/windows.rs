//! The Windows Credential Manager: one generic credential for each address, `TMOP/assistant/<id>`. It
//! stays on this PC (`CRED_PERSIST_LOCAL_MACHINE`) and does not roam with the account.

use super::super::provider::{wipe, Secret};
use super::{checked, raw, stored, KeyError, KeyId, KeyStore, StoreKind};
use windows::core::{Error, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

pub struct Store;

fn target(id: &KeyId) -> Vec<u16> {
    format!("TMOP/assistant/{}\0", id.as_str()).encode_utf16().collect()
}

/// The meaning of an error of the `Cred` functions. They give a Win32 code, which `windows` keeps in the
/// low half of the HRESULT.
fn meaning(e: &Error) -> Option<KeyError> {
    raw::windows(e.code().0 as u32 & 0xFFFF)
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

/// What `CredReadW` made: ours to free, in one piece with everything it points to.
struct Found(*mut CREDENTIALW);

impl Found {
    fn blob(&mut self) -> &mut [u8] {
        // SAFETY: not null (checked where it is made) and valid until `CredFree`. The blob is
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

impl Drop for Found {
    fn drop(&mut self) {
        wipe(self.blob());
        // SAFETY: from `CredReadW`, freed only here.
        unsafe { CredFree(self.0 as *const _) };
    }
}

impl KeyStore for Store {
    fn get(&self, id: &KeyId) -> Result<Option<Secret>, KeyError> {
        let target = target(id);
        let mut found = std::ptr::null_mut();
        // SAFETY: `target` ends with a zero and lives through the call; `found` takes the result.
        if let Err(e) = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut found) } {
            return meaning(&e).map_or(Ok(None), Err);
        }
        if found.is_null() {
            return Err(KeyError::Failed(0));
        }
        stored(Found(found).blob()).map(Some)
    }

    fn set(&self, id: &KeyId, key: &Secret) -> Result<(), KeyError> {
        let key = checked(key.expose())?;
        let mut target = target(id);
        let credential = credential(&mut target, &key);
        // SAFETY: all pointers in it are null or live through the call, which writes to none of them.
        unsafe { CredWriteW(&credential, 0) }.map_err(|e| meaning(&e).unwrap_or(KeyError::Failed(0)))
    }

    fn remove(&self, id: &KeyId) -> Result<(), KeyError> {
        let target = target(id);
        // SAFETY: `target` ends with a zero and lives through the call.
        unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) }.or_else(|e| meaning(&e).map_or(Ok(()), Err))
    }

    fn kind(&self) -> StoreKind {
        StoreKind::System
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{ERROR_NOT_FOUND, ERROR_NO_SUCH_LOGON_SESSION};

    #[test]
    fn the_entry_is_named_by_the_id_and_stays_on_this_pc() {
        let id = KeyId::new("a.example", 443).unwrap();
        let (mut name, key) = (target(&id), Secret::new("made-up"));
        assert_eq!(String::from_utf16(&name).unwrap(), "TMOP/assistant/a.example:443\0");
        let c = credential(&mut name, &key);
        assert_eq!((c.Type.0, c.Persist.0, c.CredentialBlobSize), (1, 2, 7), "generic, local machine");
        assert!(c.UserName.is_null() && c.Comment.is_null() && c.Attributes.is_null());
    }

    #[test]
    fn the_code_of_an_error_is_found() {
        assert_eq!(meaning(&Error::from(ERROR_NOT_FOUND)), None);
        assert_eq!(meaning(&Error::from(ERROR_NO_SUCH_LOGON_SESSION)), Some(KeyError::NoStore));
    }
}
