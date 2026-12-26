//! A small SSH server for tests, running in this process on its own threads.
#![allow(dead_code)] // Each test file uses a different part of this.

pub mod sftp;

use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use russh::{
    Channel, ChannelId, ChannelMsg, MethodKind, MethodSet, Pty, Sig,
    keys::{Algorithm, HashAlg, PrivateKey, PublicKey},
    server::{self, Auth, Response, Session},
};
use tokio::{
    io::{AsyncWriteExt, copy_bidirectional},
    net::TcpListener,
    runtime::Runtime,
    sync::{Notify, broadcast},
};

use sftp::{Disk, Sftp};

pub const USER: &str = "admin";

/// What the server accepts. Methods left at `None` are not offered.
#[derive(Clone, Default)]
pub struct Rules {
    pub password: Option<&'static str>,
    pub key: Option<PublicKey>,
    /// The answer to one hidden prompt.
    pub code: Option<&'static str>,
    /// After the first method works, `code` is needed as well.
    pub two_steps: bool,
    pub host_keys: Vec<PrivateKey>,
    pub banner: Option<&'static str>,
    pub no_files: bool,
    pub no_commands: bool,
    /// The status that the command `check` ends with.
    pub check: u32,
    /// How many channels a connection can have, if there is a limit.
    pub max_channels: Option<usize>,
}

impl Rules {
    fn methods(&self) -> MethodSet {
        let mut methods = MethodSet::empty();
        for (offered, method) in [
            (self.password.is_some(), MethodKind::Password),
            (self.key.is_some(), MethodKind::PublicKey),
            (
                self.code.is_some() && !self.two_steps,
                MethodKind::KeyboardInteractive,
            ),
        ] {
            if offered {
                methods.push(method);
            }
        }
        methods
    }
}

struct Shared {
    rules: Rules,
    log: Mutex<Vec<String>>,
    open: AtomicUsize,
    cut: Notify,
    /// What every open terminal prints next.
    news: broadcast::Sender<&'static str>,
    disk: Arc<Disk>,
}

pub struct TestServer {
    pub port: u16,
    shared: Arc<Shared>,
    runtime: Option<Runtime>,
}

pub fn new_key(algorithm: Algorithm) -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), algorithm).unwrap()
}

pub fn fingerprint(key: &PrivateKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

impl TestServer {
    pub fn password(password: &'static str) -> Self {
        Self::start(Rules {
            password: Some(password),
            ..Default::default()
        })
    }

    pub fn start(rules: Rules) -> Self {
        Self::start_on(0, rules)
    }

    pub fn start_on(port: u16, mut rules: Rules) -> Self {
        if rules.host_keys.is_empty() {
            rules.host_keys.push(new_key(Algorithm::Ed25519));
        }
        let runtime = Runtime::new().unwrap();
        let listener = runtime
            .block_on(TcpListener::bind(("127.0.0.1", port)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            rules,
            log: Default::default(),
            open: AtomicUsize::new(0),
            cut: Notify::new(),
            news: broadcast::Sender::new(16),
            disk: Default::default(),
        });
        runtime.spawn(accept(listener, shared.clone()));
        Self {
            port,
            shared,
            runtime: Some(runtime),
        }
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.shared.rules.host_keys[0])
    }

    /// Sign-in attempts and terminal requests, in order.
    pub fn log(&self) -> Vec<String> {
        self.shared.log.lock().unwrap().clone()
    }

    pub fn wait_for_log(&self, entry: &str) {
        wait_until(entry, || self.log().iter().any(|e| e == entry));
    }

    pub fn wait_until_logged(&self, done: impl Fn(&[String]) -> bool) {
        wait_until("the log", || done(&self.log()));
    }

    pub fn wait_until_idle(&self) {
        wait_until("no open connections", || self.shared.open.load(SeqCst) == 0);
    }

    pub fn open_connections(&self) -> usize {
        self.shared.open.load(SeqCst)
    }

    /// The files it serves.
    pub fn disk(&self) -> &Disk {
        &self.shared.disk
    }

    /// Prints something in every open terminal, without anyone having typed.
    pub fn print(&self, text: &'static str) {
        let _ = self.shared.news.send(text);
    }

    /// Breaks every connection without a goodbye.
    pub fn cut(&self) {
        self.shared.cut.notify_waiters();
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

pub fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

async fn accept(listener: TcpListener, shared: Arc<Shared>) {
    let mut config = server::Config::default();
    config.keys = shared.rules.host_keys.clone();
    config.methods = shared.rules.methods();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let config = Arc::new(config);

    while let Ok((mut tcp, _)) = listener.accept().await {
        let (shared, config) = (shared.clone(), config.clone());
        tokio::spawn(async move {
            shared.open.fetch_add(1, SeqCst);
            let (mut near, far) = tokio::io::duplex(1024 * 1024);
            let handler = Handler {
                shared: shared.clone(),
                asked: false,
                channels: HashMap::new(),
                opened: 0,
            };
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, far, handler).await {
                    let _ = session.await;
                }
            });
            tokio::select! {
                _ = copy_bidirectional(&mut tcp, &mut near) => {}
                () = shared.cut.notified() => {}
            }
            shared.open.fetch_sub(1, SeqCst);
        });
    }
}

