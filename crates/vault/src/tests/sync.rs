use std::fs;

use super::{Fixture, PASSWORD, secret};
use crate::{
    START_LEN, Secret, SignIn, SyncError, Vault, VaultError,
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
        "Sync needs a master password of at least 12 characters. Change it first."
    );
    assert!(proof(&secret("éééééééééééé")).is_ok());
}
