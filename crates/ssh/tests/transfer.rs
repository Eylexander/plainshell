#[path = "support/client.rs"]
mod client;
mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering::SeqCst,
};

use client::{Client, connect, wait};
use plainshell_ssh::{
    Files,
    files::{Arrived, Copy, FileError, Problem, Progress, Transfer},
};
use support::{Rules, TestServer, sftp::Node, wait_until};

/// The size of a file that takes much longer to copy than it takes to notice that copying was
/// cancelled, even on a busy computer.
const LONG: usize = 20_000_000;

struct Setup {
    c: Client,
    dir: tempfile::TempDir,
}

fn setup() -> Setup {
    Setup {
        c: Client::new(),
        dir: tempfile::tempdir().unwrap(),
    }
}

/// Bytes that show it if any part is missing, repeated or in the wrong place.
fn pattern(len: usize) -> Vec<u8> {
    (0..len as u32)
        .map(|i| (i ^ (i >> 7) ^ (i >> 15)) as u8)
        .collect()
}

/// Runs a transfer to its end, and returns the last progress as well.
fn end(mut transfer: Transfer) -> (Progress, Result<Vec<Problem>, FileError>) {
    wait(async {
        let mut last = Progress::default();
        while let Some(progress) = transfer.next().await {
            last = progress;
        }
        (last, transfer.finish().await)
    })
}

impl Setup {
    fn local(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn up(&self, name: &str) -> Copy {
        Copy::Upload {
            from: self.local(name),
            to: self.c.at(name),
        }
    }

    fn down(&self, name: &str) -> Copy {
        Copy::Download {
            from: self.c.at(name),
            to: self.local(name),
        }
    }

    fn run(&self, copy: Copy, replace: bool) -> Result<Vec<Problem>, FileError> {
        end(self.c.files.transfer(copy, replace, Arrived::default())).1
    }

    /// Everything on this computer, below the test's folder.
    fn local_paths(&self) -> Vec<String> {
        fn walk(folder: &Path, root: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                found.push(name.replace('\\', "/"));
                if path.is_dir() {
                    walk(&path, root, found);
                }
            }
        }
        let mut found = vec![];
        walk(self.dir.path(), self.dir.path(), &mut found);
        found.sort();
        found
    }
}

fn problem(name: &str, reason: &str) -> Problem {
    Problem {
        name: name.into(),
        reason: reason.into(),
    }
}

#[test]
fn files_arrive_unchanged_both_ways() {
    let s = setup();
    for len in [0, 1, 32 * 1024, 5 * 1024 * 1024 + 3] {
        let bytes = pattern(len);
        fs::write(s.local("up"), &bytes).unwrap();
        let transfer = s.c.files.transfer(s.up("up"), true, Arrived::default());
        let (last, result) = end(transfer);
        assert_eq!(result, Ok(vec![]));
        assert_eq!((last.bytes, last.total_bytes), (len as u64, len as u64));
        assert_eq!((last.files, last.total_files), (1, 1));
        assert!(s.c.server.disk().read("up").unwrap() == bytes, "{len} up");

        s.c.server.disk().file("down", bytes.clone());
        assert_eq!(s.run(s.down("down"), true), Ok(vec![]));
        assert!(fs::read(s.local("down")).unwrap() == bytes, "{len} down");
    }
    assert_eq!(s.c.server.disk().paths(), ["down", "up"]);
    assert_eq!(s.local_paths(), ["down", "up"]);
}

#[test]
fn folders_arrive_with_everything_in_them() {
    let s = setup();
    let tree = [
        "site",
        "site/a.txt",
        "site/empty",
        "site/img",
        "site/img/b.png",
    ];
    fs::create_dir_all(s.local("site/img")).unwrap();
    fs::create_dir(s.local("site/empty")).unwrap();
    fs::write(s.local("site/a.txt"), "text").unwrap();
    fs::write(s.local("site/img/b.png"), pattern(100_000)).unwrap();
    let (last, result) = end(s.c.files.transfer(s.up("site"), false, Arrived::default()));
    assert_eq!(result, Ok(vec![]));
    assert_eq!((last.bytes, last.files), (100_004, 2));
    assert_eq!(s.c.server.disk().paths(), tree);

    fs::remove_dir_all(s.local("site")).unwrap();
    assert_eq!(s.run(s.down("site"), false), Ok(vec![]));
    assert_eq!(s.local_paths(), tree);
    assert!(fs::read(s.local("site/img/b.png")).unwrap() == pattern(100_000));
}

#[test]
fn nothing_is_replaced_without_being_asked() {
    let s = setup();
    fs::write(s.local("a"), "mine").unwrap();
    s.c.server.disk().file("a", "theirs");
    assert_eq!(s.run(s.up("a"), false), Err(FileError::Exists));
    assert_eq!(s.run(s.down("a"), false), Err(FileError::Exists));
    fs::create_dir(s.local("f")).unwrap();
    s.c.server.disk().folder("f");
    assert_eq!(s.run(s.up("f"), false), Err(FileError::Exists));
    assert_eq!(s.run(s.down("f"), false), Err(FileError::Exists));
    assert_eq!(fs::read(s.local("a")).unwrap(), b"mine");
    assert_eq!(s.c.server.disk().read("a").unwrap(), b"theirs");
    assert_eq!(s.c.server.disk().paths(), ["a", "f"]);

    assert_eq!(s.run(s.up("a"), true), Ok(vec![]));
    assert_eq!(s.c.server.disk().read("a").unwrap(), b"mine");
}

