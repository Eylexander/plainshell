//! Optional unlocking without the master password, through the operating system's
//! credential store.

use std::path::Path;

use keyring::{Entry, Error};
use zeroize::Zeroizing;

use crate::DataKey;

const SERVICE: &str = "Plainshell vault";

#[derive(Debug, thiserror::Error)]
pub enum RememberError {
    #[error(
        "This system has no keyring to keep the key in. Install one, such as GNOME Keyring or \
         KWallet."
    )]
    NoKeyring,
    #[error("This device's credential store could not be used: {0}")]
    Store(Error),
}

impl From<Error> for RememberError {
    fn from(error: Error) -> Self {
        match error {
            // Only on Linux. The other systems always have one.
            Error::NoDefaultStore => Self::NoKeyring,
            error => Self::Store(error),
        }
    }
}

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
    match entry(vault).and_then(|entry| Ok(entry.delete_credential()?)) {
        Err(RememberError::NoKeyring | RememberError::Store(Error::NoEntry)) => Ok(()),
        result => result,
    }
}
