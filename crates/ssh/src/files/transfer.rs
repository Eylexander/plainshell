//! Copying files and folders between this computer and a server.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use russh_sftp::{
    client::{SftpSession, fs::File as RemoteFile},
    protocol::{FileAttributes, OpenFlags, SftpString},
};
use tempfile::NamedTempFile;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{oneshot, watch},
    task::spawn_blocking,
    time::timeout,
};

use super::{
    FileError, Files, RemotePath,
    local::{self, IGNORES_CASE, place_for},
    remote::{attributes, exists},
    shown,
};
use crate::connect::{RUNTIME, Stop};

const CHUNK_BYTES: usize = 256 * 1024;
/// How long to wait for the server to remove an unfinished file.
const CLEANUP: Duration = Duration::from_secs(5);

/// A file or folder to copy, and the full path it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copy {
    Upload { from: PathBuf, to: RemotePath },
    Download { from: RemotePath, to: PathBuf },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub bytes: u64,
    /// Zero until everything has been counted.
    pub total_bytes: u64,
    pub files: usize,
    pub total_files: usize,
}

/// Something in a folder that was left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The path below the copied folder.
    pub name: String,
    pub reason: String,
}

/// What has been copied already, so that trying again only copies the rest.
#[derive(Clone, Debug, Default)]
pub struct Arrived(Arc<Mutex<HashSet<PathBuf>>>);

