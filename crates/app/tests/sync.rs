mod common;

use std::{
    fs,
    io::ErrorKind,
    net::{SocketAddr, TcpListener},
    time::{Duration, Instant},
};

use common::{
    Harness, PASSWORD,
    cloud::{ACCOUNT, Computer, SyncServer, accounts, invite},
    host, row,
};
use gpui_kit::{TestAppContext, VisualTestContext, component::WindowExt, test::TestWindowExt};
use plainshell_sync::protocol::SignUp;
use plainshell_vault::{Auth, Contents, Host, KeyId, Secret, StoredKey, Vault};

const MINUTE: Duration = Duration::from_secs(60);

fn add(h: &mut Harness, name: &str) {
    h.page("new-host");
    h.fill("host-name", name);
    h.fill("host-address", "example.com");
    h.fill("host-username", "admin");
    h.click("host-save");
    h.settle();
}

fn notes(h: &mut Harness) -> usize {
    h.ui(|window, cx| window.notifications(cx).len())
}

/// Lets threads finish, also those that do what they should not.
fn linger(h: &mut Harness) {
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(5));
        h.settle();
        let time = start.elapsed();
        // Under load, a round can take much longer than usual.
        let syncing = h
            .session
            .read_with(&h.cx, |session, cx| session.is_syncing(cx));
        if time > Duration::from_millis(100) && (!syncing || time > Duration::from_secs(30)) {
            return;
        }
    }
}

#[gpui_kit::test]
async fn hosts_go_both_ways(cx: &mut TestAppContext) {
    let web = host("web");
    let (mut h, _server, mut other) = Harness::synced(cx, &[&web]).await;
    // At once after a change here.
    add(&mut h, "from-app");
    h.wait_elsewhere(&mut other, &["from-app", "web"]);
    // A change elsewhere takes until the next look.
    let new = host("from-laptop");
    other.change(|c| c.upsert_host(new.clone()));
    h.pass(5 * MINUTE);
    h.wait_until("the new host", |window| {
        window.try_find(row(&new)).is_some()
    });
    other.change(|c| c.remove_host(new.id));
    h.pass(5 * MINUTE);
    h.wait_until("it to go", |window| window.try_find(row(&new)).is_none());
    assert_eq!(notes(&mut h), 0);
}

/// Goes to another program and comes back.
fn return_to_it(h: &mut Harness) {
    VisualTestContext::from_window(h.window, &h.cx).deactivate_window();
    h.ui(|window, _| window.activate_window());
    h.settle();
}

