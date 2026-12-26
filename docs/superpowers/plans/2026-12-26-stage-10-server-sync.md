# Stage 10: Server Sync Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The same servers, passwords, keys and snippets on every computer, through a server that cannot read them.

**Architecture:** The server keeps one encrypted file per account and the random name of its version, and refuses a file that was not based on the newest version. `crates/vault` encrypts and merges and knows nothing of networks; `crates/sync` holds the messages and a blocking HTTP client; `crates/server` is the server; the app connects them.

**Tech Stack:** what is there already, plus `axum` 0.8.9, `rusqlite` 0.44.0 (`bundled`), `hkdf` 0.13.0, `base64` 0.23.1, `subtle` 2.6.1, and tokio's `signal` feature for the server.

**Spec:** `docs/superpowers/specs/2026-12-26-server-sync-design.md`

## Global Constraints
- The master password, keys derived from it, and readable vault contents never leave the computer. Tokens and proofs are `Secret` in the app, and never logged by either side.
- The app accepts only `https://`, except `http://` to `localhost`, `127.0.0.1` and `[::1]`. It follows no redirects.
- With sync off, the app contacts nothing new, and the vault file format stays version 1.
- Sync needs a master password of at least 12 characters (`MIN_SYNC_PASSWORD_CHARS`). Vaults without sync keep the minimum of 8.
- Argon2id for sync: at least 64 MiB and 3 passes, whatever the server says.
- Network and Argon2id work never runs on the interface thread.
- `unsafe_code = "forbid"`, licenses only from `deny.toml`, no `Co-Authored-By` in commits.
- Before each commit: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and the tests of the crates that changed.

## Review Focus
- Both computers already have a vault with the same servers: each server appears once, and still signs in with its key (Task 2).
- The server is restored from an old backup: nothing disappears from any computer (Task 2, Task 6).
- The connection drops after the server saved but before the app heard so: no loss, no duplicate, no endless uploads (Task 3).
- The lists are in a different order on two computers: they do not keep uploading in turns (Task 2).
- Someone is editing a server while a merge changes or deletes it: the form stays, and saving it wins (Task 6).

## Files
| File | Responsibility |
|---|---|
| `crates/vault/src/crypto.rs` | also the proof, and opening a file from the server |
| `crates/vault/src/sync/mod.rs` | what a vault remembers about sync, and the `Vault` functions for it |
| `crates/vault/src/sync/merge.rs` | putting copies together, without files or encryption |
| `crates/sync/src/protocol.rs` | the messages, shared by app and server |
| `crates/sync/src/lib.rs` | the client |
| `crates/server/src/{main,lib,api,store,limits}.rs` | commands; config and start; routes; SQLite; limits on tries |
| `crates/app/src/sync/mod.rs` | when to sync, and what happens in a round |
| `crates/app/src/sync/form.rs` | the form to sign in or create an account, for the first screen and the settings |
| `crates/app/src/sync/section.rs` | the Sync section of the settings |

---

### Task 1: Proofs
**Files:** modify `crates/vault/src/{crypto,file,lib}.rs`, `Cargo.toml`, `crates/vault/Cargo.toml`; create `crates/vault/src/sync/mod.rs`, `crates/vault/src/tests/sync.rs`

**Produces:**
```rust
pub const MIN_SYNC_PASSWORD_CHARS: usize = 12;
pub const START_LEN: usize = 40; // magic, version, Argon2id settings, salt
pub struct Proof(Secret);        // 64 hex digits; expose() -> &str
/// The slow half of signing in. `start` is what the server sent for this account.
pub struct SignIn { .. }
impl SignIn { pub fn prepare(start: &[u8], password: &Secret) -> Result<Self, SyncError>;
              pub fn proof(&self) -> Proof; }
impl PasswordChange { pub fn proof(&self, password: &Secret) -> Result<Proof, VaultError>; }
impl NewPassword { pub fn old_proof(&self) -> &Proof; pub fn new_proof(&self) -> &Proof; }
pub enum SyncError { WrongPassword, WeakServer, Damaged, NewerVersion, Vault(VaultError) }
```
The proof is HKDF-SHA256 of the Argon2id result, no salt, info `plainshell sync proof v1`, 32 bytes. `wrap` and `unwrap` give the password key back too, so nothing is derived twice. `Vault::password_change` notes whether the vault syncs (from Task 3 on), and `prepare` then wants 12 characters too.

