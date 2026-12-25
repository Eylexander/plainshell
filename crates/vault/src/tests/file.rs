use std::{fs, path::PathBuf, time::Instant};

use super::{host, secret};
use crate::{
    Auth, Secret, Vault, VaultError,
    crypto::{KdfSettings, PREFIX_LEN},
};

const PASSWORD: &str = "correct horse battery";

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plainshell.vault");
        Self { _dir: dir, path }
    }

    /// A vault with one host, using weak settings so tests stay fast.
    fn create(&self) -> Vault {
        let mut vault =
            Vault::create_with(&self.path, &secret(PASSWORD), KdfSettings::FAST).unwrap();
        vault
            .update(|c| {
                let mut h = host("very-secret-host");
                h.auth = Auth::Password(Some(secret("hunter2-hunter2")));
                c.upsert_host(h);
            })
            .unwrap();
        vault
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(suffix);
        name.into()
    }

    fn open(&self, password: &str) -> Result<Vault, VaultError> {
        Vault::open(&self.path, &secret(password))
    }
}

#[test]
fn round_trip() {
    let f = Fixture::new();
    let saved = f.create().contents().clone();
    assert_eq!(f.open(PASSWORD).unwrap().contents(), &saved);
}

#[test]
fn opens_with_data_key() {
    let f = Fixture::new();
    let vault = f.create();
    let key = vault.data_key().clone();
    drop(vault);
    assert_eq!(
        Vault::open_with_key(&f.path, &key)
            .unwrap()
            .contents()
            .hosts
            .len(),
        1
    );
}

#[test]
fn wrong_password() {
    let f = Fixture::new();
    drop(f.create());
    assert!(matches!(
        f.open("not the password"),
        Err(VaultError::WrongPassword)
    ));
}

#[test]
fn missing_vault_is_reported_and_leaves_no_files() {
    let f = Fixture::new();
    assert!(matches!(f.open(PASSWORD), Err(VaultError::NotFound)));
    assert_eq!(fs::read_dir(f.path.parent().unwrap()).unwrap().count(), 0);
}

#[test]
fn every_flipped_byte_is_rejected() {
    let f = Fixture::new();
    drop(f.create());
    let good = fs::read(&f.path).unwrap();
    for i in 0..good.len() {
        for mask in [0x01, 0xff] {
            let mut bad = good.clone();
            bad[i] ^= mask;
            fs::write(&f.path, &bad).unwrap();
            assert!(f.open(PASSWORD).is_err(), "byte {i} changed with {mask:#x}");
        }
    }
}

#[test]
fn every_truncation_is_rejected() {
    let f = Fixture::new();
    drop(f.create());
    let good = fs::read(&f.path).unwrap();
    for len in 0..good.len() {
        fs::write(&f.path, &good[..len]).unwrap();
        assert!(f.open(PASSWORD).is_err(), "cut to {len} bytes");
    }
}

#[test]
fn file_contains_no_plaintext() {
    let f = Fixture::new();
    let mut vault = f.create();
    vault.update(|_| ()).unwrap();
    for path in [f.path.clone(), f.sibling(".bak")] {
        let bytes = fs::read(path).unwrap();
        for needle in ["very-secret-host", "hunter2", PASSWORD, "hosts"] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "{needle}"
            );
        }
    }
}

#[test]
fn nonces_change_on_every_save() {
    let f = Fixture::new();
    let mut vault = f.create();
    let nonce = || fs::read(&f.path).unwrap()[PREFIX_LEN..PREFIX_LEN + 24].to_vec();
    let first = nonce();
    vault.update(|_| ()).unwrap();
    assert_ne!(first, nonce());
}

#[test]
fn huge_argon2_settings_are_rejected_quickly() {
    let f = Fixture::new();
    drop(f.create());
    let good = fs::read(&f.path).unwrap();
    for (offset, value) in [(12, 1024 * 1024 + 1), (16, 17), (20, 17)] {
        let mut bad = good.clone();
        bad[offset..offset + 4].copy_from_slice(&u32::to_le_bytes(value));
        fs::write(&f.path, bad).unwrap();
        let start = Instant::now();
        assert!(matches!(f.open(PASSWORD), Err(VaultError::Damaged)));
        assert!(start.elapsed().as_millis() < 500);
    }
}

#[test]
fn newer_version_is_reported() {
    let f = Fixture::new();
    drop(f.create());
    let mut bytes = fs::read(&f.path).unwrap();
    bytes[8] = 2;
    fs::write(&f.path, bytes).unwrap();
    assert!(matches!(f.open(PASSWORD), Err(VaultError::NewerVersion)));
}

