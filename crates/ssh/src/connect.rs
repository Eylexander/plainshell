//! Reaching a server and checking that it is the right one.

use std::{
    borrow::Cow,
    io,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex, PoisonError},
    task::{Context, Poll},
    time::{Duration, Instant},
};

use async_channel::Sender;
use russh::{
    Preferred,
    client::{self, DisconnectReason, Handle, Session},
    keys::{HashAlg, PublicKeyOrCertificate},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
    runtime::{Builder, Runtime},
    sync::{oneshot, watch},
    time::timeout,
};
use zeroize::Zeroizing;

use crate::{Error, auth::Auth};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

const KEEPALIVE: Duration = Duration::from_secs(30);

/// Connections run on their own threads, away from the interface.
pub(crate) static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("ssh")
        .enable_all()
        .build()
        .expect("the system can start threads")
});

/// A server and how to sign in to it.
pub struct Target {
    pub address: String,
    pub port: u16,
    pub username: String,
    pub sign_in: SignIn,
    /// The identity accepted earlier. `None` asks the user.
    pub known: Option<Identity>,
    /// How long to wait for the server to answer.
    pub timeout: Duration,
}

pub enum SignIn {
    /// `None` asks the user.
    Password(Option<Zeroizing<String>>),
    Key {
        private: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
    /// The server asks its own questions.
    Interactive,
}

/// What proves which server this is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The name OpenSSH uses, such as `ssh-ed25519`.
    pub algorithm: String,
    /// In the form `ssh-keygen -l` prints, such as `SHA256:...`.
    pub fingerprint: String,
}

/// Receives what the server prints. Taking long here slows the server down.
pub trait Output: Send + 'static {
    fn write(&mut self, bytes: &[u8]);
    /// When to call [`flush`](Self::flush), if output is being held back.
    fn deadline(&self) -> Option<Instant> {
        None
    }
    fn flush(&mut self) {}
}

pub enum Event {
    /// Nothing has been sent to this server yet. Answer whether it is the right one.
    UnknownServer {
        identity: Identity,
        accept: Reply<bool>,
    },
    /// Signing in needs answers from the user, one for each prompt.
    Ask {
        text: String,
        prompts: Vec<Prompt>,
        answer: Reply<Vec<Zeroizing<String>>>,
    },
    Connected,
    /// Always the last event, unless the shell was dropped.
    Ended(Result<(), Error>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    /// Whether the answer may be shown while typing.
    pub echo: bool,
}

/// The way to answer a question. Dropping it cancels the connection.
pub struct Reply<T>(oneshot::Sender<T>);

impl<T> Reply<T> {
    pub fn send(self, answer: T) {
        let _ = self.0.send(answer);
    }
}

/// Everything belonging to a connection waits for this too, so that nothing outlives it.
#[derive(Clone)]
pub(crate) struct Stop(watch::Receiver<()>);

impl Stop {
    /// Stops when the returned sender is dropped.
    pub fn new() -> (watch::Sender<()>, Self) {
        let (sender, receiver) = watch::channel(());
        (sender, Self(receiver))
    }

    pub async fn stopped(mut self) {
        while self.0.changed().await.is_ok() {}
    }
}

/// Sends questions to the user and waits for the answers.
#[derive(Clone)]
pub(crate) struct Asker {
    pub events: Sender<Event>,
    pub stop: Stop,
}

impl Asker {
    pub async fn ask<T>(&self, event: impl FnOnce(Reply<T>) -> Event) -> Result<T, Error> {
        let (sender, receiver) = oneshot::channel();
        let _ = self.events.send(event(Reply(sender))).await;
        tokio::select! {
            answer = receiver => answer.map_err(|_| Error::Cancelled),
            () = self.stop.clone().stopped() => Err(Error::Cancelled),
        }
    }
}

/// Lets other work go first after a while. To be called for each piece of output: russh hands them
/// out without a pause for as long as there are more, and [`supervise`] could not stop that.
pub(crate) async fn make_way() {
    tokio::task::consume_budget().await;
}

/// Runs a connection until it ends by itself, or until the returned sender is dropped.
pub(crate) fn supervise<F>(
    events: Sender<Event>,
    work: impl FnOnce(Asker) -> F,
) -> watch::Sender<()>
where
    F: Future<Output = Result<(), Error>> + Send + 'static,
{
    let (running, wanted) = Stop::new();
    // Dropped when the task ends for any reason, which stops everything it started.
    let (guard, stop) = Stop::new();
    let work = work(Asker {
        events: events.clone(),
        stop,
    });
    RUNTIME.spawn(async move {
        let _guard = guard;
        tokio::select! {
            // Output can keep the work busy for a while each time, so stopping comes first.
            biased;
            () = wanted.stopped() => {}
            result = work => { let _ = events.send(Event::Ended(result)).await; }
        }
    });
    running
}

/// A connection that is signed in.
pub(crate) struct Link {
    pub handle: Handle<Client>,
    notes: Notes,
}

impl Link {
    /// `window` is how much a server can send before it has to wait for this side.
    pub async fn open(mut target: Target, asker: &Asker, window: u32) -> Result<Self, Error> {
        let notes = Notes::default();
        let handle = connect(&target, asker, notes.clone(), window).await?;
        let mut link = Self { handle, notes };
        let how = std::mem::replace(&mut target.sign_in, SignIn::Interactive);
        let auth = Auth {
            handle: &mut link.handle,
            username: &target.username,
            asker,
        };
        match auth.sign_in(how).await {
            Ok(()) => Ok(link),
            Err(error) => Err(link.explain(error).await),
        }
    }

    /// The text shown before signing in.
    pub fn take_banner(&self) -> String {
        std::mem::take(&mut self.notes.lock().0)
    }

