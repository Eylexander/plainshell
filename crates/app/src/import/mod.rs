//! Hosts from the files of other programs.

mod page;

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use plainshell_ssh::keys::{self, KeyError};
use plainshell_vault::{
    Auth, Contents, Host, HostId, KeyId, Secret, StoredKey,
    import::{Found, Read, matches, parse_csv, parse_ssh_config},
};

pub use page::{ImportEvent, ImportPage};

/// Far more than anyone's list of servers. A larger file was chosen by mistake.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Private keys are a few kilobytes.
const MAX_KEY_BYTES: u64 = 64 * 1024;
/// What `ssh` tries when its configuration names no key.
const USUAL_KEYS: [&str; 3] = ["id_rsa", "id_ecdsa", "id_ed25519"];

/// Whose files these are.
#[derive(Clone)]
pub struct Person {
    pub home: PathBuf,
    pub username: String,
}

impl Person {
    fn ssh_config(&self) -> PathBuf {
        self.home.join(".ssh").join("config")
    }

    pub fn has_ssh_config(&self) -> bool {
        self.ssh_config().is_file()
    }
}

/// What the vault has already, without anything secret.
#[derive(Clone, Default)]
pub struct Known {
    places: Vec<(String, u16, String)>,
    /// By their fingerprints.
    keys: HashMap<String, (KeyId, String)>,
}

impl Known {
    pub fn new(contents: &Contents) -> Self {
        let keys = contents.keys.iter();
        Self {
            places: contents.hosts.iter().map(place).collect(),
            keys: keys
                .map(|k| (k.fingerprint.clone(), (k.id, k.name.clone())))
                .collect(),
        }
    }
}

fn place(host: &Host) -> (String, u16, String) {
    let address = host.address.to_lowercase();
    (address, host.port, host.username.clone())
}

/// A host that can be imported.
struct Candidate {
    host: Host,
    sign_in: String,
    /// What the user should know before choosing it.
    notes: Vec<String>,
    /// It is not in the vault or further up in the same file.
    new: bool,
}

struct Loaded {
    hosts: Vec<Candidate>,
    /// Those that are not in the vault.
    keys: Vec<StoredKey>,
    skipped: usize,
}

#[derive(Debug, thiserror::Error)]
enum Problem {
    #[error("The file could not be read: {0}")]
    Unreadable(#[from] io::Error),
    #[error("No hosts were found in this file. It has to be an SSH config or a CSV file.")]
    NoHosts,
}

fn load(path: &Path, person: &Person, known: &Known) -> Result<Loaded, Problem> {
    let text = read_text(path, MAX_FILE_BYTES)?;
    let read = match parse_csv(text.expose()) {
        Some(read) => read,
        None => parse_ssh_config(text.expose(), &mut |pattern| included(pattern, person)),
    };
    // Anything can be read as a configuration, so that alone means little.
    if read.hosts.is_empty() {
        return Err(Problem::NoHosts);
    }
    Ok(prepare(read, path, person, known))
}

fn read_text(path: &Path, most: u64) -> io::Result<Secret> {
    if fs::metadata(path)?.len() > most {
        return Err(io::Error::other("it is too large"));
    }
    let text = String::from_utf8(fs::read(path)?).unwrap_or_else(|error| {
        // Older programs on Windows save one byte for each character.
        error.as_bytes().iter().copied().map(char::from).collect()
    });
    Ok(Secret::new(text))
}

fn prepare(read: Read, file: &Path, person: &Person, known: &Known) -> Loaded {
    let own = file == person.ssh_config();
    let mut keys = Keys {
        known,
        read: HashMap::new(),
        new: vec![],
    };
    let mut seen: Vec<((String, u16, String), String)> = vec![];
    let mut hosts = vec![];
    for found in read.hosts {
        let mut notes = vec![];
        let (auth, sign_in) = sign_in(&found, own, file, person, &mut keys, &mut notes);
        if found.username.is_none() && !own {
            notes.push(format!(
                "No username is given, so this uses \u{201c}{}\u{201d}.",
                person.username
            ));
        }
        if found.jump {
            notes.push(
                "This one is reached through another host, which the app cannot do yet.".into(),
            );
        }
        let host = Host {
            id: HostId::new(),
            name: found.name,
            address: found.address,
            port: found.port,
            username: found.username.unwrap_or_else(|| person.username.clone()),
            auth,
            group: found.group,
            tags: found.tags,
        };
        let place = place(&host);
        let saved = known.places.contains(&place);
        let twin = seen.iter().find(|(other, _)| *other == place);
        if saved {
            notes.push("Already saved.".into());
        } else if let Some((_, name)) = twin {
            notes.push(format!("The same as \u{201c}{name}\u{201d}."));
        }
        let new = !saved && twin.is_none();
        seen.push((place, host.name.clone()));
        hosts.push(Candidate {
            host,
            sign_in,
            notes,
            new,
        });
    }
    Loaded {
        hosts,
        keys: keys.new,
        skipped: read.skipped,
    }
}

/// How to sign in, for the vault and in words.
fn sign_in(
    found: &Found,
    own: bool,
    file: &Path,
    person: &Person,
    keys: &mut Keys,
    notes: &mut Vec<String>,
) -> (Auth, String) {
    if found.password.is_some() {
        let auth = Auth::Password(found.password.clone());
        return (auth, "Signs in with the password from the file".into());
    }
    let named = found.keys.iter().map(|key| expand(key, file, person));
    let mut paths: Vec<_> = named.collect();
    if paths.is_empty() && own {
        let usual = USUAL_KEYS.map(|name| person.home.join(".ssh").join(name));
        paths.extend(usual.into_iter().filter(|path| path.is_file()));
    }
    let mut problem = None;
    for path in &paths {
        match keys.read(path) {
            Key::Ready(id, name) => {
                return (Auth::Key(id), format!("Signs in with the key {name}"));
            }
            Key::Unusable(text) => problem = problem.or(Some(text)),
        }
    }
    notes.extend(problem);
    (Auth::Password(None), "Asks for a password".into())
}

#[derive(Clone)]
enum Key {
    Ready(KeyId, String),
    /// Why not.
    Unusable(String),
}

struct Keys<'a> {
    known: &'a Known,
    /// Many hosts often share one.
    read: HashMap<PathBuf, Key>,
    new: Vec<StoredKey>,
}

