//! When to connect again by itself after a connection was lost.

use std::time::{Duration, Instant};

use gpui_kit::Task;
use plainshell_ssh::Error;

use crate::connection::Connection;

/// How long to wait before each try, in seconds. The last one repeats.
const WAITS: [u64; 5] = [1, 2, 5, 10, 30];

/// A connection that lasts this long starts the waits over.
const LASTING: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Retry {
    /// Whether it goes on until the server is back.
    pub trying: bool,
    pub waiting: Option<Task<()>>,
    tries: usize,
    live_since: Option<Instant>,
}

impl Retry {
    /// Looks at the connection's new state, and says how long to wait if it should be tried again.
    pub fn after(&mut self, connection: &Connection, now: Instant) -> Option<Duration> {
        if connection.is_live() {
            self.live_since = Some(now);
        }
        if connection.needs_answer() {
            self.trying = false;
        }
        let result = connection.result()?;
        let lived = self.live_since.take().map(|since| now - since);
        if !self.trying || lived.is_some_and(|time| time >= LASTING) {
            self.tries = 0;
        }
        self.trying = match result {
            Err(Error::Lost) => self.trying || lived.is_some(),
            // What a server that is starting, or a network that is coming back, can answer.
            Err(
                Error::NotFound(_)
                | Error::Refused(_)
                | Error::Unreachable
                | Error::TimedOut
                | Error::NotSsh,
            ) => self.trying,
            _ => false,
        };
        let wait = WAITS[self.tries.min(WAITS.len() - 1)];
        self.tries += 1;
        self.trying.then(|| Duration::from_secs(wait))
    }
}
