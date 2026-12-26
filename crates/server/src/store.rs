//! The database.

use std::{
    fs,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use plainshell_sync::protocol::{Device, MAGIC, Refusal, SALT_AT, START_LEN};
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior, params,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::{Clock, Error};

const VERSION: i64 = 1;
const TABLES: &str = "
    CREATE TABLE accounts (
        name TEXT PRIMARY KEY NOT NULL,
        proof BLOB NOT NULL,
        version BLOB NOT NULL,
        data BLOB NOT NULL
    ) STRICT;
    CREATE TABLE devices (
        account TEXT NOT NULL REFERENCES accounts (name) ON DELETE CASCADE,
        id BLOB NOT NULL,
        token BLOB NOT NULL UNIQUE,
        seen INTEGER NOT NULL,
        PRIMARY KEY (account, id)
    ) STRICT;
    CREATE TABLE invitations (code BLOB PRIMARY KEY NOT NULL, expires INTEGER NOT NULL) STRICT;
    CREATE TABLE server (secret BLOB NOT NULL) STRICT;
";
/// How a new vault of the app starts, up to the salt: 64 MiB, 3 passes and 4 lanes for Argon2id.
const USUAL_START: [u8; SALT_AT] = *b"TRVAULT\0\x01\0\0\0\0\0\x01\0\x03\0\0\0\x04\0\0\0";
/// How exact the time is at which a computer was there last, in seconds.
const SEEN_STEP: u64 = 60;
/// How long an invitation can be used, in seconds.
const INVITATION: u64 = 7 * 24 * 60 * 60;
/// Without characters that look alike.
const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz023456789";

/// Something that was not done, and changed nothing.
pub enum Failure {
    Refused(Refusal),
    Broken(rusqlite::Error),
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Self::Broken(error)
    }
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

type Answer<T> = Result<T, Failure>;

/// Who asks: a computer and its account.
#[derive(Clone)]
pub struct Caller {
    pub account: String,
    device: Uuid,
}

pub struct Version<'a> {
    pub id: Uuid,
    pub data: &'a [u8],
}

/// What decides whether someone can have an account.
pub enum Admission<'a> {
    Open,
    Invitation(&'a str),
}

/// What the owner of the server can see.
pub struct Account {
    pub name: String,
    /// The size of the vault in bytes.
    pub size: u64,
    pub computers: u32,
    /// When one of them was last there, in seconds since 1970.
    pub seen: Option<u64>,
}

pub struct Store {
    database: Mutex<Connection>,
    clock: Clock,
    /// Makes up answers about accounts that do not exist.
    secret: Vec<u8>,
}

impl Store {
    /// Opens the database in a folder, or makes a new one.
    pub fn open(folder: &Path, clock: Clock) -> Result<Self, Error> {
        fs::create_dir_all(folder)?;
        #[cfg(unix)]
        fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let mut database = Connection::open(folder.join("sync.db"))?;
        database.pragma_update(None, "journal_mode", "WAL")?;
        database.pragma_update(None, "foreign_keys", true)?;
        let change = database.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match change.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? {
            0 => {
                change.execute_batch(TABLES)?;
                change.execute("INSERT INTO server VALUES (?1)", [&random()?[..]])?;
                change.pragma_update(None, "user_version", VERSION)?;
            }
            VERSION => {}
            _ => return Err(Error::Newer),
        }
        let secret = change.query_row("SELECT secret FROM server", [], |row| row.get(0))?;
        change.commit()?;
        Ok(Self {
            database: Mutex::new(database),
            clock,
            secret,
        })
    }

    /// Closes the file, so that everything is in it and nothing in the files next to it. Something
    /// may still hold on to this for a moment, which is why dropping it is not enough.
    pub fn close(&self) {
        if let Ok(nothing) = Connection::open_in_memory() {
            *self.database() = nothing;
        }
    }

    fn database(&self) -> MutexGuard<'_, Connection> {
        // Whatever was going on when a thread panicked was rolled back.
        self.database.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does everything in `change`, or nothing if it fails.
    fn change<T>(&self, change: impl FnOnce(&Transaction) -> Answer<T>) -> Answer<T> {
        let mut database = self.database();
        let transaction = database.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = change(&transaction)?;
        transaction.commit()?;
        Ok(result)
    }

    /// How the password of an account becomes a key. For an account that does not exist, it is
    /// made up, but always the same, so that nobody can find out who has one.
    pub fn start(&self, account: &str) -> Answer<Vec<u8>> {
        let known = self
            .database()
            .query_row(
                "SELECT substr(data, 1, ?2) FROM accounts WHERE name = ?1",
                params![account, START_LEN as i64],
                |row| row.get(0),
            )
            .optional()?;
        Ok(known.unwrap_or_else(|| {
            let salt = Sha256::new()
                .chain_update(&self.secret)
                .chain_update(account)
                .finalize();
            [&USUAL_START, &salt[..START_LEN - SALT_AT]].concat()
        }))
    }

