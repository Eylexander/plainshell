use std::fs;

use uuid::Uuid;

use super::{Fixture, PASSWORD, host, secret};
use crate::{
    Account, Auth, Link, Outgoing, START_LEN, Secret, SignIn, SyncError, Vault, VaultError,
    crypto::{self, DataKey, KdfSettings, WRAPPED_KEY_AT},
};

/// What a server would send to someone who signs in to the account of this vault.
fn start(f: &Fixture) -> Vec<u8> {
    fs::read(&f.path).unwrap()[..START_LEN].to_vec()
}

fn sign_in(start: &[u8], password: &str) -> Result<SignIn, SyncError> {
    SignIn::prepare_with(start, &secret(password), KdfSettings::FAST)
}

#[test]
fn the_proof_is_the_same_on_both_sides() {
    let f = Fixture::new();
    let vault = f.create();
    let here = vault.password_change().proof(&secret(PASSWORD)).unwrap();
    let there = sign_in(&start(&f), PASSWORD).unwrap().proof();
    assert_eq!(here.expose(), there.expose());
    assert_eq!(here.expose().len(), 64);
    let other = sign_in(&start(&f), "another password").unwrap().proof();
    assert_ne!(here.expose(), other.expose());
}

#[test]
fn changing_the_password_gives_both_proofs() {
    let f = Fixture::new();
    let mut vault = f.create();
    let change = vault.password_change();
    let old = change.proof(&secret(PASSWORD)).unwrap();
    let new = secret("a brand new password");
    let changed = change.prepare(&secret(PASSWORD), &new).unwrap();
    assert_eq!(changed.old_proof().expose(), old.expose());
    vault.apply(&changed).unwrap();
    let proof = vault.password_change().proof(&new).unwrap();
    assert_eq!(changed.new_proof().expose(), proof.expose());
    assert_ne!(proof.expose(), old.expose());
}

#[test]
fn the_proof_is_not_the_key() {
    let f = Fixture::new();
    let vault = f.create();
    let proof = vault.password_change().proof(&secret(PASSWORD)).unwrap();
    let text = proof.expose();
    let bytes: Vec<_> = (0..64)
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect();
    let file = fs::read(&f.path).unwrap();
    let key = DataKey::from_bytes(&bytes).unwrap();
    let wrapped = &file[WRAPPED_KEY_AT..crypto::PREFIX_LEN];
    let nonce = &file[START_LEN..WRAPPED_KEY_AT];
    assert!(crypto::decrypt(&key, nonce, wrapped, &file[..START_LEN]).is_none());
    assert!(Vault::open_with_key(&f.path, &key).is_err());
    assert_eq!(format!("{proof:?}"), "Proof(Secret(..))");
}

#[test]
fn a_server_cannot_ask_for_less() {
    let f = Fixture::new();
    drop(Vault::create(&f.path, &secret(PASSWORD)).unwrap());
    let good = start(&f);
    let password = secret(PASSWORD);
    assert!(SignIn::prepare(&good, &password).is_ok());
    let with = |at: usize, value: u32| {
        let mut start = good.clone();
        start[at..at + 4].copy_from_slice(&value.to_le_bytes());
        SignIn::prepare(&start, &password).err().unwrap()
    };
    assert!(matches!(with(12, 8), SyncError::WeakServer));
    assert!(matches!(with(12, 64 * 1024 - 1), SyncError::WeakServer));
    assert!(matches!(with(16, 1), SyncError::WeakServer));
    assert!(matches!(with(12, 1024 * 1024 + 1), SyncError::Damaged));
    assert!(matches!(with(8, 2), SyncError::NewerVersion));
    for wrong in [&good[..39], &[&good[..], &[0]].concat(), b"", &[0; 40]] {
        let result = SignIn::prepare(wrong, &password);
        assert!(matches!(result, Err(SyncError::Damaged)));
    }
}

#[test]
fn a_wrong_password_gives_no_proof() {
    let f = Fixture::new();
    let vault = f.create();
    for wrong in ["not the password", "short"] {
        let result = vault.password_change().proof(&secret(wrong));
        assert!(matches!(result, Err(VaultError::WrongPassword)));
    }
}

#[test]
fn sync_wants_a_longer_password() {
    let proof = |password: &Secret| {
        let f = Fixture::new();
        let vault = Vault::create_with(&f.path, password, KdfSettings::FAST).unwrap();
        vault.password_change().proof(password)
    };
    // Characters, not bytes.
    let error = proof(&secret("ééééééééééé")).unwrap_err();
    assert!(matches!(error, VaultError::ShortForSync));
    assert_eq!(
        error.to_string(),
        "Sync needs a master password of at least 12 characters."
    );
    assert!(proof(&secret("éééééééééééé")).is_ok());
}