#[test]
fn something_that_appears_meanwhile_is_not_replaced() {
    let s = setup();
    let disk = s.c.server.disk();
    fs::write(s.local("up"), pattern(100_000)).unwrap();
    disk.file("down", pattern(100_000));
    for (copy, name) in [(s.up("up"), "up"), (s.down("down"), "down")] {
        disk.hold_after(50_000);
        let transfer = s.c.files.transfer(copy, false, Arrived::default());
        wait_until("the transfer to be halfway", || disk.is_holding());
        if name == "up" {
            disk.file("up", "new");
        } else {
            fs::write(s.local("down"), "new").unwrap();
        }
        disk.release();
        assert_eq!(end(transfer).1, Err(FileError::Exists), "{name}");
    }
    assert_eq!(disk.read("up").unwrap(), b"new");
    assert_eq!(fs::read(s.local("down")).unwrap(), b"new");
    assert_eq!(disk.paths(), ["down", "up"]);
    assert_eq!(s.local_paths(), ["down", "up"]);
}

#[test]
fn a_replaced_file_keeps_its_permissions_and_links() {
    let s = setup();
    let disk = s.c.server.disk();
    fs::write(s.local("run.sh"), "new").unwrap();
    disk.folder("bin");
    disk.file("bin/real.sh", "old");
    disk.set_mode("bin/real.sh", 0o750);
    disk.link("run.sh", "bin/real.sh");
    for posix_rename in [true, false] {
        disk.posix_rename.store(posix_rename, SeqCst);
        disk.file("bin/real.sh", "old");
        disk.set_mode("bin/real.sh", 0o750);
        let (files, _events) = connect(s.c.server.port).unwrap();
        let transfer = files.transfer(s.up("run.sh"), true, Arrived::default());
        assert_eq!(end(transfer).1, Ok(vec![]));
        assert_eq!(disk.read("bin/real.sh").unwrap(), b"new");
        assert_eq!(disk.mode("bin/real.sh"), 0o750);
        assert_eq!(disk.get("run.sh"), Some(Node::Link("bin/real.sh".into())));
        assert_eq!(disk.paths(), ["bin", "bin/real.sh", "run.sh"]);
    }
}

#[test]
fn a_replaced_file_keeps_its_owner() {
    let s = setup();
    let disk = s.c.server.disk();
    fs::write(s.local("page.php"), "new").unwrap();
    let replace = |is_root: bool, mode: u32| {
        disk.is_root.store(is_root, SeqCst);
        disk.file("page.php", "old");
        disk.set_owner("page.php", 33, 34);
        disk.set_mode("page.php", mode);
        assert_eq!(s.run(s.up("page.php"), true), Ok(vec![]));
        assert_eq!(disk.read("page.php").unwrap(), b"new");
        assert_eq!(disk.paths(), ["page.php"]);
        (disk.owner("page.php"), disk.mode("page.php"))
    };
    assert_eq!(replace(true, 0o640), ((33, 34), 0o640));
    // Others keep what they can: the group, but not the user.
    assert_eq!(replace(false, 0o664), ((1000, 34), 0o664));
    // A program that runs with the rights of its owner must not get those of someone else.
    assert_eq!(replace(true, 0o4755), ((33, 34), 0o4755));
    assert_eq!(replace(false, 0o4755), ((1000, 34), 0o755));
}

/// Starts copying and returns once it is halfway.
fn halfway(s: &Setup, files: &Files, copy: Copy) -> Transfer {
    let disk = s.c.server.disk();
    disk.hold_after(500_000);
    let transfer = files.transfer(copy, true, Arrived::default());
    wait_until("the transfer to be halfway", || disk.is_holding());
    transfer
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let s = setup();
    let disk = s.c.server.disk();
    fs::write(s.local("up"), pattern(LONG)).unwrap();
    disk.file("down", pattern(LONG));
    for copy in [s.up("up"), s.down("down")] {
        drop(halfway(&s, &s.c.files, copy));
        disk.release();
        wait_until("cleaning up", || {
            disk.paths() == ["down"] && s.local_paths() == ["up"]
        });
    }
    // Everything still works.
    assert_eq!(s.run(s.up("up"), false), Ok(vec![]));
}

#[test]
fn cancelling_by_disconnecting_cleans_up_first() {
    let s = setup();
    let disk = s.c.server.disk();
    fs::write(s.local("up"), pattern(LONG)).unwrap();
    let (files, _events) = connect(s.c.server.port).unwrap();
    let transfer = halfway(&s, &files, s.up("up"));
    drop((transfer, files));
    disk.release();
    wait_until("cleaning up", || disk.paths().is_empty());
    wait_until("one connection", || s.c.server.open_connections() == 1);
}

