//! What the app and the server send each other, as JSON. Bytes are in Base64. None of these types
//! can be printed, because most of them carry secrets.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// How every vault starts.
pub const MAGIC: &[u8; 8] = b"TRVAULT\0";
/// The part of a vault that someone needs to sign in: the magic bytes, the version, and how the
/// password becomes a key.
pub const START_LEN: usize = 40;
/// The salt is the last part of that.
pub const SALT_AT: usize = 24;

/// Who can create an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignUp {
    Closed,
    Invitation,
    Open,
}

#[derive(Serialize, Deserialize)]
pub struct About {
    pub version: String,
    pub sign_up: SignUp,
}

#[derive(Serialize, Deserialize)]
pub struct Start {
    pub account: String,
}

#[derive(Serialize, Deserialize)]
pub struct Started {
    #[serde(with = "base64_text")]
    pub start: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct SignIn {
    pub account: String,
    pub proof: String,
    pub device: Uuid,
}

#[derive(Serialize, Deserialize)]
pub struct SignedIn {
    pub token: String,
    #[serde(with = "base64_text")]
    pub data: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Create {
    pub account: String,
    pub proof: String,
    pub device: Uuid,
    pub invitation: Option<String>,
    pub version: Uuid,
    #[serde(with = "base64_text")]
    pub data: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Created {
    pub token: String,
}

#[derive(Serialize, Deserialize)]
pub struct Have {
    pub after: Uuid,
}

#[derive(Serialize, Deserialize)]
pub struct Stored {
    #[serde(with = "base64_text")]
    pub data: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Put {
    /// The version that this one is based on.
    pub after: Uuid,
    pub version: Uuid,
    #[serde(with = "base64_text")]
    pub data: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Password {
    pub proof: String,
    pub new_proof: String,
    pub after: Uuid,
    pub version: Uuid,
    #[serde(with = "base64_text")]
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: Uuid,
    /// When it was last there, in seconds since 1970.
    pub seen: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Delete {
    pub proof: String,
}

/// Why the server did not do something. Comes with a status that is an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refusal {
    /// The token is not, or no longer, valid.
    SignedOut,
    /// The account does not exist, or the password is wrong.
    WrongProof,
    NotInvited,
    SignUpClosed,
    NameTaken,
    Name,
    /// The change is not based on the newest version.
    Conflict,
    TooLarge,
    /// This is no vault, or one with another password.
    BadData,
    TooManyTries,
}

#[derive(Serialize, Deserialize)]
pub struct Refused {
    pub error: Refusal,
}

/// The name of an account as it is stored, or `None` if it cannot be one.
pub fn account_name(text: &str) -> Option<String> {
    let name = text.trim().to_ascii_lowercase();
    let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
    ((3..=32).contains(&name.len()) && name.chars().all(fits)).then_some(name)
}

mod base64_text {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD.decode(text).map_err(D::Error::custom)
    }
}