- [x] Write failing tests in `tests/sync.rs`:
  - `the_proof_is_the_same_on_both_sides`: `vault.password_change().proof(pw) == SignIn::prepare(&file[..START_LEN], pw).proof()`, and another password gives another proof
  - `the_proof_is_not_the_key`: the proof's bytes do not decrypt the wrapped data key
  - `a_server_cannot_ask_for_less`: starts with 8 KiB memory, or 1 pass, give `WeakServer`; more than 1 GiB gives `Damaged`; 39 or 41 bytes give `Damaged`
  - `a_wrong_password_gives_no_proof`: `PasswordChange::proof` returns `WrongPassword`
  - `sync_wants_a_longer_password`: `PasswordChange::proof` with the right password of 11 characters gives `VaultError::ShortForSync`, whose text is "Sync needs a master password of at least 12 characters. Change it first."
- [x] `cargo test -p plainshell-vault sync` fails to compile
- [x] Implement. Let the tests lower the minimum through a `pub(crate)` parameter, not through a public one
- [x] `cargo test -p plainshell-vault` passes, including the fixture `v1.vault`
- [x] Commit: "Prove knowing the master password without sending it"

### Task 2: Merging
**Files:** create `crates/vault/src/sync/merge.rs`; test in `crates/vault/src/tests/merge.rs`

**Produces:**
```rust
pub(crate) const FORMAT: u32 = 1;
pub(crate) const LINEAGE: usize = 500;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Shared {
    pub format: u32,
    pub hosts: Vec<Host>, pub keys: Vec<StoredKey>,
    pub known_servers: Vec<KnownServer>, pub snippets: Vec<Snippet>,
    /// When each item last changed, in milliseconds since 1970, by `host:<id>`, `key:<id>`,
    /// `snippet:<id>`, `server:<address in lower case>:<port>`.
    pub changed: BTreeMap<String, u64>,
    pub devices: BTreeMap<Uuid, String>,
    /// The names of the last versions, newest last.
    pub lineage: Vec<Uuid>,
}
impl Shared {
    /// Ignores order, times and lineage.
    pub fn same(&self, other: &Self) -> bool;
    /// Notes `now` for every item that differs from `before`, and drops the times of deleted ones.
    pub fn stamp(&mut self, before: &Contents, now: u64);
}
/// `base` is what both had last, or `None` if that is unknown.
pub(crate) fn merge(base: Option<&Shared>, local: &Shared, remote: &Shared, now: u64) -> Shared;
/// `None` unless `remote` descends from `base`.
pub(crate) fn common<'a>(base: &'a Shared, remote: &Shared) -> Option<&'a Shared>;
```
Per item, with B, L, R for the three copies:

| Case | Result |
|---|---|
| L = R | that |
| L = B | R, also when that means deleted |
| R = B | L, also when that means deleted |
| one deleted, the other changed | the changed one |
| both changed, or B unknown and both exist | the later time, each capped at `now`; equal times: R |
| B unknown and only one has it | that one |

The result has R's order, then what only L has. Afterwards, every host whose key is missing gets it back from L, R or B, in that order. `devices` is the union, L's names first. `lineage` is R's.

Before merging with `base` unknown, items of L that match one of R under another ID take R's: hosts by name, address (any case), port and username; keys by fingerprint; snippets by name and command. Hosts of L that use such a key follow it.