impl Arrived {
    fn contains(&self, path: &Path) -> bool {
        self.lock().contains(path)
    }
    fn insert(&self, path: PathBuf) {
        self.lock().insert(path);
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A copy in progress. Dropping it cancels, and removes the file that is not finished.
pub struct Transfer {
    progress: watch::Receiver<Progress>,
    result: oneshot::Receiver<Result<Vec<Problem>, FileError>>,
    _running: watch::Sender<()>,
}

impl Transfer {
    /// Waits for news. `None` means that it is over.
    pub async fn next(&mut self) -> Option<Progress> {
        self.progress.changed().await.ok()?;
        Some(*self.progress.borrow_and_update())
    }

    /// Waits for the end. The parts of a folder that failed are listed, and the rest was copied.
    pub async fn finish(self) -> Result<Vec<Problem>, FileError> {
        self.result.await.unwrap_or(Err(FileError::Lost))
    }
}

impl Files {
    /// Starts copying. Without `replace`, anything that exists already is an error.
    pub fn transfer(&self, copy: Copy, replace: bool, arrived: Arrived) -> Transfer {
        let (running, stop) = Stop::new();
        let (sender, progress) = watch::channel(Progress::default());
        let (done, result) = oneshot::channel();
        let files = self.clone();
        let counted = Counted::new(self.copying.clone());
        RUNTIME.spawn(async move {
            let _counted = counted;
            // All of it, not only the parts used below. This keeps the connection open until
            // everything is cleaned up.
            let files = files;
            let Some(remote) = files.remote.get() else {
                let _ = done.send(Err(FileError::Lost));
                return;
            };
            let job = Job {
                sftp: remote.transfer.clone(),
                replace,
                arrived,
                progress: sender,
                unfinished: Mutex::default(),
            };
            let result = tokio::select! {
                result = job.run(copy) => Some(result),
                () = stop.stopped() => None,
            };
            job.clean_up().await;
            drop(job);
            if let Some(result) = result {
                let _ = done.send(result);
            }
        });
        Transfer {
            progress,
            result,
            _running: running,
        }
    }
}

/// Counts as a transfer for as long as it exists.
struct Counted(Arc<watch::Sender<usize>>);

impl Counted {
    fn new(copying: Arc<watch::Sender<usize>>) -> Self {
        copying.send_modify(|copying| *copying += 1);
        Self(copying)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.send_modify(|copying| *copying -= 1);
    }
}

struct Job {
    sftp: Arc<SftpSession>,
    replace: bool,
    arrived: Arrived,
    progress: watch::Sender<Progress>,
    /// The temporary file on the server, while there is one.
    unfinished: Mutex<Option<SftpString>>,
}

/// One file or folder to copy. Folders come before what is in them.
struct Step<F, T> {
    from: F,
    to: T,
    name: String,
    /// The number of bytes, or `None` for a folder.
    size: Option<u64>,
    /// The position of the folder it is in.
    folder: Option<usize>,
}

struct Plan<F, T> {
    steps: Vec<Step<F, T>>,
    problems: Vec<Problem>,
}

/// One direction of copying.
trait Way: Sync {
    type From: Send + Sync;
    type To: Send + Sync;

    /// The path on this computer, which identifies a file for [`Arrived`].
    fn local<'a>(from: &'a Self::From, to: &'a Self::To) -> &'a Path;
    fn exists(&self, to: &Self::To) -> impl Future<Output = Result<bool, FileError>> + Send;
    /// Does nothing if the folder exists.
    fn folder(&self, to: &Self::To) -> impl Future<Output = Result<(), FileError>> + Send;
    fn file(
        &self,
        from: &Self::From,
        to: &Self::To,
    ) -> impl Future<Output = Result<(), FileError>> + Send;
}

impl Job {
    async fn run(&self, copy: Copy) -> Result<Vec<Problem>, FileError> {
        match copy {
            Copy::Upload { from, to } => {
                let plan = spawn_blocking(|| plan_upload(from, to)).await;
                let plan = plan.map_err(|_| FileError::other(""))??;
                self.follow(&Upload(self), plan).await
            }
            Copy::Download { from, to } => {
                let plan = self.plan_download(from, to).await?;
                self.follow(&Download(self), plan).await
            }
        }
    }

    async fn follow<W: Way>(
        &self,
        way: &W,
        plan: Plan<W::From, W::To>,
    ) -> Result<Vec<Problem>, FileError> {
        let Plan {
            steps,
            mut problems,
        } = plan;
        let sizes = steps.iter().filter_map(|s| s.size);
        self.progress.send_replace(Progress {
            total_bytes: sizes.clone().sum(),
            total_files: sizes.count(),
            ..Default::default()
        });

        let mut missing = vec![false; steps.len()];
        let mut bytes = 0;
        for (ix, step) in steps.iter().enumerate() {
            if step.folder.is_some_and(|folder| missing[folder]) {
                missing[ix] = true;
                continue;
            }
            let key = W::local(&step.from, &step.to);
            let result = match step.size {
                _ if self.arrived.contains(key) => Ok(()),
                None if step.folder.is_none() && !self.replace && way.exists(&step.to).await? => {
                    return Err(FileError::Exists);
                }
                None => way.folder(&step.to).await,
                Some(_) => way.file(&step.from, &step.to).await,
            };
            if result.is_err() {
                self.clean_up().await;
            }
            match result {
                Ok(()) => self.arrived.insert(key.into()),
                // Without the folder or the file itself, nothing was copied at all.
                Err(error) if step.folder.is_none() || error.is_final() => return Err(error),
                Err(error) => {
                    missing[ix] = true;
                    problems.push(Problem {
                        name: step.name.clone(),
                        reason: error.to_string(),
                    });
                }
            }
            if let Some(size) = step.size {
                bytes += size;
                self.progress.send_modify(|p| {
                    p.bytes = bytes;
                    p.files += 1;
                });
            }
        }
        Ok(problems)
    }

    async fn plan_download(
        &self,
        from: RemotePath,
        to: PathBuf,
    ) -> Result<Plan<RemotePath, PathBuf>, FileError> {
        let found = self.sftp.metadata(from.0.clone()).await?;
        let size = match (found.is_dir(), found.is_regular()) {
            (true, _) => None,
            (_, true) => Some(found.len()),
            _ => return Err(FileError::Other(SPECIAL.into())),
        };
        let mut plan = Plan::new(from, to, size);
        // Where two names are the same file, the second must not replace the first.
        let mut taken = HashSet::new();
        let mut at = 0;
        while at < plan.steps.len() {
            let step = &plan.steps[at];
            if step.size.is_some() {
                at += 1;
                continue;
            }
            let (from, to, name) = (step.from.clone(), step.to.clone(), step.name.clone());
            let entries = match self.sftp.read_dir(from.0.clone()).await {
                Ok(entries) => entries,
                Err(error) => {
                    let error = FileError::from(error);
                    if at == 0 || error.is_final() {
                        return Err(error);
                    }
                    plan.leave_out(name, error.to_string());
                    at += 1;
                    continue;
                }
            };
            for entry in entries {
                let raw = entry.file_name();
                let name = below(&name, &shown(&raw.to_string_lossy()));
                let path = from.child(raw.as_bytes());
                let place = place_for(&to, &path).filter(|_| !raw.contains(&b'/'));
                let Some(place) = place else {
                    plan.leave_out(name, FileError::BadName.to_string());
                    continue;
                };
                if IGNORES_CASE && !taken.insert(place.to_string_lossy().to_lowercase()) {
                    plan.leave_out(name, "Its name differs only in upper and lower case.");
                    continue;
                }
                let own = attributes(&self.sftp, &path.0, entry.metadata()).await?;
                let found = if own.is_symlink() {
                    match self.sftp.metadata(path.0.clone()).await {
                        Ok(target) if target.is_dir() => {
                            plan.leave_out(name, LINKED_FOLDER);
                            continue;
                        }
                        Ok(target) => target,
                        Err(error) => {
                            plan.leave_out(name, FileError::from(error).to_string());
                            continue;
                        }
                    }
                } else {
                    own
                };
                let size = match (found.is_dir(), found.is_regular()) {
                    (true, _) => None,
                    (_, true) => Some(found.len()),
                    _ => {
                        plan.leave_out(name, SPECIAL);
                        continue;
                    }
                };
                plan.add(path, place, name, size, at);
            }
            at += 1;
        }
        Ok(plan)
    }

    /// Copies the contents, counting them as they pass.
    async fn pour(
        &self,
        from: &mut (impl AsyncRead + Unpin),
        to: &mut (impl AsyncWrite + Unpin),
    ) -> Result<(), FileError> {
        let mut buffer = vec![0; CHUNK_BYTES];
        loop {
            let read = from.read(&mut buffer).await?;
            if read == 0 {
                return Ok(());
            }
            to.write_all(&buffer[..read]).await?;
            self.progress.send_modify(|p| p.bytes += read as u64);
        }
    }

    fn set_unfinished(&self, path: Option<SftpString>) -> Option<SftpString> {
        let mut unfinished = self
            .unfinished
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut unfinished, path)
    }

    async fn clean_up(&self) {
        if let Some(path) = self.set_unfinished(None) {
            let _ = timeout(CLEANUP, self.sftp.remove_file(path)).await;
        }
    }
}

const LINKED_FOLDER: &str = "Links to folders are not copied.";
const SPECIAL: &str = "This is not a regular file.";

impl<F, T> Plan<F, T> {
    fn new(from: F, to: T, size: Option<u64>) -> Self {
        let first = Step {
            from,
            to,
            name: String::new(),
            size,
            folder: None,
        };
        Self {
            steps: vec![first],
            problems: vec![],
        }
    }

