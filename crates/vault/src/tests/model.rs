use super::{host, secret};
use crate::{
    Auth, Contents, Host, KeyId, KnownServer, Snippet, SnippetId, StoredKey, by_group, search,
    search_snippets,
};

fn names(hosts: Vec<&Host>) -> Vec<&str> {
    hosts.into_iter().map(|h| h.name.as_str()).collect()
}

fn key(name: &str) -> StoredKey {
    StoredKey {
        id: KeyId::new(),
        name: name.into(),
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:abc".into(),
        private: secret("private-material"),
        passphrase: None,
    }
}

#[test]
fn debug_never_shows_secret() {
    let mut contents = Contents::default();
    let mut h = host("web");
    h.auth = Auth::Password(Some(secret("hunter2")));
    contents.upsert_host(h);
    contents.upsert_key(key("laptop"));
    let text = format!("{contents:?}");
    assert!(!text.contains("hunter2") && !text.contains("private-material"));
    assert!(text.contains("Secret(..)"));
}

#[test]
fn upsert_replaces_by_id() {
    let mut contents = Contents::default();
    let mut h = host("web");
    contents.upsert_host(h.clone());
    h.name = "renamed".into();
    contents.upsert_host(h.clone());
    assert_eq!(contents.hosts, [h.clone()]);
    contents.remove_host(h.id);
    assert!(contents.hosts.is_empty());
}

#[test]
fn key_in_use_is_not_removed() {
    let mut contents = Contents::default();
    let k = key("laptop");
    let id = k.id;
    contents.upsert_key(k);
    let mut h = host("web");
    h.auth = Auth::Key(id);
    let host_id = h.id;
    contents.upsert_host(h);

    assert_eq!(contents.remove_key(id).unwrap_err().0, ["web"]);
    assert_eq!(contents.keys.len(), 1);

    contents.remove_host(host_id);
    contents.remove_key(id).unwrap();
    assert!(contents.keys.is_empty());
}

fn server(address: &str, port: u16, fingerprint: &str) -> KnownServer {
    KnownServer {
        address: address.into(),
        port,
        algorithm: "ssh-ed25519".into(),
        fingerprint: fingerprint.into(),
    }
}

#[test]
fn trusting_replaces_only_the_same_address_and_port() {
    let mut contents = Contents::default();
    contents.trust(server("web", 22, "one"));
    contents.trust(server("web", 2222, "two"));
    contents.trust(server("db", 22, "three"));
    contents.trust(server("web", 22, "new"));
    let found = |address, port| Some(&contents.known_server(address, port)?.fingerprint[..]);
    assert_eq!(found("web", 22), Some("new"));
    assert_eq!(found("web", 2222), Some("two"));
    assert_eq!(found("db", 22), Some("three"));
    assert_eq!(found("db", 23), None);
    assert_eq!(contents.known_servers.len(), 3);
}

#[test]
fn server_addresses_ignore_case() {
    let mut contents = Contents::default();
    contents.trust(server("Web.Example.com", 22, "one"));
    assert!(contents.known_server("web.example.COM", 22).is_some());
    contents.trust(server("web.example.com", 22, "two"));
    assert_eq!(contents.known_servers.len(), 1);
}

#[test]
fn search_matches_every_word_in_any_field() {
    let mut web = host("web-1");
    web.group = Some("Prod".into());
    let mut db = host("db-1");
    db.group = Some("Prod".into());
    db.tags = vec!["postgres".into()];
    let mut other = host("web-2");
    other.username = "deploy".into();
    let hosts = [web, db, other];

    assert_eq!(names(search(&hosts, "prod WEB")), ["web-1"]);
    assert_eq!(names(search(&hosts, "postgres")), ["db-1"]);
    assert_eq!(names(search(&hosts, "deploy")), ["web-2"]);
    assert_eq!(names(search(&hosts, "web-2.example")), ["web-2"]);
    assert!(search(&hosts, "prod nothing").is_empty());
}

#[test]
fn empty_search_returns_all() {
    let hosts = [host("a"), host("b")];
    assert_eq!(search(&hosts, "  ").len(), 2);
}

#[test]
fn groups_are_sorted_with_ungrouped_last() {
    let mut hosts = [host("zeta"), host("Beta"), host("alpha"), host("nas")];
    hosts[0].group = Some("work".into());
    hosts[1].group = Some("work".into());
    hosts[2].group = Some("Home".into());
    let groups: Vec<_> = by_group(hosts.iter().collect())
        .into_iter()
        .map(|(group, hosts)| (group, names(hosts)))
        .collect();
    assert_eq!(
        groups,
        [
            (Some("Home"), vec!["alpha"]),
            (Some("work"), vec!["Beta", "zeta"]),
            (None, vec!["nas"]),
        ]
    );
}

#[test]
fn unknown_json_fields_are_ignored_and_missing_ones_default() {
    let contents: Contents = serde_json::from_str(r#"{"from_the_future": 1}"#).unwrap();
    assert_eq!(contents, Contents::default());
}

fn snippet(name: &str, command: &str) -> Snippet {
    Snippet {
        id: SnippetId::new(),
        name: name.into(),
        command: command.into(),
    }
}

#[test]
fn snippets_are_replaced_by_id_and_removed() {
    let mut contents = Contents::default();
    let mut disk = snippet("Disk", "df -h");
    let load = snippet("Load", "uptime");
    contents.upsert_snippet(disk.clone());
    contents.upsert_snippet(load.clone());
    disk.command = "df -h /".into();
    contents.upsert_snippet(disk.clone());
    assert_eq!(contents.snippets, [disk.clone(), load.clone()]);
    contents.remove_snippet(disk.id);
    assert_eq!(contents.snippets, [load]);
}

#[test]
fn snippets_are_found_by_name_and_command_and_sorted() {
    let snippets = [
        snippet("restart web", "systemctl restart nginx"),
        snippet("Disk", "df -h"),
        snippet("logs", "journalctl -u nginx\ntail -f x"),
    ];
    let found = |query| -> Vec<_> {
        let found = search_snippets(&snippets, query).into_iter();
        found.map(|s| s.name.as_str()).collect()
    };
    assert_eq!(found(""), ["Disk", "logs", "restart web"]);
    assert_eq!(found("NGINX"), ["logs", "restart web"]);
    assert_eq!(found("web nginx"), ["restart web"]);
    assert!(found("disk nginx").is_empty());
}
