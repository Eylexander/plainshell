//! Choices that are not secret, in a small file next to the vault. The lock screen needs them, so
//! they cannot be inside it. Nothing personal belongs here.

use std::{
    fs, io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use gpui_kit::{
    App, Bounds, Decorations, Global, Pixels, Size, Window, WindowBounds, WindowDecorations,
    component::WindowExt, px, size,
};
use plainshell_terminal::Theme;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::MIN_WINDOW_SIZE;

pub const TEXT_SIZES: RangeInclusive<u8> = 8..=32;
pub const NORMAL_TEXT: u8 = 14;
const NORMAL_WINDOW: (f32, f32) = (1200., 794.);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// The [`Theme`] of terminals. Without one, they follow the app.
    pub terminal_theme: Option<String>,
    /// The size of the text in terminals.
    pub text_size: u8,
    /// Whether keys such as Ctrl+W belong to the tabs in a terminal too, and not to the server.
    pub tab_keys: bool,
    /// The width and height of the window when it is not maximized.
    pub window: (f32, f32),
    pub maximized: bool,
    /// Whether the desktop draws a title bar above the window. Only Linux asks this.
    pub system_bar: bool,
    /// Whether to look for newer versions by itself.
    pub updates: bool,
    /// Whether to download those by itself too.
    pub download_updates: bool,
    /// When this version was last known to be the newest, in seconds since 1970.
    pub checked: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            terminal_theme: None,
            text_size: NORMAL_TEXT,
            tab_keys: true,
            window: NORMAL_WINDOW,
            maximized: false,
            system_bar: true,
            updates: true,
            download_updates: false,
            checked: 0,
        }
    }
}

struct Store {
    settings: Settings,
    path: PathBuf,
}

impl Global for Store {}

impl Settings {
    /// Reads the settings from a folder. Whatever cannot be used gets its usual value.
    pub fn load(folder: &Path, cx: &mut App) {
        let path = folder.join("settings.json");
        let settings = read(&path);
        cx.set_global(Store { settings, path });
    }

    pub fn get(cx: &App) -> &Self {
        &cx.global::<Store>().settings
    }

    /// Changes the settings and saves them. If that fails, the change lasts until the app closes.
    pub fn change(cx: &mut App, change: impl FnOnce(&mut Self)) -> io::Result<()> {
        let store = cx.global_mut::<Store>();
        let before = store.settings.clone();
        change(&mut store.settings);
        store.settings.limit();
        let result = if store.settings == before {
            Ok(())
        } else {
            write(&store.path, &store.settings)
        };
        cx.refresh_windows();
        result
    }

    /// The same, telling the user if it cannot be saved.
    pub fn change_in(window: &mut Window, cx: &mut App, change: impl FnOnce(&mut Self)) {
        if let Err(error) = Self::change(cx, change) {
            let text = format!("Your settings could not be saved: {error}");
            window.push_notification(text, cx);
        }
    }

    /// Whether newer versions are downloaded as soon as one is found.
    pub fn gets_updates(&self) -> bool {
        self.updates && self.download_updates
    }

    /// Who draws the title bar. A desktop that cannot do it leaves it to the app.
    pub fn decorations(cx: &App) -> WindowDecorations {
        if Self::get(cx).system_bar {
            WindowDecorations::Server
        } else {
            WindowDecorations::Client
        }
    }

    /// How the window should open.
    pub fn window_bounds(cx: &App) -> WindowBounds {
        let settings = Self::get(cx);
        let (width, height) = settings.window;
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        if settings.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }

    /// Makes room for the shadow that the app draws under Wayland, in a window that just opened.
    /// Some desktops have done so by now. With the others, such as KDE, the window would be
    /// smaller at each start, because [`Self::remember_window`] leaves out the shadow.
    pub fn add_shadow(window: &mut Window, cx: &App) {
        let Decorations::Client { tiling } = window.window_decorations() else {
            return;
        };
        let opened = Self::window_bounds(cx).get_bounds().size;
        let free = !tiling.is_tiled() && !window.is_maximized() && !window.is_fullscreen();
        if cx.compositor_name() == "Wayland" && free && window.viewport_size() == opened {
            let shadow = window.client_inset().unwrap_or_default() * 2.;
            window.resize(size(opened.width + shadow, opened.height + shadow));
        }
    }

