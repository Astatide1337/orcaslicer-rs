//! macOS generic-password storage with Orca's existing service and account.

use std::io;

use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

use crate::SessionStore;

const SERVICE: &str = "OrcaSlicer/Auth";
const ACCOUNT: &str = "orca_refresh_token";
const ITEM_NOT_FOUND: i32 = -25300;

pub struct MacKeychain;

impl SessionStore for MacKeychain {
    fn load(&self) -> io::Result<Vec<u8>> {
        get_generic_password(SERVICE, ACCOUNT).map_err(keychain_error)
    }

    fn save(&self, session: &[u8]) -> io::Result<()> {
        if session.is_empty() {
            return self.clear();
        }
        set_generic_password(SERVICE, ACCOUNT, session).map_err(keychain_error)
    }

    fn clear(&self) -> io::Result<()> {
        match delete_generic_password(SERVICE, ACCOUNT) {
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            result => result.map_err(keychain_error),
        }
    }
}

fn keychain_error(error: security_framework::base::Error) -> io::Error {
    if error.code() == ITEM_NOT_FOUND {
        io::Error::new(io::ErrorKind::NotFound, "Orca Keychain item is missing")
    } else {
        io::Error::other("Orca Keychain operation failed")
    }
}
