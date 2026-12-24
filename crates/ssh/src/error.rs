use crate::{Identity, keys::KeyError};

/// Why a connection failed or ended. Messages are shown to the user as they are.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("Could not find \u{201c}{0}\u{201d}. Check the address and your network connection.")]
    NotFound(String),
    #[error(
        "The server refused the connection on port {0}. Check the port, and that SSH is running."
    )]
    Refused(u16),
    #[error("The server cannot be reached. Check the address and your network connection.")]
    Unreachable,
    #[error("The server did not answer in time.")]
    TimedOut,
    #[error("This is not an SSH server, or it is turning connections away right now.")]
    NotSsh,
    #[error(
        "The server only supports outdated or unknown encryption, so no safe connection is possible."
    )]
    NothingInCommon,
    #[error("The server's identity has changed.")]
    ServerChanged { saved: Identity, offered: Identity },
    #[error("The saved key cannot be used. {0}")]
    Key(#[from] KeyError),
    #[error("The server did not accept the {0}.")]
    Rejected(&'static str),
    #[error("This server does not accept a {wanted}. It accepts: {offered}.")]
    MethodRefused {
        wanted: &'static str,
        offered: String,
    },
    #[error("The server did not open a terminal.")]
    NoShell,
    #[error("The server did not run the command.")]
    NoCommand,
    #[error("The server does not offer file transfer.")]
    NoFiles,
    #[error("The connection was lost.")]
    Lost,
    #[error("The server closed the connection: {0}")]
    ClosedByServer(String),
    #[error("Connecting was cancelled.")]
    Cancelled,
    #[error("The connection failed: {0}")]
    Protocol(String),
}

impl From<russh::Error> for Error {
    fn from(error: russh::Error) -> Self {
        use russh::Error as E;
        match error {
            E::Disconnect
            | E::HUP
            | E::IO(_)
            | E::SendError
            | E::RecvError
            | E::ConnectionTimeout
            | E::KeepaliveTimeout
            | E::InactivityTimeout => Self::Lost,
            E::Version => Self::NotSsh,
            E::NoCommonAlgo { .. } => Self::NothingInCommon,
            other => Self::Protocol(other.to_string()),
        }
    }
}
