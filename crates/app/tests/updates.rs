mod common;

use std::{
    sync::{atomic::Ordering::Relaxed, mpsc},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use common::{Harness, PASSWORD, known, server::TestServer};
use gpui_kit::{TestAppContext, component::WindowExt, test::TestWindowExt};
use plainshell::{settings::Settings, updates::Updates};
use plainshell_update::Error;
use plainshell_vault::Contents;

const HOUR: Duration = Duration::from_secs(60 * 60);

async fn open(cx: &TestAppContext, newest: Option<(&'static str, bool)>) -> Harness {
    let h = Harness::unlocked(cx, Contents::default()).await;
    *h.releases.newest.lock().unwrap() = newest;
    h
}

fn wait_label(h: &mut Harness, id: &'static str, label: &str) {
    h.wait_until(label, |window| {
        let found = window.try_find(id);
        found.is_some_and(|e| e.label().is_some_and(|l| l == label))
    });
}

/// Finds the update from the settings, as nothing looks by itself in tests.
fn find(h: &mut Harness) {
    h.page("settings");
    h.click("update-check");
    wait_label(h, "update-status", "Version 0.3.0 is available.");
    // The menu is next to the pages, and the settings have a tab of their own.
    h.click("home");
    h.wait_shown("update");
}

fn checked(h: &mut Harness, change: impl FnOnce(&mut Settings)) {
    h.ui(|_, cx| Settings::change(cx, change).unwrap());
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap().as_secs()
}

/// Gives threads time to do what they should not do.
fn linger(h: &mut Harness) {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(5));
        h.settle();
    }
}

#[gpui_kit::test]
async fn checking_by_hand(cx: &mut TestAppContext) {
    let mut h = open(cx, None).await;
    h.page("settings");
    assert!(!h.exists("update-status"));
    h.click("update-check");
    wait_label(
        &mut h,
        "update-status",
        "GitHub could not be reached: no cable",
    );
    assert_eq!(h.ui(|_, cx| Settings::get(cx).checked), 0);

    *h.releases.newest.lock().unwrap() = Some(("", true));
    h.click("update-check");
    wait_label(&mut h, "update-status", "This is the newest version.");
    h.click("home");
    h.settle();
    assert!(!h.exists("update"));
    h.page("settings");
    assert!(h.ui(|_, cx| Settings::get(cx).checked).abs_diff(now()) < 60);

    *h.releases.newest.lock().unwrap() = Some(("0.3.0", true));
    h.click("update-check");
    wait_label(&mut h, "update-check", "Update to 0.3.0");
    let status = h.label("update-status");
    assert_eq!(status.as_deref(), Some("Version 0.3.0 is available."));
    h.click("home");
    wait_label(&mut h, "update", "Update to 0.3.0");
}

#[gpui_kit::test]
async fn an_update_installs_and_restarts(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    let (step, steps) = mpsc::channel();
    *h.releases.steps.lock().unwrap() = Some(steps);
    find(&mut h);
    h.click("update");
    wait_label(&mut h, "update", "Updating\u{2026} 0%");
    step.send(42).unwrap();
    wait_label(&mut h, "update", "Updating\u{2026} 42%");
    // Not twice.
    h.click("update");
    linger(&mut h);
    assert_eq!(h.releases.log(), ["check", "get"]);

    drop(step);
    h.wait_closed();
    assert_eq!(h.releases.log(), ["check", "get", "install", "restart"]);
}

#[gpui_kit::test]
async fn the_other_ways_to_start_it(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    find(&mut h);
    h.page("settings");
    h.click("update-check");
    h.wait_closed();
    assert_eq!(h.releases.log().last(), Some(&"restart"));

    let mut h = open(cx, Some(("0.3.0", true))).await;
    find(&mut h);
    h.palette();
    h.pick("Update to 0.3.0");
    h.wait_closed();
    assert_eq!(h.releases.log().last(), Some(&"restart"));
}

#[gpui_kit::test]
async fn a_copy_that_cannot_replace_itself(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", false))).await;
    find(&mut h);
    h.click("update");
    h.settle();
    let page = h.cx.opened_url();
    assert_eq!(page.as_deref(), Some("https://example.com/0.3.0"));
    assert_eq!(h.releases.log(), ["check"]);
    assert_eq!(h.label("update").as_deref(), Some("Update to 0.3.0"));
}

