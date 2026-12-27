# Terminal themes

**Why:** terminals had two sets of colours, which followed the app. People who come from Termius expect to choose one of the well-known themes, whatever the rest of the app looks like.

## What was decided
- One theme for all terminals on this computer. It is saved like the text size and does not sync.
- *Same as the app* stays the default, so nothing changes for anyone until they choose. A chosen theme stays when the app goes from light to dark.
- **Dark:** Plainshell Dark, Dracula, Nord, One Dark, Monokai, Gruvbox Dark, Solarized Dark, Tokyo Night, Catppuccin Mocha, Rosé Pine, Kanagawa.
- **Light:** Plainshell Light, One Light, Gruvbox Light, Solarized Light, Catppuccin Latte, Rosé Pine Dawn.

## What the user sees
- **Settings, Terminal, Terminal colors:** a list with one row for each theme, drawn in its own colours. A click or the arrow keys change every open terminal at once, without a new connection.
- A theme covers the background, text, cursor, selection, what find marks, and the 16 basic colours.

## How it works
- The colours are the published ones. Only those that are too faint as text on the plain background are moved towards white or black, just far enough to be readable. On a coloured background they stay as published.
- What find marks is mixed from the background and the theme's yellow.
- The settings keep the name of the theme. One that this version does not know counts as *Same as the app*.

## Added after a first try
- **Prompts:** many servers send none of the 16 colours in the prompt of `root`, so no theme could show there. The app now gives plain prompts, `me@web:~#` and `[me@web ~]$`, the theme's green and blue. This is only drawn: nothing is sent, colours from the server win, and programs that use the whole screen are left alone.
- **Settings are a tab** next to Home, because the list made the page long. There is one at most, it keeps its state, and it is not among the tabs that Ctrl+1 to Ctrl+9 count.

## Ways that were not chosen
- **Writing down the readable colours by hand,** as for the two older sets: 240 more numbers that nobody can check by eye.
- **A theme file in the vault's folder:** flexible, but it needs an editor, or people who like JSON.
- **A theme for each server:** useful to mark production, but it has to sync, and computers with an older version would remove it. It can come later.

## Limits
- No editor for own colours, and the rest of the app keeps its look.
- Nothing is taken from Termius's own themes.