#[gpui_kit::test]
async fn it_looks_when_the_user_comes_back(cx: &mut TestAppContext) {
    let (mut h, _server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    let new = host("from-laptop");
    other.change(|c| c.upsert_host(new.clone()));
    // Not each time, when it has just looked.
    return_to_it(&mut h);
    linger(&mut h);
    assert!(!h.exists(row(&new)));
    h.pass(MINUTE);
    return_to_it(&mut h);
    h.wait_until("the new host", |window| {
        window.try_find(row(&new)).is_some()
    });
}

#[gpui_kit::test]
async fn it_looks_when_the_vault_opens(cx: &mut TestAppContext) {
    let (mut h, _server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    h.page("lock");
    h.wait_for("gate-submit").await;
    let new = host("from-laptop");
    other.change(|c| c.upsert_host(new.clone()));
    h.fill("gate-password", PASSWORD);
    h.click("gate-submit");
    h.wait_until("the new host", |window| {
        window.try_find(row(&new)).is_some()
    });
}

#[gpui_kit::test]
async fn without_a_connection_everything_works(cx: &mut TestAppContext) {
    let (mut h, mut server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    server.stop();
    add(&mut h, "offline-1");
    linger(&mut h);
    add(&mut h, "offline-2");
    linger(&mut h);
    assert_eq!(notes(&mut h), 0);
    server.start();
    h.pass(5 * MINUTE);
    h.wait_elsewhere(&mut other, &["offline-1", "offline-2", "web"]);
}

#[gpui_kit::test]
async fn an_old_backup_loses_nothing(cx: &mut TestAppContext) {
    let (mut h, mut server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    h.wait_elsewhere(&mut other, &["web"]);
    linger(&mut h);
    server.stop();
    let file = server.data().join("sync.db");
    let backup = fs::read(&file).unwrap();
    server.start();
    add(&mut h, "from-app");
    h.wait_elsewhere(&mut other, &["from-app", "web"]);
    other.change(|c| c.upsert_host(host("from-laptop")));
    linger(&mut h);
    server.stop();
    fs::write(&file, backup).unwrap();
    server.start();

    // The app has never seen the last one, which is only on the laptop now.
    add(&mut h, "later");
    h.wait_elsewhere(&mut other, &["from-app", "from-laptop", "later", "web"]);
    h.pass(5 * MINUTE);
    linger(&mut h);
    let saved = h.saved().await;
    assert_eq!(saved.hosts.len(), 4);
}

#[gpui_kit::test]
async fn an_open_form_is_left_alone(cx: &mut TestAppContext) {
    let web = host("web");
    let (mut h, _server, mut other) = Harness::synced(cx, &[&web, &host("db")]).await;
    h.select(&web);
    h.click(format!("edit-{}", web.id));
    h.fill("host-name", "renamed");
    other.change(|c| c.remove_host(web.id));
    h.pass(5 * MINUTE);
    linger(&mut h);
    assert_eq!(h.field("host-name"), "renamed");
    h.click("host-save");
    h.wait_elsewhere(&mut other, &["db", "renamed"]);
    assert!(h.exists(row(&web)));
}

#[gpui_kit::test]
async fn a_key_that_is_gone_is_not_saved(cx: &mut TestAppContext) {
    let web = host("web");
    let (mut h, _server, mut other) = Harness::synced(cx, &[&web]).await;
    let key = StoredKey {
        id: KeyId::new(),
        name: "from-laptop".into(),
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:abc".into(),
        private: Secret::new("not a real one".into()),
        passphrase: None,
    };
    let id = key.id;
    let with_key = Host {
        auth: Auth::Key(id),
        ..web.clone()
    };
    other.change(|c| {
        c.upsert_key(key);
        c.upsert_host(with_key);
    });
    h.pass(5 * MINUTE);
    linger(&mut h);
    h.select(&web);
    h.click(format!("edit-{}", web.id));
    // While the form is open, the laptop stops using the key and deletes it.
    other.change(|c| {
        c.upsert_host(web.clone());
        c.remove_key(id).unwrap();
    });
    h.pass(5 * MINUTE);
    linger(&mut h);
    h.click("host-save");
    assert_eq!(
        h.label("host-error").as_deref(),
        Some("This key was deleted on another computer. Choose another one.")
    );
    let saved = h.saved().await;
    assert_eq!(saved.hosts, [web]);
}

#[gpui_kit::test]
async fn keys_from_elsewhere_appear_on_their_page(cx: &mut TestAppContext) {
    let (mut h, _server, mut other) = Harness::synced(cx, &[]).await;
    h.page("keys");
    h.fill("key-name", "half typed");
    let id = KeyId::new();
    let key = StoredKey {
        id,
        name: "from-laptop".into(),
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:abc".into(),
        private: Secret::new("not a real one".into()),
        passphrase: None,
    };
    other.change(|c| c.upsert_key(key));
    h.pass(5 * MINUTE);
    h.wait_until("the key", |window| {
        window.try_find(format!("key-delete-{id}")).is_some()
    });
    assert_eq!(h.field("key-name"), "half typed");
}

#[gpui_kit::test]
async fn being_signed_out_is_said_once(cx: &mut TestAppContext) {
    let (mut h, server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    let client = server.client();
    client
        .sign_out(&other.token(), common::cloud::id(1))
        .unwrap();
    for _ in 0..50 {
        linger(&mut h);
        if notes(&mut h) > 0 {
            break;
        }
        h.pass(5 * MINUTE);
    }
    assert_eq!(notes(&mut h), 1);
    // The vault still works, and nobody is told again.
    add(&mut h, "from-app");
    h.pass(5 * MINUTE);
    linger(&mut h);
    h.pass(10 * MINUTE);
    linger(&mut h);
    // The first one is gone by itself.
    assert_eq!(notes(&mut h), 0);
    other.sync();
    assert_eq!(other.names(), ["web"]);
}

#[gpui_kit::test]
async fn locking_during_a_round(cx: &mut TestAppContext) {
    let (mut h, server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    for n in 0..5 {
        add(&mut h, &format!("host-{n}"));
        h.page("lock");
        h.wait_for("gate-submit").await;
        linger(&mut h);
        h.fill("gate-password", PASSWORD);
        h.click("gate-submit");
        h.wait_for("new-host").await;
    }
    let expected = ["host-0", "host-1", "host-2", "host-3", "host-4", "web"];
    h.wait_elsewhere(&mut other, &expected);
    // Another computer finds the same.
    let third = Computer::new(server.client(), PASSWORD);
    assert_eq!(third.names(), expected);
}

/// The settings of an app that does not sync yet.
async fn settings(cx: &TestAppContext, hosts: &[&Host]) -> Harness {
    let contents = Contents {
        hosts: hosts.iter().map(|h| (*h).clone()).collect(),
        ..Contents::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.page("settings");
    h
}

/// Fills in the form and sends it.
fn submit(h: &mut Harness, address: &str, account: &str, password: &str) {
    h.fill("sync-server", address);
    h.fill("sync-account", account);
    h.fill("sync-password", password);
    h.click("sync-submit");
}

fn wait_status(h: &mut Harness, start: &'static str) {
    h.wait_until(start, |window| {
        let status = window.try_find("sync-status");
        status.is_some_and(|e| e.label().is_some_and(|text| text.starts_with(start)))
    });
}

fn change_password(h: &mut Harness, new: &str) {
    h.fill("password-current", PASSWORD);
    h.fill("password-new", new);
    h.fill("password-repeat", new);
    h.click("password-change");
}

fn opens(h: &Harness, password: &str) -> bool {
    Vault::open(&h.path, &Secret::new(password.into())).is_ok()
}

const NEW: &str = "another long password";

#[gpui_kit::test]
async fn creating_an_account(cx: &mut TestAppContext) {
    let server = SyncServer::with(|config| config.sign_up = SignUp::Invitation);
    let mut h = settings(cx, &[&host("web")]).await;
    submit(&mut h, &server.address(), "Anna", PASSWORD);
    let text = "This server needs a valid invitation code. Each works once, for a week.";
    h.wait_label("sync-invitation-error", text);
    let code = invite(&server);
    h.fill("sync-invitation", &format!(" {code} "));
    h.click("sync-submit");
    wait_status(&mut h, "Synced at");
    let place = server.address().replace("http://", "");
    assert_eq!(h.label("sync-link"), Some(format!("anna on {place}")));
    assert!(!h.exists("sync-submit"));

    let mut other = Computer::new(server.client(), PASSWORD);
    assert_eq!(other.names(), ["web"]);
    add(&mut h, "later");
    h.wait_elsewhere(&mut other, &["later", "web"]);
}

#[gpui_kit::test]
async fn signing_in_with_a_vault(cx: &mut TestAppContext) {
    let server = SyncServer::open();
    let mut other = Computer::first(server.client(), NEW, &[&host("web")]);
    let mut h = settings(cx, &[&host("db")]).await;
    h.click("sync-mode-sign-in");
    assert!(!h.exists("sync-invitation"));
    submit(&mut h, &server.address(), ACCOUNT, NEW);
    wait_status(&mut h, "Synced at");
    h.wait_elsewhere(&mut other, &["db", "web"]);
    assert_eq!(h.saved_with(NEW).await.hosts.len(), 2);

    // This device still opens it without asking.
    let key = h.store.0.lock().unwrap().clone().unwrap();
    drop(Vault::open_with_key(&h.path, &key).unwrap());
    assert!(opens(&h, NEW));
    assert!(!opens(&h, PASSWORD));
}

#[gpui_kit::test]
async fn problems_are_next_to_their_field(cx: &mut TestAppContext) {
    let mut server = SyncServer::with(|config| config.sign_up = SignUp::Closed);
    let mut h = settings(cx, &[]).await;
    let address = server.address();
    let mut wrong = |address: &str, account: &str, password: &str, id: &'static str, text: &str| {
        submit(&mut h, address, account, password);
        h.wait_until(text, |window| {
            let error = window.try_find(id);
            error.is_some_and(|e| e.label().is_some_and(|label| label.starts_with(text)))
        });
        h.settle();
    };
    let server_error = "sync-server-error";
    wrong(
        "",
        ACCOUNT,
        PASSWORD,
        server_error,
        "This is not an address",
    );
    let text = "The address must start with https://";
    wrong("http://example.com", ACCOUNT, PASSWORD, server_error, text);
    let text = "Use 3 to 32 letters";
    wrong(&address, "a!", PASSWORD, "sync-account-error", text);
    let text = "That password is not right.";
    wrong(&address, ACCOUNT, NEW, "sync-password-error", text);
    let text = "This server does not accept new accounts.";
    wrong(&address, ACCOUNT, PASSWORD, "sync-invitation-error", text);
    server.config.sign_up = SignUp::Open;
    server.stop();
    server.start();
    let _other = Computer::first(server.client(), NEW, &[]);
    let text = "Someone has this name already.";
    wrong(&address, ACCOUNT, PASSWORD, "sync-account-error", text);
    server.stop();
    let text = "The sync server could not be reached";
    wrong(&address, ACCOUNT, PASSWORD, server_error, text);
    server.start();

    h.click("sync-mode-sign-in");
    assert!(!h.exists(server_error), "that was about something else");
    submit(&mut h, &address, ACCOUNT, PASSWORD);
    h.wait_label(
        "sync-password-error",
        "The account or the password is not right.",
    );
    assert!(opens_while_open(&h));
}

/// Nothing was changed on the way.
fn opens_while_open(h: &Harness) -> bool {
    let key = h.store.0.lock().unwrap().clone().unwrap();
    let copy = h.path.with_file_name("copy");
    fs::copy(&h.path, &copy).unwrap();
    Vault::open_with_key(&copy, &key).is_ok_and(|vault| vault.link().is_none())
}

#[gpui_kit::test]
async fn a_short_master_password(cx: &mut TestAppContext) {
    const SHORT: &str = "only eight";
    let server = SyncServer::open();
    let mut h = Harness::start(cx, |path, store| {
        let vault = Vault::create(path, &Secret::new(SHORT.into())).unwrap();
        plainshell::device::Device::store(store, vault.data_key()).unwrap();
    })
    .await;
    h.wait_for("new-host").await;
    h.page("settings");
    submit(&mut h, &server.address(), ACCOUNT, SHORT);
    h.wait_label(
        "sync-password-error",
        "Sync needs a master password of at least 12 characters. Change it first.",
    );
    assert_eq!(accounts(&server), 0);
    // The form knows about the new one.
    h.fill("password-current", SHORT);
    h.fill("password-new", NEW);
    h.fill("password-repeat", NEW);
    h.click("password-change");
    h.wait_shown("password-changed");
    submit(&mut h, &server.address(), ACCOUNT, NEW);
    wait_status(&mut h, "Synced at");
    // And from now on it has to stay long.
    h.fill("password-current", NEW);
    h.fill("password-new", SHORT);
    h.fill("password-repeat", SHORT);
    h.click("password-change");
    h.wait_label(
        "password-new-error",
        "Sync needs a master password of at least 12 characters.",
    );
}

#[gpui_kit::test]
async fn signing_out_the_other_computer(cx: &mut TestAppContext) {
    let (mut h, _server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    h.page("settings");
    wait_status(&mut h, "Synced at");
    // Its name comes along with this.
    other.change(|c| c.upsert_host(host("db")));
    h.click("sync-now");
    h.wait_label("sync-computer-0", "desktop, this computer");
    h.wait_label("sync-computer-1", "laptop, seen today");
    assert!(!h.exists("sync-sign-out-0"));
    h.click("sync-sign-out-1");
    h.wait_shown("ok");
    assert!(!other.is_signed_out());
    h.click("ok");
    h.wait_until("it to go", |window| {
        window.try_find("sync-computer-1").is_none()
    });
    assert!(other.is_signed_out());
    assert!(h.exists("sync-computer-0"));
}

#[gpui_kit::test]
async fn a_new_password_reaches_the_other_computer(cx: &mut TestAppContext) {
    let (mut h, server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    // Goes along, although the app has not seen it yet.
    other.change(|c| c.upsert_host(host("db")));
    h.page("settings");
    change_password(&mut h, NEW);
    h.wait_shown("password-changed");
    assert!(other.is_signed_out());
    let mut other = Computer::new(server.client(), NEW);
    assert_eq!(other.names(), ["db", "web"]);
    // Both go on.
    add(&mut h, "later");
    h.wait_elsewhere(&mut other, &["db", "later", "web"]);
    assert_eq!(h.saved_with(NEW).await.hosts.len(), 3);
    assert!(opens(&h, NEW));
}

#[gpui_kit::test]
async fn no_new_password_without_a_connection(cx: &mut TestAppContext) {
    let (mut h, mut server, other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    server.stop();
    h.page("settings");
    change_password(&mut h, NEW);
    h.wait_label(
        "password-repeat-error",
        "The sync server could not be reached, so the password stays as it was.",
    );
    server.start();
    assert!(!other.is_signed_out());
    h.saved().await;
    assert!(opens(&h, PASSWORD));
}

#[gpui_kit::test]
async fn a_new_password_that_was_not_saved_here(cx: &mut TestAppContext) {
    let (mut h, _server, other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    // Something else is in the way.
    let mut obstacle = h.path.clone().into_os_string();
    obstacle.push(".tmp");
    fs::create_dir(&obstacle).unwrap();
    h.page("settings");
    change_password(&mut h, NEW);
    h.wait_shown("password-repeat-error");
    let text = h.label("password-repeat-error").unwrap();
    assert!(
        text.contains("The sync server has the new password"),
        "{text}"
    );
    assert!(other.is_signed_out());
    fs::remove_dir(&obstacle).unwrap();

    h.fill("sync-password", PASSWORD);
    h.click("sync-again");
    h.wait_label(
        "sync-password-error",
        "The account or the password is not right.",
    );
    h.fill("sync-password", NEW);
    h.click("sync-again");
    wait_status(&mut h, "Synced at");
    assert_eq!(h.saved_with(NEW).await.hosts.len(), 1);
    assert!(opens(&h, NEW));
}

#[gpui_kit::test]
async fn signing_in_again(cx: &mut TestAppContext) {
    let (mut h, server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    let client = server.client();
    client
        .sign_out(&other.token(), common::cloud::id(1))
        .unwrap();
    add(&mut h, "meanwhile");
    h.page("settings");
    h.wait_shown("sync-again");
    let text = "This computer was signed out of sync.";
    assert_eq!(h.label("sync-status").as_deref(), Some(text));
    assert!(!h.exists("sync-now"));
    h.fill("sync-password", PASSWORD);
    h.press("enter");
    wait_status(&mut h, "Synced at");
    h.wait_elsewhere(&mut other, &["meanwhile", "web"]);
    // It is still the same computer to the server.
    assert_eq!(client.devices(&other.token()).unwrap().len(), 2);
}

#[gpui_kit::test]
async fn turning_off(cx: &mut TestAppContext) {
    let (mut h, mut server, other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    h.page("settings");
    h.click("sync-off");
    h.wait_shown("sync-submit");
    let client = server.client();
    for _ in 0..100 {
        if client.devices(&other.token()).unwrap().len() == 1 {
            break;
        }
        linger(&mut h);
    }
    assert_eq!(client.devices(&other.token()).unwrap().len(), 1);

    // Nothing is asked from now on.
    let address: SocketAddr = server.config.listen;
    server.stop();
    let listener = TcpListener::bind(address).unwrap();
    listener.set_nonblocking(true).unwrap();
    add(&mut h, "from-app");
    h.pass(5 * MINUTE);
    linger(&mut h);
    let nobody = listener.accept().unwrap_err();
    assert_eq!(nobody.kind(), ErrorKind::WouldBlock);
    let saved = h.saved().await;
    assert_eq!(saved.hosts.len(), 2);
    assert!(saved.sync.is_none());
}

#[gpui_kit::test]
async fn turning_off_without_a_connection(cx: &mut TestAppContext) {
    let (mut h, mut server, _other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    server.stop();
    h.page("settings");
    h.click("sync-off");
    h.wait_shown("sync-submit");
    linger(&mut h);
    assert_eq!(notes(&mut h), 0);
}

#[gpui_kit::test]
async fn deleting_the_account(cx: &mut TestAppContext) {
    let (mut h, server, other) = Harness::synced(cx, &[&host("web")]).await;
    linger(&mut h);
    h.page("settings");
    h.click("sync-delete");
    h.fill("sync-password", NEW);
    h.click("sync-delete-confirm");
    h.wait_label("sync-password-error", "That password is not right.");
    assert_eq!(accounts(&server), 1);
    h.click("sync-cancel");
    assert!(!h.exists("sync-delete-confirm"));
    h.click("sync-delete");
    assert_eq!(h.field("sync-password"), "");
    h.fill("sync-password", PASSWORD);
    h.click("sync-delete-confirm");
    h.wait_shown("sync-submit");
    assert_eq!(accounts(&server), 0);
    assert!(other.is_signed_out());
    let saved = h.saved().await;
    assert_eq!(saved.hosts.len(), 1);
    assert!(saved.sync.is_none());
}

#[gpui_kit::test]
async fn everything_can_be_reached_with_tab(cx: &mut TestAppContext) {
    let (mut h, server, mut other) = Harness::synced(cx, &[&host("web")]).await;
    other.change(|c| c.upsert_host(host("db")));
    h.page("settings");
    wait_status(&mut h, "Synced at");
    h.click("sync-now");
    wait_status(&mut h, "Synced at");
    h.wait_shown("sync-computer-1");
    tab_through(
        &mut h,
        &["sync-now", "sync-sign-out-1", "sync-off", "sync-delete"],
    );
    h.press("enter");
    tab_through(
        &mut h,
        &["sync-password", "sync-delete-confirm", "sync-cancel"],
    );
    h.press("enter");
    let client = server.client();
    client
        .sign_out(&other.token(), common::cloud::id(1))
        .unwrap();
    h.click("sync-now");
    h.wait_shown("sync-again");
    tab_through(&mut h, &["sync-password", "sync-again", "sync-off"]);
    h.press("enter");
    h.wait_shown("sync-submit");
    let fields = [
        "sync-server",
        "sync-account",
        "sync-invitation",
        "sync-password",
    ];
    tab_through(&mut h, &["sync-mode-create"]);
    tab_through(&mut h, &fields);
    tab_through(&mut h, &["sync-submit"]);
}

/// Ends with the last one, in this order.
fn tab_through(h: &mut Harness, ids: &[&'static str]) {
    for id in ids {
        let reached = (0..60).any(|_| {
            h.press("tab");
            h.ui(|window, _| {
                let found = window.try_find(*id);
                found.is_some_and(|e| e.try_focused() == Ok(Some(true)))
            })
        });
        assert!(reached, "Tab never reaches {id}");
    }
}
