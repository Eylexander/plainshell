//! Browsing a server's files.

use std::{
    fmt,
    pin::Pin,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

use async_channel::Receiver;
use russh::{ChannelMsg, client::Handle};
use russh_sftp::{
    client::{Config, SftpSession, error::Error as SftpError},
    protocol::{FileAttributes, FileType, SftpString, StatusCode},
};
use tokio::{
    sync::{Notify, watch},
    task::JoinSet,
};

use super::{Entry, FileError, Kind, shown};
use crate::{
    Error, Event, Target,
    connect::{Asker, Client, Link, RUNTIME, supervise},
};

/// Large enough to keep a fast connection with long delays busy.
const WINDOW_BYTES: u32 = 4 * 1024 * 1024;
/// How long one request may take. Slow disks and slow links both count.
const REQUEST_SECONDS: u64 = 60;

/// Where something is on a server. Servers do not promise that names are readable text.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RemotePath(pub(super) SftpString);

impl RemotePath {
    pub fn root() -> Self {
        Self("/".into())
    }

    /// What someone typed, where `~` is the home folder. [`Files::resolve`] completes it.
    pub fn typed(text: &str) -> Self {
        let text = text.trim();
        let text = match text.strip_prefix('~') {
            Some("") => "",
            Some(rest) if rest.starts_with('/') => rest.trim_start_matches('/'),
            _ => text,
        };
        Self(if text.is_empty() { "." } else { text }.into())
    }

    /// Something in this folder. The name must have passed [`usable_name`].
    pub fn join(&self, name: &str) -> Self {
        self.child(name.as_bytes())
    }

    pub(super) fn child(&self, name: &[u8]) -> Self {
        Self(self.0.join(name))
    }

    /// The folder this is in, or `None` at the top.
    pub fn parent(&self) -> Option<Self> {
        let path = self.trimmed();
        if path.is_empty() {
            return None;
        }
        Some(match path.iter().rposition(|b| *b == b'/') {
            Some(0) | None => Self::root(),
            Some(at) => Self(path[..at].into()),
        })
    }

    /// The last part, safe to show.
    pub fn name(&self) -> String {
        shown(&String::from_utf8_lossy(self.name_bytes()))
    }

    pub(super) fn name_bytes(&self) -> &[u8] {
        let path = self.trimmed();
        path.rsplit(|b| *b == b'/').next().unwrap_or(path)
    }

    fn trimmed(&self) -> &[u8] {
        let path = self.0.as_bytes();
        let end = path.iter().rposition(|b| *b != b'/').map_or(0, |at| at + 1);
        &path[..end]
    }
}

impl fmt::Display for RemotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&shown(&self.0.to_string_lossy()))
    }
}

impl fmt::Debug for RemotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Whether something on a server can have this name.
fn usable_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0'])
}

pub(super) struct Remote {
    browse: Arc<SftpSession>,
    /// A channel of its own, so that a transfer does not hold up browsing.
    pub(super) transfer: Arc<SftpSession>,
    home: RemotePath,
    broken: Arc<Notify>,
}

/// Something the server was asked. It can be awaited anywhere, and is done even if it is not.
pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T, FileError>> + Send>>;

/// A server's files. This is a cheap clone; the connection ends when the last one is dropped.
#[derive(Clone)]
pub struct Files {
    pub(super) remote: Arc<OnceLock<Remote>>,
    /// How many transfers are running or cleaning up.
    pub(super) copying: Arc<watch::Sender<usize>>,
    _running: Arc<watch::Sender<()>>,
}

/// Starts connecting. Returns immediately; what happens arrives as events. Everything on
/// [`Files`] fails with [`FileError::Lost`] until [`Event::Connected`].
pub fn open_files(target: Target) -> (Files, Receiver<Event>) {
    let (events, happened) = async_channel::unbounded();
    let remote = Arc::new(OnceLock::new());
    let running = supervise(events, |asker| run(target, remote.clone(), asker));
    let files = Files {
        remote,
        copying: Arc::new(watch::channel(0).0),
        _running: Arc::new(running),
    };
    (files, happened)
}

