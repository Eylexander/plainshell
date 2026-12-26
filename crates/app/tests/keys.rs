mod common;

use common::{
    Harness, host, private_key,
    server::{Rules, TestServer},
};
use gpui_kit::TestAppContext;
use plainshell_vault::{Auth, Contents};
use russh::keys::PublicKey;

async fn import(h: &mut Harness, name: &str, private: &str) {
    h.fill("key-name", name);
    h.fill("key-private", private);
    h.click("key-import");
    h.settle();
}

/// Copies the public half of the first key.
async fn copy_public(cx: &mut TestAppContext, saved: &Contents) -> String {
    let mut h = Harness::unlocked(cx, saved.clone()).await;
    h.page("keys");
    h.click(format!("key-copy-{}", saved.keys[0].id));
    h.settle();
    h.clipboard().unwrap()
}

#[gpui_kit::test]
async fn imports_a_pasted_key_and_offers_it_to_hosts(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    assert!(h.exists("keys-empty"));
    let private = private_key("");
    import(&mut h, "laptop", &private).await;
    assert_eq!(h.label("key-error"), None);
    assert!(!h.exists("keys-empty"));

    h.page("new-host");
    h.fill("host-address", "web");
    h.fill("host-username", "admin");
    h.click("auth-key");
    h.click("host-save");

    let saved = h.saved().await;
    assert_eq!(saved.keys[0].name, "laptop");
    assert_eq!(saved.keys[0].algorithm, "ssh-ed25519");
    assert!(saved.keys[0].fingerprint.starts_with("SHA256:"));
    assert_eq!(saved.keys[0].private.expose().trim(), private.trim());
    assert_eq!(saved.hosts[0].auth, Auth::Key(saved.keys[0].id));
}

#[gpui_kit::test]
async fn encrypted_key_asks_for_its_passphrase(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    assert!(!h.exists("key-passphrase"));
    import(&mut h, "laptop", &private_key("open sesame")).await;
    assert_eq!(
        h.label("key-passphrase-error").as_deref(),
        Some("This key is protected by a passphrase.")
    );
    assert!(h.visible("key-passphrase"), "without scrolling to find it");
    h.fill("key-passphrase", "wrong");
    h.click("key-import");
    h.settle();
    assert_eq!(
        h.label("key-passphrase-error").as_deref(),
        Some("That passphrase does not open this key.")
    );
    h.fill("key-passphrase", "open sesame");
    h.click("key-import");
    h.settle();

    let saved = h.saved().await;
    assert_eq!(
        saved.keys[0].passphrase.as_ref().unwrap().expose(),
        "open sesame"
    );
}

#[gpui_kit::test]
async fn rejects_other_text_and_duplicates(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    import(&mut h, "nonsense", "hello").await;
    assert_eq!(
        h.label("key-private-error").as_deref(),
        Some("This is not a private key the app can read.")
    );

    let private = private_key("");
    import(&mut h, "laptop", &private).await;
    import(&mut h, "again", &private).await;
    assert_eq!(
        h.label("key-private-error").as_deref(),
        Some("This key is already saved as \u{201c}laptop\u{201d}.")
    );
    assert_eq!(h.saved().await.keys.len(), 1);
}

#[gpui_kit::test]
async fn key_in_use_cannot_be_deleted(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    import(&mut h, "laptop", &private_key("")).await;
    let mut contents = h.saved().await;
    let mut web = host("web");
    web.auth = Auth::Key(contents.keys[0].id);
    contents.hosts = vec![web];
    let delete = format!("key-delete-{}", contents.keys[0].id);

    let mut h = Harness::unlocked(cx, contents.clone()).await;
    h.page("keys");
    h.click(delete.clone());
    h.settle();
    assert_eq!(
        h.label("key-error").as_deref(),
        Some("This key is still used by: web")
    );

    contents.hosts.clear();
    let mut h = Harness::unlocked(cx, contents).await;
    h.page("keys");
    h.click(delete);
    h.settle();
    h.click("ok");
    h.settle();
    assert!(h.exists("keys-empty"));
    assert!(h.saved().await.keys.is_empty());
}

#[gpui_kit::test]
async fn a_new_key_signs_in_after_its_public_half_is_on_the_server(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    h.fill("key-name", "desk");
    h.click("key-create");
    h.settle();
    let mut saved = h.saved().await;
    let key = saved.keys[0].clone();
    assert_eq!((&*key.name, &*key.algorithm), ("desk", "ssh-ed25519"));

    let public = copy_public(cx, &saved).await;
    assert!(public.starts_with("ssh-ed25519 ") && public.ends_with(" desk"));

    let server = TestServer::start(Rules {
        key: Some(PublicKey::from_openssh(&public).unwrap()),
        ..Default::default()
    });
    let (mut web, trusted) = common::known(&server, "web", "");
    web.auth = Auth::Key(key.id);
    saved.hosts = vec![web.clone()];
    saved.known_servers = vec![trusted];
    let mut h = Harness::unlocked(cx, saved).await;
    h.connect(&web);
    h.wait_screen("welcome");
}

#[gpui_kit::test]
async fn creating_a_key_does_not_lose_a_pasted_one(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    h.fill("key-private", "something");
    h.click("key-create");
    h.settle();
    assert_eq!(
        h.label("key-private-error").as_deref(),
        Some("To create a new key instead, clear this field.")
    );
    assert!(h.exists("keys-empty"));
}

#[gpui_kit::test]
async fn an_encrypted_key_gives_its_public_half(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("keys");
    import(&mut h, "laptop", &private_key("open sesame")).await;
    h.fill("key-passphrase", "open sesame");
    h.click("key-import");
    h.settle();
    let saved = h.saved().await;
    assert!(copy_public(cx, &saved).await.ends_with(" laptop"));
}
