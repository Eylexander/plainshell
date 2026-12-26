mod file;
mod merge;
mod model;
mod sync;

use std::path::PathBuf;

use crate::{Auth, Host, HostId, Secret, Vault, VaultError, crypto::KdfSettings};

pub const PASSWORD: &str = "correct horse battery";

pub struct Fixture {
    _dir: tempfile::TempDir,
    pub path: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plainshell.vault");
        Self { _dir: dir, path }
    }

    /// A vault with one host, using weak settings so tests stay fast.
    pub fn create(&self) -> Vault {
        let mut vault =
            Vault::create_with(&self.path, &secret(PASSWORD), KdfSettings::FAST).unwrap();
        vault
            .update(|c| {
                let mut h = host("very-secret-host");
                h.auth = Auth::Password(Some(secret("hunter2-hunter2")));
                c.upsert_host(h);
            })
            .unwrap();
        vault
    }

    pub fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(suffix);
        name.into()
    }

    pub fn open(&self, password: &str) -> Result<Vault, VaultError> {
        Vault::open(&self.path, &secret(password))
    }
}

pub fn host(name: &str) -> Host {
    Host {
        id: HostId::new(),
        name: name.into(),
        address: format!("{name}.example.com"),
        port: 22,
        username: "admin".into(),
        auth: Auth::Interactive,
        group: None,
        tags: vec![],
    }
}

pub fn secret(text: &str) -> Secret {
    Secret::new(text.into())
}
