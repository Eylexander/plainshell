#[path = "support/client.rs"]
mod client;
mod support;

use std::time::{Duration, SystemTime};

use client::{Client, connect, wait};
use plainshell_ssh::{
    Error, Event,
    files::{FileError, Kind, RemotePath},
};
use support::{Rules, TestServer, sftp::Node};

#[test]
fn lists_what_is_in_a_folder() {
    let c = Client::new();
    let disk = c.server.disk();
    disk.file("notes.txt", "hello");
    disk.file(".profile", "");
    disk.folder("docs");
    disk.file("docs/inside", "");
    disk.link("to-docs", "docs");
    disk.link("to-notes", "/home/admin/notes.txt");
    disk.link("to-nothing", "gone");
    disk.put("pipe", Node::Pipe);

    assert_eq!(c.files.home().to_string(), "/home/admin");
    let entries = c.list(".").unwrap();
    let found: Vec<_> = entries
        .iter()
        .map(|e| (e.name.as_str(), e.kind, e.size, e.hidden))
        .collect();
    assert_eq!(
        found,
        [
            (".profile", Kind::File, Some(0), true),
            ("docs", Kind::Folder, None, false),
            ("notes.txt", Kind::File, Some(5), false),
            ("pipe", Kind::Other, None, false),
            ("to-docs", Kind::FolderLink, None, false),
            ("to-notes", Kind::File, Some(5), false),
            ("to-nothing", Kind::Other, None, false),
        ]
    );
    let expected = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    assert_eq!(entries[2].modified, Some(expected));

    let through_link = wait(c.files.list(entries[4].path.clone())).unwrap();
    assert_eq!(through_link[0].name, "inside");
}

#[test]
fn names_are_safe_to_show_and_keep_their_bytes() {
    let c = Client::new();
    c.server.disk().file("a\x1b[2Jb\n\u{202e}c", "one");
    c.server.disk().file(b"caf\xe9", "two");
    let entries = c.list(".").unwrap();
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["a\u{fffd}[2Jb\u{fffd}\u{fffd}c", "caf\u{fffd}"]);

    wait(c.files.delete(entries[1].path.clone())).unwrap();
    assert_eq!(c.list(".").unwrap().len(), 1);
}

#[test]
fn a_path_as_a_name_is_not_usable() {
    let c = Client::new();
    c.server.disk().folder("docs");
    c.server.disk().odd_file("docs", "../../evil", b"x");
    c.server.disk().file("../evil", "x");
    let entries = c.list("docs").unwrap();
    assert_eq!(entries[0].name, "../../evil");
    assert_eq!(entries[0].kind, Kind::Other);
    assert_eq!(wait(c.files.delete(c.at("docs"))), Err(FileError::BadName));
}

#[test]
fn paths_can_be_typed() {
    let c = Client::new();
    c.server.disk().folder("docs");
    c.server.disk().link("to-docs", "docs");
    let open = |text: &str| {
        let path = wait(c.files.resolve(RemotePath::typed(text))).unwrap();
        path.to_string()
    };
    assert_eq!(open(""), "/home/admin");
    assert_eq!(open("~"), "/home/admin");
    assert_eq!(open(" ~/docs "), "/home/admin/docs");
    assert_eq!(open("docs/.."), "/home/admin");
    assert_eq!(open("/home/admin/to-docs"), "/home/admin/docs");
    assert_eq!(open("/"), "/");
}

#[test]
fn parents_end_at_the_top() {
    let path = |text: &str| RemotePath::typed(text);
    assert_eq!(path("/a/b").parent(), Some(path("/a")));
    assert_eq!(path("/a/b/").parent(), Some(path("/a")));
    assert_eq!(path("/a").parent(), Some(RemotePath::root()));
    assert_eq!(RemotePath::root().parent(), None);
    assert_eq!(path("/a/b/").name(), "b");
}

#[test]
fn makes_and_renames_without_replacing() {
    let c = Client::new();
    let disk = c.server.disk();
    disk.file("a", "first");
    disk.file("b", "second");
    let home = c.files.home();

    wait(c.files.create_folder(&home, "new")).unwrap();
    assert_eq!(disk.get("new"), Some(Node::Folder));
    let again = wait(c.files.create_folder(&home, "new"));
    assert_eq!(again, Err(FileError::Exists));

    assert_eq!(wait(c.files.rename(c.at("a"), "b")), Err(FileError::Exists));
    wait(c.files.rename(c.at("a"), "c")).unwrap();
    wait(c.files.rename(c.at("c"), "c")).unwrap();
    assert_eq!(disk.paths(), ["b", "c", "new"]);
    assert_eq!(disk.read("b").unwrap(), b"second");

    for name in ["", ".", "..", "x/y"] {
        let bad = Err(FileError::BadName);
        assert_eq!(wait(c.files.rename(c.at("c"), name)), bad, "{name}");
        assert_eq!(wait(c.files.create_folder(&home, name)), bad, "{name}");
    }

    let found = wait(c.files.existing(vec![c.at("b"), c.at("x"), c.at("new")]));
    assert_eq!(found.unwrap(), [c.at("b"), c.at("new")]);
}

#[test]
fn deletes_folders_but_never_through_links() {
    let c = Client::new();
    let disk = c.server.disk();
    disk.folder("keep");
    disk.file("keep/file", "safe");
    disk.folder("old");
    disk.folder("old/deep");
    disk.file("old/deep/file", "");
    disk.link("old/link", "/home/admin/keep");
    disk.link("link", "keep");

    wait(c.files.delete(c.at("old"))).unwrap();
    wait(c.files.delete(c.at("link"))).unwrap();
    assert_eq!(disk.paths(), ["keep", "keep/file"]);
    let gone = wait(c.files.delete(c.at("old")));
    assert_eq!(gone, Err(FileError::NotFound));
}

#[test]
fn says_why_a_folder_cannot_be_opened() {
    let c = Client::new();
    c.server.disk().folder("secret");
    c.server.disk().refuse("secret");
    assert_eq!(c.list("secret"), Err(FileError::Denied));
    assert_eq!(c.list("nowhere"), Err(FileError::NotFound));
    // The connection still works.
    assert_eq!(c.list(".").unwrap().len(), 1);
}

#[test]
fn servers_without_file_transfer_say_so() {
    let server = TestServer::start(Rules {
        password: Some(client::PASSWORD),
        no_files: true,
        ..Default::default()
    });
    assert_eq!(connect(server.port).err(), Some(Error::NoFiles));
}

#[test]
fn one_channel_is_enough() {
    let server = TestServer::start(Rules {
        password: Some(client::PASSWORD),
        max_channels: Some(1),
        ..Default::default()
    });
    server.disk().file("a", "");
    let (files, _events) = connect(server.port).unwrap();
    assert_eq!(wait(files.list(files.home())).unwrap().len(), 1);
}

#[test]
fn a_lost_connection_ends_everything() {
    let c = Client::new();
    c.server.cut();
    match wait(c.events.recv()).unwrap() {
        Event::Ended(result) => assert_eq!(result, Err(Error::Lost)),
        _ => panic!("the connection should have ended"),
    }
    assert_eq!(c.list("."), Err(FileError::Lost));
}

#[test]
fn dropping_the_files_disconnects() {
    let Client {
        server,
        files,
        events,
    } = Client::new();
    let other = files.clone();
    drop(files);
    assert!(wait(other.list(other.home())).is_ok());
    drop(other);
    server.wait_until_idle();
    drop(events);
}