- [x] Write failing tests, one per row of the table, for hosts and once for each other kind, and:
  - `a_clock_that_is_ahead_does_not_always_win`: L changed at `now + 1 year`, R at `now`: R wins
  - `a_used_key_comes_back`: L deleted the key, R has a new host with it: key and host are there
  - `two_vaults_become_one`: the same host, key and snippet under different IDs, plus one own host each: 3 hosts, 1 key, 1 snippet, and every `Auth::Key` is among `keys`
  - `an_old_backup_deletes_nothing`: R's lineage lacks the last of `base`: `common` is `None`, and L's items all survive
  - `order_does_not_matter`: the same items reversed are `same`, and `merge` of them is `same` as both
  - `merging_is_stable`: `merge(Some(&r), &m, &r, now)` is `same` as `m`, for `m` from each test above
  - `stamp` marks added and changed items only
- [x] `cargo test -p plainshell-vault merge` fails
- [x] Implement with one generic function over `trait Item { fn id(&self) -> String; }`
- [x] The tests pass
- [x] Commit: "Merge the changes of two computers"

### Task 3: A vault that syncs
**Files:** modify `crates/vault/src/{model,file,lib}.rs`, `crates/vault/src/sync/mod.rs`; test in `crates/vault/src/tests/sync.rs`

**Consumes:** Tasks 1 and 2.

**Produces:**
```rust
#[derive(Clone, ..)] pub struct Link { pub server: String, pub account: String, pub device: Uuid, pub token: Secret }
// In `Contents`: #[serde(default, skip_serializing_if = "Option::is_none")] pub sync: Option<SyncState>
pub struct SyncState { /* link, base: Shared, changed: BTreeMap<String, u64> */ }
/// `after` is the version it is based on, and `version` its own name.
pub struct Outgoing { pub after: Option<Uuid>, pub version: Uuid, pub data: Vec<u8>, /* the Shared inside */ }
/// The account's vault, opened.
pub struct Account { .. }

impl SignIn { pub fn open(self, data: &[u8]) -> Result<Account, SyncError>; }
impl Vault {
    pub fn link(&self) -> Option<&Link>;
    pub fn devices(&self) -> BTreeMap<Uuid, String>;
    /// The first upload of a new account. Nothing is saved yet.
    pub fn first_upload(&self, device: Uuid, name: &str) -> Result<Outgoing, SyncError>;
    pub fn start_sync(&mut self, link: Link, sent: Outgoing) -> Result<(), SyncError>;
    /// A new vault with what the account has.
    pub fn create_from(path: &Path, account: Account, link: Link, name: &str) -> Result<Self, SyncError>;
    /// Puts this vault and the account together. The account's password now opens this vault.
    pub fn join(&mut self, account: Account, link: Link, name: &str) -> Result<(), SyncError>;
    /// The version that this computer had last: the end of the base's lineage.
    pub fn version(&self) -> Option<Uuid>;
    /// Merges what the server has, and saves. `true` if anything here changed.
    pub fn receive(&mut self, data: &[u8]) -> Result<bool, SyncError>;
    /// `None` if the server has everything already.
    pub fn outgoing(&self) -> Result<Option<Outgoing>, SyncError>;
    pub fn outgoing_for(&self, new: &NewPassword) -> Result<Outgoing, SyncError>;
    pub fn sent(&mut self, sent: Outgoing) -> Result<(), SyncError>;
    pub fn stop_sync(&mut self) -> Result<(), VaultError>;
}
```
- `Vault::update` stamps changes when `sync` is set. The clock is a `fn() -> u64` field, so that tests can set it.
- The data on the server is what `crypto::seal` makes, with `Shared` inside. `receive` gives `SyncError::WrongPassword` if its prefix is not this vault's, and `NewerVersion` if `format > FORMAT`.
- `Outgoing` adds its `version` to the end of `lineage` and cuts that to `LINEAGE`.
- `join` replaces the backup, as `apply` does, by sharing that code. If the vault already has a base for the same server and account, it merges with it.