async fn run(target: Target, slot: Arc<OnceLock<Remote>>, asker: Asker) -> Result<(), Error> {
    let mut link = Link::open(target, &asker, WINDOW_BYTES).await?;
    let browse = match start_sftp(&link.handle).await {
        Ok(browse) => Arc::new(browse),
        Err(error) => return Err(link.explain(error).await),
    };
    // Some servers allow only one channel. Then both kinds of work share it.
    let transfer = match start_sftp(&link.handle).await {
        Ok(transfer) => Arc::new(transfer),
        Err(_) => browse.clone(),
    };
    let home = browse.canonicalize(".").await;
    let broken = Arc::new(Notify::new());
    let _ = slot.set(Remote {
        browse,
        transfer,
        home: home.map_or_else(|_| RemotePath::root(), RemotePath),
        broken: broken.clone(),
    });
    let _ = asker.events.send(Event::Connected).await;

    tokio::select! {
        _ = &mut link.handle => Err(link.goodbye().unwrap_or(Error::Lost)),
        () = broken.notified() => Err(link.explain(Error::Lost).await),
    }
}

async fn start_sftp(handle: &Handle<Client>) -> Result<SftpSession, Error> {
    let mut channel = handle.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => break,
            Some(ChannelMsg::Failure | ChannelMsg::Close) => return Err(Error::NoFiles),
            Some(_) => {}
            None => return Err(Error::Lost),
        }
    }
    let config = Config {
        request_timeout_secs: REQUEST_SECONDS,
        ..Default::default()
    };
    let started = SftpSession::new_with_config(channel.into_stream(), config).await;
    started.map_err(|_| Error::NoFiles)
}

impl Files {
    /// The folder to start in. Known once connected.
    pub fn home(&self) -> RemotePath {
        let remote = self.remote.get();
        remote.map_or_else(RemotePath::root, |r| r.home.clone())
    }

    /// Waits until every transfer has ended, including those that were cancelled and still have to
    /// remove what they left.
    pub fn idle(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut copying = self.copying.subscribe();
        async move {
            let _ = copying.wait_for(|copying| *copying == 0).await;
        }
    }

    fn work<T, F>(&self, job: impl FnOnce(Arc<SftpSession>) -> F) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, FileError>> + Send + 'static,
    {
        let task = self.remote.get().map(|remote| {
            let job = job(remote.browse.clone());
            let broken = remote.broken.clone();
            RUNTIME.spawn(async move {
                let result = job.await;
                if matches!(result, Err(FileError::Lost)) {
                    broken.notify_one();
                }
                result
            })
        });
        Box::pin(async move {
            match task {
                Some(task) => task.await.unwrap_or(Err(FileError::Lost)),
                None => Err(FileError::Lost),
            }
        })
    }

    /// The full path of something, without links or `..` in it.
    pub fn resolve(&self, path: RemotePath) -> Answer<RemotePath> {
        self.work(|sftp| async move { Ok(RemotePath(sftp.canonicalize(path.0).await?)) })
    }

    /// What is in a folder, in no particular order.
    pub fn list(&self, folder: RemotePath) -> Answer<Vec<Entry<RemotePath>>> {
        self.work(|sftp| list(sftp, folder))
    }

    /// Which of these exist, links to nothing included.
    pub fn existing(&self, paths: Vec<RemotePath>) -> Answer<Vec<RemotePath>> {
        self.work(|sftp| async move {
            let mut found = vec![];
            for path in paths {
                if exists(&sftp, &path).await? {
                    found.push(path);
                }
            }
            Ok(found)
        })
    }

    pub fn create_folder(&self, folder: &RemotePath, name: &str) -> Answer<()> {
        let to = usable_name(name).then(|| folder.join(name));
        self.work(|sftp| async move {
            let to = to.ok_or(FileError::BadName)?;
            if exists(&sftp, &to).await? {
                return Err(FileError::Exists);
            }
            Ok(sftp.create_dir(to.0).await?)
        })
    }

