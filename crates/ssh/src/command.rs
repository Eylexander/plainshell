//! Running one command on a server, without a terminal.

use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

use async_channel::Receiver;
use russh::{ChannelMsg, Sig};
use tokio::{sync::watch, time::timeout};

use crate::{
    Error, Event, Output, Target,
    connect::{Asker, Link, RUNTIME, make_way, printable, supervise},
};

/// Large enough for fast output. How much is kept is up to the [`Output`].
const WINDOW_BYTES: u32 = 256 * 1024;

/// How long a command gets to end by itself after it was asked to.
const PATIENCE: Duration = Duration::from_secs(1);

/// How a command ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Zero means success.
    Status(u32),
    /// The name of a signal, such as `TERM`.
    Signal(String),
    /// The server did not say.
    Unknown,
}

/// A command that is running or starting. Dropping it stops the command.
pub struct Command {
    exit: Arc<OnceLock<Exit>>,
    stop: watch::Sender<bool>,
    /// Closes once the connection has ended.
    ended: watch::Receiver<()>,
    running: Option<watch::Sender<()>>,
}

impl Command {
    /// Known once the last event says that all went well.
    pub fn exit(&self) -> Option<Exit> {
        self.exit.get().cloned()
    }

    /// Asks the command to end, and closes the connection. Servers can ignore the first part, so
    /// the command may go on. Resolves when the connection has ended.
    pub fn stop(mut self) -> impl Future<Output = ()> + Send + use<> {
        let ended = self.end();
        async move {
            if let Some(ended) = ended {
                let _ = ended.await;
            }
        }
    }

    fn end(&mut self) -> Option<tokio::task::JoinHandle<()>> {
        let running = self.running.take()?;
        self.stop.send_replace(true);
        let mut ended = self.ended.clone();
        Some(RUNTIME.spawn(async move {
            let _ = timeout(PATIENCE, async { while ended.changed().await.is_ok() {} }).await;
            drop(running);
            while ended.changed().await.is_ok() {}
        }))
    }
}

impl Drop for Command {
    fn drop(&mut self) {
        self.end();
    }
}

/// Starts connecting, and runs a command once signed in. Returns immediately; what happens
/// arrives as events. [`Event::Connected`] means that the command has started.
///
/// The command has no terminal, and its input is empty.
pub fn run_command(
    target: Target,
    command: String,
    output: impl Output,
) -> (Command, Receiver<Event>) {
    let (events, happened) = async_channel::unbounded();
    let exit = Arc::new(OnceLock::new());
    let (stop, wanted) = watch::channel(false);
    let (guard, ended) = watch::channel(());
    let running = supervise(events, |asker| {
        let work = run(target, command, output, exit.clone(), wanted, asker);
        async move {
            let _guard = guard;
            work.await
        }
    });
    let command = Command {
        exit,
        stop,
        ended,
        running: Some(running),
    };
    (command, happened)
}

async fn run(
    target: Target,
    command: String,
    mut output: impl Output,
    exit: Arc<OnceLock<Exit>>,
    mut stop: watch::Receiver<bool>,
    asker: Asker,
) -> Result<(), Error> {
    let mut link = tokio::select! {
        link = Link::open(target, &asker, WINDOW_BYTES) => link?,
        () = wanted(&mut stop) => return Err(Error::Cancelled),
    };
    let result = async {
        let channel = link.handle.channel_open_session().await?;
        let (mut reader, writer) = channel.split();
        writer.exec(true, command).await?;
        // Nobody can type anything, so the command must not wait for that.
        writer.eof().await?;

        let mut asked = false;
        loop {
            let message = tokio::select! {
                message = reader.wait() => message,
                () = wanted(&mut stop), if !asked => {
                    asked = true;
                    let _ = writer.signal(Sig::TERM).await;
                    continue;
                }
            };
            match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    output.write(&data);
                    make_way().await;
                }
                Some(ChannelMsg::Success) => {
                    let _ = asker.events.send(Event::Connected).await;
                }
                Some(ChannelMsg::Failure) => return Err(Error::NoCommand),
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    let _ = exit.set(Exit::Status(exit_status));
                }
                Some(ChannelMsg::ExitSignal { signal_name, .. }) => {
                    let _ = exit.set(Exit::Signal(name(signal_name)));
                }
                Some(ChannelMsg::Close) => {
                    exit.get_or_init(|| Exit::Unknown);
                    return Ok(());
                }
                None if exit.get().is_some() => return Ok(()),
                None => return Err(Error::Lost),
                Some(_) => {}
            }
        }
    }
    .await;

    match result {
        Ok(()) => Ok(()),
        Err(error) => Err(link.explain(error).await),
    }
}

async fn wanted(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

fn name(signal: Sig) -> String {
    const LONGEST: usize = 32;
    match signal {
        Sig::Custom(name) => printable(&name).chars().take(LONGEST).collect(),
        known => format!("{known:?}"),
    }
}