- [ ] Write failing tests. A helper `Cloud { data, version }` stands in for the server and refuses an `after` that is not its `version`:
  - `two_computers_agree`: A creates, B signs in, each adds a host, both sync twice: the same contents, then `outgoing()` is `None` on both
  - `a_lost_answer_does_no_harm`: A's upload arrives but `sent` is never called; the next round gives no duplicate, and then `outgoing()` is `None`
  - `a_change_during_an_upload_is_not_forgotten`: `update` between `outgoing` and `sent`: `outgoing()` is `Some` again
  - `signing_in_with_a_vault`: B's own hosts stay, the account's password opens B's vault, the old one opens neither it nor its `.bak`
  - `a_password_from_elsewhere`: after A's `outgoing_for` and `apply`, B's `receive` gives `WrongPassword` and changes nothing; B's `SignIn` and `join` with the new password work, and what A deleted meanwhile stays deleted
  - `a_newer_app_is_not_overwritten`: `format: 2` gives `NewerVersion`, and nothing is saved
  - `turning_off_keeps_everything`: `stop_sync` leaves the hosts, and `link()` is `None`
  - `the_file_shows_nothing`: neither host names, passwords, computer names nor the token appear in the vault file or in `Outgoing::data`
- [ ] The tests fail
- [ ] Implement
- [ ] `cargo test -p plainshell-vault` passes
- [ ] Commit: "Let a vault sync with an encrypted copy"

### Task 4: Server and client
**Files:** create `crates/sync/{Cargo.toml,src/lib.rs,src/protocol.rs}`, `crates/server/{Cargo.toml,src/lib.rs,src/main.rs,src/api.rs,src/store.rs}`, `crates/server/tests/server.rs`; modify `Cargo.toml`

**Produces:** the packages `plainshell-sync` and `plainshell-server`. Messages are JSON, bytes in them are base64, tokens go in `Authorization: Bearer`.

| Route | Sends | Gets |
|---|---|---|
| `GET /v1/about` | | `About { version, sign_up: closed\|invitation\|open }` |
| `POST /v1/start` | `{ account }` | `{ start }`, 40 bytes |
| `POST /v1/sign-in` | `{ account, proof, device }` | `{ token, data }`; the same `device` again gets a new token |
| `POST /v1/accounts` | `{ account, proof, device, invitation?, version, data }` | 201 `{ token }` |
| `GET /v1/vault?after=<version>` | | `{ data }`, or 204 if that is the newest |
| `PUT /v1/vault` | `{ after, version, data }` | 204, or 409 if `after` is not the newest |
| `POST /v1/password` | `{ proof, new_proof, after, version, data }` | 204, or 409; signs out all other computers |
| `GET /v1/devices` | | `[{ id, seen }]`, `seen` in seconds since 1970 |
| `DELETE /v1/devices/{id}` | | 204 |
| `POST /v1/account/delete` | `{ proof }` | 204 |

Errors: 401 wrong proof or token, 403 sign-up not allowed, 404, 409, 413 too large, 422 name not allowed or data that is no vault, 429 too many tries.

