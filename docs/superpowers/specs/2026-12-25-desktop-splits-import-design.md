# The system's title bar, splits with other servers, and importing hosts

**Why:** on KDE the app replaced the buttons that every other window has. A split could only show the same server twice. And people who come from Termius or from `ssh` had to enter every server again.

## What was decided
- **Title bar:** on Linux, the desktop draws its own title bar, with its own buttons. A switch in Settings brings back the compact window with the tabs at the very top.
- **Splits:** splitting asks which server to show, with the same one first, so that Enter does what it did before. Something open in another tab can be moved there instead.
- **Importing:** SSH config files, and CSV files in the layout that Termius uses. Nothing is saved before the user has seen a list and chosen.
- This becomes version 0.3.0.

## What the user sees
- **Settings, Appearance, only on Linux:** *Use the system's title bar*, on by default. It applies at once. Desktops without such a bar, such as GNOME under Wayland, keep the app's own.
- **Split right / Split down:** the command palette with *Connect to* and *Already open*. If there is only one possibility, it is used without asking.
- **Hosts, Import:** *Use my SSH config*, if there is one, or *Choose a file*. Then a list with a checkbox for each host, where it is, how it will sign in, and what needs attention. Hosts that are saved already are not ticked.

## How importing works
- **SSH config:** each name without wildcards becomes a host. As in `ssh`, the first value that fits wins, `Host *` gives defaults, and `Include` is followed. `Match` sections are left out, because they depend on the moment.
- **Keys:** the first `IdentityFile` that can be read is saved along with its hosts, once for all of them. In the user's own config, the usual key files count if none is named. A key with a passphrase cannot be opened here; if it is on the Keys page already, it is recognised, and otherwise the row says so.
- **CSV:** `Groups, Label, Tags, Hostname/IP, Protocol, Port, Username, Password`. The columns are found by name. Semicolons work too, because Excel writes them in many countries. Rows for anything but SSH are left out and counted.
- **Jump hosts** are not supported yet, so those rows say that they may not connect.
- The same address, port and username is the same host.

## Approaches
- **Title bar:** *the desktop's own* (chosen) costs a row, but looks and behaves like every other window there. *Imitating KDE's buttons* would never match every theme.
- **Splits:** *ask each time* (chosen), *a separate command for other servers*, which nobody would find, or *dragging tabs*, which cannot be done from the keyboard. Dragging can still be added.
- **Termius:** *files* (chosen) are documented and stay the same. *Reading its database* is possible in principle: it is encrypted with a key in the system's credential store. But the app would have to read another program's secret, the format is not documented, and any update could break it.

## Not included
Importing from Termius's own database, jump hosts, dragging tabs, and exporting.
