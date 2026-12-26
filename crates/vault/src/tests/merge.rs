use std::fmt::Debug;

use uuid::Uuid;

use super::{host, secret};
use crate::{
    Auth, Contents, Host, KeyId, KnownServer, Snippet, SnippetId, StoredKey,
    sync::merge::{FORMAT, Shared, Times, common, merge, stamp},
};

const NOW: u64 = 1_800_000_000_000;

fn key(name: &str) -> StoredKey {
    StoredKey {
        id: KeyId::new(),
        name: name.into(),
        algorithm: "ssh-ed25519".into(),
        fingerprint: format!("SHA256:{name}"),
        private: secret("private-material"),
        passphrase: None,
    }
}

fn snippet(command: &str) -> Snippet {
    Snippet {
        id: SnippetId::new(),
        name: "Disk".into(),
        command: command.into(),
    }
}

fn with_hosts(hosts: &[&Host]) -> Shared {
    Shared {
        hosts: hosts.iter().map(|h| (*h).clone()).collect(),
        ..Shared::default()
    }
}

fn at(mut shared: Shared, id: &str, time: u64) -> Shared {
    shared.changed.insert(id.into(), time);
    shared
}

/// Merges, and checks what has to be true of every result.
fn merged(base: Option<&Shared>, local: &Shared, remote: &Shared) -> Shared {
    let result = merge(base, local, remote, NOW);
    assert!(result.same(&merge(Some(remote), &result, remote, NOW)));
    assert!(result.same(&merge(None, &result, &result, NOW)));
    for host in &result.hosts {
        if let Auth::Key(id) = host.auth {
            assert!(result.keys.iter().any(|k| k.id == id), "{}", host.name);
        }
    }
    assert!(result.changed.values().all(|time| *time <= NOW));
    result
}

/// Every row of the table in the plan, for one kind of item in three versions.
fn every_row<T: Clone + PartialEq + Debug>(
    id: &str,
    [old, one, two]: [T; 3],
    list: fn(&mut Shared) -> &mut Vec<T>,
) {
    let side = |item: Option<&T>, time| {
        let mut shared = Shared::default();
        list(&mut shared).extend(item.cloned());
        if item.is_some() {
            shared.changed.insert(id.into(), time);
        }
        shared
    };
    let (old, one, two) = (Some(&old), Some(&one), Some(&two));
    let (soon, late) = (NOW - 2, NOW - 1);
    // The base (`None` if unknown), here and there with their times, and what should come of it.
    let rows = [
        ("same", Some(old), (one, soon), (one, late), one),
        ("only there", Some(old), (old, late), (one, soon), one),
        ("only here", Some(old), (one, soon), (old, late), one),
        ("new there", Some(None), (None, 0), (one, soon), one),
        ("new here", Some(None), (one, soon), (None, 0), one),
        ("deleted there", Some(old), (old, late), (None, 0), None),
        ("deleted here", Some(old), (None, 0), (old, late), None),
        ("deleted twice", Some(old), (None, 0), (None, 0), None),
        ("changed, deleted", Some(old), (one, soon), (None, 0), one),
        ("deleted, changed", Some(old), (None, 0), (one, soon), one),
        ("later here", Some(old), (one, late), (two, soon), one),
        ("later there", Some(old), (one, soon), (two, late), two),
        ("same time", Some(old), (one, soon), (two, soon), two),
        ("unknown, later here", None, (one, late), (two, soon), one),
        ("unknown, later there", None, (one, soon), (two, late), two),
        ("unknown, only here", None, (one, soon), (None, 0), one),
        ("unknown, only there", None, (None, 0), (one, soon), one),
    ];
    for (name, base, here, there, expected) in rows {
        let base = base.map(|item| side(item, 1));
        let (here, there) = (side(here.0, here.1), side(there.0, there.1));
        let mut result = merged(base.as_ref(), &here, &there);
        assert_eq!(list(&mut result).first(), expected, "{id}, {name}");
        assert_eq!(result.changed.len(), expected.iter().len(), "{id}, {name}");
    }
}

#[test]
fn hosts_from_two_computers() {
    let old = host("web");
    let (mut one, mut two) = (old.clone(), old.clone());
    one.port = 2222;
    two.auth = Auth::Password(Some(secret("hunter2")));
    every_row(&format!("host:{}", old.id), [old, one, two], |s| {
        &mut s.hosts
    });
}

