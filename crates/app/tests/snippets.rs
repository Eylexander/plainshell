mod common;

use common::{Harness, host, snippet};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use plainshell_vault::{Contents, Snippet};

fn with_snippets(snippets: impl Into<Vec<Snippet>>) -> Contents {
    Contents {
        snippets: snippets.into(),
        ..Default::default()
    }
}

fn edit(h: &mut Harness, snippet: &Snippet) {
    h.click(format!("snippet-edit-{}", snippet.id));
}

/// The names of the snippets in view, from top to bottom.
fn listed(h: &mut Harness, all: &[&Snippet]) -> Vec<String> {
    let mut shown: Vec<_> = h.ui(|window, _| {
        let rows = all.iter().filter_map(|s| {
            let row = window.try_find(format!("snippet-{}", s.id))?;
            Some((row.bounds().top(), row.label().unwrap().to_owned()))
        });
        rows.collect()
    });
    shown.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    shown.into_iter().map(|(_, name)| name).collect()
}

#[gpui_kit::test]
async fn adds_a_snippet_that_survives_locking(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.click("snippets");
    assert_eq!(
        h.label("snippets-empty").as_deref(),
        Some("No snippets yet")
    );
    assert!(!h.exists("snippet-search"));
    h.click("new-snippet");
    // The first field has the keyboard.
    h.ui(|window, cx| window.input(" Restart ", cx));
    h.fill(
        "snippet-command",
        "\n  cd /srv\r\n\techo \u{e9} && \n\nmake restart \n\n",
    );
    h.click("snippet-save");
    assert!(!h.exists("snippets-empty"));

    let saved = h.saved().await.snippets;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "Restart");
    assert_eq!(
        saved[0].command,
        "cd /srv\n\techo \u{e9} && \n\nmake restart"
    );
}

#[gpui_kit::test]
async fn explains_what_is_missing(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.click("snippets");
    h.click("new-snippet");
    h.fill("snippet-command", " \n ");
    h.click("snippet-save");
    assert_eq!(
        h.label("snippet-name-error").as_deref(),
        Some("Enter a name.")
    );
    assert_eq!(
        h.label("snippet-command-error").as_deref(),
        Some("Enter a command.")
    );
    // What is typed next goes into the first wrong field.
    h.ui(|window, cx| window.input("Disk", cx));
    h.press("enter");
    assert_eq!(h.field("snippet-name"), "Disk");
    assert!(!h.exists("snippet-name-error"));
    h.ui(|window, cx| window.input("df", cx));
    h.click("snippet-save");
    let saved = h.saved().await.snippets;
    assert_eq!(saved[0].command, "df");
}

#[gpui_kit::test]
async fn edits_and_deletes(cx: &mut TestAppContext) {
    let (mut disk, load) = (snippet("Disk", "df -h"), snippet("Load", "uptime"));
    let mut h = Harness::unlocked(cx, with_snippets([disk.clone(), load.clone()])).await;
    h.click("snippets");
    edit(&mut h, &disk);
    h.fill("snippet-command", "df -h /");
    h.click("snippet-save");
    disk.command = "df -h /".into();

    edit(&mut h, &load);
    h.click("snippet-delete");
    h.settle();
    h.click("cancel");
    h.settle();
    h.click("snippet-delete");
    h.settle();
    h.click("ok");
    h.settle();
    assert_eq!(listed(&mut h, &[&disk, &load]), ["Disk"]);
    assert_eq!(h.saved().await.snippets, [disk]);
}

#[gpui_kit::test]
async fn the_list_is_sorted_and_can_be_searched(cx: &mut TestAppContext) {
    let web = snippet("restart web", "systemctl restart nginx");
    let disk = snippet("Disk", "df -h");
    let logs = snippet("logs", "journalctl -u nginx\ntail x");
    let all = [&web, &disk, &logs];
    let mut h = Harness::unlocked(cx, with_snippets(all.map(Clone::clone))).await;
    h.click("snippets");
    assert_eq!(listed(&mut h, &all), ["Disk", "logs", "restart web"]);
    h.ui(|window, cx| window.input("NGINX", cx));
    assert_eq!(listed(&mut h, &all), ["logs", "restart web"]);
    h.fill("snippet-search", "nothing like this");
    assert_eq!(
        h.label("snippets-empty").as_deref(),
        Some("No matching snippets")
    );
}

#[gpui_kit::test]
async fn leaving_an_edited_snippet_asks_first(cx: &mut TestAppContext) {
    let (disk, web) = (snippet("Disk", "df -h"), host("web"));
    let contents = Contents {
        hosts: vec![web],
        ..with_snippets([disk.clone()])
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.click("snippets");
    edit(&mut h, &disk);
    h.click("keys");
    assert!(h.exists("keys-empty"), "nothing changed, so no question");

    h.click("snippets");
    edit(&mut h, &disk);
    h.fill("snippet-command", "half finished");
    h.click("lock");
    h.settle();
    h.click("cancel");
    h.settle();
    h.click("snippet-cancel");
    h.settle();
    h.click("ok");
    h.settle();
    assert_eq!(h.saved().await.snippets, [disk]);
}

#[gpui_kit::test]
async fn failed_save_keeps_the_form_open(cx: &mut TestAppContext) {
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    let mut blocked = h.path.clone().into_os_string();
    blocked.push(".tmp");
    std::fs::create_dir(&blocked).unwrap();

    h.click("snippets");
    h.click("new-snippet");
    h.fill("snippet-name", "Disk");
    h.fill("snippet-command", "df");
    h.click("snippet-save");
    assert!(
        h.label("snippet-error")
            .unwrap()
            .starts_with("The vault could not be read or saved")
    );
    std::fs::remove_dir(blocked).unwrap();
    h.click("snippet-save");
    assert_eq!(h.saved().await.snippets.len(), 1);
}
