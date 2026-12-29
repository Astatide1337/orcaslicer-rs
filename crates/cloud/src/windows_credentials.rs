//! Windows Credential Locker through the safe WinRT PasswordVault binding.

use std::io;

use windows::{
    Security::Credentials::{PasswordCredential, PasswordVault},
    core::{Error, HSTRING},
};

use crate::SessionStore;

const RESOURCE: &str = "OrcaSlicer/Auth";
const ACCOUNT: &str = "orca_refresh_token";
const NOT_FOUND: u32 = 0x8007_0490;

/// Uses the Windows password vault. The legacy wx CredRead entry is separate.
pub struct WindowsCredentialLocker;

impl SessionStore for WindowsCredentialLocker {
    fn load(&self) -> io::Result<Vec<u8>> {
        let vault = PasswordVault::new().map_err(vault_error)?;
        let item = vault.Retrieve(&RESOURCE.into(), &ACCOUNT.into()).map_err(vault_error)?;
        item.RetrievePassword().map_err(vault_error)?;
        let password = item.Password().map_err(vault_error)?;
        String::from_utf16(&password)
            .map(String::into_bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid Orca credential"))
    }

    fn save(&self, session: &[u8]) -> io::Result<()> {
        if session.is_empty() {
            return self.clear();
        }
        let text = std::str::from_utf8(session)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid Orca credential"))?;
        let vault = PasswordVault::new().map_err(vault_error)?;
        let item =
            PasswordCredential::CreatePasswordCredential(&RESOURCE.into(), &ACCOUNT.into(), &HSTRING::from(text))
                .map_err(vault_error)?;
        vault.Add(&item).map_err(vault_error)
    }

    fn clear(&self) -> io::Result<()> {
        let vault = PasswordVault::new().map_err(vault_error)?;
        match vault.Retrieve(&RESOURCE.into(), &ACCOUNT.into()) {
            Ok(item) => vault.Remove(&item).map_err(vault_error),
            Err(error) if error.code().0 as u32 == NOT_FOUND => Ok(()),
            Err(error) => Err(vault_error(error)),
        }
    }
}

fn vault_error(error: Error) -> io::Error {
    let kind = if error.code().0 as u32 == NOT_FOUND { io::ErrorKind::NotFound } else { io::ErrorKind::Other };
    io::Error::new(kind, "Orca Windows credential operation failed")
}