#[test]
fn keys_from_two_computers() {
    let old = key("laptop");
    let (mut one, mut two) = (old.clone(), old.clone());
    one.name = "work".into();
    two.passphrase = Some(secret("hunter2"));
    every_row(&format!("key:{}", old.id), [old, one, two], |s| &mut s.keys);
}

#[test]
fn snippets_from_two_computers() {
    let old = snippet("df");
    let (mut one, mut two) = (old.clone(), old.clone());
    one.command = "df -h".into();
    two.name = "Space".into();
    every_row(&format!("snippet:{}", old.id), [old, one, two], |s| {
        &mut s.snippets
    });
}

#[test]
fn known_servers_from_two_computers() {
    let server = |address: &str, fingerprint: &str| KnownServer {
        address: address.into(),
        port: 22,
        algorithm: "ssh-ed25519".into(),
        fingerprint: fingerprint.into(),
    };
    let three = [
        server("web.example.com", "old"),
        // The same server, whatever the case.
        server("Web.Example.com", "one"),
        server("web.example.com", "two"),
    ];
    every_row("server:web.example.com:22", three, |s| &mut s.known_servers);
}

#[test]
fn different_items_all_stay() {
    let (a, b, c) = (host("a"), host("b"), host("c"));
    let base = with_hosts(&[&a]);
    let result = merged(Some(&base), &with_hosts(&[&a, &b]), &with_hosts(&[&a, &c]));
    assert_eq!(result.hosts, [a, c, b]);
}

#[test]
fn a_clock_that_is_ahead_does_not_always_win() {
    let old = host("web");
    let (mut ahead, mut right) = (old.clone(), old.clone());
    ahead.name = "ahead".into();
    right.name = "right".into();
    let id = format!("host:{}", old.id);
    let base = with_hosts(&[&old]);
    let year = 365 * 24 * 60 * 60 * 1000;
    let ahead = at(with_hosts(&[&ahead]), &id, NOW + year);
    let right = at(with_hosts(&[&right]), &id, NOW);
    assert_eq!(merged(Some(&base), &ahead, &right).hosts[0].name, "right");
}

#[test]
fn a_used_key_comes_back() {
    let key = key("laptop");
    let mut web = host("web");
    web.auth = Auth::Key(key.id);
    let base = Shared {
        keys: vec![key.clone()],
        ..Shared::default()
    };
    let deleted = Shared::default();
    let used = Shared {
        hosts: vec![web.clone()],
        ..base.clone()
    };
    for (here, there) in [(&deleted, &used), (&used, &deleted)] {
        let result = merged(Some(&base), here, there);
        assert_eq!(result.keys, [key.clone()]);
        assert_eq!(result.hosts, [web.clone()]);
    }
}

#[test]
fn two_vaults_become_one() {
    let side = |own: &str| {
        let key = key("laptop");
        let mut web = host("web");
        web.auth = Auth::Key(key.id);
        let mut own = host(own);
        own.auth = Auth::Key(key.id);
        Shared {
            hosts: vec![web, own],
            keys: vec![key],
            snippets: vec![snippet("df")],
            ..Shared::default()
        }
    };
    let (mut here, there) = (side("nas"), side("db"));
    here.hosts[0].address = "WEB.example.com".into();
    let result = merged(None, &here, &there);
    let names: Vec<_> = result.hosts.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, ["web", "db", "nas"]);
    assert_eq!(result.keys, there.keys);
    assert_eq!(result.snippets, there.snippets);
    assert!(result.hosts.iter().all(|h| h.auth == there.hosts[0].auth));
}

