#![allow(dead_code)] // Each test file uses a different part of this.

use std::path::Path;

use plainshell_server::{Config, Running, start};
use plainshell_sync::{Server, protocol::SignUp};
use tempfile::TempDir;
use tokio::runtime::Runtime;
use uuid::Uuid;

/// The real server on a free port, with a folder of its own.
pub struct TestServer {
    runtime: Runtime,
    running: Option<Running>,
    pub config: Config,
    pub dir: TempDir,
}

impl TestServer {
    pub fn open() -> Self {
        Self::with(|config| config.sign_up = SignUp::Open)
    }

    pub fn with(change: impl FnOnce(&mut Config)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::new(dir.path().join("data"));
        config.listen = "127.0.0.1:0".parse().unwrap();
        change(&mut config);
        let mut server = Self {
            runtime: Runtime::new().unwrap(),
            running: None,
            config,
            dir,
        };
        server.start();
        server
    }

    pub fn start(&mut self) {
        let running = self.runtime.block_on(start(self.config.clone())).unwrap();
        // After a restart, everyone looks for it in the same place.
        self.config.listen = running.address;
        self.running = Some(running);
    }

    pub fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            self.runtime.block_on(running.stop());
        }
    }

    pub fn address(&self) -> String {
        format!("http://{}", self.running.as_ref().unwrap().address)
    }

    pub fn client(&self) -> Server {
        Server::new(&self.address()).unwrap()
    }

    pub fn data(&self) -> &Path {
        &self.config.data
    }
}

/// Looks like a vault to the server, which cannot tell.
pub fn data(content: &[u8]) -> Vec<u8> {
    let mut data = b"TRVAULT\0\x01\0\0\0".to_vec();
    data.resize(200, 7);
    data.extend(content);
    data
}

pub fn proof(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

pub fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