/// Stands in for the server. It knows nothing but bytes and names of versions.
#[derive(Default)]
struct Cloud {
    version: Option<Uuid>,
    data: Vec<u8>,
}

impl Cloud {
    /// `false` if another computer was faster.
    fn put(&mut self, sent: &Outgoing) -> bool {
        let fits = self.version == sent.after;
        if fits {
            self.version = Some(sent.version);
            self.data = sent.data.clone();
        }
        fits
    }

    fn open(&self, password: &str) -> Result<Account, SyncError> {
        sign_in(&self.data[..START_LEN], password)?.open(&self.data)
    }

    /// What the app does in a round. Gives the number of uploads.
    fn sync(&mut self, vault: &mut Vault) -> usize {
        for uploads in 0..5 {
            if self.version != vault.version() {
                vault.receive(&self.data).unwrap();
            }
            let Some(sent) = vault.outgoing().unwrap() else {
                return uploads;
            };
            assert!(self.put(&sent));
            vault.sent(sent).unwrap();
        }
        panic!("it never ends");
    }
}

fn link(device: u128) -> Link {
    Link {
        server: "https://sync.example.com".into(),
        account: "anna".into(),
        device: Uuid::from_u128(device),
        token: secret("very-secret-token"),
    }
}

/// A computer with an account, which has the host from [`Fixture::create`].
fn first(cloud: &mut Cloud) -> (Fixture, Vault) {
    let f = Fixture::new();
    let mut vault = f.create();
    let sent = vault.first_upload(link(1).device, "desktop").unwrap();
    assert!(cloud.put(&sent));
    vault.start_sync(link(1), sent).unwrap();
    (f, vault)
}

/// Another computer that signs in at its first start.
fn second(cloud: &Cloud) -> (Fixture, Vault) {
    let f = Fixture::new();
    let account = cloud.open(PASSWORD).unwrap();
    let vault = Vault::create_from(&f.path, account, link(2), "laptop").unwrap();
    (f, vault)
}

fn names(vault: &Vault) -> Vec<&str> {
    let mut names: Vec<_> = vault.contents().hosts.iter().map(|h| &h.name[..]).collect();
    names.sort_unstable();
    names
}

fn add(vault: &mut Vault, name: &str) {
    vault.update(|c| c.upsert_host(host(name))).unwrap();
}

#[test]
fn two_computers_agree() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    let (g, mut b) = second(&cloud);
    assert_eq!(names(&b), ["very-secret-host"]);
    add(&mut a, "from-a");
    add(&mut b, "from-b");
    cloud.sync(&mut a);
    cloud.sync(&mut b);
    cloud.sync(&mut a);
    cloud.sync(&mut b);
    assert_eq!(names(&a), ["from-a", "from-b", "very-secret-host"]);
    assert_eq!(names(&a), names(&b));
    assert_eq!((cloud.sync(&mut a), cloud.sync(&mut b)), (0, 0));
    let computers: Vec<_> = a.devices().into_values().collect();
    assert_eq!(computers, ["desktop", "laptop"]);
    assert_eq!(a.devices(), b.devices());

    // Closing the app in between makes no difference, and deleting reaches the other one.
    drop((a, b));
    let (mut a, mut b) = (f.open(PASSWORD).unwrap(), g.open(PASSWORD).unwrap());
    assert_eq!(b.link(), Some(&link(2)));
    let id = a.contents().hosts[0].id;
    a.update(|c| c.remove_host(id)).unwrap();
    assert_eq!((cloud.sync(&mut a), cloud.sync(&mut b)), (1, 0));
    assert_eq!(names(&b).len(), 2);
    assert_eq!(names(&a), names(&b));
}

#[test]
fn receiving_says_whether_anything_changed() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    let (_g, mut b) = second(&cloud);
    // Only its name is new.
    cloud.sync(&mut b);
    assert!(!a.receive(&cloud.data).unwrap());
    add(&mut b, "from-b");
    cloud.sync(&mut b);
    assert!(a.receive(&cloud.data).unwrap());
    assert!(!a.receive(&cloud.data).unwrap());
}

#[test]
fn the_later_change_wins() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    let (_g, mut b) = second(&cloud);
    let rename = |vault: &mut Vault, name: &str, clock| {
        vault.clock = clock;
        vault.update(|c| c.hosts[0].name = name.into()).unwrap();
    };
    rename(&mut a, "earlier", || 1000);
    rename(&mut b, "later", || 2000);
    // The later one reaches the server first.
    cloud.sync(&mut b);
    cloud.sync(&mut a);
    cloud.sync(&mut b);
    assert_eq!((names(&a), names(&b)), (vec!["later"], vec!["later"]));
}