    fn add(&mut self, from: F, to: T, name: String, size: Option<u64>, folder: usize) {
        self.steps.push(Step {
            from,
            to,
            name,
            size,
            folder: Some(folder),
        });
    }

    fn leave_out(&mut self, name: String, reason: impl Into<String>) {
        self.problems.push(Problem {
            name,
            reason: reason.into(),
        });
    }
}

fn below(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.into()
    } else {
        format!("{folder}/{name}")
    }
}

fn plan_upload(from: PathBuf, to: RemotePath) -> Result<Plan<PathBuf, RemotePath>, FileError> {
    let size_of = |file: &fs::Metadata| match (file.is_dir(), file.is_file()) {
        (true, _) => Ok(None),
        (_, true) => Ok(Some(file.len())),
        _ => Err(FileError::Other(SPECIAL.into())),
    };
    let size = size_of(&fs::metadata(&from)?)?;
    let mut plan = Plan::new(from, to, size);
    let mut at = 0;
    while at < plan.steps.len() {
        let step = &plan.steps[at];
        if step.size.is_some() {
            at += 1;
            continue;
        }
        let (to, folder) = (step.to.clone(), step.name.clone());
        let entries = match fs::read_dir(&step.from) {
            Ok(entries) => entries,
            Err(error) if at == 0 => return Err(error.into()),
            Err(error) => {
                plan.leave_out(folder, FileError::from(error).to_string());
                at += 1;
                continue;
            }
        };
        for entry in entries {
            let entry = entry?;
            let raw = entry.file_name();
            let name = below(&folder, &shown(&raw.to_string_lossy()));
            let Some(place) = remote_name(&raw).map(|raw| to.child(raw)) else {
                plan.leave_out(name, FileError::BadName.to_string());
                continue;
            };
            let linked = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            let size = match fs::metadata(entry.path()) {
                Ok(found) if linked && found.is_dir() => {
                    Err(FileError::Other(LINKED_FOLDER.into()))
                }
                Ok(found) => size_of(&found),
                Err(error) => Err(error.into()),
            };
            match size {
                Ok(size) => plan.add(entry.path(), place, name, size, at),
                Err(error) => plan.leave_out(name, error.to_string()),
            }
        }
        at += 1;
    }
    Ok(plan)
}

