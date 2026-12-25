# Updates and packages

**Why:** the app is meant for others, and its author uses it on Windows and on EndeavourOS. Both need an installer, and people should get fixes without looking for them, above all security fixes.

## What was decided
- The repository is public. Version 0.2.0 is the first one that is published.
- Windows gets an `.msi`. It takes the place of the `setup.exe`, because two installers for the same thing would not know about each other.
- EndeavourOS, and any other system based on Arch Linux, gets a package for `pacman`.
- The app looks for updates by default, and this can be turned off.
- The key that signs updates is a secret on GitHub, with a backup on the author's computer.

## What the user sees
- **An update exists:** an entry above **Lock** in the menu, *Update to 0.3.0*. Nothing pops up.
- **After a click:** the entry counts the download. Then the app closes, installs and opens again. If that would end connections or lose changes in a form, it asks first; after *Cancel* the entry reads *Restart to update*.
- **On Arch,** the system asks for the user's password, as for any package.
- **Copies that were not installed** (the zip, or built from source): the entry opens the download page.
- **Settings, Updates:** a switch, *Check now*, and the result in words. Only there are problems shown; a daily check that fails stays silent.

## How it works
- **What is asked:** `update.json` of the latest release on GitHub, when the app starts and every 24 hours after that. A start within 24 hours of a check that found nothing new asks nothing. No identifier is sent.
- **What makes it safe:** `update.json` names the version, and the size and SHA-256 of each file. It is signed with an Ed25519 key in the format of `ssh-keygen -Y sign`, under the name `plainshell-update`. The app has the public key built in. A signature that does not fit, an older version, or a file that differs is never used. Only HTTPS is spoken.
- **How a copy knows what it is:** the `.msi` writes its folder to `HKCU\Software\Plainshell`; the package for Arch is built with `PLAINSHELL_PACKAGE=pacman`.
- **Installing:** `msiexec /i … /passive` once the app has closed, and `pkexec pacman -U` before it closes.

## Ways that were not chosen
- **A library that updates apps** (Velopack, Squirrel): brings its own installer, and does not know `pacman`.
- **Replacing the program file directly:** leaves the version that Windows and `pacman` know about wrong.
- **Trusting HTTPS and GitHub alone:** simpler, but then whoever can upload a file to a release can run programs on every computer with the app.

## Limits
- The key is on GitHub, so someone who takes over the whole account can sign. The secret belongs to an environment that only tags starting with `v` can use, which keeps other workflows and pull requests away from it.
- The installer has no Authenticode certificate, so Windows still warns when it is downloaded by hand.
