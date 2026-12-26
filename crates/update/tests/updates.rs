//! Runs against a small server on this computer, with keys and signatures made by OpenSSH, which
//! is what signs the real ones.

use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use plainshell_update::{Error, Package, Release, Source};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const FILE: &[u8] = b"not really an installer, but it is long enough to be cut";

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

struct Setup {
    dir: TempDir,
    files: Files,
    asked: Arc<Mutex<Vec<String>>>,
    source: Source,
}

fn key(folder: &Path, name: &str) -> String {
    let file = folder.join(name);
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(made.success());
    fs::read_to_string(file.with_extension("pub")).unwrap()
}

fn sign(key: &Path, purpose: &str, text: &str) -> Vec<u8> {
    let mut signing = Command::new("ssh-keygen")
        .args(["-q", "-Y", "sign", "-n", purpose, "-f"])
        .arg(key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = signing.stdin.take().unwrap();
    input.write_all(text.as_bytes()).unwrap();
    drop(input);
    let output = signing.wait_with_output().unwrap();
    assert!(output.status.success());
    output.stdout
}

/// Serves `files`. A file that starts with `to:` sends the visitor to that address instead.
fn serve(files: Files, asked: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            let headers: Vec<_> = lines.map_while(Result::ok).collect_until_empty();
            let path = request.split(' ').nth(1).unwrap().to_owned();
            let mut log = asked.lock().unwrap();
            log.push(format!("{request}\n{}", headers.join("\n")));
            drop(log);
            let file = files.lock().unwrap().get(&path).cloned();
            let (status, extra, body) = match file {
                Some(file) if file.starts_with(b"to:") => {
                    let to = String::from_utf8(file[3..].to_vec()).unwrap();
                    ("302 Found", format!("Location: {to}\r\n"), vec![])
                }
                Some(file) => ("200 OK", String::new(), file),
                None => ("404 Not Found", String::new(), b"nothing here".to_vec()),
            };
            let length = body.len();
            let head = format!(
                "HTTP/1.1 {status}\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            // The app may have heard enough before the end.
            let _ = stream.write_all(&[head.as_bytes(), &body].concat());
        }
    });
    address
}

trait UntilEmpty {
    fn collect_until_empty(self) -> Vec<String>;
}

impl<I: Iterator<Item = String>> UntilEmpty for I {
    fn collect_until_empty(self) -> Vec<String> {
        self.take_while(|line| !line.is_empty()).collect()
    }
}

fn description(version: &str, name: &str, file: &[u8]) -> String {
    let sum: String = Sha256::digest(file)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let size = file.len();
    format!(
        r#"{{"version":"{version}","files":{{"windows-x64-msi":
            {{"name":"{name}","size":{size},"sha256":"{sum}"}}}},"later":"unknown"}}"#
    )
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (files, asked) = (Files::default(), Arc::default());
        let source = Source {
            address: serve(files.clone(), Arc::clone(&asked)),
            key: key(dir.path(), "right"),
            current: "0.2.0".parse().unwrap(),
            package: Some(Package::Msi),
            folder: dir.path().join("cache").join("update"),
        };
        let setup = Self {
            dir,
            files,
            asked,
            source,
        };
        setup.publish("0.3.0", "app.msi");
        setup
    }

    fn put(&self, path: &str, file: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(path.into(), file.into());
    }

    fn describe(&self, text: &str) {
        let signature = sign(&self.dir.path().join("right"), "plainshell-update", text);
        self.put("/latest/download/update.json", text);
        self.put("/latest/download/update.json.sig", signature);
    }

    fn publish(&self, version: &str, name: &str) {
        self.describe(&description(version, name, FILE));
        self.put(&format!("/download/v{version}/{name}"), FILE);
    }

    fn found(&self) -> Release {
        self.source.check().unwrap().expect("an update")
    }

    /// What is left in the folder for updates.
    fn left(&self) -> Vec<String> {
        let Ok(folder) = fs::read_dir(&self.source.folder) else {
            return vec![];
        };
        let name = |entry: fs::DirEntry| entry.file_name().into_string().unwrap();
        folder.map(|entry| name(entry.unwrap())).collect()
    }
}

#[test]
fn an_update_is_found_and_fetched() {
    let setup = Setup::new();
    let release = setup.found();
    assert_eq!(release.version.to_string(), "0.3.0");
    assert!(release.can_install());

    let counted = RefCell::new(vec![]);
    let count = |done| counted.borrow_mut().push(done);
    let file = setup.source.get(&release, &count).unwrap();
    assert_eq!(fs::read(&file).unwrap(), FILE);
    assert_eq!(setup.left(), ["app.msi"]);
    let counted = counted.into_inner();
    assert!(counted.is_sorted());
    assert_eq!(counted.last(), Some(&100));

    setup.source.clean();
    assert!(!setup.source.folder.exists());
    setup.source.clean();
}

#[test]
fn a_file_is_fetched_only_once() {
    let setup = Setup::new();
    let release = setup.found();
    let get = || setup.source.get(&release, &|_| ()).unwrap();
    let fetched = || {
        let asked = setup.asked.lock().unwrap();
        asked.iter().filter(|a| a.contains("app.msi")).count()
    };
    let file = get();
    assert_eq!((get(), fetched()), (file.clone(), 1));
    // One that is damaged or cut off is of no use.
    let changed = [&FILE[1..], b"!"].concat();
    for (at, there) in [&changed[..], &FILE[1..], b""].into_iter().enumerate() {
        fs::write(&file, there).unwrap();
        get();
        assert_eq!(
            (fs::read(&file).unwrap(), fetched()),
            (FILE.to_vec(), at + 2)
        );
    }
    // Once it is installed, nobody needs it any more.
    setup.publish("0.2.0", "app.msi");
    assert!(setup.source.check().unwrap().is_none());
    assert!(setup.left().is_empty());
}

