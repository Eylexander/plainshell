mod common;

use common::{Harness, PASSWORD};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use plainshell_vault::{Secret, Vault};

fn existing_vault(path: &std::path::Path, _: &common::MemoryStore) {
    Vault::create(path, &Secret::new(PASSWORD.into())).unwrap();
}

#[gpui_kit::test]
async fn first_run_creates_a_vault(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, |_, _| ()).await;
    assert_eq!(h.label("gate").as_deref(), Some("Create your vault"));
    h.fill("gate-password", PASSWORD);
    h.fill("gate-confirm", PASSWORD);
    h.click("gate-submit");
    h.wait_for("hosts-empty").await;
    assert_eq!(h.label("hosts-empty").as_deref(), Some("No hosts yet"));
    assert!(h.path.exists());
    assert!(h.store.0.lock().unwrap().is_none(), "remembering is opt-in");
}

#[gpui_kit::test]
async fn bad_new_passwords_create_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, |_, _| ()).await;
    h.fill("gate-password", "short");
    h.fill("gate-confirm", "short");
    h.click("gate-submit");
    assert_eq!(
        h.label("gate-error").as_deref(),
        Some("Use at least 8 characters.")
    );

    h.fill("gate-password", PASSWORD);
    h.fill("gate-confirm", "something else");
    h.click("gate-submit");
    assert_eq!(
        h.label("gate-error").as_deref(),
        Some("The passwords do not match.")
    );
    assert!(!h.path.exists());
}

#[gpui_kit::test]
async fn wrong_password_can_be_retried(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, existing_vault).await;
    assert_eq!(h.label("gate").as_deref(), Some("Unlock your vault"));
    assert!(!h.exists("gate-confirm"));
    // The field is ready to type in without clicking it first.
    h.ui(|window, cx| {
        window.input("not the password", cx);
        window.press("enter", cx);
    });
    h.wait_for("gate-error").await;
    assert_eq!(
        h.label("gate-error").as_deref(),
        Some("That password is not right, or the vault file is damaged.")
    );
    assert_eq!(
        h.ui(|window, _| window.find("gate-password").focused()),
        Some(true)
    );
    h.fill("gate-password", PASSWORD);
    h.ui(|window, cx| window.press("enter", cx));
    h.wait_for("new-host").await;
}

#[gpui_kit::test]
async fn remembers_only_when_asked(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, existing_vault).await;
    h.click("gate-remember");
    h.fill("gate-password", PASSWORD);
    h.click("gate-submit");
    h.wait_for("new-host").await;
    assert!(h.store.0.lock().unwrap().is_some());

    // Locking asks for the password even on a remembered device.
    h.click("lock");
    h.wait_for("gate-submit").await;
    h.settle();
    assert!(h.exists("gate-submit"));

    h.click("gate-remember");
    h.fill("gate-password", PASSWORD);
    h.click("gate-submit");
    h.wait_for("new-host").await;
    assert!(h.store.0.lock().unwrap().is_none(), "unticking forgets");
}

#[gpui_kit::test]
async fn outdated_remembered_key_falls_back_to_password(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, |path, store| {
        let mut vault = Vault::create(path, &Secret::new("first password".into())).unwrap();
        plainshell::device::Device::store(store, vault.data_key()).unwrap();
        let new = vault.password_change().prepare(
            &Secret::new("first password".into()),
            &Secret::new(PASSWORD.into()),
        );
        vault.apply(&new.unwrap()).unwrap();
    })
    .await;
    h.settle();
    assert_eq!(
        h.label("gate-error"),
        None,
        "nothing is wrong with the vault"
    );
    // Typing works straight away, without clicking the field first.
    h.ui(|window, cx| window.input(PASSWORD, cx));
    h.click("gate-submit");
    h.wait_for("new-host").await;
}
