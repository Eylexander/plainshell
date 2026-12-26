mod common;

use common::{
    Harness, PASSWORD,
    cloud::{ACCOUNT, Computer, SyncServer},
    host, row,
};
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
    h.page("lock");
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

const ACCOUNT_PASSWORD: &str = "the password of the account";

fn sign_in(h: &mut Harness, address: &str, password: &str) {
    h.fill("sync-server", address);
    h.fill("sync-account", ACCOUNT);
    h.fill("sync-password", password);
    h.click("sync-submit");
}

#[gpui_kit::test]
async fn signing_in_at_the_first_start(cx: &mut TestAppContext) {
    let server = SyncServer::open();
    let web = host("web");
    let mut other = Computer::first(server.client(), ACCOUNT_PASSWORD, &[&web]);
    let mut h = Harness::start(cx, |_, _| ()).await;
    h.click("gate-sync");
    assert_eq!(h.label("gate").as_deref(), Some("Sign in to sync"));
    assert!(!h.exists("sync-mode-create") && !h.exists("sync-invitation"));
    assert_eq!(
        h.ui(|window, _| window.find("sync-server").focused()),
        Some(true)
    );
    h.click("gate-remember");
    sign_in(&mut h, &server.address(), ACCOUNT_PASSWORD);
    h.wait_shown("new-host");
    assert!(h.exists(row(&web)));
    assert!(h.store.0.lock().unwrap().is_some());

    // It is a full member from the start.
    h.wait_until("its name on the laptop", |_| {
        other.sync();
        other.vault.devices().values().any(|name| name == "desktop")
    });

    h.page("lock");
    h.wait_for("gate-submit").await;
    assert!(!h.exists("gate-sync"));
    h.fill("gate-password", ACCOUNT_PASSWORD);
    h.click("gate-submit");
    h.wait_for("new-host").await;
    assert!(h.exists(row(&web)));
}

#[gpui_kit::test]
async fn a_wrong_password_creates_no_file(cx: &mut TestAppContext) {
    let mut server = SyncServer::open();
    let address = server.address();
    let _other = Computer::first(server.client(), ACCOUNT_PASSWORD, &[]);
    let mut h = Harness::start(cx, |_, _| ()).await;
    h.click("gate-sync");
    sign_in(&mut h, &address, PASSWORD);
    h.wait_label(
        "sync-password-error",
        "The account or the password is not right.",
    );
    server.stop();
    sign_in(&mut h, &address, ACCOUNT_PASSWORD);
    h.wait_shown("sync-server-error");
    assert!(!h.path.exists());

    // Creating one still works.
    h.click("gate-create");
    assert_eq!(h.label("gate").as_deref(), Some("Create your vault"));
    h.fill("gate-password", PASSWORD);
    h.fill("gate-confirm", PASSWORD);
    h.click("gate-submit");
    h.wait_for("hosts-empty").await;
}

#[gpui_kit::test]
async fn the_button_is_only_there_without_a_vault(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, existing_vault).await;
    assert!(h.exists("gate-submit"));
    assert!(!h.exists("gate-sync"));
}

#[gpui_kit::test]
async fn the_first_screens_fit_the_smallest_window(cx: &mut TestAppContext) {
    let mut h = Harness::start(cx, |_, _| ()).await;
    assert!(h.visible("gate-sync") && h.visible("gate-password"));
    h.click("gate-sync");
    assert!(h.visible("gate-create") && h.visible("sync-server"));
}

#[gpui_kit::test]
async fn a_computer_that_cannot_save_the_vault_is_signed_out_again(cx: &mut TestAppContext) {
    let server = SyncServer::open();
    let other = Computer::first(server.client(), ACCOUNT_PASSWORD, &[]);
    // A folder in the way makes saving fail.
    let mut h = Harness::start(cx, |path, _| {
        std::fs::create_dir(path.with_extension("vault.tmp")).unwrap();
    })
    .await;
    h.click("gate-sync");
    sign_in(&mut h, &server.address(), ACCOUNT_PASSWORD);
    h.wait_shown("sync-password-error");
    let computers = server.client().devices(&other.token()).unwrap();
    assert_eq!(computers.len(), 1);
}
