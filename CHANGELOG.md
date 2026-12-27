# Changes

## Unreleased

- Terminals can have a theme of their own: Dracula, Nord, One Dark, Monokai, Gruvbox, Solarized, Tokyo Night, Catppuccin, Rosé Pine, Kanagawa and others, 17 in all. Choose one in **Settings** under **Terminal colors**.
- A prompt like `you@server:~$` has colors in every terminal, also if the server sends none, as is common for `root`.
- Settings open in a tab of their own, next to **Home**.

## 0.5.0

- Settings can let the app download updates by itself. Then you only have to choose **Restart to update**.
- Tabs have the keys of a browser: Ctrl+T, Ctrl+W, Ctrl+Shift+T to bring back a closed one, and Ctrl+1 to Ctrl+9. They work in terminals too, and a setting gives them back to the server.

## 0.4.0

- Sync: use the same servers, passwords, keys and snippets on several computers, with changes from all of them put together. It is optional, and without it the app works as before.
- A sync server to run yourself, as a Docker image. It stores the vault encrypted and cannot read it.
- At the first start, you can sign in to sync instead of creating a new vault.
- A tab shows what is running in it, such as `vim` or the folder you are in, and a bell when its program rang one. The command palette finds open tabs, and the taskbar shows the server in use.
- Files and folders can be dragged from Explorer, Dolphin or another program onto the server's side of a files tab.
- Ctrl+click opens a web address in a terminal, and shows first where it goes.
- The **Keys** page can create a key, and copy the public half of every key for a server's `authorized_keys`.
- A terminal that lost its connection connects again by itself.
- A new server can be saved and connected to in one step, and an empty vault offers to read your SSH config.
- A replaced file on a server keeps its owner and its group, as far as the server allows.

## 0.3.0

- On Linux, the window has the title bar of your desktop, with its own buttons. Settings can bring back the compact one.
- Splitting a terminal asks which server to show next to it. Something that is open in another tab can move there and stays connected.
- Servers can be imported from an SSH config, or from a CSV file with the columns that Termius uses.
- Under KDE with Wayland, the window no longer becomes a little smaller at each start.
- Closing a terminal or stopping a command always ends its connection. While the server printed without end, it could go on in the background.

## 0.2.0

The first version that everyone can download.

- An `.msi` installer for Windows, and a package for EndeavourOS and other systems based on Arch Linux
- Updates from within the app, which accepts only what this project signed. Settings can turn off the daily look for a newer version.
- A new look, with servers as cards, tabs in the title bar, and the menu next to every page
- Private keys that `ssh-keygen` on a Mac or on Windows encrypted now open
- Stopping a command that prints without end is quick

## 0.1.0

Never published.

- Saved servers with groups, tags and search, in an encrypted vault
- Signing in with a password, a private key, or the server's own prompts
- A check of each server's identity
- Terminal tabs and split panes, with find, copy and paste, mouse support and reconnecting
- A file browser with transfers that can be cancelled and tried again
- Snippets to insert, run, or run on several servers at once
- A command palette, and every action available from the keyboard
- Light and dark themes, and a size for terminal text
