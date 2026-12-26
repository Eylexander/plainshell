//! Keeping the vaults of several computers the same, through a server that cannot read them. The
//! network is not a concern of this crate.

pub(crate) mod merge;

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Contents, NewPassword, Secret, Vault, VaultError,
    crypto::{self, DataKey, KdfSettings, Prefix, Proof, START_LEN},
    file::to_json,
};
use merge::{FORMAT, LINEAGE, Shared, Times, common, merge};

/// Messages are shown to the user as they are.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("That password is not right.")]
    WrongPassword,
    /// A server that asks for less could guess the password more easily.
    #[error("The sync server asks for weaker protection than this app accepts.")]
    WeakServer,
    #[error("What the sync server sent is damaged.")]
    Damaged,
    #[error("Another computer uses a newer version of the app. Update this one to go on syncing.")]
    NewerVersion,
    #[error(transparent)]
    Vault(VaultError),
}

impl From<VaultError> for SyncError {
    fn from(error: VaultError) -> Self {
        match error {
            VaultError::WrongPassword => Self::WrongPassword,
            VaultError::Damaged => Self::Damaged,
            VaultError::NewerVersion => Self::NewerVersion,
            error => Self::Vault(error),
        }
    }
}

/// The slow half of signing in to an account, which needs no vault.
pub struct SignIn {
    start: [u8; START_LEN],
    password_key: DataKey,
}

impl SignIn {
    /// `start` is what the server sent for this account. Slow on purpose.
    pub fn prepare(start: &[u8], password: &Secret) -> Result<Self, SyncError> {
        Self::prepare_with(start, password, KdfSettings::STANDARD)
    }

    pub(crate) fn prepare_with(
        start: &[u8],
        password: &Secret,
        least: KdfSettings,
    ) -> Result<Self, SyncError> {
        let start: [u8; START_LEN] = start.try_into().map_err(|_| SyncError::Damaged)?;
        crypto::check_start(&start)?;
        let settings = KdfSettings::read(&start);
        if !settings.is_reasonable() {
            return Err(SyncError::Damaged);
        }
        if !settings.is_at_least(least) {
            return Err(SyncError::WeakServer);
        }
        let password_key = crypto::password_key(&start, password)?;
        Ok(Self {
            start,
            password_key,
        })
    }

    /// Shows the server that the user knows the password.
    pub fn proof(&self) -> Proof {
        crypto::proof(&self.password_key)
    }

    /// Opens what the server has for the account.
    pub fn open(self, data: &[u8]) -> Result<Account, SyncError> {
        let (prefix, ..) = crypto::parse(data)?;
        if prefix[..START_LEN] != self.start {
            return Err(SyncError::Damaged);
        }
        let key = crypto::unwrap(&prefix, &self.password_key)?;
        let shared = open(&prefix, &key, data)?;
        Ok(Account {
            prefix,
            key,
            shared,
        })
    }
}

/// What a computer needs to reach its account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub server: String,
    pub account: String,
    /// This computer.
    pub device: Uuid,
    pub token: Secret,
}

/// What a vault remembers about sync.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    link: Link,
    /// The name of this computer.
    name: String,
    /// What this computer and the server both had last.
    pub(crate) base: Shared,
    pub(crate) changed: Times,
}

/// The vault of an account, opened with its password.
pub struct Account {
    prefix: Prefix,
    key: DataKey,
    shared: Shared,
}

/// A new version for the server.
pub struct Outgoing {
    /// The version it is based on. The server must refuse it if that is not its newest.
    pub after: Option<Uuid>,
    pub version: Uuid,
    /// Encrypted.
    pub data: Vec<u8>,
    pub(crate) shared: Shared,
}

fn open(prefix: &Prefix, key: &DataKey, data: &[u8]) -> Result<Shared, SyncError> {
    /// Read first, because nothing else is sure to make sense in a newer format.
    #[derive(Deserialize)]
    struct Format {
        #[serde(default)]
        format: u32,
    }
    let (_, nonce, sealed) = crypto::parse(data)?;
    let plain = crypto::open_contents(prefix, key, nonce, sealed)?;
    let Format { format } = serde_json::from_slice(&plain).map_err(|_| SyncError::Damaged)?;
    match format {
        1..=FORMAT => serde_json::from_slice(&plain).map_err(|_| SyncError::Damaged),
        0 => Err(SyncError::Damaged),
        _ => Err(SyncError::NewerVersion),
    }
}

fn seal(prefix: &Prefix, key: &DataKey, mut shared: Shared) -> Result<Outgoing, SyncError> {
    let after = shared.lineage.last().copied();
    let version = Uuid::new_v4();
    shared.format = FORMAT;
    shared.lineage.push(version);
    let old = shared.lineage.len().saturating_sub(LINEAGE);
    shared.lineage.drain(..old);
    let data = crypto::seal(prefix, key, &to_json(&shared)?)?;
    Ok(Outgoing {
        after,
        version,
        data,
        shared,
    })
}

/// What a computer has, based on what it had from the server.
fn local(contents: &Contents, base: &Shared, changed: &Times, link: &Link, name: &str) -> Shared {
    let mut devices = base.devices.clone();
    devices.insert(link.device, name.into());
    Shared {
        format: FORMAT,
        hosts: contents.hosts.clone(),
        keys: contents.keys.clone(),
        known_servers: contents.known_servers.clone(),
        snippets: contents.snippets.clone(),
        changed: changed.clone(),
        devices,
        lineage: base.lineage.clone(),
    }
}

impl SyncState {
    fn local(&self, contents: &Contents) -> Shared {
        local(contents, &self.base, &self.changed, &self.link, &self.name)
    }
}

