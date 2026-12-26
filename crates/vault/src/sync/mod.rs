//! Keeping the vaults of several computers the same, through a server that cannot read them. The
//! network is not a concern of this crate.

#[allow(dead_code)] // Until vaults sync, only the tests use it.
pub(crate) mod merge;

use crate::{
    Secret, VaultError,
    crypto::{self, DataKey, KdfSettings, Proof, START_LEN},
};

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
        if start.len() != START_LEN {
            return Err(SyncError::Damaged);
        }
        crypto::check_start(start)?;
        let settings = KdfSettings::read(start);
        if !settings.is_reasonable() {
            return Err(SyncError::Damaged);
        }
        if !settings.is_at_least(least) {
            return Err(SyncError::WeakServer);
        }
        let password_key = crypto::password_key(start, password)?;
        Ok(Self { password_key })
    }

    /// Shows the server that the user knows the password.
    pub fn proof(&self) -> Proof {
        crypto::proof(&self.password_key)
    }
}
