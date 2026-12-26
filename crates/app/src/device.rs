//! What the app needs from this device: where it keeps the vault, the key that unlocks it without a
//! password, and where the user's own files are.

use std::path::PathBuf;

use plainshell_ssh::files::local;
use plainshell_vault::{DataKey, remember};

/// This device, or a stand-in for tests.
pub trait Device {
    /// Keeps the key in the operating system's credential store.
    fn store(&self, key: &DataKey) -> Result<(), String>;
    /// `None` when nothing usable is stored.
    fn recall(&self) -> Option<DataKey>;
    fn forget(&self) -> Result<(), String>;
    /// The folder that files tabs start in.
    fn home(&self) -> PathBuf;
    /// The name of the user's account.
    fn username(&self) -> String;
    /// What the user's other computers call this one.
    fn computer(&self) -> String;
}

pub struct ThisDevice {
    pub vault: PathBuf,
}

impl Device for ThisDevice {
    fn store(&self, key: &DataKey) -> Result<(), String> {
        remember::store(&self.vault, key).map_err(|e| e.to_string())
    }

    fn recall(&self) -> Option<DataKey> {
        remember::recall(&self.vault).ok().flatten()
    }

    fn forget(&self) -> Result<(), String> {
        remember::forget(&self.vault).map_err(|e| e.to_string())
    }

    fn home(&self) -> PathBuf {
        local::home()
    }

    fn username(&self) -> String {
        let name = if cfg!(windows) { "USERNAME" } else { "USER" };
        std::env::var(name).unwrap_or_else(|_| "user".into())
    }

    fn computer(&self) -> String {
        let name = if cfg!(windows) {
            std::env::var("COMPUTERNAME").ok()
        } else {
            std::fs::read_to_string("/etc/hostname").ok()
        };
        let name = name.map(|name| name.trim().to_owned());
        name.filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Computer".into())
    }
}

/// `PLAINSHELL_DATA_DIR` overrides the platform's usual folder.
pub fn vault_path() -> Option<PathBuf> {
    let folder = match std::env::var_os("PLAINSHELL_DATA_DIR") {
        Some(folder) => folder.into(),
        None => directories::ProjectDirs::from("", "", crate::NAME)?
            .data_dir()
            .to_path_buf(),
    };
    Some(folder.join("plainshell.vault"))
}
