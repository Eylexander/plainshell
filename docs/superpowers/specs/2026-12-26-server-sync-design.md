# Server sync

**Why:** the author uses the app on Windows and on EndeavourOS. Today the only way to move is to copy the vault file by hand, and if both computers change something, one set of changes is lost.

This replaces "accounts: not planned" and "sync through storage the user controls" in the [first design](2026-12-24-termirust-design.md). Sync is optional. Without it, the app needs no account and works as before.

## What was decided
- One server program, inspired by Vaultwarden. The author runs a main one, and anyone can run their own.
- At first the main server is only for the author. The code that opens it to everyone is built now, and stays switched off.
- The server never gets the master password or anything readable from the vault.

## What the user sees
- **First start:** *Create your vault*, or *Sign in to sync* with a server address, an account name and the master password. After that, everything is there.
- **Settings, Sync, when off:** *Create an account* or *Sign in*, with the same fields, and an invitation code when creating.
- **Settings, Sync, when on:** the account, when it last synced or what is wrong, *Sync now*, the computers with *Sign out* for each, *Turn off sync* and *Delete account*.
- **What syncs:** servers, passwords, keys, snippets and accepted server identities. Theme, text size and window stay on each computer.
- **When:** at unlock, at once after each change, and every 5 minutes. Without a connection everything still works, and catches up later. Connection problems are shown only in the settings.
- **The master password is the same on every computer.** Signing in on a computer that has a vault gives that vault the account's password, and the form says so.
- **After the password changes on one computer,** the others stop syncing and ask for the new one. Their vault opens with the old one until then.

## Two computers changed something
- Different items: both changes stay.
- The same item: the later change wins. A clock that is ahead counts as now.
- One deleted it and the other changed it: it stays.
- One deleted a key that a server on the other now uses: the key stays.
- Both had a vault before: the two are put together. The same server, key or snippet appears once.

## How it works
- **One encrypted file per account.** The app fetches it, merges, and sends it back with the name of the version it started from. If another computer was faster, the server refuses, and the app starts again. Names are random, because a server restored from a backup would use the same numbers twice.
- **Merging** compares three copies: this computer's, the server's, and the one both had last. The file carries the names of its last 500 versions. If the version that this computer had last is not among them, because the server was restored from a backup or the computer was away for long, nothing counts as deleted.
- **Encryption** is that of the vault: XChaCha20-Poly1305 with a random key, which Argon2id and the master password protect.
- **Signing in:** the app derives a proof from the Argon2id result with HKDF. The server keeps only a hash of it, and the proof cannot decrypt anything. Each computer then gets its own random token. The app refuses a server that asks for weaker Argon2id settings than its own.
- **The server:** Rust, axum, one SQLite file, a Docker image. It speaks HTTP behind a proxy that adds HTTPS, such as Caddy. The app accepts only HTTPS, except from the same computer.

## Opening it to everyone later
The server has three ways to sign up: `closed`, `invitation` (the default) and `open`. The rest that `open` needs is there from the start: limits on tries, on new accounts per address, on the size of a vault and on the number of accounts, and deleting your own account in the app. Accounts have a name, not an email address, so there is nothing to verify and less to protect. The app has one constant for the address of the main server. While it is empty, the address field is too.

Not code, and needed before switching: a privacy notice, a contact for abuse, watched backups, and someone who answers when it is down.

## Ways that were not chosen
- **Each item on its own on the server,** as Vaultwarden does: less to send per change, which does not matter at this size. It needs more code on the server, and shows it how many items there are and when each changes.
- **Speaking Vaultwarden's own protocol:** no server to write, but servers and snippets do not fit its entries, and it follows Bitwarden's changes.
- **A file in Dropbox, Git or WebDAV:** no server either, but every user has to set that up, and there is no way to sign out a computer.

## Calls made while writing this down
- Sync asks for a master password of at least 12 characters, not 8, because the server holds a copy that could be stolen and guessed at.
- Invitations are made on the command line of the server. There is no web page for it. A code works once, for 7 days.
- An older app stops syncing, and says so, when a newer one has saved something it does not know. Otherwise it would delete it.

## Limits
- The server sees the account name, internet addresses, times, and the size of the vault.
- A forgotten master password cannot be reset, by anyone.
- A computer that is signed out keeps what it had. Its keys and passwords have to be replaced on the servers.
- Whoever runs the server can delete or withhold data, but not read or change it.
- The image is for x86-64 only at first.
- Not included: sharing with other people, a web page to see the vault, two-factor sign-in.
