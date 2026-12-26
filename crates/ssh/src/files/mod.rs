//! Files on a server and on this computer, and copying between them.

pub mod local;
mod remote;
mod transfer;

use std::{io, time::SystemTime};

use russh_sftp::{client::error::Error as SftpError, protocol::StatusCode};

pub use remote::{Answer, Files, RemotePath, open_files};
pub use transfer::{Arrived, Copy, Problem, Progress, Transfer};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<P> {
    pub path: P,
    /// Safe to show. It can differ from the real name, which is part of `path`.
    pub name: String,
    pub kind: Kind,
    /// Only known for files.
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
}

impl<P> Entry<P> {
    /// Changes how the path is written, and nothing else.
    pub fn map<Q>(self, path: impl FnOnce(P) -> Q) -> Entry<Q> {
        Entry {
            path: path(self.path),
            name: self.name,
            kind: self.kind,
            size: self.size,
            modified: self.modified,
            hidden: self.hidden,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// Also a link to a file.
    File,
    /// A link to a folder.
    FolderLink,
    /// Neither, such as a device, a pipe or a link to nothing.
    Other,
}

impl Kind {
    /// Whether it can be opened to see what is in it.
    pub fn is_folder(self) -> bool {
        matches!(self, Self::Folder | Self::FolderLink)
    }
}

/// Why something could not be done with a file. Messages are shown to the user as they are.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileError {
    #[error("It does not exist.")]
    NotFound,
    #[error("Permission denied.")]
    Denied,
    #[error("Something with this name already exists.")]
    Exists,
    #[error("The connection was lost.")]
    Lost,
    #[error("The server did not answer in time.")]
    TimedOut,
    #[error("This name cannot be used here.")]
    BadName,
    #[error("The disk is full.")]
    Full,
    #[error("{0}")]
    Other(String),
}

impl FileError {
    fn other(text: &str) -> Self {
        let text: String = shown(text.trim());
        // What servers say when they have no reason to give.
        if text.is_empty() || text == "Failure" {
            Self::Other("The server refused, without giving a reason.".into())
        } else {
            Self::Other(text)
        }
    }

    /// Whether everything after this would fail as well.
    fn is_final(&self) -> bool {
        matches!(self, Self::Lost | Self::TimedOut | Self::Full)
    }
}

impl From<SftpError> for FileError {
    fn from(error: SftpError) -> Self {
        match error {
            SftpError::Status(status) => match status.status_code {
                StatusCode::NoSuchFile => Self::NotFound,
                StatusCode::PermissionDenied => Self::Denied,
                StatusCode::OpUnsupported => {
                    Self::Other("The server does not support this.".into())
                }
                StatusCode::NoConnection | StatusCode::ConnectionLost => Self::Lost,
                _ => Self::other(&status.error_message),
            },
            SftpError::Timeout => Self::TimedOut,
            SftpError::Limited(text) => Self::other(&text),
            // Requests end like this when the connection does.
            SftpError::IO(_) | SftpError::UnexpectedPacket | SftpError::UnexpectedBehavior(_) => {
                Self::Lost
            }
        }
    }
}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> Self {
        // Reading and writing a server's file wraps the real error.
        let sftp = error.get_ref().and_then(|e| e.downcast_ref::<SftpError>());
        if let Some(error) = sftp {
            return error.clone().into();
        }
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::AlreadyExists => Self::Exists,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Full,
            io::ErrorKind::InvalidFilename => Self::BadName,
            _ => Self::other(&error.to_string()),
        }
    }
}

/// A name without characters that could change how the text around it looks.
pub fn shown(name: &str) -> String {
    let disturbs = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    name.chars()
        .map(|c| if disturbs(c) { '\u{fffd}' } else { c })
        .collect()
}
