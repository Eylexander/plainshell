use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
};

use zeroize::Zeroizing;

use crate::{
    Contents, Secret,
    crypto::{self, DataKey, KdfSettings, Prefix, Proof},
};

pub const MIN_PASSWORD_CHARS: usize = 8;
/// A sync server has a copy of the vault, which could be stolen there and guessed at.
pub const MIN_SYNC_PASSWORD_CHARS: usize = 12;

/// Messages are shown to the user as they are.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("That password is not right, or the vault file is damaged.")]
    WrongPassword,
    #[error("The vault file is damaged. A backup is kept next to it, ending in .bak.")]
    Damaged,
    #[error("This vault was saved by a newer version of the app. Update the app to open it.")]
    NewerVersion,
    #[error("The vault is already open in another window.")]
    InUse,
    #[error("A vault already exists here.")]
    AlreadyExists,
    #[error("There is no vault here yet.")]
    NotFound,
    #[error("Use at least {MIN_PASSWORD_CHARS} characters.")]
    WeakPassword,
    #[error(
        "Sync needs a master password of at least {MIN_SYNC_PASSWORD_CHARS} characters. Change it \
         first."
    )]
    ShortForSync,
    #[error("The vault could not be read or saved: {0}")]
    Io(#[from] io::Error),
}

/// An unlocked vault. Dropping it locks it again.
#[derive(Debug)]
pub struct Vault {
    path: PathBuf,
    prefix: Prefix,
    key: DataKey,
    contents: Contents,
    /// Held so that no other copy of the app can write the same vault.
    pub(crate) _lock: Lock,
}

#[derive(Debug)]
pub(crate) struct Lock(pub(crate) File);

impl Drop for Lock {
    /// Closing the file would do, except that on Unix a program that is just being started has a
    /// copy of it, and with that the lock, for a few milliseconds.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Vault {
    pub fn create(path: &Path, password: &Secret) -> Result<Self, VaultError> {
        Self::create_with(path, password, KdfSettings::STANDARD)
    }

    pub(crate) fn create_with(
        path: &Path,
        password: &Secret,
        settings: KdfSettings,
    ) -> Result<Self, VaultError> {
        check_strength(password)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let lock = lock(path)?;
        if path.try_exists()? {
            return Err(VaultError::AlreadyExists);
        }
        let key = DataKey::generate()?;
        let vault = Self {
            path: path.into(),
            prefix: crypto::wrap(password, settings, &key)?.0,
            key,
            contents: Contents::default(),
            _lock: lock,
        };
        vault.save()?;
        Ok(vault)
    }

    pub fn open(path: &Path, password: &Secret) -> Result<Self, VaultError> {
        Self::open_using(path, |prefix| {
            crypto::unwrap(prefix, &crypto::password_key(prefix, password)?)
        })
    }

    /// Opens without the master password, using a key from [`crate::remember`].
    pub fn open_with_key(path: &Path, key: &DataKey) -> Result<Self, VaultError> {
        Self::open_using(path, |_| Ok(key.clone()))
    }