#[gpui_kit::test]
async fn connections_and_edits_are_not_lost(cx: &mut TestAppContext) {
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
    *h.releases.newest.lock().unwrap() = Some(("0.3.0", true));
    h.double_click(format!("host-{}", host.id));
    h.wait_screen("$");
    find(&mut h);
    h.page("to-hosts");
    h.click("new-host");
    h.fill("host-name", "half done");

    let asks = |h: &mut Harness| h.ui(|window, cx| window.has_active_dialog(cx));
    h.click("update");
    h.wait_until("a question", |window| window.try_find("ok").is_some());
    assert_eq!(h.releases.log(), ["check", "get", "install"]);
    h.click("cancel");
    h.settle();
    assert!(!asks(&mut h));
    assert!(h.is_open());
    // The form is still there, and so is the offer.
    assert_eq!(h.field("host-name"), "half done");
    assert_eq!(h.label("update").as_deref(), Some("Restart to update"));

    h.click("update");
    h.settle();
    assert!(asks(&mut h));
    h.click("ok");
    h.wait_closed();
    assert_eq!(h.releases.log(), ["check", "get", "install", "restart"]);
}

#[gpui_kit::test]
async fn an_update_that_is_not_allowed_or_fails(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    find(&mut h);
    let notes = |h: &mut Harness| h.ui(|window, cx| window.notifications(cx).len());
    let try_with = |h: &mut Harness, problem, log: &[&str], then| {
        *h.releases.problem.lock().unwrap() = Some(problem);
        h.releases.log.lock().unwrap().clear();
        h.click("update");
        let releases = h.releases.clone();
        h.wait_until("the end", |_| releases.log() == log);
        wait_label(h, "update", then);
        assert!(h.is_open());
    };
    // Closing the system's question needs no comment, and keeps the download.
    let (again, restart) = ("Update to 0.3.0", "Restart to update");
    try_with(&mut h, Error::Declined, &["get", "install"], restart);
    assert_eq!(notes(&mut h), 0);
    try_with(&mut h, Error::Install("full".into()), &["install"], again);
    h.settle();
    assert_eq!(notes(&mut h), 1);
    try_with(&mut h, Error::Declined, &["get", "install"], restart);
    h.click("update");
    h.wait_closed();
}

/// This device may remember the vault, so opening the app again could unlock it.
#[gpui_kit::test]
async fn a_locked_app_does_not_restart(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    let (step, steps) = mpsc::channel();
    *h.releases.steps.lock().unwrap() = Some(steps);
    find(&mut h);
    h.click("update");
    step.send(10).unwrap();
    wait_label(&mut h, "update", "Updating\u{2026} 10%");
    h.click("lock");
    h.wait_shown("gate-submit");
    drop(step);
    let releases = h.releases.clone();
    h.wait_until("the installation", |_| releases.log().contains(&"install"));
    linger(&mut h);
    assert!(h.is_open());
    assert_eq!(h.releases.log(), ["check", "get", "install"]);

    h.fill("gate-password", PASSWORD);
    h.click("gate-submit");
    h.wait_shown("new-host");
    wait_label(&mut h, "update", "Restart to update");
    h.click("update");
    h.wait_closed();
}

#[gpui_kit::test]
async fn looking_once_a_day(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("", true))).await;
    // How often it has asked, once it has the answer.
    let count = |h: &mut Harness, expected: usize| {
        let releases = h.releases.clone();
        h.wait_until("a check", |_| releases.log().len() >= expected);
        while h.ui(|_, cx| Updates::of(cx).read(cx).is_busy()) {
            linger(h);
        }
        linger(h);
        assert_eq!(h.releases.log().len(), expected);
    };
    checked(&mut h, |s| s.updates = false);
    h.ui(|_, cx| Updates::watch(cx));
    count(&mut h, 0);

    checked(&mut h, |s| s.updates = true);
    h.pass(HOUR);
    count(&mut h, 1);
    // It was the newest an hour ago.
    h.pass(HOUR);
    count(&mut h, 1);

    // A day later, without a connection. Nobody asked, so nobody is told, but it tries again.
    *h.releases.newest.lock().unwrap() = None;
    checked(&mut h, |s| s.checked = now() - 25 * 60 * 60);
    for expected in [2, 3] {
        h.pass(HOUR);
        count(&mut h, expected);
    }
    h.page("settings");
    assert!(!h.exists("update-status"));
    h.click("home");

    // A clock that was wrong.
    *h.releases.newest.lock().unwrap() = Some(("0.3.0", true));
    checked(&mut h, |s| s.checked = now() + 1_000_000);
    h.pass(HOUR);
    wait_label(&mut h, "update", "Update to 0.3.0");
    // There is nothing more to find out.
    checked(&mut h, |s| s.checked = 0);
    h.pass(HOUR);
    count(&mut h, 4);
}

