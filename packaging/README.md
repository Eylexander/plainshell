# Making a release

Windows is the only platform with releases for now. CI is set up to build and test macOS and Linux too, but nobody has tried the app there yet.

## With GitHub

1. Set `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and describe the changes in `CHANGELOG.md`.
2. Commit, then push a tag with the same number: `git tag v0.1.0` and `git push origin v0.1.0`.
3. [`release.yml`](../.github/workflows/release.yml) runs all tests, builds the files and makes a **draft** release.
4. Install from the draft on a real computer, then publish it by hand.

If the repository was public at the time, anyone can check that a file was built there and not by someone else:

```
gh attestation verify plainshell-0.1.0-windows-x64-setup.exe --repo Eylexander/plainshell
```

## On your own computer

You need what building the app needs, [Inno Setup 6](https://jrsoftware.org/isinfo.php), and [cargo-about](https://github.com/EmbarkStudios/cargo-about) 0.9.

```
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
```

The files appear in `dist`. `-InnoSetup` and `-CargoAbout` take the paths of those programs if they are somewhere unusual.

## What is here

| File | What it is |
|---|---|
| `icon.svg` | The icon. `icon.png` (512 pixels) and `icon.ico` (16 to 256) are drawn from it, and must be made again when it changes. |
| `about.toml`, `about.hbs` | The licenses of the libraries, which come with the program. |
| `windows/installer.iss` | The installer. It is for one user and needs no administrator. |

The name of the app is in `crates/app/build.rs`. The installer takes it from the finished program. The entry in the system's store of passwords has its own copy, in `crates/vault/src/remember.rs`.

## Signing

The files are not signed, so Windows warns about them. Signing needs a certificate, which costs money.
