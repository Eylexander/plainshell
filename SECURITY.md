# Security policy

Only the newest release gets security fixes. Nobody outside the project has audited the app.

## Report a vulnerability

Please do not open a public issue. On this repository's GitHub page, open the **Security** tab and choose **Report a vulnerability**. Only the maintainers can see the report.

Include the version or commit, your operating system, the steps to reproduce the problem, and what an attacker could gain. Remove real passwords, private keys and server names first.

## What the app protects

- **The vault file.** Everything you save is encrypted with XChaCha20-Poly1305. The key comes from your master password through Argon2id. Someone who copies the file has to guess the password.
- **Connections.** A server whose identity differs from the saved one is blocked before anything is sent to it.
- **What you type and see.** Passwords, keys and output are never written to a log.

## What it cannot protect

- A computer that someone else controls. While the vault is open, programs that run as you can read the app's memory.
- A vault on a device that remembers it. Anyone who can use your account there can open it.
- A weak master password.

## Dependencies

Dependencies are checked against the RustSec advisory database on every change and once a week. Any accepted advisory is listed with its reason in [`deny.toml`](deny.toml).