#[gpui_kit::test]
async fn an_update_can_download_by_itself(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    checked(&mut h, |s| s.download_updates = true);
    h.ui(|_, cx| Updates::watch(cx));
    wait_label(&mut h, "update", "Restart to update");
    linger(&mut h);
    // On Linux, installing asks for a password, so that waits for the user.
    assert_eq!(h.releases.log(), ["check", "get"]);
    assert!(h.is_open());
    h.page("settings");
    let status = h.label("update-status");
    assert_eq!(status.as_deref(), Some("Version 0.3.0 is ready."));
    h.click("home");
    // Once is enough.
    h.pass(HOUR * 48);
    linger(&mut h);
    assert_eq!(h.releases.log(), ["check", "get"]);

    h.click("update");
    h.wait_closed();
    assert_eq!(h.releases.log(), ["check", "get", "install", "restart"]);
}

#[gpui_kit::test]
async fn a_download_by_itself_can_fail(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    checked(&mut h, |s| s.download_updates = true);
    h.releases.cut_off.store(true, Relaxed);
    h.ui(|_, cx| Updates::watch(cx));
    let releases = h.releases.clone();
    h.wait_until("a download", |_| releases.log() == ["check", "get"]);
    wait_label(&mut h, "update", "Update to 0.3.0");
    // Nobody asked for it, so nobody is told.
    assert_eq!(h.ui(|window, cx| window.notifications(cx).len()), 0);

    // It tries again, but not at once.
    h.releases.cut_off.store(false, Relaxed);
    h.pass(HOUR);
    linger(&mut h);
    assert_eq!(h.releases.log(), ["check", "get"]);
    h.pass(HOUR * 24);
    wait_label(&mut h, "update", "Restart to update");
    assert_eq!(h.releases.log(), ["check", "get", "get"]);
}

#[gpui_kit::test]
async fn a_copy_that_cannot_replace_itself_downloads_nothing(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", false))).await;
    checked(&mut h, |s| s.download_updates = true);
    h.ui(|_, cx| Updates::watch(cx));
    wait_label(&mut h, "update", "Update to 0.3.0");
    linger(&mut h);
    assert_eq!(h.releases.log(), ["check"]);
}

#[gpui_kit::test]
async fn downloading_can_be_switched_on(cx: &mut TestAppContext) {
    let mut h = open(cx, Some(("0.3.0", true))).await;
    find(&mut h);
    linger(&mut h);
    assert_eq!(h.releases.log(), ["check"], "off from the start");
    h.page("settings");
    // An app that does not look has nothing to download.
    h.click("updates");
    h.click("download-updates");
    linger(&mut h);
    assert!(!h.ui(|_, cx| Settings::get(cx).download_updates));
    h.click("updates");
    // It starts with the one that is known already.
    h.click("download-updates");
    assert!(h.ui(|_, cx| Settings::get(cx).download_updates));
    wait_label(&mut h, "update-check", "Restart to update");
    assert_eq!(h.releases.log(), ["check", "get"]);
}

#[gpui_kit::test]
async fn the_switch_is_kept(cx: &mut TestAppContext) {
    let mut h = open(cx, None).await;
    h.page("settings");
    assert!(h.ui(|_, cx| Settings::get(cx).updates), "on from the start");
    h.click("updates");
    assert!(!h.ui(|_, cx| Settings::get(cx).updates));
    let file = std::fs::read(h.path.with_file_name("settings.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(saved["updates"], false);
}
