//! A file system in memory, served over SFTP. Paths are bytes, as on a real server.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    },
};

use russh_sftp::{
    protocol::{
        Attrs, Data, File, FileAttributes, FileMode, Handle, Name, OpenFlags, Packet, SftpHandle,
        SftpString, Status, StatusCode, Version,
    },
    server::Handler,
};
use tokio::sync::watch;

pub const HOME: &str = "/home/admin";
/// The user who signed in, and their group.
const USER: (u32, u32) = (1000, 1000);
const POSIX_RENAME: &str = "posix-rename@openssh.com";

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Folder,
    File(Vec<u8>),
    Link(Vec<u8>),
    Pipe,
}

#[derive(Clone)]
struct Item {
    node: Node,
    mode: u32,
    /// The user and the group.
    owner: (u32, u32),
}

pub struct Disk {
    items: Mutex<BTreeMap<Vec<u8>, Item>>,
    refused: Mutex<HashSet<Vec<u8>>>,
    /// Folders that are only listed once they are released.
    slow: watch::Sender<HashSet<Vec<u8>>>,
    /// Names that a well-behaved server would never list, by folder.
    odd: Mutex<Vec<(Vec<u8>, Vec<u8>)>>,
    /// How many bytes of file contents may pass before the server waits.
    limit: watch::Sender<u64>,
    moved: AtomicU64,
    pub posix_rename: AtomicBool,
    /// Whether the user can give files away. Others can only change the group.
    pub is_root: AtomicBool,
}

impl Default for Disk {
    fn default() -> Self {
        let disk = Self {
            items: Default::default(),
            refused: Default::default(),
            slow: watch::channel(HashSet::new()).0,
            odd: Default::default(),
            limit: watch::channel(u64::MAX).0,
            moved: AtomicU64::new(0),
            posix_rename: AtomicBool::new(true),
            is_root: AtomicBool::new(true),
        };
        for folder in ["/", "/home", HOME] {
            disk.put(folder, Node::Folder);
        }
        disk
    }
}

fn parent(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|b| *b == b'/') {
        Some(0) | None => b"/",
        Some(at) => &path[..at],
    }
}

fn join(folder: &[u8], name: &[u8]) -> Vec<u8> {
    let slash: &[u8] = if folder.ends_with(b"/") { b"" } else { b"/" };
    [folder, slash, name].concat()
}

impl Disk {
    /// Relative paths are in the home folder.
    fn full(path: &[u8]) -> Vec<u8> {
        match path {
            b"" | b"." => HOME.into(),
            [b'/', ..] => path.to_vec(),
            _ => join(HOME.as_bytes(), path),
        }
    }

    pub fn put(&self, path: impl AsRef<[u8]>, node: Node) {
        let mode = if node == Node::Folder { 0o755 } else { 0o644 };
        let path = Self::full(path.as_ref());
        let owner = USER;
        let item = Item { node, mode, owner };
        self.items.lock().unwrap().insert(path, item);
    }

    pub fn file(&self, path: impl AsRef<[u8]>, bytes: impl Into<Vec<u8>>) {
        self.put(path, Node::File(bytes.into()));
    }

    pub fn folder(&self, path: impl AsRef<[u8]>) {
        self.put(path, Node::Folder);
    }

    pub fn link(&self, path: impl AsRef<[u8]>, to: impl AsRef<[u8]>) {
        self.put(path, Node::Link(to.as_ref().to_vec()));
    }

    /// Lists a file under a name that can be anything, even with slashes in it.
    pub fn odd_file(&self, folder: &str, name: impl AsRef<[u8]>, bytes: &[u8]) {
        let folder = Self::full(folder.as_bytes());
        self.file(join(&folder, name.as_ref()), bytes);
        let mut odd = self.odd.lock().unwrap();
        odd.push((folder, name.as_ref().to_vec()));
    }

    pub fn get(&self, path: impl AsRef<[u8]>) -> Option<Node> {
        let items = self.items.lock().unwrap();
        items
            .get(&Self::full(path.as_ref()))
            .map(|i| i.node.clone())
    }