```rust
// crates/sync. Everything blocks.
#[derive(Clone)] pub struct Server { .. }
impl Server {
    pub fn new(address: &str) -> Result<Self, Error>; // adds https:// if there is no scheme
    pub fn address(&self) -> &str;
    pub fn about(&self) -> Result<About, Error>;
    pub fn start(&self, account: &str) -> Result<Vec<u8>, Error>;
    pub fn sign_in(&self, account: &str, proof: &str, device: Uuid) -> Result<SignedIn, Error>; // token, data
    pub fn create(&self, account: &str, proof: &str, device: Uuid, invitation: Option<&str>, version: Uuid, data: &[u8]) -> Result<String, Error>; // token
    pub fn get(&self, token: &str, after: Uuid) -> Result<Option<Vec<u8>>, Error>;
    pub fn put(&self, token: &str, after: Uuid, version: Uuid, data: &[u8]) -> Result<(), Error>;
    pub fn change_password(&self, token: &str, proof: &str, new_proof: &str, after: Uuid, version: Uuid, data: &[u8]) -> Result<(), Error>;
    pub fn devices(&self, token: &str) -> Result<Vec<Device>, Error>;
    pub fn sign_out(&self, token: &str, device: Uuid) -> Result<(), Error>;
    pub fn delete_account(&self, token: &str, proof: &str) -> Result<(), Error>;
}
pub enum Error { Address, Insecure, Connection(String), NotASyncServer, WrongSignIn, SignedOut,
                 NotInvited, SignUpClosed, NameTaken, Name, Conflict, TooLarge, TooManyTries, Answer(u16) }

// crates/server
pub struct Config { pub listen: SocketAddr, pub data: PathBuf, pub sign_up: SignUp, pub trust_proxy: bool,
                    pub vault_limit: usize, pub max_accounts: u32 }
impl Config { pub fn from_env() -> Result<Self, String>; }
pub async fn start(config: Config) -> Result<Running, Error>; // Running { pub address: SocketAddr, .. }, stops when dropped
```
- Tables: `accounts(name PRIMARY KEY, proof BLOB, version BLOB, data BLOB)`, `devices(account, id, token BLOB UNIQUE, seen)` with a primary key of account and ID, `invitations(code BLOB, expires)`, `server(secret BLOB)`. `PRAGMA user_version = 1`, WAL, foreign keys that delete along. One connection behind a mutex, used in `spawn_blocking`; each write is one `IMMEDIATE` transaction.
- Proofs, tokens and codes are stored as SHA-256 and compared with `subtle`. They are random or come out of Argon2id, so a slow hash adds nothing. Tokens are 32 random bytes in hex.
- Names are 3 to 32 of `a-z 0-9 . _ -`, made lower case first.
- An unknown account gets a `start` with the standard settings and the first 16 bytes of `SHA-256(secret || name)` as salt, so that names cannot be tried out.

- [ ] Write failing tests that run the real server on port 0 with the real client and real `Vault`s:
  - `from_one_computer_to_another`: create, sign in from a second folder, change, get: the host arrives
  - `the_second_one_has_to_merge_first`: two `put` with the same `after`: the second gives `Conflict`, and the first one's data stays
  - `nothing_new`: `get` with the newest version is `None`
  - `a_new_password_signs_out_the_others`: B's token gives `SignedOut`, A's still works, the old proof gives `WrongSignIn`; with an old `after` nothing changes at all
  - `a_lost_computer`: `sign_out(B)`: B gets `SignedOut`, and `devices` has only A
  - `deleting_an_account`: needs the right proof; then token and sign-in fail, and the name is free
  - `accounts_are_apart`: A's token cannot sign out a device of another account
  - `unknown_accounts_look_like_known_ones`: `start` is the same twice, `SignIn::prepare` accepts it, and the sign-in error equals that for a wrong password
  - `a_restart_keeps_everything`
  - `addresses`: `sync.example.com` becomes `https://sync.example.com`; `http://sync.example.com` is `Insecure`; `http://127.0.0.1:1` is allowed; `http://localhost.example.com` is not
  - `not_a_sync_server`: 404 and an HTML page give `NotASyncServer`; a redirect is not followed
- [ ] The tests fail
- [ ] Implement. Set up TLS as `crates/update/src/lib.rs` does, with the same timeouts
- [ ] `cargo test -p plainshell-sync -p plainshell-server` and `cargo deny check` pass
- [ ] Commit: "Add a sync server and its client"

### Task 5: Who may sign up, and limits
**Files:** create `crates/server/src/limits.rs`, `crates/server/tests/limits.rs`; modify `crates/server/src/{api,store,main,lib}.rs`

