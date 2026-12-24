use std::collections::BTreeMap;

use crate::{Host, Snippet};

/// Hosts where every word of `query` appears in some field, ignoring case.
pub fn search<'a>(hosts: &'a [Host], query: &str) -> Vec<&'a Host> {
    let fits = matcher(query);
    let fields = |host: &'a Host| {
        [&host.name, &host.address, &host.username]
            .into_iter()
            .chain(&host.group)
            .chain(&host.tags)
    };
    hosts.iter().filter(|h| fits(&mut fields(h))).collect()
}

/// Snippets where every word of `query` appears in the name or the command, ignoring case.
/// They are sorted by name.
pub fn search_snippets<'a>(snippets: &'a [Snippet], query: &str) -> Vec<&'a Snippet> {
    let fits = matcher(query);
    let mut found: Vec<_> = snippets
        .iter()
        .filter(|s| fits(&mut [&s.name, &s.command].into_iter()))
        .collect();
    found.sort_by_cached_key(|s| s.name.to_lowercase());
    found
}

/// Whether every word appears in one of the fields.
fn matcher(query: &str) -> impl Fn(&mut dyn Iterator<Item = &String>) -> bool {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    move |fields| {
        let fields: Vec<_> = fields.map(|field| field.to_lowercase()).collect();
        words.iter().all(|w| fields.iter().any(|f| f.contains(w)))
    }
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
