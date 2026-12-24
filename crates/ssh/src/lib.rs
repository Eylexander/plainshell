//! SSH connections: sign-in, server identity, shells, file transfer and commands.

mod auth;
mod command;
mod connect;
mod error;
pub mod files;
pub mod keys;
mod shell;

pub use command::{Command, Exit, run_command};
pub use connect::{DEFAULT_TIMEOUT, Event, Identity, Output, Prompt, Reply, SignIn, Target};
pub use error::Error;
pub use files::{Files, open_files};
pub use shell::{Replier, Shell, open_shell};
pub use zeroize::Zeroizing;
