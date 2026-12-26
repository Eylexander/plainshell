# Making a release

There are releases for Windows and for systems based on Arch Linux. CI also builds and tests the app on macOS and Ubuntu, but nobody has tried it there.

## With GitHub

1. Set `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and describe the changes in `CHANGELOG.md`.
2. Commit and push. Start [`packages.yml`](../.github/workflows/packages.yml) by hand, which builds the packages without a release, and try them on a real computer. Nobody is asked again after the next step.
3. Push a tag with the same number: `git tag v0.2.0` and `git push origin v0.2.0`.
4. [`release.yml`](../.github/workflows/release.yml) runs all tests, builds the files, signs the description of them, and **publishes** the release. If any of that fails, nothing is published. From then on, every copy of the app offers it as an update. At the end, the image of the sync server appears as `ghcr.io/eylexander/plainshell-server`, with the number and as `latest`.

GitHub makes the first image private. Once, after the first release with one, open the package on GitHub and make it public under **Package settings**.

`packages.yml` also runs when something here changes.

Anyone can check that a file was built on GitHub and not by someone else:

```
gh attestation verify plainshell-0.2.0-windows-x64.msi --repo Eylexander/plainshell
```

## On your own computer

**For Windows,** you need what building the app needs, WiX 5 (`dotnet tool install --global wix --version 5.0.2`), and [cargo-about](https://github.com/EmbarkStudios/cargo-about) 0.9. Later versions of WiX ask for a fee.

```
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
```

The files appear in `dist`. `-Wix` and `-CargoAbout` take the paths of those programs if they are somewhere unusual.

**For the sync server,** you need Docker. The first lines of [`server/Dockerfile`](server/Dockerfile) show the command.

**For Arch Linux,** you need `base-devel` and cargo-about 0.9. Run `makepkg -si` in `packaging/arch`, which also installs the package.

## What is here

| File | What it is |
|---|---|
| `icon.svg` | The icon. `icon.png` (512 pixels) and `icon.ico` (16 to 256) are drawn from it, and must be made again when it changes. |
| `about.toml`, `about.hbs` | The licenses of the libraries, which come with the program. |
| `windows/plainshell.wxs` | The installer for Windows. It is for one user and needs no administrator. |
| `arch/` | The package for Arch Linux, and the entry in the menu of the desktop. |
| `server/` | The image of the sync server, and what is needed to run it with HTTPS. [How to run it](../docs/server.md) is written for others. |
| `sign.sh` | Describes the files of a release in `update.json`, and signs that. |

The name of the app is in `crates/app/build.rs`. The packages have their own copies. The entry in the system's store of passwords has its own copy, in `crates/vault/src/remember.rs`.

## The key for updates

The app installs an update only if `update.json` is signed with the private half of [`key.pub`](../crates/update/key.pub). That half is the secret `UPDATE_KEY` in the environment `release` on GitHub, which only tags that start with `v` can use. GitHub never shows it again, so keep a backup.

- **If it is lost,** no copy of the app can update itself any more. Make a new key with `ssh-keygen -t ed25519`, put its public half in `key.pub`, and tell everyone to install the next version by hand.
- **If someone else has it,** do the same at once, and say so in a security advisory.

## The warning on Windows

Windows warns about the installer, because it has no certificate from a company that Windows trusts. Those cost money.
