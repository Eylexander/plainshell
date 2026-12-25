//! Tabs that show this computer's files next to a server's.

mod list;
mod name;
mod pane;
mod queue;
mod view;

use std::{
    hash::Hash,
    path::{Path, PathBuf},
};

use gpui_kit::BackgroundExecutor;
use plainshell_ssh::files::{Answer, Entry, FileError, Files, RemotePath, local};

pub use view::FilesView;

/// One side of the tab. Each has its own kind of path, so they cannot be mixed up.
pub(crate) trait Disk: Clone + 'static {
    type Path: Clone + Eq + Hash + Send + 'static;

    /// The ID of its part of the tab.
    const ID: &'static str;

    /// The folder to start in.
    fn home(&self) -> Self::Path;
    /// What someone typed while looking at a folder.
    fn find(&self, text: String, folder: &Self::Path) -> Answer<Self::Path>;
    fn list(&self, folder: &Self::Path) -> Answer<Vec<Entry<Self::Path>>>;
    fn create_folder(&self, folder: &Self::Path, name: &str) -> Answer<()>;
    fn rename(&self, path: &Self::Path, name: &str) -> Answer<()>;
    fn delete(&self, path: &Self::Path) -> Answer<()>;

    fn parent(path: &Self::Path) -> Option<Self::Path>;
    /// Something in a folder.
    fn child(folder: &Self::Path, name: &str) -> Self::Path;
    /// The whole path, as it is shown and typed.
    fn text(path: &Self::Path) -> String;
    /// Whether anything can be added to a folder and changed in it.
    fn can_change(folder: &Self::Path) -> bool;
}

/// This computer.
#[derive(Clone)]
pub(crate) struct Local {
    pub home: PathBuf,
    pub background: BackgroundExecutor,
}

impl Local {
    /// Waits for the disk away from the interface.
    fn work<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> Result<T, FileError> + Send + 'static,
    ) -> Answer<T> {
        Box::pin(self.background.spawn(async move { job() }))
    }
}

impl Disk for Local {
    type Path = PathBuf;
    const ID: &'static str = "local";

    fn home(&self) -> PathBuf {
        self.home.clone()
    }

    fn find(&self, text: String, folder: &PathBuf) -> Answer<PathBuf> {
        let path = typed(text.trim(), &self.home, folder);
        self.work(move || {
            if path == local::top() {
                return Ok(path);
            }
            Ok(std::path::absolute(path)?)
        })
    }

    fn list(&self, folder: &PathBuf) -> Answer<Vec<Entry<PathBuf>>> {
        let folder = folder.clone();
        self.work(move || local::list(&folder))
    }

    fn create_folder(&self, folder: &PathBuf, name: &str) -> Answer<()> {
        let (folder, name) = (folder.clone(), name.to_owned());
        self.work(move || local::create_folder(&folder, &name))
    }

    fn rename(&self, path: &PathBuf, name: &str) -> Answer<()> {
        let (path, name) = (path.clone(), name.to_owned());
        self.work(move || local::rename(&path, &name))
    }

    fn delete(&self, path: &PathBuf) -> Answer<()> {
        let path = path.clone();
        self.work(move || local::delete(&path))
    }

    fn parent(path: &PathBuf) -> Option<PathBuf> {
        local::parent(path)
    }

    fn child(folder: &PathBuf, name: &str) -> PathBuf {
        folder.join(name)
    }

    fn text(path: &PathBuf) -> String {
        path.display().to_string()
    }

    fn can_change(folder: &PathBuf) -> bool {
        local::can_change(folder)
    }
}

/// The path that someone means, where `~` is the home folder.
fn typed(text: &str, home: &Path, folder: &Path) -> PathBuf {
    let in_home = text.strip_prefix('~').map(|rest| {
        let below = rest.trim_start_matches(['/', '\\']);
        (rest.is_empty() || below.len() < rest.len()).then(|| home.join(below))
    });
    if let Some(Some(path)) = in_home {
        return path;
    }
    if text.is_empty() {
        return local::top();
    }
    // On Windows a drive without a slash means wherever that drive was used last.
    if cfg!(windows) && text.len() == 2 && text.ends_with(':') {
        return format!("{text}\\").into();
    }
    folder.join(text)
}

/// The server.
impl Disk for Files {
    type Path = RemotePath;
    const ID: &'static str = "remote";

    fn home(&self) -> RemotePath {
        Files::home(self)
    }

    fn find(&self, text: String, folder: &RemotePath) -> Answer<RemotePath> {
        let text = text.trim();
        self.resolve(if text.is_empty() || text.starts_with(['/', '~']) {
            RemotePath::typed(text)
        } else {
            folder.join(text)
        })
    }

    fn list(&self, folder: &RemotePath) -> Answer<Vec<Entry<RemotePath>>> {
        Files::list(self, folder.clone())
    }

    fn create_folder(&self, folder: &RemotePath, name: &str) -> Answer<()> {
        Files::create_folder(self, folder, name)
    }

    fn rename(&self, path: &RemotePath, name: &str) -> Answer<()> {
        Files::rename(self, path.clone(), name)
    }

    fn delete(&self, path: &RemotePath) -> Answer<()> {
        Files::delete(self, path.clone())
    }

    fn parent(path: &RemotePath) -> Option<RemotePath> {
        path.parent()
    }

    fn child(folder: &RemotePath, name: &str) -> RemotePath {
        folder.join(name)
    }

    fn text(path: &RemotePath) -> String {
        path.to_string()
    }

    fn can_change(_: &RemotePath) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_start_where_people_expect() {
        let (home, folder) = (Path::new("/home/me"), Path::new("/srv"));
        let at = |text| typed(text, home, folder);
        assert_eq!(at("~"), home);
        assert_eq!(at("~/docs"), home.join("docs"));
        assert_eq!(at("docs"), folder.join("docs"));
        assert_eq!(at("/etc"), Path::new("/etc"));
        // A name that starts with a tilde is not the home folder.
        assert_eq!(at("~backup"), folder.join("~backup"));
        assert_eq!(at(""), local::top());
        #[cfg(windows)]
        assert_eq!(at("d:"), Path::new("d:\\"));
    }
}