#[test]
fn failed_save_keeps_old_file_and_contents() {
    let f = Fixture::new();
    let mut vault = f.create();
    let (file, contents) = (fs::read(&f.path).unwrap(), vault.contents().clone());
    // A directory in the way makes writing the temporary file fail.
    fs::create_dir(f.sibling(".tmp")).unwrap();
    assert!(matches!(
        vault.update(|c| c.hosts.clear()),
        Err(VaultError::Io(_))
    ));
    assert_eq!(vault.contents(), &contents);
    assert_eq!(fs::read(&f.path).unwrap(), file);
}

#[test]
fn leftover_temporary_file_is_harmless() {
    let f = Fixture::new();
    drop(f.create());
    fs::write(f.sibling(".tmp"), b"half written").unwrap();
    let mut vault = f.open(PASSWORD).unwrap();
    vault.update(|c| c.upsert_host(host("second"))).unwrap();
    assert!(!f.sibling(".tmp").exists());
}

#[test]
fn second_open_reports_in_use() {
    let f = Fixture::new();
    let vault = f.create();
    assert!(matches!(f.open(PASSWORD), Err(VaultError::InUse)));
    drop(vault);
    f.open(PASSWORD).unwrap();
}

#[test]
fn closing_frees_the_file_even_if_a_copy_of_the_lock_is_left() {
    let f = Fixture::new();
    let vault = f.create();
    // What a program that is being started holds for a moment.
    let copy = vault._lock.0.try_clone().unwrap();
    drop(vault);
    f.open(PASSWORD).unwrap();
    drop(copy);
}

#[test]
fn create_never_overwrites() {
    let f = Fixture::new();
    drop(f.create());
    let before = fs::read(&f.path).unwrap();
    let again = Vault::create_with(&f.path, &secret(PASSWORD), KdfSettings::FAST);
    assert!(matches!(again, Err(VaultError::AlreadyExists)));
    assert_eq!(fs::read(&f.path).unwrap(), before);
}

#[test]
fn short_passwords_are_refused() {
    let f = Fixture::new();
    // Counts characters, not bytes: this is 7 characters but 14 bytes.
    let result = Vault::create_with(&f.path, &secret("ééééééé"), KdfSettings::FAST);
    assert!(matches!(result, Err(VaultError::WeakPassword)));
    assert!(!f.path.exists());
}

#[test]
fn old_password_opens_neither_file_nor_backup_after_change() {
    let f = Fixture::new();
    let mut vault = f.create();
    let old_key = vault.data_key().clone();
    let change = vault.password_change();
    let (old, new) = (secret(PASSWORD), secret("a brand new one"));
    let refused = |current: &Secret, new: &Secret| change.prepare(current, new).err().unwrap();
    assert!(matches!(
        refused(&secret("wrong password"), &new),
        VaultError::WrongPassword
    ));
    assert!(matches!(
        refused(&old, &secret("short")),
        VaultError::WeakPassword
    ));
    vault.apply(&change.prepare(&old, &new).unwrap()).unwrap();
    drop(vault);

    let backup = Fixture::new();
    fs::copy(f.sibling(".bak"), &backup.path).unwrap();
    for file in [&f, &backup] {
        assert!(matches!(
            file.open(PASSWORD),
            Err(VaultError::WrongPassword)
        ));
        assert!(Vault::open_with_key(&file.path, &old_key).is_err());
        assert_eq!(
            file.open("a brand new one").unwrap().contents().hosts.len(),
            1
        );
    }
}

#[test]
fn version_1_fixture_still_opens() {
    let f = Fixture::new();
    fs::write(&f.path, include_bytes!("../../tests/fixtures/v1.vault")).unwrap();
    let vault = f.open(PASSWORD).unwrap();
    assert_eq!(vault.contents().hosts[0].name, "fixture-host");
    assert!(vault.contents().known_servers.is_empty());
}

/// Run once per format version, with `cargo test -- --ignored write_fixture`.
#[test]
#[ignore = "writes the committed fixture"]
fn write_fixture() {
    let f = Fixture::new();
    let mut vault = Vault::create(&f.path, &secret(PASSWORD)).unwrap();
    vault
        .update(|c| c.upsert_host(host("fixture-host")))
        .unwrap();
    let out = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/v1.vault");
    fs::copy(&f.path, out).unwrap();
}

#[test]
#[ignore = "needs a desktop session with a credential store"]
fn remembered_key_round_trip() {
    let f = Fixture::new();
    let vault = f.create();
    crate::remember::store(&f.path, vault.data_key()).unwrap();
    let key = crate::remember::recall(&f.path).unwrap().unwrap();
    drop(vault);
    Vault::open_with_key(&f.path, &key).unwrap();
    crate::remember::forget(&f.path).unwrap();
    assert!(crate::remember::recall(&f.path).unwrap().is_none());
    crate::remember::forget(&f.path).unwrap();
}