impl Keys<'_> {
    fn read(&mut self, path: &Path) -> Key {
        if let Some(key) = self.read.get(path) {
            return key.clone();
        }
        let key = self.open(path);
        self.read.insert(path.into(), key.clone());
        key
    }

    fn open(&mut self, path: &Path) -> Key {
        let name = path.file_name().map(|name| name.to_string_lossy());
        let name = name.unwrap_or_default().into_owned();
        let Ok(private) = read_text(path, MAX_KEY_BYTES) else {
            return Key::Unusable(format!("The key {} was not found.", path.display()));
        };
        let known = |fingerprint: &str| {
            let (id, name) = self.known.keys.get(fingerprint)?;
            Some(Key::Ready(*id, name.clone()))
        };
        match keys::inspect(private.expose(), None) {
            Ok(info) => {
                let same = self.new.iter().find(|k| k.fingerprint == info.fingerprint);
                let same = same.map(|key| Key::Ready(key.id, key.name.clone()));
                if let Some(key) = known(&info.fingerprint).or(same) {
                    return key;
                }
                let id = KeyId::new();
                self.new.push(StoredKey {
                    id,
                    name: name.clone(),
                    algorithm: info.algorithm,
                    fingerprint: info.fingerprint,
                    private,
                    passphrase: None,
                });
                Key::Ready(id, name)
            }
            Err(KeyError::NeedsPassphrase) => {
                let fingerprint = keys::fingerprint(private.expose());
                fingerprint.and_then(|f| known(&f)).unwrap_or_else(|| {
                    Key::Unusable(format!(
                        "The key {name} has a passphrase. Import it on the Keys page first to use it."
                    ))
                })
            }
            Err(_) => Key::Unusable(format!("The app cannot read the key {name}.")),
        }
    }
}

/// The path of a key as `ssh` would find it.
fn expand(written: &str, file: &Path, person: &Person) -> PathBuf {
    let written = written.replace("%d", &person.home.to_string_lossy());
    match in_home(&written, person) {
        Some(path) => path,
        // An absolute path stays as it is.
        None => file.parent().unwrap_or(Path::new("")).join(&written),
    }
}

fn in_home(written: &str, person: &Person) -> Option<PathBuf> {
    let rest = written.strip_prefix('~')?;
    let rest = rest.strip_prefix(['/', '\\'])?;
    Some(person.home.join(rest))
}

/// The text of the files that a pattern after `Include` stands for. It can only leave the name of
/// the file open, not that of a folder.
fn included(pattern: &str, person: &Person) -> Vec<String> {
    let path = in_home(pattern, person)
        // An absolute path stays as it is.
        .unwrap_or_else(|| person.home.join(".ssh").join(pattern));
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return vec![];
    };
    let name = name.to_string_lossy();
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .filter(|file| matches(&name, &file.file_name().to_string_lossy()))
        .map(|file| file.path())
        .collect();
    files.sort();
    let texts = files
        .iter()
        .filter_map(|file| read_text(file, MAX_FILE_BYTES).ok());
    texts.map(|text| text.expose().to_owned()).collect()
}
