#!/usr/bin/env bash
# Describes the files of a release for the app, and signs the description, so that the app
# installs only what comes from here. Usage: sign.sh KEY FOLDER
set -euo pipefail

key=$1
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(grep -m1 '^version = ' "$root/Cargo.toml" | cut -d '"' -f 2)
cd "$2"

describe() {
  local size sum
  size=$(wc -c < "$2")
  sum=$(sha256sum "$2" | cut -d ' ' -f 1)
  printf '    "%s": { "name": "%s", "size": %d, "sha256": "%s" }' "$1" "$2" "$size" "$sum"
}

# The first names are in crates/update/src/install.rs.
msi=$(describe windows-x64-msi "plainshell-$version-windows-x64.msi")
arch=$(describe arch-x86_64 "plainshell-$version-1-x86_64.pkg.tar.zst")
printf '{\n  "version": "%s",\n  "files": {\n%s,\n%s\n  }\n}\n' "$version" "$msi" "$arch" \
  > update.json

# The purpose is in crates/update/src/lib.rs.
rm -f update.json.sig
ssh-keygen -q -Y sign -n plainshell-update -f "$key" update.json

# The app would refuse a signature by any other key than its own.
allowed=$(mktemp)
trap 'rm -f "$allowed"' EXIT
echo "release $(cat "$root/crates/update/key.pub")" > "$allowed"
ssh-keygen -Y verify -n plainshell-update -I release -f "$allowed" -s update.json.sig < update.json

rm -f SHA256SUMS
sha256sum -- * > SHA256SUMS
cat update.json
