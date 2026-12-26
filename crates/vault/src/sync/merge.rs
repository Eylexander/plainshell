//! Putting together what two computers have, without files, encryption or a clock.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Auth, Contents, Host, KnownServer, Snippet, StoredKey};

/// Goes up when something is added that an older app would throw away.
pub(crate) const FORMAT: u32 = 1;
/// How many versions a copy knows the names of.
pub(crate) const LINEAGE: usize = 500;

/// When each item last changed, in milliseconds since 1970. See [`Item::id`].
pub(crate) type Times = BTreeMap<String, u64>;

/// What the computers of an account share. The server only gets it encrypted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Shared {
    pub format: u32,
    pub hosts: Vec<Host>,
    pub keys: Vec<StoredKey>,
    pub known_servers: Vec<KnownServer>,
    pub snippets: Vec<Snippet>,
    pub changed: Times,
    /// The names of the computers.
    pub devices: BTreeMap<Uuid, String>,
    /// The names of the last versions, newest last.
    pub lineage: Vec<Uuid>,
}

trait Item: Clone + PartialEq {
    /// The same on every computer, and different for every item of any kind.
    fn id(&self) -> String;
}

impl Item for Host {
    fn id(&self) -> String {
        format!("host:{}", self.id)
    }
}

impl Item for StoredKey {
    fn id(&self) -> String {
        format!("key:{}", self.id)
    }
}

impl Item for Snippet {
    fn id(&self) -> String {
        format!("snippet:{}", self.id)
    }
}

impl Item for KnownServer {
    fn id(&self) -> String {
        format!("server:{}:{}", self.address.to_ascii_lowercase(), self.port)
    }
}

fn by_id<T: Item>(items: &[T]) -> HashMap<String, &T> {
    items.iter().map(|item| (item.id(), item)).collect()
}

impl Shared {
    /// Whether both hold the same things. The order, the times and the lineage do not matter.
    pub fn same(&self, other: &Self) -> bool {
        by_id(&self.hosts) == by_id(&other.hosts)
            && by_id(&self.keys) == by_id(&other.keys)
            && by_id(&self.known_servers) == by_id(&other.known_servers)
            && by_id(&self.snippets) == by_id(&other.snippets)
            && self.devices == other.devices
    }
}

/// Notes `now` for every item that is new or changed, and forgets those that are gone.
pub(crate) fn stamp(times: &mut Times, before: &Contents, after: &Contents, now: u64) {
    fn note<T: Item>(times: &mut Times, before: &[T], after: &[T], now: u64) {
        let (before, after) = (by_id(before), by_id(after));
        for id in before.keys().filter(|id| !after.contains_key(*id)) {
            times.remove(id);
        }
        for (id, item) in after {
            if before.get(&id) != Some(&item) {
                times.insert(id, now);
            }
        }
    }
    note(times, &before.hosts, &after.hosts, now);
    note(times, &before.keys, &after.keys, now);
    note(times, &before.known_servers, &after.known_servers, now);
    note(times, &before.snippets, &after.snippets, now);
}

/// `base` if `remote` came out of it, so that what is missing there was deleted. Otherwise, for
/// example after the server was restored from a backup, nobody can tell.
pub(crate) fn common<'a>(base: &'a Shared, remote: &Shared) -> Option<&'a Shared> {
    let last = base.lineage.last()?;
    remote.lineage.contains(last).then_some(base)
}

/// Puts two copies together. `base` is what both had last, or `None` if that is unknown.
pub(crate) fn merge(base: Option<&Shared>, local: &Shared, remote: &Shared, now: u64) -> Shared {
    let united;
    let (local, remote) = match base {
        Some(_) => (local, remote),
        None => {
            united = unite(local, remote);
            (&united.0, &united.1)
        }
    };
    let mut merge = Merge {
        local: &local.changed,
        remote: &remote.changed,
        now,
        changed: Times::new(),
    };
    let hosts = merge.items(base.map(|b| &b.hosts[..]), &local.hosts, &remote.hosts);
    let mut keys = merge.items(base.map(|b| &b.keys[..]), &local.keys, &remote.keys);
    let known_servers = merge.items(
        base.map(|b| &b.known_servers[..]),
        &local.known_servers,
        &remote.known_servers,
    );
    let snippets = merge.items(
        base.map(|b| &b.snippets[..]),
        &local.snippets,
        &remote.snippets,
    );

    // One computer may have deleted a key that a host on the other one uses by now.
    let every_key = || {
        let base = base.into_iter().flat_map(|b| &b.keys);
        local.keys.iter().chain(&remote.keys).chain(base)
    };
    for host in &hosts {
        if let Auth::Key(id) = host.auth
            && !keys.iter().any(|key| key.id == id)
        {
            keys.extend(every_key().find(|key| key.id == id).cloned());
        }
    }

    let mut devices = remote.devices.clone();
    devices.extend(local.devices.clone());
    Shared {
        format: FORMAT,
        hosts,
        keys,
        known_servers,
        snippets,
        changed: merge.changed,
        devices,
        lineage: remote.lineage.clone(),
    }
}