    pub fn read(&self, path: impl AsRef<[u8]>) -> Option<Vec<u8>> {
        match self.get(path)? {
            Node::File(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn mode(&self, path: impl AsRef<[u8]>) -> u32 {
        self.items.lock().unwrap()[&Self::full(path.as_ref())].mode
    }

    pub fn set_mode(&self, path: impl AsRef<[u8]>, mode: u32) {
        let mut items = self.items.lock().unwrap();
        items.get_mut(&Self::full(path.as_ref())).unwrap().mode = mode;
    }

    pub fn owner(&self, path: impl AsRef<[u8]>) -> (u32, u32) {
        self.items.lock().unwrap()[&Self::full(path.as_ref())].owner
    }

    pub fn set_owner(&self, path: impl AsRef<[u8]>, user: u32, group: u32) {
        let mut items = self.items.lock().unwrap();
        items.get_mut(&Self::full(path.as_ref())).unwrap().owner = (user, group);
    }

    /// Every path below the home folder.
    pub fn paths(&self) -> Vec<String> {
        let items = self.items.lock().unwrap();
        let below = format!("{HOME}/");
        let paths = items.keys().map(|p| String::from_utf8_lossy(p));
        paths
            .filter_map(|p| p.strip_prefix(&below).map(str::to_owned))
            .collect()
    }

    pub fn refuse(&self, path: &str) {
        let path = Self::full(path.as_bytes());
        self.refused.lock().unwrap().insert(path);
    }

    pub fn allow_all(&self) {
        self.refused.lock().unwrap().clear();
    }

    /// Makes listing a folder wait until [`Disk::release`].
    pub fn hold_listing(&self, path: &str) {
        let path = Self::full(path.as_bytes());
        self.slow.send_modify(|slow| {
            slow.insert(path);
        });
    }

    /// Lets this many more bytes of file contents pass, and then stops answering.
    pub fn hold_after(&self, bytes: u64) {
        self.limit.send_replace(self.moved.load(SeqCst) + bytes);
    }

    pub fn release(&self) {
        self.limit.send_replace(u64::MAX);
        self.slow.send_replace(HashSet::new());
    }

    /// Whether the server is holding an answer back.
    pub fn is_holding(&self) -> bool {
        self.moved.load(SeqCst) > *self.limit.borrow()
    }

    async fn pass(&self, bytes: usize) {
        let moved = self.moved.fetch_add(bytes as u64, SeqCst) + bytes as u64;
        let _ = self.limit.subscribe().wait_for(|l| moved <= *l).await;
    }

    fn check(&self, path: &[u8]) -> Result<(), StatusCode> {
        if self.refused.lock().unwrap().contains(path) {
            Err(StatusCode::PermissionDenied)
        } else {
            Ok(())
        }
    }

    /// Follows the links in a path. The last part does not have to exist.
    fn real(&self, path: &[u8]) -> Result<Vec<u8>, StatusCode> {
        let mut path = Self::full(path);
        let items = self.items.lock().unwrap();
        for _ in 0..20 {
            if items
                .get(&path)
                .is_some_and(|i| !matches!(i.node, Node::Link(_)))
            {
                return Ok(path);
            }
            let mut at = b"/".to_vec();
            let mut parts = path.split(|b| *b == b'/').filter(|p| !p.is_empty());
            let mut linked = None;
            while let Some(part) = parts.next() {
                match part {
                    b"." => continue,
                    b".." => at = parent(&at).to_vec(),
                    _ => at = join(&at, part),
                }
                if let Some(Item {
                    node: Node::Link(to),
                    ..
                }) = items.get(&at)
                {
                    let start = if to.starts_with(b"/") {
                        to.clone()
                    } else {
                        join(parent(&at), to)
                    };
                    linked = Some(parts.by_ref().fold(start, |all, part| join(&all, part)));
                }
            }
            match linked {
                Some(next) => path = next,
                None => return Ok(at),
            }
        }
        Err(StatusCode::NoSuchFile)
    }

    fn attrs(&self, path: &[u8]) -> Result<FileAttributes, StatusCode> {
        self.check(parent(path))?;
        let items = self.items.lock().unwrap();
        let item = items.get(path).ok_or(StatusCode::NoSuchFile)?;
        let mut attrs = FileAttributes {
            permissions: Some(item.mode),
            uid: Some(item.owner.0),
            gid: Some(item.owner.1),
            mtime: Some(1_700_000_000),
            atime: Some(1_700_000_000),
            size: Some(4096),
            ..FileAttributes::empty()
        };
        let kind = match &item.node {
            Node::Folder => FileMode::DIR,
            Node::File(bytes) => {
                attrs.size = Some(bytes.len() as u64);
                FileMode::REG
            }
            Node::Link(_) => FileMode::LNK,
            Node::Pipe => FileMode::FIFO,
        };
        attrs.set_type(kind);
        Ok(attrs)
    }

    fn children(&self, folder: &[u8]) -> Vec<Vec<u8>> {
        let start = join(folder, b"");
        let items = self.items.lock().unwrap();
        let names = items.keys().filter_map(|p| p.strip_prefix(&start[..]));
        let mut names: Vec<_> = names
            .filter(|name| !name.is_empty() && !name.contains(&b'/'))
            .map(<[u8]>::to_vec)
            .collect();
        for (at, name) in self.odd.lock().unwrap().iter() {
            if at == folder && !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    fn rename(&self, from: &[u8], to: &[u8], replace: bool) -> Result<(), StatusCode> {
        let (from, to) = (Self::full(from), Self::full(to));
        self.check(&from)?;
        self.check(parent(&to))?;
        let mut items = self.items.lock().unwrap();
        if !items.contains_key(&from) {
            return Err(StatusCode::NoSuchFile);
        }
        if items.contains_key(&to) && !replace {
            return Err(StatusCode::Failure);
        }
        let start = join(&from, b"");
        let moving: Vec<_> = items
            .keys()
            .filter(|p| **p == from || p.starts_with(&start))
            .cloned()
            .collect();
        for path in moving {
            let item = items.remove(&path).unwrap();
            items.insert([&to[..], &path[from.len()..]].concat(), item);
        }
        Ok(())
    }
}

enum Open {
    Folder(Option<Vec<Vec<u8>>>),
    File,
}

pub struct Sftp {
    disk: Arc<Disk>,
    open: HashMap<Vec<u8>, (Vec<u8>, Open)>,
    next: u32,
}

impl Sftp {
    pub fn new(disk: Arc<Disk>) -> Self {
        Self {
            disk,
            open: HashMap::new(),
            next: 0,
        }
    }

    fn opened(&mut self, id: u32, path: Vec<u8>, open: Open) -> Handle {
        self.next += 1;
        let handle = format!("h{}", self.next).into_bytes();
        self.open.insert(handle.clone(), (path, open));
        Handle {
            id,
            handle: handle.into(),
        }
    }

    fn path(&self, handle: &SftpHandle) -> Result<Vec<u8>, StatusCode> {
        let open = self.open.get(handle.as_bytes());
        open.map(|(path, _)| path.clone())
            .ok_or(StatusCode::Failure)
    }

    fn set_attrs(&self, path: &[u8], attrs: &FileAttributes) -> Result<(), StatusCode> {
        let mut items = self.disk.items.lock().unwrap();
        let item = items.get_mut(path).ok_or(StatusCode::NoSuchFile)?;
        if let (Some(user), Some(group)) = (attrs.uid, attrs.gid) {
            if user != item.owner.0 && !self.disk.is_root.load(SeqCst) {
                return Err(StatusCode::PermissionDenied);
            }
            item.owner = (user, group);
            // As on Linux, so that nobody gets the rights of another user this way.
            item.mode &= 0o777;
        }
        if let Some(mode) = attrs.permissions {
            item.mode = mode & 0o7777;
        }
        Ok(())
    }
}

fn done(id: u32) -> Result<Status, StatusCode> {
    Ok(Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".into(),
        language_tag: "en".into(),
    })
}

impl Handler for Sftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, StatusCode> {
        let mut version = Version::new();
        if self.disk.posix_rename.load(SeqCst) {
            version.extensions.insert(POSIX_RENAME.into(), "1".into());
        }
        Ok(version)
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
        let path = self.disk.real(path.as_bytes())?;
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let attrs = self.disk.attrs(&self.disk.real(path.as_bytes())?)?;
        Ok(Attrs { id, attrs })
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let attrs = self.disk.attrs(&Disk::full(path.as_bytes()))?;
        Ok(Attrs { id, attrs })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        let attrs = self.disk.attrs(&self.path(&handle)?)?;
        Ok(Attrs { id, attrs })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        self.set_attrs(&self.disk.real(path.as_bytes())?, &attrs)?;
        done(id)
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: SftpHandle,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        self.set_attrs(&self.path(&handle)?, &attrs)?;
        done(id)
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        let path = self.disk.real(path.as_bytes())?;
        self.disk.check(&path)?;
        let mut slow = self.disk.slow.subscribe();
        let _ = slow.wait_for(|slow| !slow.contains(&path)).await;
        if self.disk.get(&path) != Some(Node::Folder) {
            return Err(StatusCode::NoSuchFile);
        }
        let names = self.disk.children(&path);
        Ok(self.opened(id, path, Open::Folder(Some(names))))
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        let Some((folder, Open::Folder(names))) = self.open.get_mut(handle.as_bytes()) else {
            return Err(StatusCode::Failure);
        };
        let names = names.take().ok_or(StatusCode::Eof)?;
        let mut files = vec![File::dummy("."), File::dummy("..")];
        for name in names {
            let attrs = self.disk.attrs(&join(folder, &name))?;
            files.push(File {
                filename: name.into(),
                longname: String::new(),
                attrs,
            });
        }
        Ok(Name { id, files })
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let path = self.disk.real(path.as_bytes())?;
        self.disk.check(&path)?;
        match self.disk.get(&path) {
            Some(Node::File(_)) if flags.contains(OpenFlags::EXCLUDE) => {
                return Err(StatusCode::Failure);
            }
            Some(Node::File(_)) => {
                if flags.contains(OpenFlags::TRUNCATE) {
                    self.disk.file(&path, []);
                }
            }
            Some(_) => return Err(StatusCode::Failure),
            None if flags.contains(OpenFlags::CREATE) => {
                self.disk.check(parent(&path))?;
                if self.disk.get(parent(&path)) != Some(Node::Folder) {
                    return Err(StatusCode::NoSuchFile);
                }
                self.disk.file(&path, []);
                self.set_attrs(&path, &attrs)?;
            }
            None => return Err(StatusCode::NoSuchFile),
        }
        Ok(self.opened(id, path, Open::File))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let path = self.path(&handle)?;
        let bytes = self.disk.read(&path).ok_or(StatusCode::Failure)?;
        let start = (offset as usize).min(bytes.len());
        let end = (start + len as usize).min(bytes.len());
        if start == end {
            return Err(StatusCode::Eof);
        }
        self.disk.pass(end - start).await;
        Ok(Data {
            id,
            data: bytes[start..end].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        self.disk.pass(data.len()).await;
        let path = self.path(&handle)?;
        let mut items = self.disk.items.lock().unwrap();
        let Some(Item {
            node: Node::File(bytes),
            ..
        }) = items.get_mut(&path)
        else {
            return Err(StatusCode::Failure);
        };
        let end = offset as usize + data.len();
        if bytes.len() < end {
            bytes.resize(end, 0);
        }
        bytes[offset as usize..end].copy_from_slice(&data);
        done(id)
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
        self.open.remove(handle.as_bytes());
        done(id)
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _: FileAttributes,
    ) -> Result<Status, StatusCode> {
        let path = Disk::full(path.as_bytes());
        self.disk.check(parent(&path))?;
        if self.disk.get(&path).is_some() {
            return Err(StatusCode::Failure);
        }
        self.disk.folder(path);
        done(id)
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        let path = Disk::full(path.as_bytes());
        self.disk.check(parent(&path))?;
        if self.disk.get(&path) != Some(Node::Folder) || !self.disk.children(&path).is_empty() {
            return Err(StatusCode::Failure);
        }
        self.disk.items.lock().unwrap().remove(&path);
        done(id)
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        let path = Disk::full(path.as_bytes());
        self.disk.check(parent(&path))?;
        self.disk.check(&path)?;
        match self.disk.get(&path) {
            None => return Err(StatusCode::NoSuchFile),
            Some(Node::Folder) => return Err(StatusCode::Failure),
            Some(_) => self.disk.items.lock().unwrap().remove(&path),
        };
        done(id)
    }

    async fn rename(
        &mut self,
        id: u32,
        from: SftpString,
        to: SftpString,
    ) -> Result<Status, StatusCode> {
        self.disk.rename(from.as_bytes(), to.as_bytes(), false)?;
        done(id)
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, StatusCode> {
        if request != POSIX_RENAME || !self.disk.posix_rename.load(SeqCst) {
            return Err(StatusCode::OpUnsupported);
        }
        let split = |bytes: &[u8]| -> (Vec<u8>, Vec<u8>) {
            let len = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            (bytes[4..4 + len].to_vec(), bytes[4 + len..].to_vec())
        };
        let (from, rest) = split(&data);
        let (to, _) = split(&rest);
        self.disk.rename(&from, &to, true)?;
        Ok(done(id)?.into())
    }
}