#[test]
fn a_lost_answer_does_no_harm() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    add(&mut a, "from-a");
    let sent = a.outgoing().unwrap().unwrap();
    assert!(cloud.put(&sent));
    drop(a);
    let mut a = f.open(PASSWORD).unwrap();
    add(&mut a, "another");
    assert_eq!(cloud.sync(&mut a), 1);
    assert_eq!(names(&a), ["another", "from-a", "very-secret-host"]);
    assert_eq!(cloud.sync(&mut a), 0);
}

#[test]
fn a_change_during_an_upload_is_not_forgotten() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    assert!(a.outgoing().unwrap().is_none());
    add(&mut a, "one");
    let sent = a.outgoing().unwrap().unwrap();
    add(&mut a, "two");
    a.sent(sent).unwrap();
    assert!(a.outgoing().unwrap().is_some());
}

#[test]
fn the_backup_is_from_before_the_last_change_and_not_from_before_the_last_sync() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    let (_g, mut b) = second(&cloud);
    // Only the name of the other computer is new.
    cloud.sync(&mut b);
    a.update(|c| c.hosts.clear()).unwrap();
    assert_eq!(cloud.sync(&mut a), 1);
    assert!(names(&a).is_empty());
    drop(a);
    fs::copy(f.sibling(".bak"), &f.path).unwrap();
    assert_eq!(names(&f.open(PASSWORD).unwrap()), ["very-secret-host"]);
}

#[test]
fn the_backup_is_also_from_before_a_change_that_came_from_elsewhere() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    let (_g, mut b) = second(&cloud);
    b.update(|c| c.hosts.clear()).unwrap();
    cloud.sync(&mut b);
    cloud.sync(&mut a);
    assert!(names(&a).is_empty());
    drop(a);
    fs::copy(f.sibling(".bak"), &f.path).unwrap();
    assert_eq!(names(&f.open(PASSWORD).unwrap()), ["very-secret-host"]);
}

#[test]
fn the_server_went_back_to_a_backup() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    let (_g, mut b) = second(&cloud);
    cloud.sync(&mut b);
    let backup = (cloud.version, cloud.data.clone());
    add(&mut b, "from-b");
    cloud.sync(&mut b);
    add(&mut a, "from-a");
    cloud.sync(&mut a);
    (cloud.version, cloud.data) = backup;
    cloud.sync(&mut a);
    cloud.sync(&mut b);
    cloud.sync(&mut a);
    assert_eq!(names(&a), ["from-a", "from-b", "very-secret-host"]);
    assert_eq!(names(&a), names(&b));
}

#[test]
fn the_lineage_does_not_grow_forever() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    for n in 0..510 {
        a.contents.hosts[0].port = n;
        let sent = a.outgoing().unwrap().unwrap();
        assert!(cloud.put(&sent));
        a.contents.sync.as_mut().unwrap().base = sent.shared;
    }
    let lineage = &a.contents().sync.as_ref().unwrap().base.lineage;
    assert_eq!(
        (lineage.len(), lineage.last().copied()),
        (500, cloud.version)
    );
}

#[test]
fn signing_in_with_a_vault() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    let g = Fixture::new();
    let old = "the old password";
    let mut b = Vault::create_with(&g.path, &secret(old), KdfSettings::FAST).unwrap();
    add(&mut b, "from-b");
    let before = b.data_key().clone();

    b.join(cloud.open(PASSWORD).unwrap(), link(2), "laptop")
        .unwrap();
    assert_ne!(b.data_key(), &before);
    cloud.sync(&mut b);
    cloud.sync(&mut a);
    drop(b);
    let backup = Fixture::new();
    fs::copy(g.sibling(".bak"), &backup.path).unwrap();
    for file in [&g, &backup] {
        assert!(matches!(file.open(old), Err(VaultError::WrongPassword)));
        let vault = file.open(PASSWORD).unwrap();
        assert_eq!(names(&vault), ["from-b", "very-secret-host"]);
        assert_eq!(names(&vault), names(&a));
    }
}

