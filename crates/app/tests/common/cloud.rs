//! A real sync server, and another computer that uses the same account as the app.

use std::time::{Duration, Instant};

use gpui_kit::TestAppContext;
use plainshell_server::Store;
use plainshell_sync::{Error, Server};
use plainshell_vault::{DataKey, Host, Link, Secret, SignIn, Vault};
use tempfile::TempDir;

use super::{Harness, MemoryStore, PASSWORD};
use plainshell::device::Device;

#[path = "../../../server/tests/common/mod.rs"]
mod support;
pub use support::{TestServer as SyncServer, id};

pub const ACCOUNT: &str = "anna";

/// Another computer, without a window.
pub struct Computer {
    pub vault: Vault,
    client: Server,
    _dir: TempDir,
}

impl Computer {
    /// Creates the account.
    pub fn first(client: Server, password: &str, hosts: &[&Host]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let password = Secret::new(password.into());
        let mut vault = Vault::create(&dir.path().join("vault"), &password).unwrap();
        vault.update(|c| c.hosts = cloned(hosts)).unwrap();
        create(&client, &mut vault, &password, 2, "laptop");
        Self {
            vault,
            client,
            _dir: dir,
        }
    }

    /// Signs in to the account.
    pub fn new(client: Server, password: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let start = client.start(ACCOUNT).unwrap();
        let prepared = SignIn::prepare(&start, &Secret::new(password.into())).unwrap();
        let proof = prepared.proof();
        let answer = client.sign_in(ACCOUNT, proof.expose(), id(2)).unwrap();
        let link = link(&client, 2, answer.token);
        let account = prepared.open(&answer.data).unwrap();
        let path = dir.path().join("vault");
        Self {
            vault: Vault::create_from(&path, account, link, "laptop").unwrap(),
            client,
            _dir: dir,
        }
    }

    pub fn token(&self) -> String {
        self.vault.link().unwrap().token.expose().into()
    }

    /// Until both have the same.
    pub fn sync(&mut self) {
        let token = self.token();
        for _ in 0..10 {
            let have = self.vault.version().unwrap();
            if let Some(data) = self.client.get(&token, have).unwrap() {
                self.vault.receive(&data).unwrap();
            }
            let Some(sent) = self.vault.outgoing().unwrap() else {
                return;
            };
            let after = sent.after.unwrap();
            let put = self.client.put(&token, after, sent.version, &sent.data);
            // The app may have been faster.
            if put.is_ok() {
                self.vault.sent(sent).unwrap();
            }
        }
        panic!("it never ends");
    }

    pub fn is_signed_out(&self) -> bool {
        let have = self.vault.version().unwrap();
        matches!(self.client.get(&self.token(), have), Err(Error::SignedOut))
    }

    pub fn change(&mut self, change: impl FnOnce(&mut plainshell_vault::Contents)) {
        self.vault.update(change).unwrap();
        self.sync();
    }

    pub fn names(&self) -> Vec<String> {
        let hosts = self.vault.contents().hosts.iter();
        let mut names: Vec<_> = hosts.map(|h| h.name.clone()).collect();
        names.sort_unstable();
        names
    }
}

fn cloned(hosts: &[&Host]) -> Vec<Host> {
    hosts.iter().map(|h| (*h).clone()).collect()
}

fn create(client: &Server, vault: &mut Vault, password: &Secret, device: u128, name: &str) {
    let sent = vault.first_upload(id(device), name).unwrap();
    let proof = vault.password_change().proof(password).unwrap();
    let (proof, version) = (proof.expose(), sent.version);
    let token = client.create(ACCOUNT, proof, id(device), None, version, &sent.data);
    let link = link(client, device, token.unwrap());
    vault.start_sync(link, sent).unwrap();
}

fn link(client: &Server, device: u128, token: String) -> Link {
    Link {
        server: client.address().into(),
        account: ACCOUNT.into(),
        device: id(device),
        token: Secret::new(token),
    }
}

impl Harness {
    /// The app with an account on a real server, and another computer with the same one.
    pub async fn synced(cx: &TestAppContext, hosts: &[&Host]) -> (Self, SyncServer, Computer) {
        let server = SyncServer::open();
        let client = server.client();
        let hosts = cloned(hosts);
        let harness = Self::start(cx, |path, store: &MemoryStore| {
            let password = Secret::new(PASSWORD.into());
            let mut vault = Vault::create(path, &password).unwrap();
            vault.update(|c| c.hosts = hosts).unwrap();
            create(&client, &mut vault, &password, 1, "desktop");
            let key: &DataKey = vault.data_key();
            store.store(key).unwrap();
        });
        let mut harness = harness.await;
        harness.wait_for("new-host").await;
        let other = Computer::new(server.client(), PASSWORD);
        (harness, server, other)
    }

    /// Lets the app work until the other computer has these hosts.
    pub fn wait_elsewhere(&mut self, other: &mut Computer, expected: &[&str]) {
        let start = Instant::now();
        loop {
            self.settle();
            other.sync();
            if other.names() == expected {
                return;
            }
            let late = start.elapsed() > Duration::from_secs(30);
            assert!(!late, "{:?}, not {expected:?}", other.names());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// How many accounts there are.
pub fn accounts(server: &SyncServer) -> usize {
    store(server).accounts().unwrap().len()
}

pub fn invite(server: &SyncServer) -> String {
    store(server).invite().unwrap()
}

fn store(server: &SyncServer) -> Store {
    Store::open(server.data(), server.config.clock.clone()).unwrap()
}
