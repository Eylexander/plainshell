//! Reading hosts from the files of other programs. This only looks at text: whoever calls it opens
//! the files, and decides what to save.

use crate::Secret;

/// How deep files can include others. The same as in `ssh`.
const MAX_DEPTH: usize = 16;

/// A host as a file describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<Secret>,
    /// Paths of private keys as they are written in the file, the preferred one first.
    pub keys: Vec<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    /// It is only reached through another host.
    pub jump: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub hosts: Vec<Found>,
    /// How many entries cannot be used, such as those for something other than SSH.
    pub skipped: usize,
}

/// Reads a table with the columns that Termius uses. `None` if this is no such table.
pub fn parse_csv(text: &str) -> Option<Read> {
    let text = text.trim_start_matches('\u{feff}');
    // Excel writes semicolons where the comma is used in numbers.
    b",;\t".iter().find_map(|separator| table(text, *separator))
}

fn table(text: &str, separator: u8) -> Option<Read> {
    let mut rows = csv::ReaderBuilder::new()
        .delimiter(separator)
        .flexible(true)
        .from_reader(text.as_bytes());
    let titles = rows.headers().ok()?.clone();
    let column = |names: &[&str]| {
        let is = |title: &str| names.iter().any(|n| title.trim().eq_ignore_ascii_case(n));
        titles.iter().position(is)
    };
    let address = column(&["Hostname/IP", "Hostname", "Address", "IP address"])?;
    let name = column(&["Label", "Name"]);
    let group = column(&["Groups", "Group"]);
    let tags = column(&["Tags"]);
    let protocol = column(&["Protocol"]);
    let port = column(&["Port"]);
    let username = column(&["Username", "User"]);
    let password = column(&["Password"]);

    let mut read = Read::default();
    for row in rows.records() {
        let Ok(row) = row else {
            read.skipped += 1;
            continue;
        };
        let raw = |at: Option<usize>| at.and_then(|at| row.get(at)).unwrap_or_default();
        let cell = |at| Some(raw(at).trim().to_owned()).filter(|text| !text.is_empty());
        // Such a row only names a group, or is empty.
        let Some(address) = cell(Some(address)) else {
            continue;
        };
        let ssh = cell(protocol).is_none_or(|p| {
            // Mosh signs in over SSH.
            p.eq_ignore_ascii_case("ssh") || p.eq_ignore_ascii_case("mosh")
        });
        let port = cell(port).map_or(Some(22), |port| to_port(&port));
        let (true, Some(port)) = (ssh && is_address(&address), port) else {
            read.skipped += 1;
            continue;
        };
        read.hosts.push(Found {
            name: cell(name).unwrap_or_else(|| address.clone()),
            address,
            port,
            username: cell(username),
            // Spaces can be part of a password.
            password: Some(raw(password))
                .filter(|p| !p.is_empty())
                .map(|p| Secret::new(p.to_owned())),
            keys: vec![],
            group: cell(group),
            tags: list(&cell(tags).unwrap_or_default()),
            jump: false,
        });
    }
    Some(read)
}

fn list(text: &str) -> Vec<String> {
    let parts = text.split(',').map(str::trim);
    parts
        .filter(|part| !part.is_empty())
        .map(Into::into)
        .collect()
}

fn to_port(text: &str) -> Option<u16> {
    text.parse().ok().filter(|port| *port != 0)
}

fn is_address(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_whitespace)
}

/// Reads the configuration of `ssh`. `include` gives the text of every file that a pattern after
/// `Include` stands for.
pub fn parse_ssh_config(text: &str, include: &mut dyn FnMut(&str) -> Vec<String>) -> Read {
    let mut sections = vec![Section::new(Names::All)];
    collect(text, include, &mut sections, 0);

    let mut names: Vec<&str> = vec![];
    for section in &sections {
        if let Names::Matching(patterns) = &section.names {
            for name in patterns {
                let plain = !name.contains(['*', '?']) && !name.starts_with('!');
                if plain && !names.contains(&name.as_str()) {
                    names.push(name);
                }
            }
        }
    }
    let mut read = Read::default();
    for name in names {
        match host(name, &sections) {
            Some(host) => read.hosts.push(host),
            None => read.skipped += 1,
        }
    }
    read
}

