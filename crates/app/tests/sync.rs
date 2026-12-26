mod common;

use std::{fs, time::Duration};

use common::{Harness, PASSWORD, cloud::Computer, host, row};
use gpui_kit::{TestAppContext, component::WindowExt, test::TestWindowExt};
use plainshell_vault::{KeyId, Secret, StoredKey};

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

/// Lets threads finish what they should not do.
fn linger(h: &mut Harness) {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(5));
        h.settle();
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
