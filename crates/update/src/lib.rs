//! Finds newer versions of the app, checks that they are genuine, and installs them.
//!
//! Everything here blocks, so call it on a thread where that is fine.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use ssh_key::{PublicKey, SshSig};
use ureq::{
    Agent, Body,
    http::Response,
    tls::{RootCerts, TlsConfig},
};

mod install;

pub use install::Package;

/// Where the releases are.
pub const ADDRESS: &str = "https://github.com/Eylexander/plainshell/releases";
/// Its private half signs every release.
pub const KEY: &str = include_str!("../key.pub");
/// Keeps a signature that was made for something else from being used here.
const PURPOSE: &str = "plainshell-update";

const DESCRIPTION_LIMIT: u64 = 64 * 1024;
const SIGNATURE_LIMIT: u64 = 4 * 1024;

/// Where updates come from, and what they are for.
#[derive(Clone, Debug)]
pub struct Source {
    pub address: String,
    pub key: String,
    pub current: Version,
    /// How this copy was installed, if it can be updated.
    pub package: Option<Package>,
    /// Where to put downloads. Nothing else may be in there.
    pub folder: PathBuf,
}

/// A newer version.
#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    file: Option<Download>,
}

#[derive(Clone, Debug, Deserialize)]
struct Download {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Description {
    version: Version,
    files: HashMap<String, Download>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("GitHub could not be reached: {0}")]
    Connection(String),
    #[error("GitHub answered with error {0}.")]
    Answer(u16),
    #[error("The update is not signed by the makers of this app, so it was not used.")]
    Signature,
    #[error("The description of the update makes no sense.")]
    Unreadable,
    #[error("The download is not what it should be, so it was deleted. Try again later.")]
    Damaged,
    #[error("The update could not be saved: {0}")]
    File(#[from] io::Error),
    #[error("The update could not be installed: {0}")]
    Install(String),
    /// The user did not allow it.
    #[error("The update was not installed.")]
    Declined,
}

impl Release {
    /// A release that only exists in a test.
    pub fn made_up(version: Version, can_install: bool) -> Self {
        let file = can_install.then(|| Download {
            name: "made-up".into(),
            size: 0,
            sha256: String::new(),
        });
        Self { version, file }
    }

    /// Whether there is a file that fits this copy of the app.
    pub fn can_install(&self) -> bool {
        self.file.is_some()
    }
}

impl Source {
    /// The real one, for this copy of the app.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            address: ADDRESS.into(),
            key: KEY.into(),
            current: env!("CARGO_PKG_VERSION").parse().expect("Cargo checks it"),
            package: Package::of_this_copy(),
            folder,
        }
    }

    /// Looks for a newer version.
    pub fn check(&self) -> Result<Option<Release>, Error> {
        let file = |name: &str, limit| {
            let answer = self.ask(&format!("latest/download/{name}"))?;
            let read = answer.into_body().with_config().limit(limit).read_to_vec();
            read.map_err(problem)
        };
        let text = file("update.json", DESCRIPTION_LIMIT)?;
        let signature = match file("update.json.sig", SIGNATURE_LIMIT) {
            Err(Error::Unreadable) => return Err(Error::Signature),
            signature => signature?,
        };
        if !self.is_genuine(&text, &signature) {
            return Err(Error::Signature);
        }

        let Ok(mut description) = serde_json::from_slice::<Description>(&text) else {
            return Err(Error::Unreadable);
        };
        if !description.files.values().all(Download::makes_sense) {
            return Err(Error::Unreadable);
        }
        // Someone could offer an old version again, with its real signature, to bring back a flaw.
        if description.version <= self.current {
            // What is there was for this version or an older one.
            self.clean();
            return Ok(None);
        }
        let package = self.package.map(Package::name);
        Ok(Some(Release {
            version: description.version,
            file: package.and_then(|name| description.files.remove(name)),
        }))
    }

    /// Downloads the file for this copy and checks it, unless it is there already. `progress` gets
    /// a percentage.
    pub fn get(&self, release: &Release, progress: &dyn Fn(u8)) -> Result<PathBuf, Error> {
        let Some(wanted) = &release.file else {
            return Err(Error::Install("there is no file for this system".into()));
        };
        let path = self.folder.join(&wanted.name);
        if fs::read(&path).is_ok_and(|file| wanted.is(file.len() as u64, Sha256::digest(&file))) {
            return Ok(path);
        }
        let address = format!("download/v{}/{}", release.version, wanted.name);
        let mut body = self.ask(&address)?.into_body().into_reader();
        self.clean();
        fs::create_dir_all(&self.folder)?;
        let result = wanted.save(&mut body, &path, progress);
        if result.is_err() {
            self.clean();
        }
        result.map(|()| path)
    }

    /// Deletes what was downloaded.
    pub fn clean(&self) {
        // Whatever stays is deleted another time.
        let _ = fs::remove_dir_all(&self.folder);
    }

    /// The page about a release.
    pub fn page(&self, release: &Release) -> String {
        format!("{}/tag/v{}", self.address, release.version)
    }

    fn is_genuine(&self, text: &[u8], signature: &[u8]) -> bool {
        let key = PublicKey::from_openssh(&self.key).expect("the key is built in");
        SshSig::from_pem(signature)
            .is_ok_and(|signature| key.verify(PURPOSE, text, &signature).is_ok())
    }

    fn ask(&self, path: &str) -> Result<Response<Body>, Error> {
        #[expect(
            deprecated,
            reason = "it cannot keep secrets from future computers, and there are none here"
        )]
        let provider = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            .https_only(self.address.starts_with("https:"))
            .user_agent("plainshell")
            .timeout_resolve(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build()
            .into();
        let address = format!("{}/{path}", self.address);
        agent.get(address).call().map_err(problem)
    }
}

impl Download {
    fn makes_sense(&self) -> bool {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let name = !self.name.is_empty() && !self.name.starts_with('.');
        let sum = self.sha256.len() == 64 && self.sha256.chars().all(|c| c.is_ascii_hexdigit());
        name && self.name.chars().all(plain) && sum
    }

    fn save(&self, from: &mut dyn Read, to: &PathBuf, progress: &dyn Fn(u8)) -> Result<(), Error> {
        let mut file = File::create(to)?;
        let mut sum = Sha256::new();
        let mut done = 0;
        let mut shown = 0;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                // Ends too early, compared with what the server announced.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Err(Error::Damaged),
                Err(e) => return Err(Error::Connection(e.to_string())),
            };
            done += read as u64;
            if done > self.size {
                return Err(Error::Damaged);
            }
            sum.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
            let percent = (done * 100 / self.size) as u8;
            if percent > shown {
                shown = percent;
                progress(percent);
            }
        }
        file.sync_all()?;
        if !self.is(done, sum.finalize()) {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    /// Whether a file with this size and this sum is the promised one.
    fn is(&self, size: u64, sum: impl AsRef<[u8]>) -> bool {
        let sum: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        size == self.size && sum.eq_ignore_ascii_case(&self.sha256)
    }
}

fn problem(error: ureq::Error) -> Error {
    match error {
        ureq::Error::StatusCode(code) => Error::Answer(code),
        ureq::Error::BodyExceedsLimit(_) => Error::Unreadable,
        ureq::Error::Io(error) => Error::Connection(error.to_string()),
        error => Error::Connection(error.to_string()),
    }
}
