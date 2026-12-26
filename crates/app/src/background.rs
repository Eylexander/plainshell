//! Threads for what blocks for long.

use std::thread;

use async_channel::{Receiver, Sender};

/// Runs something that reports back several times.
pub fn in_background<T: Send + 'static>(
    work: impl FnOnce(Sender<T>) + Send + 'static,
) -> Receiver<T> {
    let (sender, receiver) = async_channel::unbounded();
    thread::spawn(move || work(sender));
    receiver
}

/// Runs something and gives its result. `None` if it panicked.
pub async fn ask<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let answer = in_background(move |answer| {
        // Nobody may be waiting any more.
        let _ = answer.send_blocking(work());
    });
    answer.recv().await.ok()
}
