# Security policy

Only the newest release gets security fixes. Nobody outside the project has audited the app.

## Report a vulnerability

Please do not open a public issue. On this repository's GitHub page, open the **Security** tab and choose **Report a vulnerability**. Only the maintainers can see the report.

Include the version or commit, your operating system, the steps to reproduce the problem, and what an attacker could gain. Remove real passwords, private keys and server names first.

## What the app protects

- **The vault file.** Everything you save is encrypted with XChaCha20-Poly1305. The key comes from your master password through Argon2id. Someone who copies the file has to guess the password.
- **Connections.** A server whose identity differs from the saved one is blocked before anything is sent to it.
- **What you type and see.** Passwords, keys and output are never written to a log.

- **Updates.** The app installs an update only if it is signed with this project's key, which is built into the app, and never an older version. The key is a secret that only release builds on GitHub can use.

## What it cannot protect

- A computer that someone else controls. While the vault is open, programs that run as you can read the app's memory.
- A vault on a device that remembers it. Anyone who can use your account there can open it.
- A weak master password.
- The project itself. Someone who takes over its GitHub account could publish an update that the app accepts.

## Dependencies

Dependencies are checked against the RustSec advisory database on every change and once a week. Any accepted advisory is listed with its reason in [`deny.toml`](deny.toml).
