//! Files on this computer. These wait for the disk, so call them away from the interface.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{Entry, FileError, Kind, RemotePath, shown};

/// The folder to start in.
pub fn home() -> PathBuf {
    std::env::home_dir()
        .filter(|home| home.is_dir())
        .unwrap_or_else(top)
}

/// Above every other folder. On Windows that is the list of drives, written as an empty path.
pub fn top() -> PathBuf {
    if cfg!(windows) { "" } else { "/" }.into()
}

/// The folder this is in, or `None` at the top.
pub fn parent(path: &Path) -> Option<PathBuf> {
    match path.parent() {
        Some(parent) => Some(parent.into()),
        None if path == top() => None,
        None => Some(top()),
    }
}

/// What is in a folder, in no particular order.
pub fn list(folder: &Path) -> Result<Vec<Entry<PathBuf>>, FileError> {
    if cfg!(windows) && folder == top() {
        return Ok(drives());
    }
    if !folder.is_absolute() {
        return Err(FileError::NotFound);
    }
    let mut entries = vec![];
    for listed in fs::read_dir(folder)? {
        let listed = listed?;
        // Something can disappear while the folder is being read.
        let Ok(own) = listed.metadata() else {
            continue;
        };
        let linked = own.is_symlink();
        let target = linked.then(|| fs::metadata(listed.path()));
        let (found, broken) = match target {
            Some(Ok(target)) => (target, false),
            Some(Err(_)) => (own.clone(), true),
            None => (own.clone(), false),
        };
        let kind = match (found.is_dir(), found.is_file()) {
            _ if broken => Kind::Other,
            (true, _) if linked => Kind::FolderLink,
            (true, _) => Kind::Folder,
            (_, true) => Kind::File,
            _ => Kind::Other,
        };
        let name = listed.file_name().to_string_lossy().into_owned();
        entries.push(Entry {
            path: listed.path(),
            hidden: name.starts_with('.') || is_marked_hidden(&own),
            name: shown(&name),
            kind,
            size: (kind == Kind::File).then_some(found.len()),
            modified: found.modified().ok(),
        });
    }
    Ok(entries)
}

#[cfg(windows)]
fn is_marked_hidden(file: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    file.file_attributes() & HIDDEN != 0
}

#[cfg(not(windows))]
fn is_marked_hidden(_: &fs::Metadata) -> bool {
    false
}

fn drives() -> Vec<Entry<PathBuf>> {
    let drives = (b'A'..=b'Z').map(|letter| format!("{}:\\", char::from(letter)));
    drives
        .filter(|drive| Path::new(drive).is_dir())
        .map(|drive| Entry {
            name: drive[..2].into(),
            path: drive.into(),
            kind: Kind::Folder,
            size: None,
            modified: None,
            hidden: false,
        })
        .collect()
}

/// Whether things can be added to a folder and changed in it. That is not so for the list of
/// drives.
pub fn can_change(folder: &Path) -> bool {
    folder.is_absolute()
}

/// Whether something is there, links to nothing included.
pub fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub fn create_folder(folder: &Path, name: &str) -> Result<(), FileError> {
    if !can_change(folder) {
        return Err(FileError::Denied);
    }
    if !usable_name(name) {
        return Err(FileError::BadName);
    }
    Ok(fs::create_dir(folder.join(name))?)
}

pub fn rename(path: &Path, name: &str) -> Result<(), FileError> {
    if !is_inside_a_folder(path) {
        return Err(FileError::Denied);
    }
    if !usable_name(name) {
        return Err(FileError::BadName);
    }
    let to = path.with_file_name(name);
    // Where upper and lower case are the same, this finds the file itself.
    let same = path.file_name().is_some_and(|old| {
        let old = old.to_string_lossy().to_lowercase();
        IGNORES_CASE && old == name.to_lowercase()
    });
    if !same && exists(&to) {
        return Err(FileError::Exists);
    }
    Ok(fs::rename(path, to)?)
}

/// Whether this is something in a folder, and not a whole drive.
fn is_inside_a_folder(path: &Path) -> bool {
    path.is_absolute() && path.file_name().is_some()
}

/// Deletes a file, or a folder with everything in it, for good. Links are never followed.
pub fn delete(path: &Path) -> Result<(), FileError> {
    if !is_inside_a_folder(path) {
        return Err(FileError::Denied);
    }
    let own = fs::symlink_metadata(path)?;
    let result = if own.is_dir() {
        fs::remove_dir_all(path)
    } else if own.is_symlink() && fs::metadata(path).is_ok_and(|target| target.is_dir()) {
        remove_folder_link(path)
    } else {
        fs::remove_file(path)
    };
    Ok(result?)
}

fn remove_folder_link(path: &Path) -> io::Result<()> {
    if cfg!(windows) {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

/// Whether `A` and `a` are the same file, as they normally are on these systems.
pub(super) const IGNORES_CASE: bool = cfg!(any(windows, target_os = "macos"));

/// Whether something on this computer can have this name. Windows gives some names a meaning of
/// their own, so using one that a server chose would not be safe.
pub fn usable_name(name: &str) -> bool {
    if matches!(name, "" | "." | "..") || name.contains(|c: char| c == '/' || c.is_control()) {
        return false;
    }
    !cfg!(windows) || usable_on_windows(name)
}

fn usable_on_windows(name: &str) -> bool {
    if name.contains(['<', '>', ':', '"', '\\', '|', '?', '*']) || name.ends_with(['.', ' ']) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_uppercase();
    if matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return false;
    }
    let numbered = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !numbered.is_some_and(|rest| {
        let mut rest = rest.chars();
        let digit = rest.next().is_some_and(|c| "0123456789¹²³".contains(c));
        digit && rest.next().is_none()
    })
}

/// Where something from a server goes in a folder, or `None` if this computer cannot use its name.
pub fn place_for(folder: &Path, file: &RemotePath) -> Option<PathBuf> {
    let name = std::str::from_utf8(file.name_bytes()).ok()?;
    (can_change(folder) && usable_name(name)).then(|| folder.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_a_meaning_on_windows_are_refused() {
        for name in [
            "a:b", "C:evil", "a\\b", "what?", "CON", "con.txt", "Nul .log", "COM1", "lpt9.x",
            "COM²", "dot.", "space ",
        ] {
            assert!(!usable_on_windows(name), "{name}");
        }
        for name in [
            "file.txt", "console", "COM", "COM10", "LPTX", ".bashrc", "é à", "a b",
        ] {
            assert!(usable_on_windows(name), "{name}");
        }
    }
}
