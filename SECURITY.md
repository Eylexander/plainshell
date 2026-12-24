# Security policy

TermiRust is in early development and has no supported release yet. Do not trust it
with real credentials.

## Report a vulnerability

Please do not open a public issue. On this repository's GitHub page, open the
**Security** tab and choose **Report a vulnerability**. Only the maintainers can see
the report.

Include the version or commit, your operating system, the steps to reproduce the
problem, and what an attacker could gain. Remove real passwords, private keys and host
names first.

## Dependencies

Dependencies are checked against the RustSec advisory database on every change and once
a week. Any accepted advisory is listed with its reason in [`deny.toml`](deny.toml).
