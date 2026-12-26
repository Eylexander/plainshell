//! The vault file layout and its encryption. See the stage 2 plan for the byte table.

use std::fmt::{self, Write};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::{Secret, VaultError};

const MAGIC: &[u8; 8] = b"TRVAULT\0";
const VERSION: u32 = 1;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;

const SETTINGS_AT: usize = 12;
const SALT_AT: usize = 24;
const KEY_NONCE_AT: usize = 40;
pub(crate) const WRAPPED_KEY_AT: usize = KEY_NONCE_AT + NONCE_LEN;
/// What a server may know to let someone sign in: the magic bytes, the version, the settings and
/// the salt.
pub const START_LEN: usize = KEY_NONCE_AT;
/// Everything before the contents nonce.
pub(crate) const PREFIX_LEN: usize = WRAPPED_KEY_AT + KEY_LEN + TAG_LEN;
const CONTENTS_AT: usize = PREFIX_LEN + NONCE_LEN;

/// The start of the file: settings and the encrypted data key.
pub(crate) type Prefix = [u8; PREFIX_LEN];

/// Shows a sync server that someone knows the master password. It cannot decrypt anything.
#[derive(Debug)]
pub struct Proof(Secret);

impl Proof {
    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

/// The random key that encrypts the vault contents.
#[derive(Clone, PartialEq, Eq)]
pub struct DataKey(Zeroizing<[u8; KEY_LEN]>);

impl DataKey {
    pub(crate) fn generate() -> Result<Self, VaultError> {
        let mut key = Zeroizing::new([0; KEY_LEN]);
        random(key.as_mut())?;
        Ok(Self(key))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self(Zeroizing::new(bytes.try_into().ok()?)))
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.0.as_ref()
    }
}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataKey(..)")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct KdfSettings {
    memory_kib: u32,
    passes: u32,
    lanes: u32,
}

impl KdfSettings {
    /// RFC 9106, second recommended option.
    pub(crate) const STANDARD: Self = Self {
        memory_kib: 64 * 1024,
        passes: 3,
        lanes: 4,
    };

    #[cfg(test)]
    pub(crate) const FAST: Self = Self {
        memory_kib: 8,
        passes: 1,
        lanes: 1,
    };

    /// Limits that stop an altered file from exhausting memory or time.
    pub(crate) fn is_reasonable(self) -> bool {
        self.memory_kib <= 1024 * 1024 && self.passes <= 16 && self.lanes <= 16
    }

    pub(crate) fn is_at_least(self, least: Self) -> bool {
        self.memory_kib >= least.memory_kib && self.passes >= least.passes
    }

    /// From a prefix or the start of one.
    pub(crate) fn read(start: &[u8]) -> Self {
        let number = |at: usize| {
            let bytes = start[at..at + 4].try_into().expect("four bytes");
            u32::from_le_bytes(bytes)
        };
        Self {
            memory_kib: number(SETTINGS_AT),
            passes: number(SETTINGS_AT + 4),
            lanes: number(SETTINGS_AT + 8),
        }
    }

    pub(crate) fn derive(self, password: &Secret, salt: &[u8]) -> Result<DataKey, VaultError> {
        let params = Params::new(self.memory_kib, self.passes, self.lanes, Some(KEY_LEN))
            .map_err(|_| VaultError::Damaged)?;
        let mut key = Zeroizing::new([0; KEY_LEN]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.expose().as_bytes(), salt, key.as_mut())
            .map_err(|_| VaultError::Damaged)?;
        Ok(DataKey(key))
    }
}

