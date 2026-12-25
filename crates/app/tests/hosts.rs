mod common;

use common::{Harness, host, row};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use plainshell_vault::{Auth, Contents, Host, Secret};

/// Opens a host's form the way a person does: select it, then choose Edit.
fn edit(h: &mut Harness, host: &Host) {
    h.select(host);
    h.click(format!("edit-{}", host.id));
}

fn with_hosts(hosts: impl Into<Vec<Host>>) -> Contents {
    Contents {
        hosts: hosts.into(),
        ..Default::default()
    }
}

#[gpui_kit::test]
async fn adds_a_host_that_survives_locking(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("new-host");
    h.fill("host-address", " web.example.com ");
    h.fill("host-username", "admin");
    h.fill("host-group", "Work");
    h.fill("host-tags", "prod, web,, ");
    h.fill("host-password", "hunter2");
    h.click("host-save");
    assert!(!h.exists("hosts-empty"));

    let saved = h.saved().await.hosts;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "web.example.com", "defaults to the address");
    assert_eq!(saved[0].address, "web.example.com");
    assert_eq!(saved[0].port, 22);
    assert_eq!(saved[0].username, "admin");
    assert_eq!(saved[0].group.as_deref(), Some("Work"));
    assert_eq!(saved[0].tags, ["prod", "web"]);
    assert_eq!(
        saved[0].auth,
        Auth::Password(Some(Secret::new("hunter2".into())))
    );
}

#[gpui_kit::test]
async fn explains_what_is_missing(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("new-host");
    for port in ["0", "65536", "ssh", ""] {
        h.fill("host-port", port);
        h.click("host-save");
        assert_eq!(
            h.label("host-port-error").as_deref(),
            Some("Use a number from 1 to 65535."),
            "{port:?}"
        );
    }
    assert_eq!(
        h.label("host-address-error").as_deref(),
        Some("Enter a host name or IP address.")
    );
    assert_eq!(
        h.label("host-username-error").as_deref(),
        Some("Enter a username.")
    );
    // Saving from further down brings the first problem back into view.
    h.fill("host-tags", "x");
    assert!(!h.visible("host-address-error"));
    h.click("host-save");
    assert!(h.visible("host-address-error"));

    h.fill("host-address", "two words");
    h.click("host-save");
    assert!(h.exists("host-address-error"));

    // Nothing was saved, and the form is still there.
    h.click("host-cancel");
    h.click("ok");
    h.settle();
    assert!(h.exists("hosts-empty"));
}

#[gpui_kit::test]
async fn edits_without_losing_the_saved_password(cx: &mut TestAppContext) {
    let mut web = host("web");
    web.auth = Auth::Password(Some(Secret::new("hunter2".into())));
    let mut h = Harness::unlocked(cx, with_hosts([web.clone()])).await;
    edit(&mut h, &web);
    h.fill("host-name", "renamed");
    h.fill("host-port", "2222");
    h.click("host-save");

    web.name = "renamed".into();
    web.port = 2222;
    assert_eq!(h.saved().await.hosts, [web]);
}

#[gpui_kit::test]
async fn deleting_asks_first(cx: &mut TestAppContext) {
    let web = host("web");
    let mut h = Harness::unlocked(cx, with_hosts([web.clone()])).await;
    edit(&mut h, &web);
    h.click("host-delete");
    h.settle();
    h.click("cancel");
    h.settle();
    assert!(h.exists("host-name"));

    h.click("host-delete");
    h.settle();
    h.click("ok");
    h.settle();
    assert!(!h.exists(row(&web)));
    assert!(h.saved().await.hosts.is_empty());
}

#[gpui_kit::test]
async fn leaving_an_edited_form_asks_first(cx: &mut TestAppContext) {
    let (web, db) = (host("web"), host("db"));
    let mut h = Harness::unlocked(cx, with_hosts([web.clone(), db.clone()])).await;

    // An untouched form can be left freely.
    edit(&mut h, &web);
    edit(&mut h, &db);
    assert_eq!(
        h.ui(|window, _| window.find("host-name").value().map(String::from)),
        Some("db".into())
    );

    h.fill("host-name", "half finished");
    h.click("home");
    h.settle();
    h.click("cancel");
    h.settle();
    assert_eq!(
        h.ui(|window, _| window.find("host-name").value().map(String::from)),
        Some("half finished".into())
    );
    h.click("to-hosts");
    h.settle();
    h.click("ok");
    h.settle();
    edit(&mut h, &web);
    assert_eq!(
        h.ui(|window, _| window.find("host-name").value().map(String::from)),
        Some("web".into())
    );
}

#[gpui_kit::test]
async fn searches_and_groups_the_hosts(cx: &mut TestAppContext) {
    let (mut web, mut db, nas) = (host("web"), host("db"), host("nas"));
    web.group = Some("Work".into());
    db.group = Some("Home".into());
    let mut h = Harness::unlocked(cx, with_hosts([web.clone(), nas.clone(), db.clone()])).await;

    let top = |h: &mut Harness, host: &Host| h.ui(|w, _| w.find(row(host)).bounds().top());
    assert!(top(&mut h, &db) < top(&mut h, &web), "Home before Work");
    assert!(top(&mut h, &web) < top(&mut h, &nas), "ungrouped last");

    h.fill("search", "WORK");
    assert!(h.exists(row(&web)));
    assert!(!h.exists(row(&db)) && !h.exists(row(&nas)));

    h.fill("search", "nothing like this");
    assert_eq!(h.label("no-matches").as_deref(), Some("No matching hosts"));
}

#[gpui_kit::test]
async fn cards_stand_side_by_side_where_they_fit(cx: &mut TestAppContext) {
    let hosts: Vec<_> = ["a", "b", "c"].map(host).into();
    let mut h = Harness::unlocked(cx, with_hosts(hosts.clone())).await;
    let place = |h: &mut Harness, host: &Host| h.ui(|w, _| w.find(row(host)).bounds());
    let [a, b, _] = [0, 1, 2].map(|at| place(&mut h, &hosts[at]));
    assert!(a.left() == b.left() && a.bottom() < b.top());

    h.resize(900., 600.);
    let [a, b, c] = [0, 1, 2].map(|at| place(&mut h, &hosts[at]));
    assert!(a.top() == b.top() && a.right() < b.left());
    assert!(c.left() == a.left() && c.top() > a.bottom());
    assert_eq!(c.size, a.size, "the last one is as wide as the others");
}

#[gpui_kit::test]
async fn failed_save_keeps_the_form_open(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    let mut blocked = h.path.clone().into_os_string();
    blocked.push(".tmp");
    std::fs::create_dir(&blocked).unwrap();

    h.page("new-host");
    h.fill("host-address", "web");
    h.fill("host-username", "admin");
    h.click("host-save");
    assert!(
        h.label("host-error")
            .unwrap()
            .starts_with("The vault could not be read or saved")
    );

    std::fs::remove_dir(blocked).unwrap();
    h.click("host-save");
    assert!(!h.exists("host-error"));
    assert_eq!(h.saved().await.hosts.len(), 1);
}
