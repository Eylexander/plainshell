//! An interactive shell on a server.

use std::{sync::LazyLock, time::Duration};

use async_channel::{Receiver, Sender};
use russh::{ChannelMsg, ChannelWriteHalf, client::Msg};
use tokio::{
    runtime::{Builder, Runtime},
    sync::watch,
    time::{sleep_until, timeout},
};

use crate::{
    Error, Event, Output, SignIn, Target,
    auth::Auth,
    connect::{Asker, Notes, Stop, connect},
};

/// Connections run on their own threads, away from the interface.
static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("ssh")
        .enable_all()
        .build()
        .expect("the system can start threads")
});

/// A server can ask for replies faster than it reads them.
const MAX_WAITING_REPLIES: usize = 1024;

enum Input {
    Data(Vec<u8>),
    Resize(u16, u16),
}

/// A running or starting shell. Dropping it ends the connection.
pub struct Shell {
    input: Sender<Input>,
    _running: watch::Sender<()>,
}

impl Shell {
    /// Sends what the user typed or pasted.
    pub fn send(&self, bytes: Vec<u8>) {
        let _ = self.input.try_send(Input::Data(bytes));
    }

    /// The part that answers the server's own questions, which can be given to other threads.
    pub fn replier(&self) -> Replier {
        Replier(self.input.clone())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.input.try_send(Input::Resize(cols, rows));
    }
}

#[derive(Clone)]
pub struct Replier(Sender<Input>);

impl Replier {
    /// Sends an automatic answer, unless the server is not reading them.
    pub fn send(&self, bytes: Vec<u8>) {
        if self.0.len() < MAX_WAITING_REPLIES {
            let _ = self.0.try_send(Input::Data(bytes));
        }
    }
}

/// Starts connecting. Returns immediately; what happens arrives as events.
///
/// `output` is given the part that sends automatic replies, because it needs one to exist.
pub fn open_shell<O: Output>(
    target: Target,
    cols: u16,
    rows: u16,
    output: impl FnOnce(Replier) -> O,
) -> (Shell, Receiver<Event>) {
    let (input, received) = async_channel::unbounded();
    let (events, happened) = async_channel::unbounded();
    let (running, wanted) = Stop::new();
    let shell = Shell {
        input,
        _running: running,
    };
    let output = output(shell.replier());

    RUNTIME.spawn(async move {
        // Dropped when this task ends for any reason, which stops everything it started.
        let (_guard, stop) = Stop::new();
        let asker = Asker {
            events: events.clone(),
            stop,
        };
        let running = run(target, (cols, rows), output, received, &asker);
        tokio::select! {
            result = running => { let _ = events.send(Event::Ended(result)).await; }
            () = wanted.stopped() => {}
        }
    });
    (shell, happened)
}

async fn run(
    mut target: Target,
    (cols, rows): (u16, u16),
    mut output: impl Output,
    input: Receiver<Input>,
    asker: &Asker,
) -> Result<(), Error> {
    let notes = Notes::default();
    let mut handle = connect(&target, asker, notes.clone()).await?;
    let how = std::mem::replace(&mut target.sign_in, SignIn::Interactive);
    let result = async {
        Auth {
            handle: &mut handle,
            username: &target.username,
            asker,
        }
        .sign_in(how)
        .await?;

        let banner = notes.take_banner();
        if !banner.is_empty() {
            output.write(banner.replace('\n', "\r\n").as_bytes());
        }

        let channel = handle.channel_open_session().await?;
        channel
            .request_pty(true, "xterm-256color", cols.into(), rows.into(), 0, 0, &[])
            .await?;
        // Servers may ignore this. It tells programs that they can use any colour.
        channel.set_env(false, "COLORTERM", "truecolor").await?;
        channel.request_shell(true).await?;
        let (mut reader, writer) = channel.split();
        let writing = write_all(input, writer);
        tokio::pin!(writing);

        let mut confirmed = 0;
        let mut finished = false;
        loop {
            let deadline = output.deadline();
            let message = tokio::select! {
                message = reader.wait() => message,
                () = &mut writing => return Err(Error::Lost),
                () = async { sleep_until(deadline.unwrap_or_else(std::time::Instant::now).into()).await },
                    if deadline.is_some() =>
                {
                    output.flush();
                    continue;
                }
            };
            match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    output.write(&data);
                }
                // The first two answers are about the terminal and the shell.
                Some(ChannelMsg::Success) => {
                    confirmed += 1;
                    if confirmed == 2 {
                        let _ = asker.events.send(Event::Connected).await;
                    }
                }
                Some(ChannelMsg::Failure) => return Err(Error::NoShell),
                Some(ChannelMsg::ExitStatus { .. } | ChannelMsg::ExitSignal { .. }) => {
                    finished = true;
                }
                Some(ChannelMsg::Close) => return Ok(()),
                None if finished => return Ok(()),
                None => return Err(Error::Lost),
                Some(_) => {}
            }
        }
    }
    .await;

    if result == Err(Error::Lost) {
        // The reason the server gave arrives just after the connection closes.
        let _ = timeout(Duration::from_millis(500), &mut handle).await;
        if let Some(message) = notes.goodbye() {
            return Err(Error::ClosedByServer(message));
        }
    }
    result
}

/// Ends when the connection does.
async fn write_all(input: Receiver<Input>, writer: ChannelWriteHalf<Msg>) {
    while let Ok(message) = input.recv().await {
        let sent = match message {
            Input::Data(bytes) => writer.data_bytes(bytes).await,
            Input::Resize(cols, rows) => writer.window_change(cols.into(), rows.into(), 0, 0).await,
        };
        if sent.is_err() {
            break;
        }
    }
    // Output that is still waiting must be read before the connection counts as lost.
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_replies_stay_bounded_but_typing_is_kept() {
        let (input, received) = async_channel::unbounded();
        let shell = Shell {
            input,
            _running: watch::channel(()).0,
        };
        let replier = shell.replier();
        for _ in 0..10 * MAX_WAITING_REPLIES {
            replier.send(vec![0; 8]);
        }
        assert_eq!(received.len(), MAX_WAITING_REPLIES);
        shell.send(b"typed".to_vec());
        assert_eq!(received.len(), MAX_WAITING_REPLIES + 1);
    }
}
