//! SSH connections: sign-in, server identity, shells, file transfer and commands.

mod auth;
mod connect;
mod error;
pub mod keys;
mod shell;

pub use connect::{DEFAULT_TIMEOUT, Event, Identity, Output, Prompt, Reply, SignIn, Target};
pub use error::Error;
pub use shell::{Replier, Shell, open_shell};
pub use zeroize::Zeroizing;