    pub fn rename(&self, path: RemotePath, name: &str) -> Answer<()> {
        let folder = path.parent().filter(|_| usable_name(name));
        let to = folder.map(|folder| folder.join(name));
        self.work(|sftp| async move {
            let to = to.ok_or(FileError::BadName)?;
            if to == path {
                return Ok(());
            }
            if exists(&sftp, &to).await? {
                return Err(FileError::Exists);
            }
            Ok(sftp.rename(path.0, to.0).await?)
        })
    }

    /// Deletes a file, or a folder with everything in it. Links are never followed.
    pub fn delete(&self, path: RemotePath) -> Answer<()> {
        self.work(|sftp| async move {
            if !sftp.symlink_metadata(path.0.clone()).await?.is_dir() {
                return Ok(sftp.remove_file(path.0).await?);
            }
            // Folders come before what is in them, so going backwards empties them first.
            let mut folders = vec![path.0];
            let mut at = 0;
            while let Some(folder) = folders.get(at).cloned() {
                for entry in sftp.read_dir(folder.clone()).await? {
                    if entry.file_name().contains(&b'/') {
                        return Err(FileError::BadName);
                    }
                    let path = folder.join(entry.file_name());
                    if attributes(&sftp, &path, entry.metadata()).await?.is_dir() {
                        folders.push(path);
                    } else {
                        sftp.remove_file(path).await?;
                    }
                }
                at += 1;
            }
            for folder in folders.into_iter().rev() {
                sftp.remove_dir(folder).await?;
            }
            Ok(())
        })
    }
}

/// The attributes that came with a listing, or if the server left out the kind, asked for again.
pub(super) async fn attributes(
    sftp: &SftpSession,
    path: &SftpString,
    listed: FileAttributes,
) -> Result<FileAttributes, FileError> {
    if listed.permissions.is_some() {
        Ok(listed)
    } else {
        Ok(sftp.symlink_metadata(path.clone()).await?)
    }
}

pub(super) async fn exists(sftp: &SftpSession, path: &RemotePath) -> Result<bool, FileError> {
    match sftp.symlink_metadata(path.0.clone()).await {
        Ok(_) => Ok(true),
        Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(false),
        Err(error) => Err(error.into()),
    }
}

async fn list(
    sftp: Arc<SftpSession>,
    folder: RemotePath,
) -> Result<Vec<Entry<RemotePath>>, FileError> {
    let mut entries = vec![];
    // Where links lead is asked all at once, since each answer takes a round trip.
    let mut links = JoinSet::new();
    for listed in sftp.read_dir(folder.0.clone()).await? {
        let path = folder.child(listed.file_name().as_bytes());
        let attributes = attributes(&sftp, &path.0, listed.metadata()).await?;
        if attributes.is_symlink() {
            let (sftp, ix, path) = (sftp.clone(), entries.len(), path.0.clone());
            links.spawn(async move { (ix, sftp.metadata(path).await) });
        }
        let mut entry = entry(path, &attributes);
        // Only a server that is up to something lists a path as a name.
        if listed.file_name().contains(&b'/') {
            entry.name = shown(&listed.file_name().to_string_lossy());
            entry.kind = Kind::Other;
        }
        entries.push(entry);
    }
    while let Some(answer) = links.join_next().await {
        let Ok((ix, target)) = answer else { continue };
        // A link to nothing stays what it is.
        if let Ok(target) = target {
            let link = &mut entries[ix];
            let path = link.path.clone();
            let mut target = entry(path, &target);
            if target.kind == Kind::Folder {
                target.kind = Kind::FolderLink;
            }
            *link = target;
        }
    }
    Ok(entries)
}

fn entry(path: RemotePath, attributes: &FileAttributes) -> Entry<RemotePath> {
    let kind = match attributes.file_type() {
        FileType::Dir => Kind::Folder,
        FileType::File => Kind::File,
        FileType::Symlink | FileType::Other => Kind::Other,
    };
    let since = |seconds: u32| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.into());
    Entry {
        name: path.name(),
        hidden: path.name_bytes().starts_with(b"."),
        kind,
        size: attributes.size.filter(|_| kind == Kind::File),
        modified: attributes.mtime.map(since),
        path,
    }
}