    /// Keeps the size of a window that is about to close.
    pub fn remember_window(window: &Window, cx: &mut App) {
        // Under Wayland this is the size without the shadow, see `add_shadow`. Elsewhere a window
        // opens with its shadow inside this size.
        let bounds = if cx.compositor_name() == "Wayland" {
            window.inner_window_bounds()
        } else {
            window.window_bounds()
        };
        let (bounds, maximized) = match bounds {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
        };
        let Size { width, height } = bounds.size;
        // Too late to bother anyone with a problem.
        let _ = Self::change(cx, |settings| {
            settings.window = (width.into(), height.into());
            settings.maximized = maximized;
        });
    }

    pub fn text_size(cx: &App) -> Pixels {
        px(Self::get(cx).text_size.into())
    }

    fn limit(&mut self) {
        self.text_size = self.text_size.clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end());
        let least = MIN_WINDOW_SIZE;
        let side = |side: f32, least: Pixels, usual| {
            if side.is_finite() {
                side.clamp(least.into(), 20_000.)
            } else {
                usual
            }
        };
        let (width, height) = self.window;
        self.window = (
            side(width, least.width, NORMAL_WINDOW.0),
            side(height, least.height, NORMAL_WINDOW.1),
        );
    }
}

fn read(path: &Path) -> Settings {
    let saved: Map<_, _> = fs::read(path)
        .ok()
        .and_then(|file| serde_json::from_slice(&file).ok())
        .unwrap_or_default();
    let usual = Settings::default();
    // One at a time, so that one bad value does not cost the others.
    let mut settings = Settings {
        theme: field(&saved, "theme").unwrap_or(usual.theme),
        // A newer version may know more of them.
        terminal_theme: field(&saved, "terminal_theme")
            .filter(|id: &String| Theme::find(id).is_some()),
        text_size: field(&saved, "text_size").unwrap_or(usual.text_size),
        tab_keys: field(&saved, "tab_keys").unwrap_or(usual.tab_keys),
        window: field(&saved, "window").unwrap_or(usual.window),
        maximized: field(&saved, "maximized").unwrap_or(usual.maximized),
        system_bar: field(&saved, "system_bar").unwrap_or(usual.system_bar),
        updates: field(&saved, "updates").unwrap_or(usual.updates),
        download_updates: field(&saved, "download_updates").unwrap_or(usual.download_updates),
        checked: field(&saved, "checked").unwrap_or(usual.checked),
    };
    settings.limit();
    settings
}

fn field<T: DeserializeOwned>(saved: &Map<String, Value>, name: &str) -> Option<T> {
    serde_json::from_value(saved.get(name)?.clone()).ok()
}

/// Replaces the file in one step, so that it is never half written.
fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(settings)?)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusable_values_become_the_usual_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(read(&path), Settings::default(), "missing");
        for text in ["", "{", "[]", "null", "\u{0}\u{1}"] {
            fs::write(&path, text).unwrap();
            assert_eq!(read(&path), Settings::default(), "{text:?}");
        }
        let text = r#"{"theme":"sepia","terminal_theme":"sepia","text_size":18,"window":"big",
            "maximized":true,"new":1}"#;
        fs::write(&path, text).unwrap();
        let expected = Settings {
            text_size: 18,
            maximized: true,
            ..Settings::default()
        };
        assert_eq!(read(&path), expected);
    }

    #[test]
    fn sizes_are_limited() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let least = (MIN_WINDOW_SIZE.width.into(), MIN_WINDOW_SIZE.height.into());
        for (text, size, window) in [
            (r#"{"text_size":1,"window":[1,-5]}"#, 8, least),
            (r#"{"text_size":200,"window":[1e30,1e30]}"#, 32, (2e4, 2e4)),
            (r#"{"text_size":-3}"#, NORMAL_TEXT, NORMAL_WINDOW),
        ] {
            fs::write(&path, text).unwrap();
            let settings = read(&path);
            assert_eq!((settings.text_size, settings.window), (size, window));
        }
    }

    #[test]
    fn saved_settings_are_read_again() {
        let dir = tempfile::tempdir().unwrap();
        // The folder does not exist before the first vault does.
        let path = dir.path().join("new").join("settings.json");
        let settings = Settings {
            theme: ThemeChoice::Dark,
            terminal_theme: Some("nord".into()),
            text_size: 20,
            tab_keys: false,
            window: (900., 700.),
            maximized: true,
            system_bar: false,
            updates: false,
            download_updates: true,
            checked: 1_800_000_000,
        };
        write(&path, &settings).unwrap();
        assert_eq!(read(&path), settings);
        write(&path, &Settings::default()).unwrap();
        assert_eq!(read(&path), Settings::default());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn saving_can_fail() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(write(&file.join("settings.json"), &Settings::default()).is_err());
    }
}