    /// Adds the reason the server gave, if there is one.
    pub async fn explain(&mut self, error: Error) -> Error {
        if error != Error::Lost {
            return error;
        }
        // It arrives just after the connection closes.
        let _ = timeout(Duration::from_millis(500), &mut self.handle).await;
        self.goodbye().unwrap_or(error)
    }

    pub fn goodbye(&self) -> Option<Error> {
        let message = self.notes.lock().1.clone();
        message.map(Error::ClosedByServer)
    }
}

pub(crate) struct Client {
    asker: Asker,
    known: Option<Identity>,
    /// Set once the server has shown its identity, so waiting for the user is not a timeout.
    answered: watch::Sender<bool>,
    notes: Notes,
}

/// What the server said outside the terminal.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<(String, Option<String>)>>);

impl Notes {
    fn lock(&self) -> std::sync::MutexGuard<'_, (String, Option<String>)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl client::Handler for Client {
    type Error = Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Error> {
        self.answered.send_replace(true);
        let key = key.public_key();
        let offered = Identity {
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        };
        match &self.known {
            Some(saved) if saved.fingerprint == offered.fingerprint => Ok(true),
            Some(saved) => Err(Error::ServerChanged {
                saved: saved.clone(),
                offered,
            }),
            None => {
                let accepted = self
                    .asker
                    .ask(|accept| Event::UnknownServer {
                        identity: offered,
                        accept,
                    })
                    .await?;
                if accepted {
                    Ok(true)
                } else {
                    Err(Error::Cancelled)
                }
            }
        }
    }

    async fn auth_banner(&mut self, banner: &str, _: &mut Session) -> Result<(), Error> {
        const MAX_BANNER_BYTES: usize = 64 * 1024;
        let text = &mut self.notes.lock().0;
        if text.len() + banner.len() <= MAX_BANNER_BYTES {
            text.push_str(&printable(banner));
        }
        Ok(())
    }

    async fn disconnected(&mut self, reason: DisconnectReason<Error>) -> Result<(), Error> {
        match reason {
            DisconnectReason::ReceivedDisconnect(info) => {
                let message = printable(&info.message).trim().to_owned();
                self.notes.lock().1 = (!message.is_empty()).then_some(message);
                Ok(())
            }
            DisconnectReason::Error(error) => Err(error),
        }
    }
}

/// Text from the server without characters that could control the terminal or the app.
pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// Reaches the server and has its identity checked. Nothing about the user is sent.
async fn connect(
    target: &Target,
    asker: &Asker,
    notes: Notes,
    window: u32,
) -> Result<Handle<Client>, Error> {
    let stream = reach(target).await?;
    let _ = stream.set_nodelay(true);
    let stream = Stoppable {
        stream,
        stop: Some(Box::pin(asker.stop.clone().stopped())),
    };

    let mut config = client::Config::default();
    config.window_size = window;
    config.keepalive_interval = Some(KEEPALIVE);
    config.preferred = preferred(target.known.as_ref());
    let (answered, waiting) = watch::channel(false);
    let was_answered = waiting.clone();
    let client = Client {
        asker: asker.clone(),
        known: target.known.clone(),
        answered,
        notes,
    };
    tokio::select! {
        result = client::connect_stream(Arc::new(config), stream, client) => match result {
            Err(Error::Lost) if !*was_answered.borrow() => Err(Error::NotSsh),
            result => result,
        },
        () = silence(target.timeout, waiting) => Err(Error::TimedOut),
    }
}

async fn reach(target: &Target) -> Result<TcpStream, Error> {
    let address = target.address.trim_matches(['[', ']']);
    let found = timeout(
        target.timeout,
        tokio::net::lookup_host((address, target.port)),
    )
    .await
    .map_err(|_| Error::TimedOut)?;
    let places: Vec<_> = found.into_iter().flatten().collect();
    if places.is_empty() {
        return Err(Error::NotFound(target.address.clone()));
    }
    // One unreachable address must not use up the time for the others.
    let each = target.timeout / places.len() as u32;
    let mut last = Error::Unreachable;
    for place in places {
        last = match timeout(each, TcpStream::connect(place)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => match error.kind() {
                io::ErrorKind::ConnectionRefused => Error::Refused(target.port),
                io::ErrorKind::TimedOut => Error::TimedOut,
                _ => Error::Unreachable,
            },
            Err(_) => Error::TimedOut,
        };
    }
    Err(last)
}

/// Ends if the server has not shown its identity in time.
async fn silence(limit: Duration, mut answered: watch::Receiver<bool>) {
    if timeout(limit, answered.wait_for(|answered| *answered))
        .await
        .is_err()
    {
        return;
    }
    drop(answered);
    std::future::pending().await
}

/// Servers can have several identities. Asking for the saved kind first avoids a false alarm.
fn preferred(known: Option<&Identity>) -> Preferred {
    let mut preferred = Preferred::DEFAULT;
    if let Some(known) = known {
        let mut keys = preferred.key.to_vec();
        // Sorting is stable, so the rest keep their order. RSA has one name for the key and
        // others for its signatures.
        keys.sort_by_key(|a| {
            let same = if known.algorithm == "ssh-rsa" {
                a.clone().is_rsa()
            } else {
                a.to_string() == known.algorithm
            };
            !same
        });
        preferred.key = Cow::Owned(keys);
    }
    preferred
}

/// A stream that fails once the connection is no longer wanted.
struct Stoppable<S> {
    stream: S,
    stop: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Stoppable<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Some(stop) = &mut self.stop
            && stop.as_mut().poll(cx).is_ready()
        {
            self.stop = None;
        }
        if self.stop.is_none() {
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        }
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Stoppable<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
