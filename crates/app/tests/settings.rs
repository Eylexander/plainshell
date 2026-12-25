mod common;

use std::fs;

use common::{Harness, PASSWORD, known, server::TestServer, shortcut};
use gpui_kit::{
    TestAppContext,
    component::{ActiveTheme, WindowExt},
};
use plainshell::settings::{Settings, ThemeChoice};
use plainshell_vault::{Contents, Secret, Vault, VaultError};

fn settings(h: &mut Harness) -> Settings {
    h.ui(|_, cx| Settings::get(cx).clone())
}

/// The settings as the next start will find them.
fn saved(h: &Harness) -> serde_json::Value {
    let file = fs::read(h.path.with_file_name("settings.json")).unwrap();
    serde_json::from_slice(&file).unwrap()
}

async fn open(cx: &TestAppContext) -> Harness {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.click("settings");
    h
}

#[gpui_kit::test]
async fn the_theme_changes_at_once(cx: &mut TestAppContext) {
    let mut h = open(cx).await;
    let dark = |h: &mut Harness| h.ui(|_, cx| cx.theme().is_dark());
    assert!(!dark(&mut h), "the system is light in tests");
    h.click("theme-dark");
    assert!(dark(&mut h));
    assert_eq!(settings(&mut h).theme, ThemeChoice::Dark);
    assert_eq!(saved(&h)["theme"], "dark");
    h.click("theme-light");
    assert!(!dark(&mut h));
    h.click("theme-dark");
    h.click("theme-system");
    assert!(!dark(&mut h));
    // It holds for the lock screen too.
    h.click("theme-dark");
    h.click("lock");
    h.settle();
    assert!(h.exists("gate"));
    assert!(dark(&mut h));
}

#[gpui_kit::test]
async fn text_size_reaches_terminals(cx: &mut TestAppContext) {
    let server = TestServer::start(common::server::Rules {
        password: Some("hunter2"),
        ..Default::default()
    });
    let (host, trusted) = known(&server, "web", "hunter2");
    let contents = Contents {
        hosts: vec![host.clone()],
        known_servers: vec![trusted],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.double_click(format!("host-{}", host.id));
    h.wait_screen("$");
    let resizes = || {
        let log = server.log();
        log.iter().filter(|l| l.starts_with("resize")).count()
    };

    let before = resizes();
    h.press(shortcut::LARGER);
    h.press(shortcut::LARGER);
    assert_eq!(settings(&mut h).text_size, 16);
    h.wait_until("a new size", |_| resizes() > before);
    h.press(shortcut::SMALLER);
    assert_eq!(saved(&h)["text_size"], 15);
    h.press(shortcut::NORMAL);
    assert_eq!(settings(&mut h).text_size, 14);

    h.palette();
    h.pick("Larger text");
    assert_eq!(settings(&mut h).text_size, 15);

    h.click("settings");
    assert_eq!(h.label("text-size").as_deref(), Some("Text size 15"));
    h.click("text-smaller");
    assert_eq!(h.label("text-size").as_deref(), Some("Text size 14"));
    for _ in 0..10 {
        h.click("text-smaller");
    }
    assert_eq!(settings(&mut h).text_size, 8);
}

#[gpui_kit::test]
async fn a_new_master_password(cx: &mut TestAppContext) {
    let mut h = open(cx).await;
    let try_with = |h: &mut Harness, current: &str, new: &str, repeat: &str| {
        h.fill("password-current", current);
        h.fill("password-new", new);
        h.fill("password-repeat", repeat);
        h.click("password-change");
        h.settle();
    };
    let new = "a brand new one";
    try_with(&mut h, PASSWORD, "short", "short");
    let error = h.label("password-new-error").unwrap();
    assert!(error.contains("at least 8"), "{error}");
    try_with(&mut h, PASSWORD, new, "a brand new two");
    let error = h.label("password-repeat-error");
    assert_eq!(error.as_deref(), Some("The passwords do not match."));
    try_with(&mut h, "not the password", new, new);
    let error = h.label("password-current-error");
    assert_eq!(error.as_deref(), Some("That password is not right."));
    assert!(!h.exists("password-changed"));

    try_with(&mut h, PASSWORD, new, new);
    assert!(h.exists("password-changed"));
    assert_eq!(h.field("password-current"), "", "nothing stays behind");
    // Twice in a row works too.
    let last = "an even newer one";
    try_with(&mut h, PASSWORD, last, last);
    assert!(h.exists("password-current-error"));
    try_with(&mut h, new, last, last);
    assert!(h.exists("password-changed"));

    // This device still opens it without asking.
    let key = h.store.0.lock().unwrap().clone().unwrap();
    h.click("lock");
    h.settle();
    drop(Vault::open_with_key(&h.path, &key).unwrap());
    let with = |password: &str| Vault::open(&h.path, &Secret::new(password.into()));
    assert!(matches!(with(PASSWORD), Err(VaultError::WrongPassword)));
    assert!(matches!(with(new), Err(VaultError::WrongPassword)));
    with(last).unwrap();
}

#[gpui_kit::test]
async fn remembering_can_be_switched(cx: &mut TestAppContext) {
    let mut h = open(cx).await;
    let remembered = |h: &Harness| h.store.0.lock().unwrap().is_some();
    assert!(remembered(&h));
    h.click("remember");
    assert!(!remembered(&h));
    // Changing the password does not turn it on again.
    h.fill("password-current", PASSWORD);
    h.fill("password-new", "a brand new one");
    h.fill("password-repeat", "a brand new one");
    h.press("enter");
    h.settle();
    assert!(h.exists("password-changed"));
    assert!(!remembered(&h));
    h.click("remember");
    assert!(remembered(&h));
}

#[gpui_kit::test]
async fn about_names_the_version(cx: &mut TestAppContext) {
    let mut h = open(cx).await;
    let version = format!("{} {}", plainshell::NAME, env!("CARGO_PKG_VERSION"));
    assert_eq!(h.label("version"), Some(version));
}

#[gpui_kit::test]
async fn problems_with_saving_are_told(cx: &mut TestAppContext) {
    let mut h = open(cx).await;
    // Something else is in the way.
    fs::create_dir(h.path.with_file_name("settings.json.tmp")).unwrap();
    h.click("theme-dark");
    assert_eq!(settings(&mut h).theme, ThemeChoice::Dark, "for now");
    assert_eq!(h.ui(|window, cx| window.notifications(cx).len()), 1);
}

#[gpui_kit::test]
async fn the_window_size_is_kept(cx: &mut TestAppContext) {
    let mut h = open(cx).await;
    assert!(h.close_window());
    let window = &saved(&h)["window"];
    assert_eq!(*window, serde_json::json!([720.0, 514.0]));
}