    /// Gives a token.
    pub fn create(
        &self,
        admission: Admission,
        most: u32,
        account: &str,
        proof: &str,
        device: Uuid,
        first: Version,
    ) -> Answer<String> {
        check_data(first.data)?;
        self.change(|database| {
            if let Admission::Invitation(code) = admission {
                // It comes back if anything goes wrong after this.
                let used = database.execute(
                    "DELETE FROM invitations WHERE code = ?1 AND expires > ?2",
                    params![hash(&plain(code)), (self.clock)() as i64],
                )?;
                if used == 0 {
                    return Err(Refusal::NotInvited.into());
                }
            }
            let accounts: u32 =
                database.query_row("SELECT count(*) FROM accounts", [], |row| row.get(0))?;
            if accounts >= most {
                return Err(Refusal::SignUpClosed.into());
            }
            let result = database.execute(
                "INSERT INTO accounts VALUES (?1, ?2, ?3, ?4)",
                params![account, hash(proof), first.id, first.data],
            );
            match result {
                Err(error) if error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
                    return Err(Refusal::NameTaken.into());
                }
                result => result?,
            };
            self.add_device(database, account, device)
        })
    }

    /// Gives a token and the newest vault.
    pub fn sign_in(&self, account: &str, proof: &str, device: Uuid) -> Answer<(String, Vec<u8>)> {
        self.change(|database| {
            check_proof(database, account, proof)?;
            let token = self.add_device(database, account, device)?;
            let data = database.query_row(
                "SELECT data FROM accounts WHERE name = ?1",
                [account],
                |row| row.get(0),
            )?;
            Ok((token, data))
        })
    }

    fn add_device(&self, database: &Transaction, account: &str, device: Uuid) -> Answer<String> {
        let token = random()?;
        let token: String = token.iter().map(|byte| format!("{byte:02x}")).collect();
        database.execute(
            "INSERT OR REPLACE INTO devices VALUES (?1, ?2, ?3, ?4)",
            params![account, device, hash(&token), (self.clock)() as i64],
        )?;
        Ok(token)
    }

    /// Finds out who has this token.
    pub fn caller(&self, token: &str) -> Answer<Caller> {
        self.change(|database| {
            let token = hash(token);
            let found = database.query_row(
                "SELECT account, id, seen FROM devices WHERE token = ?1",
                [&token[..]],
                |row| {
                    let caller = Caller {
                        account: row.get(0)?,
                        device: row.get(1)?,
                    };
                    Ok((caller, row.get::<_, i64>(2)?))
                },
            );
            let (caller, seen) = found.optional()?.ok_or(Refusal::SignedOut)?;
            let now = (self.clock)();
            if now.abs_diff(seen as u64) >= SEEN_STEP {
                database.execute(
                    "UPDATE devices SET seen = ?2 WHERE token = ?1",
                    params![token, now as i64],
                )?;
            }
            Ok(caller)
        })
    }

    /// The newest vault, unless that is version `after`.
    pub fn get(&self, caller: &Caller, after: Uuid) -> Answer<Option<Vec<u8>>> {
        let found = self.database().query_row(
            "SELECT data FROM accounts WHERE name = ?1 AND version != ?2",
            params![caller.account, after],
            |row| row.get(0),
        );
        Ok(found.optional()?)
    }

    pub fn put(&self, caller: &Caller, after: Uuid, new: Version) -> Answer<()> {
        check_data(new.data)?;
        self.change(|database| {
            let account = &caller.account;
            check_version(database, account, after)?;
            // Otherwise nobody could sign in any more.
            let fits: bool = database.query_row(
                "SELECT substr(data, 1, ?2) = ?3 FROM accounts WHERE name = ?1",
                params![account, START_LEN as i64, &new.data[..START_LEN]],
                |row| row.get(0),
            )?;
            if !fits {
                return Err(Refusal::BadData.into());
            }
            replace(database, account, new)
        })
    }

    /// Also signs out everyone else.
    pub fn change_password(
        &self,
        caller: &Caller,
        proofs: [&str; 2],
        after: Uuid,
        new: Version,
    ) -> Answer<()> {
        check_data(new.data)?;
        let [old_proof, new_proof] = proofs;
        let account = &caller.account;
        self.change(|database| {
            check_proof(database, account, old_proof)?;
            check_version(database, account, after)?;
            replace(database, account, new)?;
            database.execute(
                "UPDATE accounts SET proof = ?2 WHERE name = ?1",
                params![account, hash(new_proof)],
            )?;
            database.execute(
                "DELETE FROM devices WHERE account = ?1 AND id != ?2",
                params![account, caller.device],
            )?;
            Ok(())
        })
    }

    pub fn devices(&self, caller: &Caller) -> Answer<Vec<Device>> {
        let database = self.database();
        let mut query =
            database.prepare("SELECT id, seen FROM devices WHERE account = ?1 ORDER BY id")?;
        let devices = query.query_map([&caller.account], |row| {
            Ok(Device {
                id: row.get(0)?,
                seen: row.get::<_, i64>(1)? as u64,
            })
        })?;
        Ok(devices.collect::<Result<_, _>>()?)
    }

    pub fn sign_out(&self, caller: &Caller, device: Uuid) -> Answer<()> {
        self.change(|database| {
            database.execute(
                "DELETE FROM devices WHERE account = ?1 AND id = ?2",
                params![caller.account, device],
            )?;
            Ok(())
        })
    }

    pub fn delete_account(&self, caller: &Caller, proof: &str) -> Answer<()> {
        self.change(|database| {
            check_proof(database, &caller.account, proof)?;
            database.execute("DELETE FROM accounts WHERE name = ?1", [&caller.account])?;
            Ok(())
        })
    }
}

