# Plainshell user guide

Plainshell connects you to servers over SSH. It gives you a terminal, a file browser and saved commands, and keeps your servers and passwords in one encrypted file on your computer. You need no account.

- [Install](#install)
- [Add a server and connect](#add-a-server-and-connect)
- [Import servers](#import-servers)
- [Sign in with a key](#sign-in-with-a-key)
- [The terminal](#the-terminal)
- [Copy files](#copy-files)
- [Saved commands](#saved-commands)
- [Settings](#settings)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Your data and backups](#your-data-and-backups)
- [When something goes wrong](#when-something-goes-wrong)

## Install

### Windows

You need Windows 10 or later on a 64-bit computer.

1. Download the file ending in `.msi` from the [releases page](https://github.com/Eylexander/plainshell/releases/latest).
2. Open it. Windows may say **Windows protected your PC**, because no company vouches for the installer. If you downloaded it from the releases page, choose **More info**, then **Run anyway**.
3. The app opens when it is installed. It is also in the Start menu. It is installed only for you and needs no administrator.

If you would rather not install anything, download the `.zip` file, unpack it, and open `plainshell.exe`.

To check that a download is complete, run `Get-FileHash` on it in PowerShell and compare the result with the line in `SHA256SUMS` on the same page.

### EndeavourOS and Arch Linux

1. Download the file ending in `.pkg.tar.zst` from the [releases page](https://github.com/Eylexander/plainshell/releases/latest).
2. In the folder with the download, run `sudo pacman -U plainshell-*.pkg.tar.zst`. This also installs what the app needs.
3. Open **Plainshell** from the menu of your desktop, or run `plainshell`.

The package is not in the repositories of Arch, so `pacman -Syu` does not update it. The app does that itself.

### Updates

Once a day, the app asks GitHub whether there is a newer version. If there is one, **Update to** with its number appears above **Lock** in the menu. Choose it, and the app downloads the update, installs it and opens again. If that would end connections or lose changes, it asks first. On Linux, the system asks for your password. Your vault is not touched.

To look at any time, or to stop the app from looking by itself, open **Settings** and go to **Updates**.

A copy from the `.zip` file cannot replace itself. There, the same entry opens the download page.

### Choose a master password

The first time you open the app, it asks for a master password of at least 8 characters. This password protects your vault, the encrypted file with everything you save.

**Nobody can recover a forgotten master password.** Keep it in a password manager or somewhere else safe.

With **Remember on this device** switched on, the app opens without asking. The key is then kept where your system keeps passwords: Windows Credential Manager, or on Linux a keyring such as GNOME Keyring or KWallet. Anyone who can use your account on the computer can then open the vault.

## Add a server and connect

1. Choose **New host**.
2. Enter the server's **Address**, such as `web-1.example.com`, and your **Username** on it. The port is 22 unless someone told you otherwise.
3. Under **Sign in with**, choose **Password** and enter it. Leave it empty if you would rather type it each time.
4. Choose **Save**, then double-click the server's card.

A **Name**, a **Group** and **Tags** are optional. They help when there are many servers, because the search box looks through all of them, and servers in the same group stand together in the same colour.

![Servers as cards, in groups](images/hosts-dark.png)

Point at a card to see its buttons: **Connect**, **Files** and **Edit**. An amber cursor on a card means that you are connected to that server.

### The first connection

The first time you connect to a server, you see its **fingerprint**, a code that identifies it. Compare it with the one from whoever runs the server, then choose **Trust and connect**. Most hosting companies show it in their control panel. If you can already sign in to the server another way, this command prints it:

```
ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub
```

### If the identity changes

From then on the app checks that it reaches the same server. If the fingerprint is different, the connection is blocked and nothing is sent.

That happens when a server was reinstalled. It also happens when someone is trying to read along. Ask whoever runs the server first. Only if the change is expected, choose **Trust the new identity…**

## Import servers

If you already have your servers elsewhere, choose **Import** next to **New host**.

- **Use my SSH config** reads `~/.ssh/config`, the file that the `ssh` command uses. The button is only there if you have one.
- **Choose a file** takes any file in that format, or a CSV file.

You then see what was found, how each server will sign in, and what needs your attention. Choose the ones you want, then **Import**. Nothing is saved before that, and the file stays as it is.

Private keys that the file names are saved in your vault too. If a key has a passphrase, import it on the **Keys** page first.

### From Termius

Termius can import servers but offers no way to export them. You can enter them in a CSV file with the columns of its own template. Only **Hostname/IP** is required:

```
Groups,Label,Tags,Hostname/IP,Protocol,Port,Username,Password
Work,web-1,"linux, production",web-1.example.com,ssh,22,deploy,
```

If you put passwords in the file, delete it after importing. It is not encrypted.

## Sign in with a key

1. Choose **Keys** in the menu on the left.
2. Paste your **private key**, or choose **Choose file**. Keys are often in the `.ssh` folder of your user folder, in files such as `id_ed25519`. The file ending in `.pub` is not the private key.
3. Give it a name, and enter its passphrase if it has one. Choose **Import**.
4. Edit the server, set **Sign in with** to **Private key**, and choose the key.

If a server asks for a one-time code, choose **Server prompts**. The app then shows the server's own questions.

## The terminal

Every connection opens in a tab at the top of the window. **Home**, the first tab, goes back to your servers without closing anything, and the plus button looks for the next one to open.

![Two terminals side by side](images/terminal-dark.png)

The cursor on a tab tells how its connection is doing: solid amber when connected, an outline while connecting, and red when it failed or was lost.

To see several servers at once, split the terminal with Ctrl+Shift+E or Ctrl+Shift+O, or from the menu at the right end of the tabs. The app asks what to show there:

- **The same server again** is first in the list, so Enter is enough.
- **Another server:** type a part of its name and press Enter.
- **Something from another tab:** choose **Move … here**. It stays connected.

You can split as often as there is room. Drag the line between two terminals to change their sizes.

- **Copy:** select text with the mouse, then press Ctrl+Shift+C. Ctrl+C goes to the program on the server and usually stops it.
- **Paste:** press Ctrl+Shift+V. If that could run several commands at once, the app shows the text and asks first.
- **Find:** press Ctrl+Shift+F.
- **Select in programs that use the mouse,** such as `htop`: hold Shift while you select.

If the connection drops, the text stays on screen. Press Enter to connect again.

## Copy files

Point at a server's card and choose the folder button. Your computer is on the left and the server is on the right.

![Files on this computer next to files on the server](images/files-light.png)

- Double-click a folder to open it, or type a path and press Enter.
- Select files or whole folders, then choose **Upload** or **Download**. They go to the folder that is open on the other side.
- If something with the same name exists, nothing is replaced until you choose **Replace**.
- **Transfers** at the bottom shows the progress. You can cancel a transfer or try it again.

Files keep a temporary name until they are complete, so you never mistake half a file for a whole one.

**Deleting is permanent on both sides.** Nothing goes to the recycle bin.

## Saved commands

Choose **Snippets** in the menu on the left to save commands you use often.

- **In a terminal:** open the command palette with Ctrl+Shift+P, choose the snippet, then **Insert** to look at it first or **Run** to start it at once.
- **On several servers:** choose **Run…** next to the snippet. Check the command, choose the servers, and start it. Each server gets its own result, with everything the command printed and whether it worked.

![One command with the results of two servers](images/run-light.png)

## Settings

Choose **Settings** in the menu on the left to change:

- **Theme:** light, dark, or the same as your system. Terminals follow it.
- **Use the system's title bar**, on Linux. It adds a row at the top with the same buttons as your other windows. Switch it off for a more compact window. Some desktops, such as GNOME, may not offer one.
- **Text size** in terminals.
- **Remember on this device**, and your master password.
- **Look for updates** once a day, or **Check now**.

**Lock**, at the bottom of the menu, closes all connections and asks for the master password again.

## Keyboard shortcuts

Everything can be done from the keyboard. Tab moves between buttons and fields, and Enter presses a button. The arrow keys change a choice, such as the theme.

| | |
|---|---|
| Command palette, for every server, snippet and action | Ctrl+Shift+P |
| Copy, paste | Ctrl+Shift+C, Ctrl+Shift+V |
| Find | Ctrl+Shift+F |
| Split right, down | Ctrl+Shift+E, Ctrl+Shift+O |
| Next, previous tab | Ctrl+Tab, Ctrl+Shift+Tab |
| Close a tab, or one side of a split | Ctrl+Shift+W |
| Larger, smaller, normal text | Ctrl+Plus, Ctrl+Minus, Ctrl+0 |
| Scroll a page | Shift+Page Up, Shift+Page Down |

In a terminal, Tab goes to the server. Use the command palette to leave it: **Hosts** goes to your servers, and Ctrl+Tab from there goes back.

On the page with your servers:

| | |
|---|---|
| Choose a server | Arrow keys, Home, End |
| Connect | Enter |
| Go from the search box to the servers | Down |
| Connect to the first match | Enter in the search box |

In a list of files:

| | |
|---|---|
| Open a folder, or copy a file to the other side | Enter |
| Go to the folder above | Backspace |
| Rename, delete | F2, Delete |
| Refresh | F5 |

## Your data and backups

Everything you save is in one folder:

- **Windows:** `%APPDATA%\Plainshell\data`. To open it, press Windows+R and enter this.
- **Linux:** `~/.local/share/plainshell`

| File | What it holds |
|---|---|
| `plainshell.vault` | Your servers, passwords, keys and snippets, encrypted with your master password |
| `plainshell.vault.bak` | The vault as it was before the last change |
| `settings.json` | Theme, text size, window, and whether to look for updates, not encrypted |

**To make a backup,** copy `plainshell.vault` somewhere safe. **To move to another computer,** install the app there and put `plainshell.vault` in the same folder before you open it.

The app contacts only the servers you connect to and, to look for updates, GitHub. GitHub sees your internet address, as with any website, but nothing about you or your servers. The app sends no statistics.

**To uninstall,** close the app. On Windows, use Windows Settings, under Apps. On Arch Linux, run `sudo pacman -Rs plainshell`. Your vault stays. Delete the folder above if you want it gone too.

## When something goes wrong

| Message | What to do |
|---|---|
| **That password is not right, or the vault file is damaged.** | Check Caps Lock and the keyboard layout. If you are sure of the password, restore a backup as described below. |
| **The vault file is damaged. A backup is kept next to it, ending in .bak.** | Close the app. Rename `plainshell.vault` to something else, then rename `plainshell.vault.bak` to `plainshell.vault`. The last change is lost. |
| **The vault is already open in another window.** | The app is already running. Look for its window. |
| **Could not find “web-1.example.com”.** | The address has a typing error, or you are not connected to the network. Some servers need a VPN. |
| **The server cannot be reached.** | Check the address and the port. The server may be off, or a firewall may be in the way. |
| **The server did not answer in time.** | Usually a firewall, or a server that is off. |
| **This is not an SSH server, or it is turning connections away right now.** | Check the port. If it is right, wait a few minutes: some servers block you for a while after several wrong passwords. |
| **The server did not accept the password.** | Check the username as well as the password. |
| **The server did not accept the key.** | The matching public key has to be in `~/.ssh/authorized_keys` on the server. |
| **This server does not accept a password.** | The message says what the server accepts. Edit the server and change **Sign in with**. |
| **The server does not offer file transfer.** | File transfer (SFTP) is switched off on that server. The terminal still works. |

If you forgot your master password, the vault cannot be opened. Close the app, delete `plainshell.vault` and `plainshell.vault.bak`, and start again.

To report a problem, open an issue on the project's page. Leave out passwords, private keys and the names of your servers. For a security problem, see [SECURITY.md](../SECURITY.md) instead.
