//! The client side of tests about files.
#![allow(dead_code)]

use async_channel::Receiver;
use plainshell_ssh::{
    DEFAULT_TIMEOUT, Error, Event, Files, SignIn, Target, Zeroizing,
    files::{Entry, FileError, RemotePath},
    open_files,
};

use super::support::{TestServer, USER};

pub const PASSWORD: &str = "hunter2";

pub struct Client {
    pub server: TestServer,
    pub files: Files,
    pub events: Receiver<Event>,
}

/// Waits for something, for as long as a slow computer may need.
pub fn wait<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let limit = std::time::Duration::from_secs(20);
    let work = async { tokio::time::timeout(limit, work).await };
    runtime.block_on(work).expect("this took too long")
}

pub fn target(port: u16) -> Target {
    Target {
        address: "127.0.0.1".into(),
        port,
        username: USER.into(),
        sign_in: SignIn::Password(Some(Zeroizing::new(PASSWORD.into()))),
        known: None,
        timeout: DEFAULT_TIMEOUT,
    }
}

/// Connects, and returns the reason if that fails.
pub fn connect(port: u16) -> Result<(Files, Receiver<Event>), Error> {
    let (files, events) = open_files(target(port));
    loop {
        match wait(events.recv()).unwrap() {
            Event::UnknownServer { accept, .. } => accept.send(true),
            Event::Connected => return Ok((files, events)),
            Event::Ended(result) => return Err(result.unwrap_err()),
            Event::Ask { .. } => panic!("the password should be enough"),
        }
    }
}

impl Client {
    pub fn new() -> Self {
        let server = TestServer::password(PASSWORD);
        let (files, events) = connect(server.port).unwrap();
        Self {
            server,
            files,
            events,
        }
    }

    pub fn at(&self, path: &str) -> RemotePath {
        let home = self.files.home();
        if path == "." { home } else { home.join(path) }
    }

    pub fn list(&self, path: &str) -> Result<Vec<Entry<RemotePath>>, FileError> {
        let mut entries = wait(self.files.list(self.at(path)))?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }
}
