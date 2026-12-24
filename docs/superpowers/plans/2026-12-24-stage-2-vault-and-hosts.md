# Stage 2: Vault and Hosts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Create, unlock and lock an encrypted vault, and manage hosts and private keys in it.

**Architecture:** `crates/vault` owns the data types, encryption and file. `crates/ssh` reads private keys. `crates/app` shows one of three screens (create, unlock, workspace) and never touches encryption directly. Password derivation runs off the interface thread.

**Tech Stack:** `argon2` 0.6.0, `chacha20poly1305` 0.11.0, `zeroize` 1.9, `serde`/`serde_json`, `uuid` 1.30, `keyring` 4.2.0, `directories` 6.0.0, `russh` 0.67.1 (key parsing only), `tempfile` in tests

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`

## Global Constraints

- Everything saved is encrypted, including host names. Secrets never appear in logs, errors or `Debug` output.
- Argon2id version 0x13 with 64 MiB, 3 passes, 4 lanes (RFC 9106, second recommended option). XChaCha20-Poly1305 with a fresh random nonce on every encryption.
- The master password has at least 8 characters. The create screen says it cannot be recovered.
- Default file: `vault.trv` in the platform data folder. `TERMIRUST_DATA_DIR` overrides the folder, for tests.

## Vault file, version 1

All integers little-endian.

| Bytes | Field |
|---|---|
| 8 | `TRVAULT` followed by a zero byte |
| 4 | format version, `1` |
| 4 + 4 + 4 | Argon2 memory in KiB, passes, lanes |
| 16 | salt |
| 24 + 48 | nonce and encrypted data key (32-byte key, 16-byte tag) |
| 24 + rest | nonce and encrypted contents (JSON) |

The data key is authenticated together with every byte before its nonce. The contents are authenticated together with every byte before their nonce. A reader rejects memory above 1 GiB, more than 16 passes or more than 16 lanes **before** deriving, so an altered file cannot exhaust memory.

## Review Focus

- Password changed after a leak: the backup must not open with the old password. Task 2.
- Disk full or file locked while saving: the previous vault still opens and the interface shows the unsaved state honestly. Task 2.
- App opened twice: the second copy reports that the vault is in use. Task 2.
- Private key with Windows line endings or a trailing blank line: imports normally. Task 3.
- Deleting a key that hosts still use: refused, naming the hosts. Task 1.

### Task 1: Data types and search

**Files:** `crates/vault/src/{lib,secret,model,search}.rs`

**Produces:**
- `Secret::new(String)`, `Secret::expose(&self) -> &str`; `Debug` prints `Secret(..)`
- `HostId`, `KeyId`
- `Host { id, name, address, port: u16, username, auth: Auth, group: Option<String>, tags: Vec<String> }`
- `Auth::{Password(Option<Secret>), Key(KeyId), Interactive}`; `None` means ask when connecting
- `StoredKey { id, name, algorithm, fingerprint, private: Secret, passphrase: Option<Secret> }`
- `Contents { hosts, keys }` with `upsert_host`, `remove_host`, `upsert_key`, `remove_key(KeyId) -> Result<(), KeyInUse>`; `KeyInUse(pub Vec<String>)` holds host names
- `search(&[Host], &str) -> Vec<&Host>`; `by_group(Vec<&Host>) -> Vec<(Option<&str>, Vec<&Host>)>`

- [x] Failing tests: `debug_never_shows_secret`; `key_in_use_is_not_removed`; `search_matches_every_word_in_any_field` (name, address, username, group, tags; case-insensitive; `"prod web"` needs both words); `empty_search_returns_all`; `groups_are_sorted_with_ungrouped_last`; `unknown_json_fields_are_ignored_and_missing_ones_default`.
- [x] Implement; tests pass; commit.

### Task 2: Encrypted file

**Files:** `crates/vault/src/{crypto,file,remember}.rs`

**Produces:**
- `Vault::create(&Path, &Secret)`, `Vault::open(&Path, &Secret)`, `Vault::open_with_key(&Path, &DataKey)`, each `-> Result<Vault, VaultError>`
- `Vault::contents(&self) -> &Contents`; `Vault::update(&mut self, impl FnOnce(&mut Contents) -> R) -> Result<R, VaultError>`, which saves and restores the previous contents if saving fails
- `Vault::change_password(&mut self, current: &Secret, new: &Secret)`; `Vault::data_key(&self) -> &DataKey`
- `VaultError::{WrongPassword, Damaged, NewerVersion, InUse, AlreadyExists, NotFound, WeakPassword, Io}`
- `remember::{store, recall, forget}`, keyed by vault path

- [x] Failing tests: `round_trip`; `wrong_password`; `every_flipped_byte_is_rejected`; `every_truncation_is_rejected`; `file_contains_no_plaintext` (host name, password); `nonces_change_on_every_save`; `huge_argon2_settings_are_rejected_quickly`; `newer_version_is_reported`; `failed_save_keeps_old_file_and_contents`; `leftover_temporary_file_is_harmless`; `second_open_reports_in_use`; `create_never_overwrites`; `old_password_opens_neither_file_nor_backup_after_change`; `version_1_fixture_still_opens` (a committed file).
- [x] Implement. Saving: write `vault.trv.tmp`, `sync_all`, copy the current file to `vault.trv.bak`, rename over. Changing the password also rewrites the backup. Lock: `File::try_lock` on `vault.trv.lock`.
- [x] `remember` round trip, `#[ignore]`d in CI because it needs a desktop session; run by hand on Windows.
- [x] Tests pass; commit.