#[test]
fn being_idle_includes_cleaning_up() {
    let s = setup();
    let disk = s.c.server.disk();
    wait(s.c.files.idle());
    fs::write(s.local("up"), pattern(LONG)).unwrap();
    let transfer = halfway(&s, &s.c.files, s.up("up"));
    assert!(!disk.paths().is_empty());
    drop(transfer);
    let idle = s.c.files.idle();
    disk.release();
    wait(idle);
    assert!(disk.paths().is_empty());
}

#[test]
fn a_lost_connection_leaves_no_half_files() {
    let s = setup();
    let disk = s.c.server.disk();
    fs::write(s.local("up"), pattern(1_000_000)).unwrap();
    disk.file("down", pattern(1_000_000));
    for copy in [s.up("up"), s.down("down")] {
        let (files, _events) = connect(s.c.server.port).unwrap();
        let transfer = halfway(&s, &files, copy);
        s.c.server.cut();
        assert_eq!(end(transfer).1, Err(FileError::Lost));
        disk.release();
    }
    assert_eq!(s.local_paths(), ["up"]);
    assert_eq!(disk.get("up"), None);
}

#[test]
fn one_bad_file_does_not_stop_the_rest() {
    let s = setup();
    let disk = s.c.server.disk();
    disk.folder("site");
    disk.folder("site/locked");
    disk.file("site/locked/x", "x");
    disk.file("site/a", "a");
    disk.file("site/b", "b");
    disk.file("site/c", "c");
    disk.put("site/pipe", Node::Pipe);
    disk.link("site/loop", "/home/admin/site");
    disk.link("site/to-a", "a");
    disk.refuse("site/b");
    disk.refuse("site/locked");
    let arrived = Arrived::default();
    let copy = s.down("site");
    let transfer = s.c.files.transfer(copy.clone(), false, arrived.clone());
    let mut problems = end(transfer).1.unwrap();
    problems.sort_by(|a, b| a.name.cmp(&b.name));
    let skipped = [
        problem("loop", "Links to folders are not copied."),
        problem("pipe", "This is not a regular file."),
    ];
    let denied = "Permission denied.";
    assert_eq!(problems[0], problem("b", denied));
    assert_eq!(problems[1], problem("locked", denied));
    assert_eq!(problems[2..], skipped);
    assert_eq!(fs::read(s.local("site/to-a")).unwrap(), b"a");

    // Trying again copies only what is missing.
    disk.allow_all();
    disk.file("site/a", "changed");
    let transfer = s.c.files.transfer(copy, false, arrived);
    let mut problems = end(transfer).1.unwrap();
    problems.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(problems, skipped);
    assert_eq!(fs::read(s.local("site/a")).unwrap(), b"a");
    assert_eq!(fs::read(s.local("site/b")).unwrap(), b"b");
    assert_eq!(fs::read(s.local("site/locked/x")).unwrap(), b"x");
}

#[test]
fn a_hostile_server_cannot_write_elsewhere() {
    let s = setup();
    let disk = s.c.server.disk();
    disk.folder("d");
    let mut bad = vec!["../../evil", "/evil", "a\nb"];
    if cfg!(windows) {
        bad.extend(["C:evil", "a\\b", "..\\evil", "CON", "file:stream"]);
    }
    for name in &bad {
        disk.odd_file("d", name, b"evil");
    }
    disk.file("d/good", "good");
    let problems = s.run(s.down("d"), true).unwrap();
    assert_eq!(problems.len(), bad.len(), "{problems:?}");
    assert!(
        problems
            .iter()
            .all(|p| p.reason == "This name cannot be used here.")
    );
    assert_eq!(s.local_paths(), ["d", "d/good"]);
}

#[test]
fn names_that_differ_only_in_case_do_not_replace_each_other() {
    let s = setup();
    let disk = s.c.server.disk();
    disk.folder("d");
    disk.file("d/README", "first");
    disk.file("d/readme", "second");
    let problems = s.run(s.down("d"), true).unwrap();
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].name, "readme");
        assert_eq!(fs::read(s.local("d/README")).unwrap(), b"first");
    } else {
        assert_eq!(problems, []);
    }
}

#[test]
fn browsing_works_during_a_transfer() {
    let s = setup();
    s.c.server.disk().file("down", pattern(1_000_000));
    let transfer = halfway(&s, &s.c.files, s.down("down"));
    assert_eq!(s.c.list(".").unwrap().len(), 1);
    s.c.server.disk().release();
    assert_eq!(end(transfer).1, Ok(vec![]));
}

#[test]
fn one_channel_is_enough() {
    let server = TestServer::start(Rules {
        password: Some(client::PASSWORD),
        max_channels: Some(1),
        ..Default::default()
    });
    server.disk().file("a", pattern(300_000));
    let dir = tempfile::tempdir().unwrap();
    let (files, _events) = connect(server.port).unwrap();
    let copy = Copy::Download {
        from: files.home().join("a"),
        to: dir.path().join("a"),
    };
    assert_eq!(
        end(files.transfer(copy, false, Arrived::default())).1,
        Ok(vec![])
    );
}