/// A part of the configuration, and which hosts it is for.
struct Section {
    names: Names,
    /// Keywords in lower case, each with what follows.
    values: Vec<(String, Vec<String>)>,
}

#[derive(Clone)]
enum Names {
    All,
    Matching(Vec<String>),
    /// Depends on something that is only known while connecting.
    Unknown,
}

impl Section {
    fn new(names: Names) -> Self {
        Self {
            names,
            values: vec![],
        }
    }

    fn is_for(&self, name: &str) -> bool {
        match &self.names {
            Names::All => true,
            Names::Unknown => false,
            Names::Matching(patterns) => {
                let (not, only): (Vec<_>, Vec<_>) =
                    patterns.iter().partition(|p| p.starts_with('!'));
                only.iter().any(|p| matches(p, name)) && !not.iter().any(|p| matches(&p[1..], name))
            }
        }
    }
}

fn collect(
    text: &str,
    include: &mut dyn FnMut(&str) -> Vec<String>,
    sections: &mut Vec<Section>,
    depth: usize,
) {
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        let end = line
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(line.len());
        let keyword = line[..end].to_ascii_lowercase();
        if keyword.is_empty() || keyword.starts_with('#') {
            continue;
        }
        let rest = line[end..].trim_start();
        let values = words(rest.strip_prefix('=').unwrap_or(rest));
        match keyword.as_str() {
            "host" => sections.push(Section::new(Names::Matching(values))),
            "match" => {
                let all = matches!(&values[..], [one] if one.eq_ignore_ascii_case("all"));
                let names = if all { Names::All } else { Names::Unknown };
                sections.push(Section::new(names));
            }
            "include" if depth < MAX_DEPTH => {
                let names = sections.last().map(|s| s.names.clone());
                let texts: Vec<_> = values.iter().flat_map(|v| include(v)).collect();
                for text in texts {
                    collect(&text, include, sections, depth + 1);
                }
                // What follows belongs to the section around it again.
                sections.push(Section::new(names.unwrap_or(Names::All)));
            }
            _ => {
                if let Some(section) = sections.last_mut() {
                    section.values.push((keyword, values));
                }
            }
        }
    }
}

/// Splits what follows a keyword. Quotes keep spaces together, and `#` starts a comment.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![];
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // Any other backslash is part of a path on Windows.
            '\\' if matches!(chars.peek(), Some('"' | '\'' | '\\')) => {
                word.get_or_insert_default().extend(chars.next());
            }
            _ if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            '#' if quote.is_none() && word.is_none() => break,
            _ if quote.is_none() && c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// Everything the sections say about a name. The first one that says something wins.
fn host(name: &str, sections: &[Section]) -> Option<Found> {
    let all = |keyword: &'static str| {
        let fitting = sections.iter().filter(|section| section.is_for(name));
        let values = fitting.flat_map(|section| &section.values);
        values
            .filter(move |(k, _)| k == keyword)
            .filter_map(|(_, values)| values.first())
    };
    let first = |keyword| all(keyword).next();
    let set = |keyword| first(keyword).is_some_and(|v| !v.eq_ignore_ascii_case("none"));

    let address = match first("hostname") {
        Some(address) => address
            .replace("%%", "\0")
            .replace("%h", name)
            .replace('\0', "%"),
        None => name.to_owned(),
    };
    let port = first("port").map_or(Some(22), |port| to_port(port))?;
    is_address(&address).then(|| Found {
        name: name.to_owned(),
        address,
        port,
        username: first("user").cloned(),
        password: None,
        keys: all("identityfile")
            .filter(|path| !path.eq_ignore_ascii_case("none"))
            .cloned()
            .collect(),
        group: None,
        tags: vec![],
        jump: set("proxyjump") || set("proxycommand"),
    })
}

/// Whether a name fits a pattern, in which `*` stands for any text and `?` for one character.
/// Capital letters make no difference.
pub fn matches(pattern: &str, name: &str) -> bool {
    let lower = |text: &str| -> Vec<char> { text.to_lowercase().chars().collect() };
    let (pattern, name) = (lower(pattern), lower(name));
    let (mut p, mut n) = (0, 0);
    // Where to go on if what comes after the last `*` does not fit.
    let mut star = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    p = at + 1;
                    n = from + 1;
                    star = Some((at, n));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}
