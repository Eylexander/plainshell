//! How often someone can guess a password or create an account. Kept in memory, so it starts over
//! with the server.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Mutex, MutexGuard, PoisonError},
};

use crate::Clock;

const GUESSES: Limit = Limit {
    time: 15 * 60,
    each: 10,
    all: 50,
};
const ACCOUNTS: Limit = Limit {
    time: 24 * 60 * 60,
    each: 5,
    all: 5,
};
/// How many addresses are remembered.
const MOST: usize = 100_000;

struct Limit {
    /// How long something counts, in seconds.
    time: u64,
    /// How often for one account, and for all together.
    each: usize,
    all: usize,
}

pub struct Limits {
    clock: Clock,
    entries: Mutex<HashMap<IpAddr, Entry>>,
}

#[derive(Default)]
struct Entry {
    /// Wrong passwords: when, and for which account.
    guesses: Vec<(u64, String)>,
    /// New accounts. They have no name here.
    accounts: Vec<(u64, String)>,
}

#[derive(Clone, Copy)]
enum Kind {
    Guess,
    Account,
}

/// Something that counts, until it turns out that it should not.
pub struct Attempt {
    address: IpAddr,
    kind: Kind,
    what: (u64, String),
}

impl Entry {
    fn list(&mut self, kind: Kind) -> &mut Vec<(u64, String)> {
        match kind {
            Kind::Guess => &mut self.guesses,
            Kind::Account => &mut self.accounts,
        }
    }

    fn last(&self) -> u64 {
        let last = |list: &[(u64, String)]| list.last().map_or(0, |(time, _)| *time);
        last(&self.guesses).max(last(&self.accounts))
    }
}

impl Limits {
    pub fn new(clock: Clock) -> Self {
        Self {
            clock,
            entries: Mutex::default(),
        }
    }

    /// Before checking a password. `None` if there were too many wrong ones. Counted from the
    /// start, so that many at the same time do not get through.
    pub fn guess(&self, from: IpAddr, account: String) -> Option<Attempt> {
        self.count(from, Kind::Guess, &GUESSES, account)
    }

    /// Before creating an account.
    pub fn join(&self, from: IpAddr) -> Option<Attempt> {
        self.count(from, Kind::Account, &ACCOUNTS, String::new())
    }

    fn count(&self, from: IpAddr, kind: Kind, limit: &Limit, name: String) -> Option<Attempt> {
        let address = household(from);
        let now = (self.clock)();
        let mut entries = self.entries();
        if entries.len() >= MOST && !entries.contains_key(&address) {
            make_room(&mut entries);
        }
        let list = entries.entry(address).or_default().list(kind);
        list.retain(|(time, _)| now.abs_diff(*time) < limit.time);
        let each = list.iter().filter(|(_, other)| *other == name).count();
        if each >= limit.each || list.len() >= limit.all {
            return None;
        }
        let what = (now, name);
        list.push(what.clone());
        Some(Attempt {
            address,
            kind,
            what,
        })
    }

    /// The password was right, or there is no new account.
    pub fn undo(&self, attempt: Attempt) {
        let mut entries = self.entries();
        let Some(entry) = entries.get_mut(&attempt.address) else {
            return;
        };
        let list = entry.list(attempt.kind);
        if let Some(at) = list.iter().position(|what| *what == attempt.what) {
            list.remove(at);
        }
        if entry.guesses.is_empty() && entry.accounts.is_empty() {
            entries.remove(&attempt.address);
        }
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<IpAddr, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Forgets the older half, so that this is not needed again soon.
fn make_room(entries: &mut HashMap<IpAddr, Entry>) {
    let mut times: Vec<_> = entries.values().map(Entry::last).collect();
    let middle = times.len() / 2;
    let (_, middle, _) = times.select_nth_unstable(middle);
    let middle = *middle;
    let mut spare = entries.len() / 2;
    entries.retain(|_, entry| {
        let goes = spare > 0 && entry.last() <= middle;
        spare -= usize::from(goes);
        !goes
    });
}

/// One customer usually gets a whole network of IPv6 addresses.
fn household(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => {
            let network = address.to_bits() & (u128::MAX << 64);
            Ipv6Addr::from_bits(network).into()
        }
        address => address,
    }
}

#[cfg(test)]
mod tests {
    use std::{net::Ipv4Addr, sync::Arc};

    use super::*;

    #[test]
    fn many_addresses_do_not_fill_the_memory() {
        let limits = Limits::new(Arc::new(|| 1000));
        for n in 0..MOST as u32 + 10 {
            let from = Ipv4Addr::from_bits(n).into();
            assert!(limits.guess(from, "anna".into()).is_some());
        }
        let left = limits.entries().len();
        assert!((MOST / 2..=MOST).contains(&left), "{left}");
    }

    #[test]
    fn the_oldest_go_first() {
        let time = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let clock = time.clone();
        let limits = Limits::new(Arc::new(move || {
            clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        }));
        let address = |n| IpAddr::from(Ipv4Addr::from_bits(n));
        for n in 0..100 {
            limits.guess(address(n), "anna".into());
        }
        make_room(&mut limits.entries());
        let entries = limits.entries();
        assert_eq!(entries.len(), 50);
        assert!(!entries.contains_key(&address(0)) && entries.contains_key(&address(99)));
    }

    #[test]
    fn what_did_not_count_leaves_nothing_behind() {
        let limits = Limits::new(Arc::new(|| 1000));
        let attempt = limits.guess(Ipv4Addr::LOCALHOST.into(), "anna".into());
        limits.undo(attempt.unwrap());
        assert!(limits.entries().is_empty());
    }
}
