mod common;

use common::{Harness, host, private_key};
use gpui_kit::TestAppContext;
use plainshell_vault::{Auth, Contents};

async fn import(h: &mut Harness, name: &str, private: &str) {
    h.fill("key-name", name);
    h.fill("key-private", private);
    h.click("key-import");
    h.settle();
}

#[gpui_kit::test]
async fn imports_a_pasted_key_and_offers_it_to_hosts(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.click("keys");
    assert!(h.exists("keys-empty"));
    let private = private_key("");
    import(&mut h, "laptop", &private).await;
    assert_eq!(h.label("key-error"), None);
    assert!(!h.exists("keys-empty"));

    h.click("new-host");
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
    h.click("keys");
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
    h.click("keys");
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
    h.click("keys");
    import(&mut h, "laptop", &private_key("")).await;
    let mut contents = h.saved().await;
    let mut web = host("web");
    web.auth = Auth::Key(contents.keys[0].id);
    contents.hosts = vec![web];
    let delete = format!("key-delete-{}", contents.keys[0].id);

    let mut h = Harness::unlocked(cx, contents.clone()).await;
    h.click("keys");
    h.click(delete.clone());
    h.settle();
    assert_eq!(
        h.label("key-error").as_deref(),
        Some("This key is still used by: web")
    );

    contents.hosts.clear();
    let mut h = Harness::unlocked(cx, contents).await;
    h.click("keys");
    h.click(delete);
    h.settle();
    h.click("ok");
    h.settle();
    assert!(h.exists("keys-empty"));
    assert!(h.saved().await.keys.is_empty());
}