**Produces:** the commands `plainshell-server [serve]`, `invite`, `accounts`, `remove <name>`, `backup <file>`, and `Store::{open, invite, accounts, remove, backup}`.

| Variable | Usual value |
|---|---|
| `PLAINSHELL_SERVER_LISTEN` | `127.0.0.1:8470` |
| `PLAINSHELL_SERVER_DATA` | `data` |
| `PLAINSHELL_SERVER_SIGN_UP` | `invitation` |
| `PLAINSHELL_SERVER_TRUST_PROXY` | `false`; if `true`, the last entry of `X-Forwarded-For` is the visitor |
| `PLAINSHELL_SERVER_VAULT_LIMIT` | `5242880` bytes |
| `PLAINSHELL_SERVER_MAX_ACCOUNTS` | `1000` |

Limits, in memory, per address (IPv6: per /64), also for the proofs in `password` and `account/delete`:
- 10 wrong proofs in 15 minutes for one account, 50 for all together
- 5 new accounts a day

A right proof does not reset them. The table holds at most 100 000 addresses and drops the oldest.

- [ ] Write failing tests:
  - `a_code_works_once`; `a_code_expires` after 7 days; without a code `NotInvited`; a name that is taken does not use up the code
  - `closed` refuses even a valid code; `open` needs none, stops at `max_accounts`, and at the sixth account from one address
  - `guessing_is_slowed_down`: the 11th try gives `TooManyTries`, even with the right proof; the same account from another address (with `trust_proxy`) still works
  - `a_made_up_address_does_not_help`: without `trust_proxy`, `X-Forwarded-For` changes nothing
  - `too_large`: data over the limit gives `TooLarge`, and the server goes on working
  - `rubbish`: data without the vault's first bytes, a name such as `../x`, and cut-off JSON give 422 or 400
  - `a_backup_can_be_used`: `backup` while the server runs, then start from that file
  - `a_wrong_setting_stops_the_start`: `SIGN_UP=opn` names the variable and the allowed values
- [ ] The tests fail
- [ ] Implement. Time comes from a `fn() -> SystemTime` in the store and the limits. Stop on Ctrl+C and SIGTERM, finishing open requests
- [ ] The tests pass
- [ ] Commit: "Limit who can sign up and how often one can guess"

### Task 6: Syncing in the app
**Files:** create `crates/app/src/sync/mod.rs`, `crates/app/tests/sync.rs`; modify `crates/app/src/{lib,workspace,tabs,updates,device}.rs`, `crates/app/src/snippets/mod.rs`, `crates/app/tests/common/mod.rs`, `crates/app/Cargo.toml`

**Produces:**
```rust
pub(crate) enum SyncStatus { Off, Running, Done(SystemTime), Failed(SharedString), SignedOut, NeedsUpdate }
impl Workspace {
    /// Changes the vault, then syncs. Replaces every `self.vault.update` in the app.
    pub(crate) fn change<R>(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Contents) -> R) -> Result<R, VaultError>;
    pub(crate) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>);
}
// `Device` gets `fn computer(&self) -> String;`: COMPUTERNAME on Windows, /etc/hostname elsewhere, or "Computer"
```
A round: get, `receive`, `outgoing`, put, `sent`, and again until `outgoing` is `None`. `Conflict` starts over, at most 5 times. Only the network runs in the background; the vault stays on the interface thread. If something changes during a round, one more follows. Rounds start at unlock, after `change`, and every 5 minutes, but not by themselves in `SignedOut` and `NeedsUpdate`. `SyncError::WrongPassword` and `Error::SignedOut` both become `SignedOut`.

After `receive` changed something, the keys page gets the new list, and other pages are drawn again. Open forms are left alone.

`in_background` moves from `updates.rs` to a place both can use.