struct Merge<'a> {
    local: &'a Times,
    remote: &'a Times,
    now: u64,
    /// The times of what was chosen.
    changed: Times,
}

impl Merge<'_> {
    fn items<T: Item>(&mut self, base: Option<&[T]>, local: &[T], remote: &[T]) -> Vec<T> {
        let before = base.map(by_id);
        let (here, there) = (by_id(local), by_id(remote));
        let only_here = local.iter().filter(|item| !there.contains_key(&item.id()));
        let mut chosen = vec![];
        for item in remote.iter().chain(only_here) {
            let id = item.id();
            // A clock that is ahead must not win for as long as it takes the others to catch up.
            let time = |times: &Times| times.get(&id).map(|time| *time.min(&self.now));
            let (here_at, there_at) = (time(self.local), time(self.remote));
            let (here, there) = (here.get(&id).copied(), there.get(&id).copied());
            let unchanged = |item: Option<&T>| {
                let before = before.as_ref().map(|before| before.get(&id).copied());
                before == Some(item)
            };
            let (item, at) = if here == there {
                (here, here_at.max(there_at))
            } else if unchanged(here) {
                (there, there_at)
            } else if unchanged(there) || there.is_none() {
                (here, here_at)
            } else if here.is_none() || here_at <= there_at {
                (there, there_at)
            } else {
                (here, here_at)
            };
            if let Some(item) = item {
                chosen.push(item.clone());
                self.changed.extend(at.map(|at| (id, at)));
            }
        }
        chosen
    }
}

/// Two vaults that were filled by hand have the same things under different IDs. Gives those of
/// `local` the IDs that they have in `remote`. A password that only one of them has is given to
/// both, so that it stays whichever is chosen.
fn unite(local: &Shared, remote: &Shared) -> (Shared, Shared) {
    let (mut local, mut remote) = (local.clone(), remote.clone());
    let times = &mut local.changed;

    pair(
        &mut local.keys,
        &mut remote.keys,
        times,
        |here, there| here.fingerprint == there.fingerprint,
        |here, there| {
            let old = std::mem::replace(&mut here.id, there.id);
            let copy = |from: &StoredKey, to: &mut StoredKey| {
                // The passphrase belongs to this way of encrypting the key.
                to.private = from.private.clone();
                to.passphrase = from.passphrase.clone();
            };
            match (&here.passphrase, &there.passphrase) {
                (Some(_), None) => copy(here, there),
                (None, Some(_)) => copy(there, here),
                _ => {}
            }
            for host in &mut local.hosts {
                if host.auth == Auth::Key(old) {
                    host.auth = Auth::Key(there.id);
                }
            }
        },
    );

    const ASK: Auth = Auth::Password(None);
    pair(
        &mut local.hosts,
        &mut remote.hosts,
        times,
        |here, there| {
            here.name == there.name
                && here.address.eq_ignore_ascii_case(&there.address)
                && here.port == there.port
                && here.username == there.username
                && (here.auth == there.auth || here.auth == ASK || there.auth == ASK)
        },
        |here, there| {
            here.id = there.id;
            if there.auth == ASK {
                there.auth = here.auth.clone();
            } else {
                here.auth = there.auth.clone();
            }
        },
    );

    pair(
        &mut local.snippets,
        &mut remote.snippets,
        times,
        |here, there| here.name == there.name && here.command == there.command,
        |here, there| here.id = there.id,
    );
    (local, remote)
}

/// Joins each item of `local` with one of `remote` that `is_same`, if neither has a counterpart
/// under its own ID.
fn pair<T: Item>(
    local: &mut [T],
    remote: &mut [T],
    times: &mut Times,
    is_same: impl Fn(&T, &T) -> bool,
    mut join: impl FnMut(&mut T, &mut T),
) {
    let ids = |items: &[T]| items.iter().map(Item::id).collect::<HashSet<_>>();
    let (mut here, there) = (ids(local), ids(remote));
    for item in local {
        let old = item.id();
        if there.contains(&old) {
            continue;
        }
        let twin = remote
            .iter_mut()
            .find(|twin| !here.contains(&twin.id()) && is_same(item, twin));
        if let Some(twin) = twin {
            join(item, twin);
            let new = item.id();
            let time = times.remove(&old);
            times.extend(time.map(|time| (new.clone(), time)));
            here.insert(new);
        }
    }
}
