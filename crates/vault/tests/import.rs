use plainshell_vault::import::{Found, Read, matches, parse_csv, parse_ssh_config};

fn ssh(text: &str) -> Vec<Found> {
    parse_ssh_config(text, &mut |_| vec![]).hosts
}

fn found(name: &str, address: &str, port: u16, username: &str) -> Found {
    Found {
        name: name.into(),
        address: address.into(),
        port,
        username: (!username.is_empty()).then(|| username.into()),
        password: None,
        keys: vec![],
        group: None,
        tags: vec![],
        jump: false,
    }
}

/// The first line of the template that Termius offers.
const TITLES: &str = "Groups,Label,Tags,Hostname/IP,Protocol,Port,Username,Password\n";

fn csv(rows: &str) -> Read {
    parse_csv(&format!("{TITLES}{rows}")).expect("a table")
}

#[test]
fn a_table_from_termius() {
    let read = csv(
        "Work/Web,web-1,\"prod, linux\",192.0.2.10,ssh,2222,deploy,\"a,\"\"b \"\n\
                    ,,,nas.example.com,,,,\n",
    );
    assert_eq!(read.skipped, 0);
    let [web, nas] = &read.hosts[..] else {
        panic!("{read:?}");
    };
    assert_eq!(web.password.as_ref().unwrap().expose(), "a,\"b ");
    assert_eq!(web.group.as_deref(), Some("Work/Web"));
    assert_eq!(web.tags, ["prod", "linux"]);
    let plain = Found {
        password: None,
        group: None,
        tags: vec![],
        ..web.clone()
    };
    assert_eq!(plain, found("web-1", "192.0.2.10", 2222, "deploy"));
    assert_eq!(*nas, found("nas.example.com", "nas.example.com", 22, ""));
}

#[test]
fn tables_as_excel_saves_them() {
    let text = "\u{feff}Groups;Label;Tags;Hostname/IP;Protocol;Port;Username;Password\r\n\
                Caf\u{e9};web;;192.0.2.1;ssh;22;admin;p;extra\r\n\
                ;;;;;;;\r\n";
    let read = parse_csv(text).unwrap();
    assert_eq!((read.hosts.len(), read.skipped), (1, 0));
    assert_eq!(read.hosts[0].group.as_deref(), Some("Caf\u{e9}"));
    // In another order, with fewer columns, and in small letters.
    let read = parse_csv("username\thostname\nroot\tdb\n").unwrap();
    assert_eq!(read.hosts, [found("db", "db", 22, "root")]);
}

#[test]
fn rows_that_cannot_be_used_are_counted() {
    let read = csv(",old,,192.0.2.1,telnet,23,,\n\
                    ,a,,192.0.2.2,ssh,99999,,\n\
                    ,b,,two words,ssh,22,,\n\
                    Only a group,,,,,,,\n\
                    ,m,,192.0.2.3,mosh,,,\n");
    assert_eq!(read.skipped, 3);
    assert_eq!(read.hosts, [found("m", "192.0.2.3", 22, "")]);
}

#[test]
fn other_text_is_no_table() {
    for text in ["", "Host web\n  HostName 192.0.2.1\n", "a,b,c\n1,2,3\n"] {
        assert_eq!(parse_csv(text), None, "{text}");
    }
}

#[test]
fn hosts_from_an_ssh_config() {
    let hosts = ssh("# mine\n\
         Host web w1\n\
         \tHostName=web.example.com\n\
         \tPort = 2222   # not the usual one\n\
         \tuser deploy\n\
         Host \"nas\"\n\
         HOSTNAME 192.0.2.20\n\
         Host bare\n");
    assert_eq!(
        hosts,
        [
            found("web", "web.example.com", 2222, "deploy"),
            found("w1", "web.example.com", 2222, "deploy"),
            found("nas", "192.0.2.20", 22, ""),
            found("bare", "bare", 22, ""),
        ]
    );
}

#[test]
fn the_first_value_that_fits_wins() {
    let hosts = ssh("User early\n\
         Host *.example.com !db.example.com\n\
           Port 2200\n\
         Host web.example.com db.example.com\n\
           User late\n\
           Port 22\n\
           HostName %h.internal\n\
         Host *\n\
           Port 1\n");
    assert_eq!(
        hosts,
        [
            found("web.example.com", "web.example.com.internal", 2200, "early"),
            found("db.example.com", "db.example.com.internal", 22, "early"),
        ]
    );
}

#[test]
fn keys_and_jump_hosts() {
    let hosts = ssh("Host a\n\
           IdentityFile \"~/my keys/a\"\n\
           IdentityFile C:\\Users\\me\\key\n\
           ProxyJump gate\n\
         Host b\n\
           IdentityFile none\n\
           ProxyJump none\n\
         Host *\n\
           IdentityFile ~/.ssh/all\n");
    assert_eq!(
        hosts[0].keys,
        ["~/my keys/a", "C:\\Users\\me\\key", "~/.ssh/all"]
    );
    assert_eq!(hosts[1].keys, ["~/.ssh/all"]);
    assert_eq!((hosts[0].jump, hosts[1].jump), (true, false));
}

#[test]
fn sections_that_depend_on_the_moment_are_left_out() {
    let hosts = ssh("Host web\n\
         Match host web exec \"true\"\n\
           User wrong\n\
         Match all\n\
           User right\n");
    assert_eq!(hosts, [found("web", "web", 22, "right")]);
}

#[test]
fn included_files_are_read_in_their_place() {
    let mut asked = vec![];
    let read = parse_ssh_config("Include config.d/*\nUser me\nHost last\n", &mut |pattern| {
        asked.push(pattern.to_owned());
        vec!["Host one\nPort 1\n".into(), "Host two\n".into()]
    });
    assert_eq!(asked, ["config.d/*"]);
    // `User` stands outside of the sections in those files.
    assert_eq!(
        read.hosts,
        [
            found("one", "one", 1, "me"),
            found("two", "two", 22, "me"),
            found("last", "last", 22, "me"),
        ]
    );
    // A file that includes itself ends somewhere.
    let text = "Host again\nInclude self\n";
    let read = parse_ssh_config(text, &mut |_| vec![text.into()]);
    assert_eq!(read.hosts.len(), 1);
}

#[test]
fn a_wrong_port_only_costs_that_host() {
    let read = parse_ssh_config("Host a\nPort many\nHost b\n", &mut |_| vec![]);
    assert_eq!((read.hosts.len(), read.skipped), (1, 1));
}

#[test]
fn patterns() {
    for (pattern, name) in [
        ("*", ""),
        ("*", "web"),
        ("w?b", "WEB"),
        ("*.example.com", "a.b.example.com"),
        ("a*b*c", "a-b-b-c"),
        ("web", "web"),
    ] {
        assert!(matches(pattern, name), "{pattern} {name}");
    }
    for (pattern, name) in [("", "a"), ("w?b", "wb"), ("*.com", "com"), ("a*b", "a-c")] {
        assert!(!matches(pattern, name), "{pattern} {name}");
    }
}