- [ ] Write failing tests. `common/mod.rs` gets `Harness::synced`, which starts two apps on one real server:
  - `a_new_host_appears_on_the_other_computer`: added in A; after `pass(5 minutes)` it is in B's list
  - `without_a_connection_everything_works`: stop the server, add a host in A, start the server on the same data: it arrives in B
  - `an_old_backup_loses_nothing`: go back to an older data folder; the hosts of A and B are all there afterwards
  - `an_open_form_is_left_alone`: B edits a host that A deletes; the form keeps its text, and after Save both have the host
  - `the_first_message_only`: signed out elsewhere: one notification, "This computer was signed out of sync. Sign in again in the settings.", also after 15 minutes
  - `without_sync_nothing_is_asked`: with sync off, the server sees no request
  - `locking_during_a_round` does not panic, and the next unlock syncs
- [ ] The tests fail
- [ ] Implement, and check that `rg "vault\.update" crates/app/src` finds only `change`
- [ ] `cargo test -p plainshell` passes
- [ ] Commit: "Sync after each change and every five minutes"

### Task 7: Sync in the settings
**Files:** create `crates/app/src/sync/{form,section}.rs`; modify `crates/app/src/{settings_page,workspace}.rs`; test in `crates/app/tests/sync.rs`

**Produces:**
```rust
/// The address that the form starts with. Set it once the main server is open to everyone.
pub(crate) const MAIN_SERVER: Option<&str> = None;
pub(crate) enum Mode { Create, SignIn }
pub(crate) enum Field { Server, Account, Invitation, Password }
pub(crate) struct Entries { pub mode: Mode, pub server: String, pub account: String, pub invitation: String, pub password: Secret }
/// Only asks and shows problems. Whoever has the vault does the work, and calls `fail` or replaces it.
pub(crate) struct SyncForm { .. }
impl EventEmitter<Entries> for SyncForm {}
impl SyncForm {
    pub fn new(modes: &'static [Mode], window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn fail(&mut self, problem: Problem, window: &mut Window, cx: &mut Context<Self>);
}
pub(crate) type Problem = (Field, SharedString);
/// Both block, so they run in the background.
pub(crate) fn sign_in(entries: &Entries, device: Uuid) -> Result<(Account, Link), Problem>;
pub(crate) fn create(entries: &Entries, change: &PasswordChange, first: &Outgoing, device: Uuid) -> Result<Link, Problem>;
```
Signing in again keeps the device's ID.

Off:
```
Sync
 (o) Create an account   ( ) Sign in
 Server address    [ sync.example.com       ]
 Account name      [                        ]
 Invitation code   [                        ]   only when creating
 Master password   [                        ]
 The server stores your vault encrypted and cannot read it.
 [ Turn on sync ]
```
With *Sign in*, the text is "This vault and the one in your account are put together. From then on, the account's master password opens the vault on this computer."

On:
```
Sync
 anna on sync.example.com                    [ Sync now ]
 Synced 2 minutes ago
 Computers
   desktop    this computer
   laptop     seen yesterday                 [ Sign out ]
 [ Turn off sync ]  [ Delete account ]
```
Signed out: the reason, *Master password*, *Sign in again*, *Turn off sync*.

IDs for tests: `sync-mode-create`, `sync-mode-sign-in`, `sync-server`, `sync-account`, `sync-invitation`, `sync-password`, `sync-submit`, `sync-status`, `sync-now`, `sync-computer-<n>`, `sync-sign-out-<n>`, `sync-off`, `sync-delete`.

- *Sign out* asks first: "It keeps what it already has. If it was lost or stolen, also change your master password, and replace the keys and passwords on your servers."
- *Turn off sync* keeps the vault, and signs this computer out if the server can be reached.
- *Delete account* asks for the master password, and says that every computer keeps its own vault.
- Changing the master password while sync is on syncs first, then sends `outgoing_for`, then calls `apply` and `sent`. If the server cannot be reached, nothing changes: "The sync server could not be reached, so the password stays as it was." New passwords need 12 characters then.
- Whenever the vault's key changes, a device that remembers it stores the new one, as `SettingsEvent::Password` does today.