/// Encrypts `data_key` with `password`, using a fresh salt. Also gives the key that the password
/// turned into.
pub(crate) fn wrap(
    password: &Secret,
    settings: KdfSettings,
    data_key: &DataKey,
) -> Result<(Prefix, DataKey), VaultError> {
    let mut prefix = [0; PREFIX_LEN];
    prefix[..8].copy_from_slice(MAGIC);
    prefix[8..12].copy_from_slice(&VERSION.to_le_bytes());
    for (i, n) in [settings.memory_kib, settings.passes, settings.lanes]
        .into_iter()
        .enumerate()
    {
        let at = SETTINGS_AT + i * 4;
        prefix[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    // Fills the salt and the nonce after it.
    random(&mut prefix[SALT_AT..WRAPPED_KEY_AT])?;

    let password_key = settings.derive(password, &prefix[SALT_AT..KEY_NONCE_AT])?;
    let wrapped = encrypt(
        &password_key,
        &prefix[KEY_NONCE_AT..WRAPPED_KEY_AT],
        data_key.as_bytes(),
        &prefix[..KEY_NONCE_AT],
    )?;
    prefix[WRAPPED_KEY_AT..].copy_from_slice(&wrapped);
    Ok((prefix, password_key))
}

/// The key that a password turns into. Slow on purpose.
pub(crate) fn password_key(start: &[u8], password: &Secret) -> Result<DataKey, VaultError> {
    KdfSettings::read(start).derive(password, &start[SALT_AT..START_LEN])
}

/// Independent of the key itself, so whoever has it is no closer to the key.
pub(crate) fn proof(password_key: &DataKey) -> Proof {
    let mut proof = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(None, password_key.as_bytes())
        .expand(b"plainshell sync proof v1", proof.as_mut())
        .expect("the length is allowed");
    // Of the right size from the start, because growing would leave copies behind.
    let mut text = String::with_capacity(2 * proof.len());
    for byte in proof.iter() {
        write!(text, "{byte:02x}").expect("writing to text cannot fail");
    }
    Proof(Secret::new(text))
}

/// Recovers the data key. A wrong password and an altered prefix look the same.
pub(crate) fn unwrap(prefix: &Prefix, password_key: &DataKey) -> Result<DataKey, VaultError> {
    let key = decrypt(
        password_key,
        &prefix[KEY_NONCE_AT..WRAPPED_KEY_AT],
        &prefix[WRAPPED_KEY_AT..],
        &prefix[..KEY_NONCE_AT],
    )
    .ok_or(VaultError::WrongPassword)?;
    DataKey::from_bytes(&key).ok_or(VaultError::Damaged)
}

/// Checks the magic bytes and the version.
pub(crate) fn check_start(file: &[u8]) -> Result<(), VaultError> {
    let version = file.get(8..12).ok_or(VaultError::Damaged)?;
    if &file[..8] != MAGIC {
        return Err(VaultError::Damaged);
    }
    match u32::from_le_bytes(version.try_into().expect("four bytes")) {
        VERSION => Ok(()),
        newer if newer > VERSION => Err(VaultError::NewerVersion),
        _ => Err(VaultError::Damaged),
    }
}

/// Checks the fixed fields and splits the file into prefix, nonce and contents.
pub(crate) fn parse(file: &[u8]) -> Result<(Prefix, &[u8], &[u8]), VaultError> {
    check_start(file)?;
    if file.len() < CONTENTS_AT + TAG_LEN {
        return Err(VaultError::Damaged);
    }
    let prefix: Prefix = file[..PREFIX_LEN].try_into().expect("length was checked");
    if !KdfSettings::read(&prefix).is_reasonable() {
        return Err(VaultError::Damaged);
    }
    Ok((prefix, &file[PREFIX_LEN..CONTENTS_AT], &file[CONTENTS_AT..]))
}

/// Builds a complete file, with a fresh nonce for the contents.
pub(crate) fn seal(prefix: &Prefix, key: &DataKey, plain: &[u8]) -> Result<Vec<u8>, VaultError> {
    let mut file = Vec::with_capacity(CONTENTS_AT + plain.len() + TAG_LEN);
    file.extend_from_slice(prefix);
    file.resize(CONTENTS_AT, 0);
    random(&mut file[PREFIX_LEN..])?;
    let sealed = encrypt(key, &file[PREFIX_LEN..], plain, prefix)?;
    file.extend_from_slice(&sealed);
    Ok(file)
}

pub(crate) fn open_contents(
    prefix: &Prefix,
    key: &DataKey,
    nonce: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    decrypt(key, nonce, sealed, prefix).ok_or(VaultError::Damaged)
}

fn encrypt(key: &DataKey, nonce: &[u8], msg: &[u8], aad: &[u8]) -> Result<Vec<u8>, VaultError> {
    let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("nonce length is fixed");
    cipher(key)
        .encrypt(&XNonce::from(nonce), Payload { msg, aad })
        .map_err(|_| VaultError::Io(std::io::Error::other("encryption failed")))
}

pub(crate) fn decrypt(
    key: &DataKey,
    nonce: &[u8],
    msg: &[u8],
    aad: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
    let nonce: [u8; NONCE_LEN] = nonce.try_into().ok()?;
    let plain = cipher(key).decrypt(&XNonce::from(nonce), Payload { msg, aad });
    plain.ok().map(Zeroizing::new)
}

fn cipher(key: &DataKey) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new_from_slice(key.as_bytes()).expect("key length is fixed")
}

fn random(buffer: &mut [u8]) -> Result<(), VaultError> {
    getrandom::fill(buffer).map_err(|e| VaultError::Io(std::io::Error::other(e.to_string())))
}
