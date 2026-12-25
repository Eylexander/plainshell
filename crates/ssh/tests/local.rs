use std::{fs, path::Path};

use plainshell_ssh::files::{FileError, Kind, RemotePath, local};

#[test]
fn lists_what_is_in_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("notes.txt"), "hello").unwrap();
    fs::write(dir.path().join(".hidden"), "").unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();

    let mut entries = local::list(dir.path()).unwrap();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let found: Vec<_> = entries
        .iter()
        .map(|e| (e.name.as_str(), e.kind, e.size, e.hidden))
        .collect();
    assert_eq!(
        found,
        [
            (".hidden", Kind::File, Some(0), true),
            ("docs", Kind::Folder, None, false),
            ("notes.txt", Kind::File, Some(5), false),
        ]
    );
    assert!(entries[2].modified.is_some());
    assert_eq!(entries[1].path, dir.path().join("docs"));

    let missing = local::list(&dir.path().join("nowhere"));
    assert_eq!(missing, Err(FileError::NotFound));
    assert_eq!(local::list(Path::new("docs")), Err(FileError::NotFound));
}

#[test]
fn everything_leads_up_to_the_top() {
    let mut path = local::home();
    assert!(path.is_absolute());
    while let Some(parent) = local::parent(&path) {
        path = parent;
    }
    assert_eq!(path, local::top());
    let first = local::list(&local::top()).unwrap();
    assert!(!first.is_empty());
    if cfg!(windows) {
        assert!(first.iter().any(|drive| drive.name == "C:"));
        let drive = Path::new("C:\\");
        assert_eq!(local::parent(drive), Some(local::top()));
    }
}

#[test]
fn makes_and_renames_without_replacing() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    fs::write(at("a"), "first").unwrap();
    fs::write(at("b"), "second").unwrap();

    local::create_folder(dir.path(), "new").unwrap();
    let again = local::create_folder(dir.path(), "new");
    assert_eq!(again, Err(FileError::Exists));
    assert_eq!(local::rename(&at("a"), "b"), Err(FileError::Exists));
    assert_eq!(fs::read(at("b")).unwrap(), b"second");

    local::rename(&at("a"), "A").unwrap();
    let names = local::list(dir.path()).unwrap();
    assert!(names.iter().any(|e| e.name == "A"));
    for name in ["", "..", "x/y", "x\ny"] {
        assert_eq!(local::rename(&at("b"), name), Err(FileError::BadName));
    }
}

#[test]
fn deletes_folders_with_their_contents() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old");
    fs::create_dir_all(old.join("deep")).unwrap();
    fs::write(old.join("deep/file"), "").unwrap();
    fs::write(dir.path().join("file"), "").unwrap();
    local::delete(&old).unwrap();
    local::delete(&dir.path().join("file")).unwrap();
    assert!(local::list(dir.path()).unwrap().is_empty());
    assert_eq!(local::delete(&old), Err(FileError::NotFound));
}

#[test]
fn names_from_a_server_stay_in_their_folder() {
    let folder = &std::env::temp_dir();
    let place = |name: &str| local::place_for(folder, &RemotePath::typed(name));
    assert_eq!(place("/x/file.txt"), Some(folder.join("file.txt")));
    assert_eq!(place("/x/.."), None);
    assert_eq!(place("/x/a\nb"), None);
    if cfg!(windows) {
        for name in ["/x/..\\evil", "/x/C:evil", "/x/file:stream", "/x/NUL"] {
            assert_eq!(place(name), None, "{name}");
        }
    }
}

#[test]
fn whole_drives_and_relative_paths_cannot_be_changed() {
    let mut drive = std::env::temp_dir();
    while drive.pop() {
        if drive.parent().is_none() {
            break;
        }
    }
    // Nothing here would do harm if the check were missing: the names do not exist.
    for path in ["", "missing-a7c1", "missing-a7c1/b"] {
        let path = Path::new(path);
        assert_eq!(local::delete(path), Err(FileError::Denied), "{path:?}");
        assert_eq!(local::rename(path, "x"), Err(FileError::Denied), "{path:?}");
        assert_eq!(local::create_folder(path, "x"), Err(FileError::Denied));
        assert_eq!(local::place_for(path, &RemotePath::typed("/a/x")), None);
    }
    // Only asked to rename, never to delete.
    assert_eq!(local::rename(&drive, "x"), Err(FileError::Denied));
    assert!(!local::can_change(Path::new("")) && local::can_change(&drive));
}
