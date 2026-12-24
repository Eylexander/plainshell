use std::collections::BTreeMap;

use crate::Host;

/// Hosts where every word of `query` appears in some field, ignoring case.
pub fn search<'a>(hosts: &'a [Host], query: &str) -> Vec<&'a Host> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    hosts
        .iter()
        .filter(|host| {
            let fields: Vec<_> = [&host.name, &host.address, &host.username]
                .into_iter()
                .chain(&host.group)
                .chain(&host.tags)
                .map(|field| field.to_lowercase())
                .collect();
            words.iter().all(|w| fields.iter().any(|f| f.contains(w)))
        })
        .collect()
}

/// Groups in alphabetical order, then hosts without a group. Hosts are sorted by name.
pub fn by_group(mut hosts: Vec<&Host>) -> Vec<(Option<&str>, Vec<&Host>)> {
    hosts.sort_by_cached_key(|h| h.name.to_lowercase());
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for host in hosts {
        let group = host.group.as_deref();
        // `false` sorts first, which puts hosts without a group last.
        let order = (group.is_none(), group.map(str::to_lowercase), group);
        groups.entry(order).or_default().push(host);
    }
    groups
        .into_iter()
        .map(|((.., group), h)| (group, h))
        .collect()
}
