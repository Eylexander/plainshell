//! Optional unlocking without the master password, through the operating system's
//! credential store.

use std::path::Path;

use keyring::{Entry, Error};
use zeroize::Zeroizing;

use crate::DataKey;

const SERVICE: &str = "Plainshell vault";

#[derive(Debug, thiserror::Error)]
#[error("This device's credential store could not be used: {0}")]
pub struct RememberError(#[from] Error);

fn entry(vault: &Path) -> Result<Entry, RememberError> {
    Ok(Entry::new(SERVICE, &vault.to_string_lossy())?)
}

pub fn store(vault: &Path, key: &DataKey) -> Result<(), RememberError> {
    Ok(entry(vault)?.set_secret(key.as_bytes())?)
}

/// `None` if nothing usable is stored.
pub fn recall(vault: &Path) -> Result<Option<DataKey>, RememberError> {
    match entry(vault)?.get_secret() {
        Ok(bytes) => Ok(DataKey::from_bytes(&Zeroizing::new(bytes))),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Succeeds if nothing was stored.
pub fn forget(vault: &Path) -> Result<(), RememberError> {
    match entry(vault)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