    fn open_using(
        path: &Path,
        find_key: impl FnOnce(&Prefix) -> Result<DataKey, VaultError>,
    ) -> Result<Self, VaultError> {
        if !path.try_exists()? {
            return Err(VaultError::NotFound);
        }
        let lock = lock(path)?;
        let file = fs::read(path)?;
        let (prefix, nonce, sealed) = crypto::parse(&file)?;
        let key = find_key(&prefix)?;
        let plain = crypto::open_contents(&prefix, &key, nonce, sealed)?;
        let contents = serde_json::from_slice(&plain).map_err(|_| VaultError::Damaged)?;
        Ok(Self {
            path: path.into(),
            prefix,
            key,
            contents,
            _lock: lock,
        })
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    pub fn data_key(&self) -> &DataKey {
        &self.key
    }

    /// Changes the contents and saves them. If saving fails, the change is undone.
    pub fn update<R>(&mut self, change: impl FnOnce(&mut Contents) -> R) -> Result<R, VaultError> {
        let before = self.contents.clone();
        let result = change(&mut self.contents);
        if let Err(error) = self.save() {
            self.contents = before;
            return Err(error);
        }
        Ok(result)
    }

    /// Starts changing the master password. The slow part needs no vault, so it can run on
    /// another thread.
    pub fn password_change(&self) -> PasswordChange {
        PasswordChange(self.prefix)
    }

    /// Finishes changing the master password. Also replaces the data key, so nothing derived from
    /// the old password opens later saves. A remembered key stops working and must be stored
    /// again.
    pub fn apply(&mut self, new: &NewPassword) -> Result<(), VaultError> {
        let before = (
            self.prefix,
            std::mem::replace(&mut self.key, new.key.clone()),
        );
        self.prefix = new.prefix;
        if let Err(error) = self.save() {
            (self.prefix, self.key) = before;
            return Err(error);
        }
        // The backup still opens with the old password, so replace it, or at least remove it.
        let backup = sibling(&self.path, ".bak");
        if fs::copy(&self.path, &backup).is_err() {
            fs::remove_file(&backup)?;
        }
        Ok(())
    }

    fn save(&self) -> Result<(), VaultError> {
        let plain = to_json(&self.contents)?;
        let file = crypto::seal(&self.prefix, &self.key, &plain)?;
        let temporary = sibling(&self.path, ".tmp");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(&temporary)?;
        out.write_all(&file)?;
        out.sync_all()?;
        drop(out);

        if self.path.try_exists()? {
            fs::copy(&self.path, sibling(&self.path, ".bak"))?;
        }
        fs::rename(&temporary, &self.path)?;
        // Makes the rename itself survive a power cut.
        #[cfg(unix)]
        if let Some(folder) = self.path.parent() {
            File::open(folder)?.sync_all()?;
        }
        Ok(())
    }
}

/// See [`Vault::password_change`].
#[derive(Clone)]
pub struct PasswordChange(Prefix);

/// A password that was accepted, for [`Vault::apply`].
pub struct NewPassword {
    prefix: Prefix,
    key: DataKey,
    old_proof: Proof,
    new_proof: Proof,
}

impl NewPassword {
    /// Shows a sync server that the user knew the password before.
    pub fn old_proof(&self) -> &Proof {
        &self.old_proof
    }

    pub fn new_proof(&self) -> &Proof {
        &self.new_proof
    }
}

impl PasswordChange {
    /// Checks both passwords. Slow on purpose.
    pub fn prepare(&self, current: &Secret, new: &Secret) -> Result<NewPassword, VaultError> {
        let old = crypto::password_key(&self.0, current)?;
        crypto::unwrap(&self.0, &old)?;
        check_strength(new)?;
        let key = DataKey::generate()?;
        let (prefix, password_key) = crypto::wrap(new, KdfSettings::read(&self.0), &key)?;
        Ok(NewPassword {
            prefix,
            key,
            old_proof: crypto::proof(&old),
            new_proof: crypto::proof(&password_key),
        })
    }

    /// Shows a sync server that the user knows the password. Slow on purpose.
    pub fn proof(&self, password: &Secret) -> Result<Proof, VaultError> {
        let key = crypto::password_key(&self.0, password)?;
        crypto::unwrap(&self.0, &key)?;
        if password.expose().chars().count() < MIN_SYNC_PASSWORD_CHARS {
            return Err(VaultError::ShortForSync);
        }
        Ok(crypto::proof(&key))
    }
}

fn check_strength(password: &Secret) -> Result<(), VaultError> {
    if password.expose().chars().count() < MIN_PASSWORD_CHARS {
        return Err(VaultError::WeakPassword);
    }
    Ok(())
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.to_path_buf().into_os_string();
    name.push(suffix);
    name.into()
}

fn lock(path: &Path) -> Result<Lock, VaultError> {
    let mut options = OpenOptions::new();
    let file = options
        .write(true)
        .create(true)
        .truncate(false)
        .open(sibling(path, ".lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Lock(file)),
        Err(TryLockError::WouldBlock) => Err(VaultError::InUse),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Serialises into a buffer of the right size, because growing one would leave copies behind.
fn to_json(contents: &Contents) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, contents).map_err(io::Error::from)?;
    let mut json = Zeroizing::new(Vec::with_capacity(count.0));
    serde_json::to_writer(&mut *json, contents).map_err(io::Error::from)?;
    Ok(json)
}