#[test]
fn putting_vaults_together_loses_no_password() {
    let with = |auth| Host {
        auth,
        ..host("web")
    };
    let saved = |text| Auth::Password(Some(secret(text)));
    let hosts =
        |here: &Host, there: &Host| merged(None, &with_hosts(&[here]), &with_hosts(&[there])).hosts;
    let (none, one, two) = (
        with(Auth::Password(None)),
        with(saved("one")),
        with(saved("two")),
    );
    for (here, there) in [(&none, &one), (&one, &none)] {
        let result = hosts(here, there);
        assert_eq!(result.len(), 1);
        assert_eq!((result[0].id, &result[0].auth), (there.id, &one.auth));
    }
    // Nobody knows which one is right.
    assert_eq!(hosts(&one, &two).len(), 2);

    let (mut open, locked) = (key("laptop"), key("laptop"));
    open.passphrase = Some(secret("hunter2"));
    open.private = secret("the same, encrypted in another way");
    for (here, there) in [(&open, &locked), (&locked, &open)] {
        let side = |key: &StoredKey| Shared {
            keys: vec![key.clone()],
            ..Shared::default()
        };
        let result = merged(None, &side(here), &side(there)).keys;
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, there.id);
        // These two belong together.
        assert_eq!(result[0].private, open.private);
        assert_eq!(result[0].passphrase, open.passphrase);
    }
}

#[test]
fn twins_within_a_vault_are_left_alone() {
    let (one, two) = (host("web"), host("web"));
    let there = host("web");
    let here = with_hosts(&[&one, &two]);
    // One of them is the one there. The other one was wanted, or the user can delete it.
    assert_eq!(merged(None, &here, &with_hosts(&[&there])).hosts.len(), 2);
    let both = with_hosts(&[&one, &there]);
    assert_eq!(merged(None, &both, &with_hosts(&[&there])).hosts.len(), 2);
}

#[test]
fn an_old_backup_deletes_nothing() {
    let versions = [1, 2, 3].map(Uuid::from_u128);
    let (old, new) = (host("old"), host("new"));
    let base = Shared {
        lineage: versions.to_vec(),
        ..with_hosts(&[&old, &new])
    };
    let backup = Shared {
        lineage: versions[..2].to_vec(),
        ..with_hosts(&[&old])
    };
    assert!(common(&base, &backup).is_none());
    let result = merged(common(&base, &backup), &base, &backup);
    assert_eq!(result.hosts.len(), 2);

    let next = Shared {
        lineage: [&versions[..], &[Uuid::from_u128(4)]].concat(),
        ..with_hosts(&[&old])
    };
    assert_eq!(common(&base, &next), Some(&base));
    let result = merged(common(&base, &next), &base, &next);
    assert_eq!(result.hosts, [old]);
    assert_eq!(result.lineage, next.lineage);
    // Nothing is known before the first version.
    assert!(common(&Shared::default(), &next).is_none());
}

#[test]
fn order_does_not_matter() {
    let (a, b) = (host("a"), host("b"));
    let (one, other) = (with_hosts(&[&a, &b]), with_hosts(&[&b, &a]));
    assert!(one.same(&other));
    assert!(merged(Some(&one), &one, &other).same(&one));
    assert!(merged(None, &one, &other).same(&one));
    assert!(!one.same(&with_hosts(&[&a])));
    assert!(!with_hosts(&[&a]).same(&one));
}

#[test]
fn computers_keep_their_names() {
    let [desktop, laptop] = [1, 2].map(Uuid::from_u128);
    let mut here = Shared::default();
    here.devices.insert(laptop, "laptop".into());
    let mut there = Shared::default();
    there.devices.insert(desktop, "desktop".into());
    there.devices.insert(laptop, "old name".into());
    let result = merged(None, &here, &there);
    assert_eq!(result.devices[&desktop], "desktop");
    assert_eq!(result.devices[&laptop], "laptop");
    assert!(!result.same(&there));
    assert_eq!(result.format, FORMAT);
}

#[test]
fn only_changes_are_stamped() {
    let (same, changed, gone, new) = (host("same"), host("changed"), host("gone"), host("new"));
    let id = |h: &Host| format!("host:{}", h.id);
    let before = Contents {
        hosts: vec![same.clone(), changed.clone(), gone.clone()],
        ..Contents::default()
    };
    let mut after = before.clone();
    after.remove_host(gone.id);
    after.upsert_host(new.clone());
    after.hosts[1].port = 2222;
    let mut times: Times = [&same, &changed, &gone].map(|h| (id(h), 5)).into();
    stamp(&mut times, &before, &after, NOW);
    let expected = [(id(&same), 5), (id(&changed), NOW), (id(&new), NOW)];
    assert_eq!(times, expected.into());
}
