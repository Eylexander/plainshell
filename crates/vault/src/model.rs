use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Secret, SyncState};

macro_rules! id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            #[allow(clippy::new_without_default)] // Each call gives a different value.
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id!(HostId);
id!(KeyId);
id!(SnippetId);

/// How to sign in to a host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Auth {
    /// `None` means ask when connecting.
    Password(Option<Secret>),
    Key(KeyId),
    /// The server asks its own questions, such as a one-time code.
    Interactive,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub id: HostId,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub auth: Auth,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredKey {
    pub id: KeyId,
    pub name: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub private: Secret,
    #[serde(default)]
    pub passphrase: Option<Secret>,
}

/// A saved command. It can have several lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub id: SnippetId,
    pub name: String,
    pub command: String,
}

/// The identity a server showed when the user first accepted it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownServer {
    pub address: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
}

impl KnownServer {
    fn is_at(&self, address: &str, port: u16) -> bool {
        self.port == port && self.address.eq_ignore_ascii_case(address)
    }
}

/// The names of the hosts that still sign in with a key.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("This key is still used by: {}", .0.join(", "))]
pub struct KeyInUse(pub Vec<String>);

/// Everything the vault stores.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub hosts: Vec<Host>,
    pub keys: Vec<StoredKey>,
    pub known_servers: Vec<KnownServer>,
    pub snippets: Vec<Snippet>,
    /// How this vault is kept the same as those of other computers, if it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncState>,
}

impl Contents {
    /// Whether everything but sync is the same.
    pub(crate) fn has_same_items(&self, other: &Self) -> bool {
        let Self {
            hosts,
            keys,
            known_servers,
            snippets,
            sync: _,
        } = self;
        (hosts, keys) == (&other.hosts, &other.keys)
            && (known_servers, snippets) == (&other.known_servers, &other.snippets)
    }

    pub fn upsert_host(&mut self, host: Host) {
        match self.hosts.iter_mut().find(|h| h.id == host.id) {
            Some(existing) => *existing = host,
            None => self.hosts.push(host),
        }
    }

    pub fn remove_host(&mut self, id: HostId) {
        self.hosts.retain(|h| h.id != id);
    }

    pub fn upsert_snippet(&mut self, snippet: Snippet) {
        match self.snippets.iter_mut().find(|s| s.id == snippet.id) {
            Some(existing) => *existing = snippet,
            None => self.snippets.push(snippet),
        }
    }

    pub fn remove_snippet(&mut self, id: SnippetId) {
        self.snippets.retain(|s| s.id != id);
    }

    pub fn known_server(&self, address: &str, port: u16) -> Option<&KnownServer> {
        self.known_servers.iter().find(|s| s.is_at(address, port))
    }

    /// Remembers a server, replacing what was known about that address and port.
    pub fn trust(&mut self, server: KnownServer) {
        self.known_servers
            .retain(|s| !s.is_at(&server.address, server.port));
        self.known_servers.push(server);
    }

    pub fn upsert_key(&mut self, key: StoredKey) {
        match self.keys.iter_mut().find(|k| k.id == key.id) {
            Some(existing) => *existing = key,
            None => self.keys.push(key),
        }
    }

    pub fn remove_key(&mut self, id: KeyId) -> Result<(), KeyInUse> {
        let users: Vec<_> = self
            .hosts
            .iter()
            .filter(|h| h.auth == Auth::Key(id))
            .map(|h| h.name.clone())
            .collect();
        if !users.is_empty() {
            return Err(KeyInUse(users));
        }
        self.keys.retain(|k| k.id != id);
        Ok(())
    }
}