/// The contents of a vault after merging. `remote` is what the server has.
fn contents(merged: Shared, remote: Shared, link: Link, name: String) -> Contents {
    Contents {
        hosts: merged.hosts,
        keys: merged.keys,
        known_servers: merged.known_servers,
        snippets: merged.snippets,
        sync: Some(SyncState {
            link,
            name,
            base: remote,
            changed: merged.changed,
        }),
    }
}

impl Vault {
    /// `None` if this vault does not sync.
    pub fn link(&self) -> Option<&Link> {
        self.contents.sync.as_ref().map(|sync| &sync.link)
    }

    /// The names of the computers that use the account.
    pub fn devices(&self) -> BTreeMap<Uuid, String> {
        let Some(sync) = &self.contents.sync else {
            return BTreeMap::new();
        };
        let mut devices = sync.base.devices.clone();
        devices.insert(sync.link.device, sync.name.clone());
        devices
    }

    /// The version that this computer had last.
    pub fn version(&self) -> Option<Uuid> {
        let sync = self.contents.sync.as_ref()?;
        sync.base.lineage.last().copied()
    }

    /// What to create an account with. Goes to [`Vault::start_sync`] once the server has it.
    pub fn first_upload(&self, device: Uuid, name: &str) -> Result<Outgoing, SyncError> {
        let shared = Shared {
            hosts: self.contents.hosts.clone(),
            keys: self.contents.keys.clone(),
            known_servers: self.contents.known_servers.clone(),
            snippets: self.contents.snippets.clone(),
            devices: [(device, name.into())].into(),
            ..Shared::default()
        };
        seal(&self.prefix, &self.key, shared)
    }

    /// From now on, this vault belongs to the account that was created with `sent`.
    pub fn start_sync(&mut self, link: Link, sent: Outgoing) -> Result<(), SyncError> {
        let name = sent.shared.devices.get(&link.device).cloned();
        let sync = SyncState {
            name: name.unwrap_or_default(),
            link,
            base: sent.shared,
            changed: Times::new(),
        };
        let contents = Contents {
            sync: Some(sync),
            ..self.contents.clone()
        };
        Ok(self.replace(contents)?)
    }

    /// A new vault with what the account has. The account's password opens it.
    pub fn create_from(
        path: &Path,
        account: Account,
        link: Link,
        name: &str,
    ) -> Result<Self, SyncError> {
        let Account {
            prefix,
            key,
            shared,
        } = account;
        let contents = contents(shared.clone(), shared, link, name.into());
        Ok(Self::create_new(path, contents, || Ok((prefix, key)))?)
    }

    /// Puts this vault and the account together. From now on, the account's password opens this
    /// vault. A remembered key stops working and must be stored again.
    pub fn join(&mut self, account: Account, link: Link, name: &str) -> Result<(), SyncError> {
        let remote = account.shared;
        let nothing = Shared::default();
        let known = self.contents.sync.as_ref().filter(|sync| {
            (&sync.link.server, &sync.link.account) == (&link.server, &link.account)
        });
        let (base, changed) = known.map_or((&nothing, &nothing.changed), |sync| {
            (&sync.base, &sync.changed)
        });
        let local = local(&self.contents, base, changed, &link, name);
        let merged = merge(common(base, &remote), &local, &remote, (self.clock)());
        let contents = contents(merged, remote, link, name.into());
        Ok(self.replace_all(account.prefix, account.key, contents)?)
    }

    /// Merges what the server has, and saves the result. Gives whether anything changed here.
    /// [`SyncError::WrongPassword`] means that another computer changed the password.
    pub fn receive(&mut self, data: &[u8]) -> Result<bool, SyncError> {
        let Some(sync) = &self.contents.sync else {
            return Ok(false);
        };
        let (prefix, ..) = crypto::parse(data)?;
        if prefix != self.prefix {
            return Err(SyncError::WrongPassword);
        }
        let remote = open(&prefix, &self.key, data)?;
        let local = sync.local(&self.contents);
        let base = common(&sync.base, &remote);
        let merged = merge(base, &local, &remote, (self.clock)());
        // Only the lists count, not the names of the computers.
        let changed = !merged.same(&Shared {
            devices: merged.devices.clone(),
            ..local
        });
        let contents = contents(merged, remote, sync.link.clone(), sync.name.clone());
        self.replace(contents)?;
        Ok(changed)
    }

    /// What the server does not have yet. `None` if it has everything.
    pub fn outgoing(&self) -> Result<Option<Outgoing>, SyncError> {
        let Some(sync) = &self.contents.sync else {
            return Ok(None);
        };
        let local = sync.local(&self.contents);
        if local.same(&sync.base) {
            return Ok(None);
        }
        seal(&self.prefix, &self.key, local).map(Some)
    }

    /// Everything, encrypted for a new password. Goes to [`Vault::sent`] after [`Vault::apply`].
    pub fn outgoing_for(&self, new: &NewPassword) -> Result<Outgoing, SyncError> {
        let Some(sync) = &self.contents.sync else {
            return Err(SyncError::Damaged);
        };
        seal(&new.prefix, &new.key, sync.local(&self.contents))
    }

    /// The server has accepted `sent`.
    pub fn sent(&mut self, sent: Outgoing) -> Result<(), SyncError> {
        let mut contents = self.contents.clone();
        if let Some(sync) = &mut contents.sync {
            sync.base = sent.shared;
            self.replace(contents)?;
        }
        Ok(())
    }

    /// Keeps what is in the vault, and forgets the account.
    pub fn stop_sync(&mut self) -> Result<(), VaultError> {
        self.update(|contents| contents.sync = None)
    }
}