#[test]
fn a_password_from_elsewhere() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    add(&mut a, "gone soon");
    cloud.sync(&mut a);
    let (g, mut b) = second(&cloud);
    add(&mut b, "from-b");

    let id = a.contents().hosts[1].id;
    a.update(|c| c.remove_host(id)).unwrap();
    let new = "a brand new password";
    let change = a.password_change();
    let changed = change.prepare(&secret(PASSWORD), &secret(new)).unwrap();
    let sent = a.outgoing_for(&changed).unwrap();
    assert!(cloud.put(&sent));
    a.apply(&changed).unwrap();
    a.sent(sent).unwrap();
    assert_eq!(cloud.sync(&mut a), 0);

    let file = fs::read(&g.path).unwrap();
    let result = b.receive(&cloud.data);
    assert!(matches!(result, Err(SyncError::WrongPassword)));
    assert_eq!(fs::read(&g.path).unwrap(), file);
    assert!(matches!(
        cloud.open(PASSWORD),
        Err(SyncError::WrongPassword)
    ));

    b.join(cloud.open(new).unwrap(), link(2), "laptop").unwrap();
    cloud.sync(&mut b);
    // What was deleted stays so, and nothing of its own is lost.
    assert_eq!(names(&b), ["from-b", "very-secret-host"]);
    drop(b);
    assert!(g.open(new).is_ok());
}

#[test]
fn a_new_password_is_long_enough_for_sync() {
    let mut cloud = Cloud::default();
    let (_f, mut a) = first(&mut cloud);
    let prepare = |vault: &Vault, new: &str| {
        let change = vault.password_change();
        change.prepare(&secret(PASSWORD), &secret(new)).err()
    };
    assert!(matches!(
        prepare(&a, "eleven char"),
        Some(VaultError::ShortForSync)
    ));
    assert!(prepare(&a, "twelve chars").is_none());
    a.stop_sync().unwrap();
    assert!(prepare(&a, "eleven char").is_none());
}

/// Encrypts something for the server as if the app with this vault had done it.
fn seal(vault: &Vault, json: &str) -> Vec<u8> {
    crypto::seal(&vault.prefix, &vault.key, json.as_bytes()).unwrap()
}

#[test]
fn a_newer_app_is_not_overwritten() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    let file = fs::read(&f.path).unwrap();
    // Something this app cannot even read.
    cloud.data = seal(&a, r#"{"format":2,"hosts":"elsewhere"}"#);
    let result = a.receive(&cloud.data);
    assert!(matches!(result, Err(SyncError::NewerVersion)));
    assert!(matches!(cloud.open(PASSWORD), Err(SyncError::NewerVersion)));
    assert_eq!(fs::read(&f.path).unwrap(), file);
}

#[test]
fn damage_changes_nothing() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    let file = fs::read(&f.path).unwrap();
    let mut flipped = cloud.data.clone();
    *flipped.last_mut().unwrap() ^= 1;
    let cut = cloud.data[..100].to_vec();
    for data in [
        flipped,
        cut,
        vec![],
        seal(&a, "[]"),
        seal(&a, "{\"hosts\":1}"),
    ] {
        assert!(matches!(a.receive(&data), Err(SyncError::Damaged)));
    }
    assert_eq!(fs::read(&f.path).unwrap(), file);
}

#[test]
fn turning_off_keeps_everything() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    a.stop_sync().unwrap();
    assert!(a.link().is_none() && a.version().is_none());
    assert!(a.outgoing().unwrap().is_none());
    drop(a);
    let a = f.open(PASSWORD).unwrap();
    assert_eq!(names(&a), ["very-secret-host"]);
    assert!(a.link().is_none());
}

#[test]
fn a_new_vault_never_replaces_one() {
    let mut cloud = Cloud::default();
    let (f, a) = first(&mut cloud);
    drop(a);
    let account = cloud.open(PASSWORD).unwrap();
    let result = Vault::create_from(&f.path, account, link(2), "laptop");
    let exists = SyncError::Vault(VaultError::AlreadyExists).to_string();
    assert_eq!(result.unwrap_err().to_string(), exists);
}

#[test]
fn neither_file_nor_server_shows_anything() {
    let mut cloud = Cloud::default();
    let (f, mut a) = first(&mut cloud);
    let auth = Auth::Password(Some(secret("hunter3")));
    a.update(|c| c.hosts[0].auth = auth).unwrap();
    cloud.sync(&mut a);
    let secrets = [
        "very-secret",
        "hunter",
        "desktop",
        "anna",
        "example.com",
        "hosts",
        PASSWORD,
    ];
    for bytes in [cloud.data, fs::read(&f.path).unwrap()] {
        for needle in secrets {
            let shown = bytes.windows(needle.len()).any(|w| w == needle.as_bytes());
            assert!(!shown, "{needle}");
        }
    }
    assert!(!format!("{:?}", a.contents()).contains("very-secret-token"));
}