#[cfg(unix)]
fn remote_name(name: &std::ffi::OsStr) -> Option<&[u8]> {
    Some(std::os::unix::ffi::OsStrExt::as_bytes(name))
}

#[cfg(not(unix))]
fn remote_name(name: &std::ffi::OsStr) -> Option<&[u8]> {
    name.to_str().map(str::as_bytes)
}

/// A name that is short enough for every server and that nothing else uses.
fn temporary_name() -> Result<String, FileError> {
    let random = getrandom::u64().map_err(|e| FileError::other(&e.to_string()))?;
    Ok(format!(".plainshell-{random:016x}.part"))
}

struct Upload<'a>(&'a Job);

impl Way for Upload<'_> {
    type From = PathBuf;
    type To = RemotePath;

    fn local<'a>(from: &'a PathBuf, _: &'a RemotePath) -> &'a Path {
        from
    }

    async fn exists(&self, to: &RemotePath) -> Result<bool, FileError> {
        exists(&self.0.sftp, to).await
    }

    async fn folder(&self, to: &RemotePath) -> Result<(), FileError> {
        let sftp = &self.0.sftp;
        match sftp.create_dir(to.0.clone()).await {
            Ok(()) => Ok(()),
            // Servers do not say that this is why it failed.
            Err(error) => match sftp.metadata(to.0.clone()).await {
                Ok(found) if found.is_dir() => Ok(()),
                Ok(_) => Err(FileError::Exists),
                Err(_) => Err(error.into()),
            },
        }
    }

    async fn file(&self, from: &PathBuf, to: &RemotePath) -> Result<(), FileError> {
        let Self(job) = self;
        let sftp = &job.sftp;
        let mut to = to.clone();
        let mut old = None;
        if exists(sftp, &to).await? {
            if !job.replace {
                return Err(FileError::Exists);
            }
            // A link stays a link, and what it leads to is replaced.
            if sftp.symlink_metadata(to.0.clone()).await?.is_symlink() {
                to = RemotePath(sftp.canonicalize(to.0).await?);
            }
            if let Ok(found) = sftp.metadata(to.0.clone()).await {
                if found.is_dir() {
                    return Err(FileError::Other("A folder with this name exists.".into()));
                }
                old = Some(found);
            }
        }
        let mode = old.as_ref().and_then(|old| old.permissions);

        let mut source = tokio::fs::File::open(from).await?;
        let folder = to.parent().unwrap_or_else(RemotePath::root);
        let temporary = folder.join(&temporary_name()?);
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE;
        job.set_unfinished(Some(temporary.0.clone()));
        let mut target = sftp
            .open_with_flags_and_attributes(temporary.0.clone(), flags, permissions(mode, 0o777))
            .await?;
        if let Some(old) = old {
            let same_owner = keep_owner(&target, &old).await;
            // The server may have left some out when creating the file. It never adds any, so
            // the worst that a refusal does is keep others from reading it. Running with the
            // rights of the owner only makes sense for the old owner.
            let bits = if same_owner { 0o7777 } else { 0o777 };
            let _ = target.set_metadata(permissions(mode, bits)).await;
        }
        job.pour(&mut source, &mut target).await?;
        target.close().await?;

        self.put_in_place(&temporary, &to).await?;
        job.set_unfinished(None);
        Ok(())
    }
}

