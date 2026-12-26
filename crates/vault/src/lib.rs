//! Saved hosts, keys and snippets, encrypted at rest.

mod crypto;
mod file;
pub mod import;
mod model;
pub mod remember;
mod search;
mod secret;
mod sync;

pub use crypto::{DataKey, Proof, START_LEN};
pub use file::{
    MIN_PASSWORD_CHARS, MIN_SYNC_PASSWORD_CHARS, NewPassword, PasswordChange, Vault, VaultError,
};
pub use model::{
    Auth, Contents, Host, HostId, KeyId, KeyInUse, KnownServer, Snippet, SnippetId, StoredKey,
};
pub use search::{by_group, search, search_snippets};
pub use secret::Secret;
pub use sync::{Account, Link, Outgoing, SignIn, SyncError, SyncState};

#[cfg(test)]
mod tests;
