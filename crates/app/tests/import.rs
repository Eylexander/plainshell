mod common;

use std::{fs, path::PathBuf};

use common::{Harness, host, private_key};
use gpui_kit::TestAppContext;
use plainshell_vault::{Auth, Contents, Host};

#[gpui_kit::test]
async fn an_empty_vault_offers_the_users_config(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    assert!(!h.exists("use-ssh-config"), "there is none");
    put(&h, ".ssh/config", "Host web\n  User deploy\n");
    h.page("import");
    h.click("import-cancel");
    h.click("use-ssh-config");
    h.wait_for("import-found").await;
    h.click("import-start");
    h.settle();
    assert!(!h.exists("use-ssh-config"));
    assert_eq!(h.saved().await.hosts[0].name, "web");
}

/// Writes a file where the user has theirs.
fn put(h: &Harness, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
    let path = h.home().join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

async fn read_config(h: &mut Harness) {
    h.page("import");
    h.click("import-config");
    h.wait_for("import-found").await;
}

async fn read_file(h: &mut Harness, path: PathBuf) {
    h.page("import");
    h.click("import-file");
    h.settle();
    h.cx.simulate_path_prompt_response(|_| Some(vec![path]));
    h.settle();
}

fn notes(h: &mut Harness, host: &str) -> String {
    h.label(format!("import-row-{host}")).expect("a row")
}

fn by_name<'a>(contents: &'a Contents, name: &str) -> &'a Host {
    let mut hosts = contents.hosts.iter();
    hosts.find(|h| h.name == name).expect("an imported host")
}

#[gpui_kit::test]
async fn hosts_and_keys_from_the_users_own_config(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    // It is only offered if there is one.
    h.page("import");
    assert!(h.exists("import-file") && !h.exists("import-config"));
    h.click("import-cancel");
    assert!(h.exists("new-host"));

    put(&h, ".ssh/work", private_key(""));
    put(&h, ".ssh/locked", private_key("secret"));
    put(&h, ".ssh/config.d/more", "Host extra\n  Port 2222\n");
    put(
        &h,
        ".ssh/config",
        "Include config.d/*\n\
         Host web db\n  IdentityFile ~/.ssh/work\n  User deploy\n\
         Host old\n  IdentityFile ~/.ssh/locked\n\
         Host gone\n  IdentityFile ~/.ssh/nothing\n  ProxyJump web\n",
    );
    read_config(&mut h).await;
    assert_eq!(h.label("import-found").as_deref(), Some("5 hosts found"));
    assert!(notes(&mut h, "web").contains("with the key work"));
    assert!(notes(&mut h, "old").contains("locked has a passphrase"));
    let gone = notes(&mut h, "gone");
    assert!(gone.contains("was not found") && gone.contains("another host"));

    // Nothing is saved yet, and only what is chosen will be.
    h.click("import-gone");
    h.click("import-start");
    h.settle();
    assert!(h.exists("new-host"));
    let saved = h.saved().await;
    assert_eq!(saved.hosts.len(), 4);
    // One key for both.
    let [key] = &saved.keys[..] else {
        panic!("{} keys", saved.keys.len());
    };
    assert_eq!(key.name, "work");
    for name in ["web", "db"] {
        let host = by_name(&saved, name);
        assert_eq!(host.auth, Auth::Key(key.id));
        assert_eq!(host.username, "deploy");
    }
    let extra = by_name(&saved, "extra");
    assert_eq!((extra.port, extra.username.as_str()), (2222, "me"));
    assert_eq!(by_name(&saved, "old").auth, Auth::Password(None));
}

#[gpui_kit::test]
async fn keys_that_are_not_used_stay_out(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    put(&h, ".ssh/id_ed25519", private_key(""));
    put(&h, ".ssh/other", private_key(""));
    let config = "Host web\nHost db\n  IdentityFile ~/.ssh/other\n";
    put(&h, ".ssh/config", config);
    read_config(&mut h).await;
    // The usual key, as `ssh` would use it.
    assert!(notes(&mut h, "web").contains("with the key id_ed25519"));
    h.click("import-db");
    h.click("import-start");
    h.settle();
    let saved = h.saved().await;
    assert_eq!((saved.hosts.len(), saved.keys.len()), (1, 1));
    assert_eq!(saved.keys[0].name, "id_ed25519");
}

#[gpui_kit::test]
async fn a_table_from_termius(cx: &mut TestAppContext) {
    let there = host("web");
    let contents = Contents {
        hosts: vec![there.clone()],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    let table = format!(
        "Groups;Label;Tags;Hostname/IP;Protocol;Port;Username;Password\r\n\
         Work;again;;{};ssh;22;admin;\r\n\
         Caf\u{e9};nas;a,b;192.0.2.9;ssh;;root;p\u{e9}\r\n\
         ;twin;;192.0.2.9;ssh;22;root;\r\n\
         ;nobody;;192.0.2.10;;;;\r\n\
         ;switch;;192.0.2.11;telnet;23;;\r\n",
        there.address.to_uppercase()
    );
    // One byte for each character, as Excel does it.
    let bytes: Vec<u8> = table.chars().map(|c| c as u8).collect();
    let path = put(&h, "hosts.csv", bytes);
    read_file(&mut h, path).await;
    assert_eq!(h.label("import-found").as_deref(), Some("4 hosts found"));
    let skipped = h.label("import-skipped");
    assert_eq!(skipped.as_deref(), Some("1 other entry cannot be used."));
    assert!(notes(&mut h, "again").contains("Already saved"));
    assert!(notes(&mut h, "twin").contains("The same as \u{201c}nas\u{201d}"));
    assert!(notes(&mut h, "nobody").contains("No username"));
    // A password is mentioned, never shown.
    assert!(!notes(&mut h, "nas").contains("p\u{e9}"));

    // Only new ones are chosen from the start.
    h.click("import-start");
    h.settle();
    let saved = h.saved().await;
    assert_eq!(saved.hosts.len(), 3);
    let nas = by_name(&saved, "nas");
    assert_eq!(nas.group.as_deref(), Some("Caf\u{e9}"));
    assert_eq!(nas.tags, ["a", "b"]);
    let Auth::Password(Some(password)) = &nas.auth else {
        panic!("no password");
    };
    assert_eq!(password.expose(), "p\u{e9}");
}

#[gpui_kit::test]
async fn a_file_without_hosts_is_explained(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    for text in ["", "just some text\n", "a,b\n1,2\n"] {
        let path = put(&h, "file", text);
        read_file(&mut h, path).await;
        let problem = h.label("import-error").expect("an explanation");
        assert!(problem.contains("No hosts were found"), "{problem}");
    }
    let missing = h.home().join("missing");
    read_file(&mut h, missing).await;
    assert!(
        h.label("import-error")
            .unwrap()
            .contains("could not be read")
    );
    // Choosing no file at all is fine.
    h.click("import-file");
    h.settle();
    h.cx.simulate_path_prompt_response(|_| None);
    h.settle();
    h.click("import-cancel");
    assert!(h.saved().await.hosts.is_empty());
}