#[test]
fn github_sends_visitors_elsewhere() {
    let setup = Setup::new();
    let mut files = setup.files.lock().unwrap();
    for path in ["/latest/download/update.json", "/download/v0.3.0/app.msi"] {
        let file = files.remove(path).unwrap();
        files.insert(format!("/elsewhere{path}"), file);
        files.insert(path.into(), format!("to:/elsewhere{path}").into());
    }
    drop(files);
    setup.source.get(&setup.found(), &|_| ()).unwrap();
}

#[test]
fn nothing_about_the_user_is_sent() {
    let setup = Setup::new();
    setup.found();
    for request in setup.asked.lock().unwrap().iter() {
        let mut headers: Vec<_> = request.lines().skip(1).collect();
        headers.retain(|header| {
            let name = header.split(':').next().unwrap().to_lowercase();
            !matches!(&*name, "host" | "accept")
        });
        assert_eq!(headers, ["user-agent: plainshell"], "{request}");
    }
}

#[test]
fn only_newer_versions_count() {
    let setup = Setup::new();
    for (version, newer) in [
        ("0.2.0", false),
        ("0.1.9", false),
        ("0.2.0-beta.1", false),
        ("0.2.1", true),
        ("0.10.0", true),
        ("1.0.0", true),
    ] {
        setup.publish(version, "app.msi");
        assert_eq!(setup.source.check().unwrap().is_some(), newer, "{version}");
    }
}

#[test]
fn a_release_without_a_file_for_this_copy() {
    let mut setup = Setup::new();
    for package in [None, Some(Package::Pacman)] {
        setup.source.package = package;
        let release = setup.found();
        assert!(!release.can_install());
        assert!(setup.source.get(&release, &|_| ()).is_err());
        assert_eq!(
            setup.source.page(&release),
            format!("{}/tag/v0.3.0", setup.source.address)
        );
    }
}

#[test]
fn only_the_right_signature_counts() {
    let setup = Setup::new();
    key(setup.dir.path(), "wrong");
    let text = description("0.3.0", "app.msi", FILE);
    let by = |key: &str, purpose, text| sign(&setup.dir.path().join(key), purpose, text);
    for (what, signature) in [
        ("another key", by("wrong", "plainshell-update", &text)),
        ("another purpose", by("right", "file", &text)),
        ("another text", by("right", "plainshell-update", "other")),
        ("no signature", b"<html>Please sign in</html>".to_vec()),
        ("nothing", vec![]),
        ("far too much", vec![b'a'; 1 << 20]),
    ] {
        setup.put("/latest/download/update.json.sig", signature);
        let result = setup.source.check();
        assert!(
            matches!(result, Err(Error::Signature)),
            "{what}: {result:?}"
        );
    }
    // The built-in key is one that can be used.
    let mut source = setup.source;
    source.key = plainshell_update::KEY.into();
    assert!(matches!(source.check(), Err(Error::Signature)));
}

#[test]
fn a_description_that_makes_no_sense() {
    let setup = Setup::new();
    let up = |name| description("0.3.0", name, FILE);
    for text in [
        "".into(),
        "{}".into(),
        up("app.msi").replace("0.3.0", "new"),
        up("../app.msi"),
        up("a/b.msi"),
        up("C:app.msi"),
        up(".."),
        up(""),
        up("app.msi").replace(r#""sha256":""#, r#""sha256":"zz"#),
    ] {
        setup.describe(&text);
        let result = setup.source.check();
        assert!(
            matches!(result, Err(Error::Unreadable)),
            "{text}: {result:?}"
        );
    }
}

#[test]
fn a_file_that_is_not_the_promised_one() {
    let setup = Setup::new();
    let release = setup.found();
    let mut changed = FILE.to_vec();
    changed[7] ^= 1;
    for file in [&FILE[1..], &[FILE, b"!"].concat(), &changed, b""] {
        setup.put("/download/v0.3.0/app.msi", file);
        let result = setup.source.get(&release, &|_| ());
        assert!(matches!(result, Err(Error::Damaged)), "{result:?}");
        assert!(setup.left().is_empty());
    }
}

#[test]
fn problems_with_the_connection() {
    let mut setup = Setup::new();
    let release = setup.found();
    setup.files.lock().unwrap().clear();
    assert!(matches!(setup.source.check(), Err(Error::Answer(404))));
    let result = setup.source.get(&release, &|_| ());
    assert!(matches!(result, Err(Error::Answer(404))));

    // Nobody listens there any more.
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    setup.source.address = format!("http://{}", gone.unwrap());
    assert!(matches!(setup.source.check(), Err(Error::Connection(_))));
}

#[test]
fn a_folder_that_cannot_be_used() {
    let mut setup = Setup::new();
    let file = setup.dir.path().join("file");
    fs::write(&file, "").unwrap();
    setup.source.folder = file.join("update");
    let result = setup.source.get(&setup.found(), &|_| ());
    assert!(matches!(result, Err(Error::File(_))), "{result:?}");
}