fn permissions(mode: Option<u32>, bits: u32) -> FileAttributes {
    FileAttributes {
        permissions: mode.map(|mode| mode & bits),
        ..FileAttributes::empty()
    }
}

/// Gives a new file the user and the group of the one it replaces, as far as the server allows.
/// Returns whether both are the same now.
async fn keep_owner(new: &RemoteFile, old: &FileAttributes) -> bool {
    let Ok(now) = new.metadata().await else {
        return false;
    };
    let give = |user, group| {
        new.set_metadata(FileAttributes {
            uid: user,
            gid: group,
            ..FileAttributes::empty()
        })
    };
    if (now.uid, now.gid) == (old.uid, old.gid) {
        return true;
    }
    if give(old.uid, old.gid).await.is_ok() {
        return true;
    }
    // Only root can give files away, but everyone can use the groups they are in.
    now.gid != old.gid && give(now.uid, old.gid).await.is_ok() && now.uid == old.uid
}

impl Upload<'_> {
    async fn put_in_place(&self, from: &RemotePath, to: &RemotePath) -> Result<(), FileError> {
        let Self(job) = self;
        let sftp = &job.sftp;
        if !job.replace {
            return match sftp.rename(from.0.clone(), to.0.clone()).await {
                Ok(()) => Ok(()),
                Err(_) if exists(sftp, to).await? => Err(FileError::Exists),
                Err(error) => Err(error.into()),
            };
        }
        if sftp.posix_rename(from.0.clone(), to.0.clone()).await? {
            return Ok(());
        }
        // This server cannot replace a file in one step, so the old one is kept until the new
        // one is in place.
        if !exists(sftp, to).await? {
            return Ok(sftp.rename(from.0.clone(), to.0.clone()).await?);
        }
        let folder = to.parent().unwrap_or_else(RemotePath::root);
        let old = folder.join(&temporary_name()?);
        sftp.rename(to.0.clone(), old.0.clone()).await?;
        if let Err(error) = sftp.rename(from.0.clone(), to.0.clone()).await {
            let _ = sftp.rename(old.0, to.0.clone()).await;
            return Err(error.into());
        }
        let _ = sftp.remove_file(old.0).await;
        Ok(())
    }
}

struct Download<'a>(&'a Job);

impl Way for Download<'_> {
    type From = RemotePath;
    type To = PathBuf;

    fn local<'a>(_: &'a RemotePath, to: &'a PathBuf) -> &'a Path {
        to
    }

    async fn exists(&self, to: &PathBuf) -> Result<bool, FileError> {
        Ok(local::exists(to))
    }

    async fn folder(&self, to: &PathBuf) -> Result<(), FileError> {
        match tokio::fs::create_dir(to).await {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && to.is_dir() => Ok(()),
            result => Ok(result?),
        }
    }

    async fn file(&self, from: &RemotePath, to: &PathBuf) -> Result<(), FileError> {
        let Self(job) = self;
        let mut to = to.clone();
        if let Ok(old) = fs::symlink_metadata(&to) {
            if !job.replace {
                return Err(FileError::Exists);
            }
            // A link stays a link, and what it leads to is replaced.
            if old.is_symlink() {
                to = fs::canonicalize(to)?;
            }
            if to.is_dir() {
                return Err(FileError::Other("A folder with this name exists.".into()));
            }
        }
        let folder = to.parent().ok_or(FileError::NotFound)?;
        let mut source = job.sftp.open(from.0.clone()).await?;
        // Removes itself unless it is kept in the end.
        let temporary = temporary_file(folder)?;
        let mut target = tokio::fs::File::from_std(temporary.reopen()?);
        job.pour(&mut source, &mut target).await?;
        target.flush().await?;
        drop(target.into_std().await);
        let _ = source.close().await;

        let replace = job.replace;
        let kept = spawn_blocking(move || {
            let kept = if replace {
                temporary.persist(to)
            } else {
                temporary.persist_noclobber(to)
            };
            kept.map(drop).map_err(|e| FileError::from(e.error))
        });
        kept.await.unwrap_or_else(|_| Err(FileError::other("")))
    }
}

fn temporary_file(folder: &Path) -> io::Result<NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".plainshell-").suffix(".part");
    // Like any other new file, instead of readable by the owner only.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    builder.tempfile_in(folder)
}