struct Handler {
    shared: Arc<Shared>,
    asked: bool,
    /// Open, but not used for anything yet.
    channels: HashMap<ChannelId, Channel<server::Msg>>,
    opened: usize,
}

impl Handler {
    fn note(&self, entry: impl Into<String>) {
        self.shared.log.lock().unwrap().push(entry.into());
    }

    /// Refuses, but lets the user try again, as OpenSSH does.
    fn reject(&self) -> Auth {
        Auth::Reject {
            proceed_with_methods: Some(self.shared.rules.methods()),
            partial_success: false,
        }
    }

    fn first_step(&self, accepted: bool) -> Auth {
        if !accepted {
            self.reject()
        } else if self.shared.rules.two_steps {
            let mut next = MethodSet::empty();
            next.push(MethodKind::KeyboardInteractive);
            Auth::Reject {
                proceed_with_methods: Some(next),
                partial_success: true,
            }
        } else {
            Auth::Accept
        }
    }
}

impl server::Handler for Handler {
    type Error = russh::Error;

    async fn authentication_banner(&mut self) -> Result<Option<String>, Self::Error> {
        Ok(self.shared.rules.banner.map(str::to_owned))
    }

    async fn auth_none(&mut self, user: &str) -> Result<Auth, Self::Error> {
        self.note(format!("none {user}"));
        Ok(self.reject())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.note(format!("password {password}"));
        Ok(self.first_step(user == USER && self.shared.rules.password == Some(password)))
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.note("key");
        let expected = self.shared.rules.key.as_ref().map(|k| k.key_data());
        Ok(self.first_step(user == USER && expected == Some(key.public_key.key_data())))
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(mut response) = response else {
            self.asked = true;
            return Ok(Auth::Partial {
                name: "Second step".into(),
                instructions: "Look at your \x1bphone.".into(),
                prompts: Cow::Borrowed(&[(Cow::Borrowed("Code: "), false)]),
            });
        };
        let answer = response.next().unwrap_or_default();
        let answer = String::from_utf8_lossy(&answer).into_owned();
        self.note(format!("answer {answer}"));
        Ok(if self.shared.rules.code == Some(&answer) {
            Auth::Accept
        } else {
            self.reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if self
            .shared
            .rules
            .max_channels
            .is_some_and(|max| self.opened >= max)
        {
            reply
                .reject(russh::ChannelOpenFailure::ResourceShortage)
                .await;
            return Ok(());
        }
        self.opened += 1;
        reply.accept().await;
        self.channels.insert(channel.id(), channel);
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.note(format!("terminal {term} {cols}x{rows}"));
        session.channel_success(channel)
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(channel) = self.channels.remove(&channel) {
            tokio::spawn(shell(channel, self.shared.clone()));
        }
        session.channel_success(channel)
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        self.note(format!("exec {command}"));
        if self.shared.rules.no_commands {
            return session.channel_failure(channel);
        }
        session.channel_success(channel)?;
        if let Some(channel) = self.channels.remove(&channel) {
            tokio::spawn(run(channel, session.handle(), command, self.shared.clone()));
        }
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.note(format!("subsystem {name}"));
        if name != "sftp" || self.shared.rules.no_files {
            return session.channel_failure(channel);
        }
        session.channel_success(channel)?;
        if let Some(channel) = self.channels.remove(&channel) {
            let handler = Sftp::new(self.shared.disk.clone());
            russh_sftp::server::run(channel.into_stream(), handler).await;
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        _: ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.note(format!("resize {cols}x{rows}"));
        Ok(())
    }
}

/// Runs one of these commands: `echo ESCAPED`, `fail CODE` (prints to both streams),
/// `check` (its status depends on the rules), `die SIGNAL`, `input` (repeats its input once that
/// has ended), `forever` (never stops printing), `count` (the same, but slowly), `wait` (ends on
/// a signal), `stubborn` (does not), `vanish` (ends without saying how).
async fn run(
    channel: Channel<server::Msg>,
    session: server::Handle,
    command: String,
    shared: Arc<Shared>,
) {
    let id = channel.id();
    let (mut reader, writer) = channel.split();
    let mut out = writer.make_writer();
    let mut err = writer.make_writer_ext(Some(1));
    let (name, rest) = command.split_once(' ').unwrap_or((&command, ""));
    let mut status = 0;
    match name {
        "echo" => {
            let text = rest.replace("\\e", "\x1b").replace("\\n", "\n") + "\n";
            let _ = out.write_all(text.as_bytes()).await;
        }
        "fail" => {
            let _ = out.write_all(b"to stdout\n").await;
            let _ = err.write_all(b"to stderr\n").await;
            status = rest.parse().unwrap();
        }
        "check" => {
            status = shared.rules.check;
            let _ = out.write_all(format!("check: {status}\n").as_bytes()).await;
        }
        "die" => {
            let signal = Sig::Custom(rest.into());
            let empty = String::new;
            let _ = session
                .exit_signal_request(id, signal, false, empty(), empty())
                .await;
            let _ = writer.close().await;
            return;
        }
        "forever" => {
            let print = async { while out.write_all(&b"more\n".repeat(500)).await.is_ok() {} };
            // Messages that nobody reads would block the whole connection after a while.
            let read = async { while reader.wait().await.is_some() {} };
            tokio::select! { () = print => {} () = read => {} }
            return;
        }
        "count" => {
            let print = async {
                let mut n = 0;
                loop {
                    n += 1;
                    let _ = out.write_all(format!("line {n}\n").as_bytes()).await;
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            let read = async { while reader.wait().await.is_some() {} };
            tokio::select! { () = print => {} () = read => {} }
            return;
        }
        "input" | "wait" | "stubborn" => {
            let _ = out.write_all(b"started\n").await;
            let mut input = vec![];
            loop {
                match reader.wait().await {
                    Some(ChannelMsg::Data { data }) => input.extend_from_slice(&data),
                    Some(ChannelMsg::Eof) if name == "input" => break,
                    Some(ChannelMsg::Signal { signal }) => {
                        let entry = format!("signal {signal:?}");
                        shared.log.lock().unwrap().push(entry);
                        if name == "wait" {
                            status = 143;
                            break;
                        }
                    }
                    None => return,
                    Some(_) => {}
                }
            }
            let text = format!("input: {:?}\n", String::from_utf8_lossy(&input));
            let _ = out.write_all(text.as_bytes()).await;
        }
        "vanish" => {
            let _ = writer.close().await;
            return;
        }
        _ => {
            let text = format!("{name}: command not found\n");
            let _ = err.write_all(text.as_bytes()).await;
            status = 127;
        }
    }
    let _ = writer.eof().await;
    let _ = writer.exit_status(status).await;
    let _ = writer.close().await;
}

/// Echoes what is typed, and runs these commands:
/// `exit`, `flood BYTES`, `forever`, `print ESCAPED`, `hold` (starts an update and never ends it).
/// Anything else is repeated back as `got: ...`.
async fn shell(channel: Channel<server::Msg>, shared: Arc<Shared>) {
    let (mut reader, writer) = channel.split();
    let mut out = writer.make_writer();
    let _ = out.write_all(b"welcome\r\n$ ").await;
    let (mut news, mut news_out) = (shared.news.subscribe(), writer.make_writer());
    tokio::spawn(async move {
        while let Ok(text) = news.recv().await
            && news_out.write_all(text.as_bytes()).await.is_ok()
        {}
    });
    let mut line = Vec::new();
    let running = Arc::new(AtomicBool::new(false));
    while let Some(message) = reader.wait().await {
        let ChannelMsg::Data { data } = message else {
            continue;
        };
        shared
            .log
            .lock()
            .unwrap()
            .push(format!("typed {:?}", String::from_utf8_lossy(&data)));
        for byte in data {
            match byte {
                3 => {
                    running.store(false, SeqCst);
                    line.clear();
                    let _ = out.write_all(b"^C\r\n$ ").await;
                }
                b'\r' => {
                    let command = String::from_utf8_lossy(&std::mem::take(&mut line)).into_owned();
                    let _ = out.write_all(b"\r\n").await;
                    match command.split_once(' ').unwrap_or((&command, "")) {
                        ("exit", _) => {
                            let _ = writer.exit_status(0).await;
                            let _ = writer.eof().await;
                            let _ = writer.close().await;
                            return;
                        }
                        ("flood", bytes) => {
                            let bytes: usize = bytes.parse().unwrap();
                            let _ = out.write_all(&vec![b'x'; bytes]).await;
                            let _ = out.write_all(b"done\r\n$ ").await;
                        }
                        ("forever", _) => {
                            running.store(true, SeqCst);
                            let (running, mut out) = (running.clone(), writer.make_writer());
                            tokio::spawn(async move {
                                while running.load(SeqCst)
                                    && out.write_all(&b"more \r\n".repeat(500)).await.is_ok()
                                {
                                }
                            });
                        }
                        ("print", text) => {
                            let text = text.replace("\\e", "\x1b").replace("\\n", "\r\n");
                            let text = text.replace("\\a", "\x07");
                            let _ = out.write_all(text.as_bytes()).await;
                            let _ = out.write_all(b"\r\n$ ").await;
                        }
                        ("hold", _) => {
                            let _ = out.write_all(b"\x1b[?2026hheld").await;
                        }
                        _ => {
                            let text = format!("got: {command}\r\n$ ");
                            let _ = out.write_all(text.as_bytes()).await;
                        }
                    }
                }
                byte => {
                    line.push(byte);
                    let _ = out.write_all(&[byte]).await;
                }
            }
        }
    }
    running.store(false, SeqCst);
}