### Task 3: Reading private keys

**Files:** `crates/ssh/src/{lib,keys}.rs`, keys generated by `ssh-keygen` during the tests, so no private key is committed

**Produces:** `keys::inspect(private: &str, passphrase: Option<&str>) -> Result<KeyInfo, KeyError>`; `KeyInfo { algorithm: String, fingerprint: String }`; `KeyError::{NeedsPassphrase, WrongPassphrase, NotAPrivateKey}`

- [x] Failing tests: Ed25519, ECDSA and RSA in OpenSSH, PEM and PKCS#8 form; plain and encrypted; wrong and empty passphrase; public key and random text both give `NotAPrivateKey`; CRLF, blank lines and surrounding spaces accepted; every fingerprint equals `ssh-keygen -l`.
- [x] Implement; tests pass; commit.

### Task 4: Create, unlock and lock

**Files:** `crates/app/src/{main,lib,session,gate}.rs`; test `crates/app/tests/gate.rs`

**Produces:** `App root Session` with `Locked` and `Unlocked(Entity<Workspace>)` states

- [x] Failing headless tests: first run shows create; short or mismatched passwords show a message and create nothing; a correct password shows the workspace; a wrong one shows `That password is not right, or the vault file is damaged.` and keeps focus in the field; Lock returns to unlock and drops the vault.
- [x] Implement with "Remember on this device" off by default. Tests pass; commit.

### Task 5: Hosts

**Files:** `crates/app/src/{workspace,host_form}.rs`; test `crates/app/tests/hosts.rs`

- [x] Failing headless tests: add a host and see it after reopening the vault; a missing address or a port outside 1 to 65535 shows a message by the field; edit; delete asks first and Cancel keeps it; search narrows the sidebar; groups appear in order; a failed save shows an error and keeps the form open.
- [x] Implement. Port defaults to 22 and name defaults to the address. Tests pass; commit.

### Task 6: Keys

**Files:** `crates/app/src/keys_page.rs`; test `crates/app/tests/keys.rs`

- [x] Failing headless tests: import by pasting; an encrypted key asks for its passphrase; deleting a key in use names the hosts; the host form lists imported keys.
- [x] Implement, including "Choose file". Tests pass; commit.

### Task 7: Check the whole stage

- [x] Every check from the README passes.
- [x] By hand on Windows: create a vault, add a host and a key, close and reopen, lock and unlock, use "Remember on this device".
- [x] Search the vault, backup and temporary files for the test password and host name; neither appears.
