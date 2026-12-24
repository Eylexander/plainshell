//! Where this device keeps the vault, and the key that unlocks it without a password.

use std::path::PathBuf;

use termirust_vault::{DataKey, remember};

/// The operating system's credential store, or a stand-in for tests.
pub trait KeyStore {
    fn store(&self, key: &DataKey) -> Result<(), String>;
    /// `None` when nothing usable is stored.
    fn recall(&self) -> Option<DataKey>;
    fn forget(&self) -> Result<(), String>;
}

pub struct SystemStore {
    pub vault: PathBuf,
}

impl KeyStore for SystemStore {
    fn store(&self, key: &DataKey) -> Result<(), String> {
        remember::store(&self.vault, key).map_err(|e| e.to_string())
    }

    fn recall(&self) -> Option<DataKey> {
        remember::recall(&self.vault).ok().flatten()
    }

    fn forget(&self) -> Result<(), String> {
        remember::forget(&self.vault).map_err(|e| e.to_string())
    }
}

/// `TERMIRUST_DATA_DIR` overrides the platform's usual folder.
pub fn vault_path() -> Option<PathBuf> {
    let folder = match std::env::var_os("TERMIRUST_DATA_DIR") {
        Some(folder) => folder.into(),
        None => directories::ProjectDirs::from("", "", "TermiRust")?
            .data_dir()
            .to_path_buf(),
    };
    Some(folder.join("vault.trv"))
}