/// For the owner of the server.
impl Store {
    /// Gives a code that someone can create an account with.
    pub fn invite(&self) -> Result<String, Error> {
        let letters = random()?.map(|byte| char::from(LETTERS[usize::from(byte % 32)]));
        let groups: Vec<String> = letters[..20].chunks(5).map(String::from_iter).collect();
        let code = groups.join("-");
        let now = (self.clock)();
        let database = self.database();
        database.execute("DELETE FROM invitations WHERE expires <= ?1", [now as i64])?;
        database.execute(
            "INSERT INTO invitations VALUES (?1, ?2)",
            params![hash(&plain(&code)), (now + INVITATION) as i64],
        )?;
        Ok(code)
    }

    pub fn accounts(&self) -> Result<Vec<Account>, Error> {
        let database = self.database();
        let mut query = database.prepare(
            "SELECT name, length(data), count(id), max(seen) FROM accounts
             LEFT JOIN devices ON account = name GROUP BY name ORDER BY name",
        )?;
        let accounts = query.query_map([], |row| {
            Ok(Account {
                name: row.get(0)?,
                size: row.get::<_, i64>(1)? as u64,
                computers: row.get(2)?,
                seen: row.get::<_, Option<i64>>(3)?.map(|seen| seen as u64),
            })
        })?;
        Ok(accounts.collect::<Result<_, _>>()?)
    }

    /// Deletes an account. Gives whether there was one.
    pub fn remove(&self, account: &str) -> Result<bool, Error> {
        let database = self.database();
        Ok(database.execute("DELETE FROM accounts WHERE name = ?1", [account])? > 0)
    }

    /// Writes a complete copy of the database into a new file, also while the server runs.
    pub fn backup(&self, file: &Path) -> Result<(), Error> {
        // Made here, so that nobody else can read it at any time. SQLite accepts an empty file.
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(file)?;
        self.database()
            .execute("VACUUM INTO ?1", [file.to_string_lossy()])?;
        Ok(())
    }
}

/// An invitation without what people add or change when they copy it.
fn plain(code: &str) -> String {
    let letters = code.chars().filter(char::is_ascii_alphanumeric);
    letters.map(|c| c.to_ascii_lowercase()).collect()
}

/// Whether this can be a vault, as far as anyone can tell from outside.
fn check_data(data: &[u8]) -> Answer<()> {
    if data.len() <= START_LEN || !data.starts_with(MAGIC) {
        return Err(Refusal::BadData.into());
    }
    Ok(())
}

fn check_proof(database: &Transaction, account: &str, proof: &str) -> Answer<()> {
    let known = database.query_row(
        "SELECT proof FROM accounts WHERE name = ?1",
        [account],
        |row| row.get::<_, Vec<u8>>(0),
    );
    let known = known.optional()?.unwrap_or_default();
    if !bool::from(known.ct_eq(&hash(proof)[..])) {
        return Err(Refusal::WrongProof.into());
    }
    Ok(())
}

fn check_version(database: &Transaction, account: &str, after: Uuid) -> Answer<()> {
    let newest: Uuid = database.query_row(
        "SELECT version FROM accounts WHERE name = ?1",
        [account],
        |row| row.get(0),
    )?;
    if newest != after {
        return Err(Refusal::Conflict.into());
    }
    Ok(())
}

fn replace(database: &Transaction, account: &str, new: Version) -> Answer<()> {
    database.execute(
        "UPDATE accounts SET version = ?2, data = ?3 WHERE name = ?1",
        params![account, new.id, new.data],
    )?;
    Ok(())
}

/// Tokens are random and proofs come out of Argon2id, so a slow hash would add nothing.
fn hash(text: &str) -> [u8; 32] {
    Sha256::digest(text).into()
}

fn random() -> rusqlite::Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.to_string().into()))?;
    Ok(bytes)
}
