//! Reading private keys that the user imports, and creating new ones.

use russh::keys::{Algorithm, Error, HashAlg, PrivateKey, decode_secret_key, ssh_key::LineEnding};
use zeroize::Zeroizing;

/// What to show about a private key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    /// The name OpenSSH uses, such as `ssh-ed25519`.
    pub algorithm: String,
    /// In the form `ssh-keygen -l` prints, such as `SHA256:...`.
    pub fingerprint: String,
}

/// Messages are shown to the user as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("This key is protected by a passphrase.")]
    NeedsPassphrase,
    #[error("That passphrase does not open this key.")]
    WrongPassphrase,
    #[error(
        "This key uses an outdated encryption format. Convert it with: ssh-keygen -p -f <key file>"
    )]
    OutdatedEncryption,
    #[error("This is not a private key the app can read.")]
    NotAPrivateKey,
    #[error("The app could not write this key.")]
    NotWritten,
}

/// Checks that a private key can be read, and describes it.
pub fn inspect(private: &str, passphrase: Option<&str>) -> Result<KeyInfo, KeyError> {
    let key = read(private, passphrase)?;
    Ok(KeyInfo {
        algorithm: key.algorithm().to_string(),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
    })
}

/// A new private key, without a passphrase.
pub fn create() -> Result<Zeroizing<String>, KeyError> {
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519);
    key.and_then(|key| key.to_openssh(LineEnding::LF))
        .map_err(|_| KeyError::NotWritten)
}

/// The line that a server needs in `~/.ssh/authorized_keys` to accept this key.
pub fn public(private: &str, passphrase: Option<&str>, name: &str) -> Result<String, KeyError> {
    let mut key = read(private, passphrase)?.public_key().clone();
    let name: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    key.set_comment(name.trim());
    key.to_openssh().map_err(|_| KeyError::NotWritten)
}

/// Which key this is, without its passphrase. Only OpenSSH writes that next to the locked part.
pub fn fingerprint(private: &str) -> Option<String> {
    let key = PrivateKey::from_openssh(private.trim()).ok()?;
    Some(key.fingerprint(HashAlg::Sha256).to_string())
}

pub(crate) fn read(private: &str, passphrase: Option<&str>) -> Result<PrivateKey, KeyError> {
    // Pasting often adds spaces around lines, which the parser would reject.
    let mut text = Zeroizing::new(String::with_capacity(private.len() + 1));
    for line in private.trim().lines() {
        text.push_str(line.trim());
        text.push('\n');
    }

    match encryption(&text) {
        Encryption::None => match decode_secret_key(&text, None) {
            Err(Error::KeyIsEncrypted) => {}
            result => return result.map_err(|_| KeyError::NotAPrivateKey),
        },
        Encryption::Readable => {}
        Encryption::Outdated => return Err(KeyError::OutdatedEncryption),
    }
    match passphrase {
        None | Some("") => Err(KeyError::NeedsPassphrase),
        Some(passphrase) => {
            let pkcs8 = text.starts_with(PKCS8);
            decode_secret_key(&text, Some(passphrase)).map_err(|error| match error {
                // The part around the encrypted one, or the key inside after decrypting it.
                Error::Der(_) | Error::Spki(_) if pkcs8 => KeyError::NotAPrivateKey,
                _ => KeyError::WrongPassphrase,
            })
        }
    }
}

const PKCS8: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";

enum Encryption {
    /// None that the header mentions. OpenSSH keys only say so inside the encoded part.
    None,
    Readable,
    Outdated,
}

/// The parser reports most encrypted keys like any other unreadable text, so check the header.
fn encryption(text: &str) -> Encryption {
    let has = |wanted: &str| text.lines().any(|line| line.starts_with(wanted));
    if text.starts_with("PuTTY-User-Key-File-") {
        if has("Encryption: none") {
            Encryption::None
        } else {
            Encryption::Readable
        }
    } else if has(PKCS8) {
        Encryption::Readable
    } else if has("Proc-Type: 4,ENCRYPTED") {
        // Of this old format, the parser only knows RSA with one cipher.
        if has("-----BEGIN RSA PRIVATE KEY-----") && has("DEK-Info: AES-128-CBC,") {
            Encryption::Readable
        } else {
            Encryption::Outdated
        }
    } else {
        Encryption::None
    }
}