- [ ] Write failing tests:
  - `creating_an_account` with a code; `signing_in_with_a_vault`: both vaults' hosts are there, and *Remember* still opens the vault after locking
  - each `plainshell_sync::Error` that a form can get shows next to its field: address, name, code, password
  - `a_short_master_password` shows the text from Task 1, in the Sync form, and next to *New password* when changing it while sync is on
  - `signing_out_the_other_computer`, by its name
  - `a_new_password_reaches_the_other_computer`: A changes it, B is signed out, signs in with it, and has everything
  - `no_new_password_without_a_connection`: the old one still opens the vault
  - `a_new_password_that_was_not_saved_here`: the server took it but `apply` failed; signing in again with the new one repairs it
  - `turning_off` and `deleting_the_account` keep the hosts
  - everything can be reached with Tab
- [ ] The tests fail
- [ ] Implement; look at it in light and dark, at the smallest window size
- [ ] `cargo test -p plainshell` passes
- [ ] Commit: "Turn sync on and off in the settings"

### Task 8: Signing in at the first start
**Files:** modify `crates/app/src/{gate,session}.rs`; test in `crates/app/tests/gate.rs`

**Consumes:** `SyncForm::new(&[Mode::SignIn], ..)`, `sign_in`, `Vault::create_from`.

Below *Create vault* is the button *Sign in to sync instead* (`gate-sync`), and in the form *Create a new vault instead* (`gate-create`). *Remember on this device* works for both.

- [ ] Write failing tests:
  - `signing_in_at_the_first_start`: the hosts of the account are there, and locking and unlocking with its password works
  - `a_wrong_password_creates_no_file`, and neither does an unreachable server
  - `the_button_is_only_there_without_a_vault`
- [ ] The tests fail
- [ ] Implement
- [ ] The tests pass
- [ ] Commit: "Sign in to sync at the first start"

### Task 9: Running a server, and release 0.4.0
**Files:** create `packaging/server/{Dockerfile,compose.yml,Caddyfile}`, `.dockerignore`, `docs/server.md`; modify `.github/workflows/{packages,release}.yml`, `packaging/README.md`, `README.md`, `SECURITY.md`, `docs/guide.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`

- [ ] Dockerfile: build with `rust:1.101-slim-bookworm` and `cargo build --release --locked -p plainshell-server`; run on `gcr.io/distroless/cc-debian12:nonroot`, listening on `0.0.0.0:8470`, with `/data` as volume that `nonroot` owns. Pin both images by digest
- [ ] `compose.yml`: the server without a public port, `TRUST_PROXY=true`, and Caddy with ports 80 and 443 for the domain in `.env`
- [ ] Try it: `docker compose up`, `docker compose exec sync plainshell-server invite`, two apps with different `PLAINSHELL_DATA_DIR`; `docker stop` takes less than 2 seconds; the data is there after `docker compose down` and `up`
- [ ] Search the server's database and its log for a test password, a host name and the token: none may appear
- [ ] `packages.yml` builds the image without pushing it. In `release.yml`, a job that needs `test`, with only `packages: write`, pushes `ghcr.io/eylexander/plainshell-server` as `0.4.0` and `latest`. The updater ignores it, because it is not in `update.json`
- [ ] `docs/server.md`: what is needed (a computer that is always on, a domain), start, invite, backup and restore, update, the variables, and **Opening it to everyone** with the list from the spec that is not code, `SIGN_UP=open` and `MAIN_SERVER`
- [ ] README ("no account needed" stays true: say that sync is optional), guide (Sync; moving to another computer; which servers the app contacts; the new messages), SECURITY (what the server sees, and what a stolen database allows)
- [ ] Version 0.4.0 and `CHANGELOG.md`; all checks from the README
- [ ] Commit: "Package the sync server". The tag waits for the author: pushing it publishes at once
- [ ] Try the packages on Windows and EndeavourOS against the real server
