//! The light and the dark look.

use std::rc::Rc;

use gpui_kit::{
    App, Hsla, Window, WindowAppearance,
    component::{Theme, ThemeMode},
    rgb,
};
use plainshell_terminal::{Palette, Theme as TerminalTheme};

use crate::settings::{Settings, ThemeChoice};

/// Changes to the toolkit's own themes: the colours of the app's icon on quiet blue greys, and
/// text that is easy to read.
const LIGHT: &[(&str, &str)] = &[
    ("background", "#f7f8fa"),
    ("foreground", "#161b26"),
    ("border", "#141a261a"),
    ("sidebar.background", "#edf0f5"),
    ("sidebar.border", "#141a261a"),
    ("sidebar.foreground", "#161b26"),
    ("title_bar.background", "#e4e8ef"),
    ("title_bar.border", "#e4e8ef"),
    ("tab_bar.background", "#e4e8ef"),
    ("popover.background", "#ffffff"),
    ("popover.foreground", "#161b26"),
    ("muted.background", "#e9edf3"),
    ("muted.foreground", "#5d6677"),
    ("accent.background", "#e4e9f1"),
    ("accent.foreground", "#161b26"),
    ("secondary.background", "#dde3ec"),
    ("secondary.hover.background", "#d3dae5"),
    ("secondary.active.background", "#c8d1de"),
    ("secondary.foreground", "#161b26"),
    ("input.border", "#cbd2de"),
    ("switch.background", "#aab4c3"),
    ("caret", "#161b26"),
    ("primary.background", "#2458d3"),
    ("primary.hover.background", "#1f4cb8"),
    ("primary.active.background", "#1a409b"),
    ("primary.foreground", "#ffffff"),
    ("progress.bar.background", "#2458d3"),
    ("ring", "#2458d3"),
    ("link", "#2458d3"),
    ("link.hover", "#1f4cb8"),
    ("link.active", "#1a409b"),
    ("list.background", "#ffffff"),
    ("list.hover.background", "#edf0f5"),
    ("list.active.border", "#2458d3"),
    ("table.background", "#ffffff"),
    ("table.head.background", "#ffffff"),
    ("table.hover.background", "#edf0f5"),
    ("table.active.border", "#2458d3"),
    ("table.head.foreground", "#5d6677"),
    ("table.row.border", "#141a260f"),
    ("danger.background", "#c62828"),
    ("danger.foreground", "#ffffff"),
    ("success.background", "#1b7f37"),
    ("success.foreground", "#ffffff"),
];
const DARK: &[(&str, &str)] = &[
    ("background", "#161a21"),
    ("foreground", "#eef0f4"),
    ("border", "#eef0f41a"),
    ("sidebar.background", "#11141a"),
    ("sidebar.border", "#eef0f414"),
    ("sidebar.foreground", "#eef0f4"),
    ("title_bar.background", "#0c0e13"),
    ("title_bar.border", "#0c0e13"),
    ("tab_bar.background", "#0c0e13"),
    ("popover.background", "#1f242d"),
    ("popover.foreground", "#eef0f4"),
    ("muted.background", "#1f242d"),
    ("muted.foreground", "#949cab"),
    ("accent.background", "#2a313d"),
    ("accent.foreground", "#eef0f4"),
    ("secondary.background", "#2a313d"),
    ("secondary.hover.background", "#343c4a"),
    ("secondary.active.background", "#3d4656"),
    ("secondary.foreground", "#eef0f4"),
    ("input.border", "#3a4250"),
    ("switch.background", "#4a5364"),
    ("caret", "#ffb454"),
    ("primary.background", "#2f66e6"),
    ("primary.hover.background", "#2458d3"),
    ("primary.active.background", "#1f4cb8"),
    ("primary.foreground", "#ffffff"),
    ("progress.bar.background", "#7fa9ff"),
    ("ring", "#7fa9ff"),
    ("link", "#7fa9ff"),
    ("link.hover", "#9cbdff"),
    ("link.active", "#6595f5"),
    ("list.background", "#161a21"),
    ("list.hover.background", "#1f242d"),
    ("list.active.border", "#7fa9ff"),
    ("table.background", "#161a21"),
    ("table.head.background", "#161a21"),
    ("table.hover.background", "#1f242d"),
    ("table.active.border", "#7fa9ff"),
    ("table.head.foreground", "#949cab"),
    ("table.row.border", "#eef0f40d"),
    ("danger.background", "#ff8080"),
    ("danger.foreground", "#2b0a0a"),
    ("success.background", "#7ed491"),
    ("success.foreground", "#06240f"),
];

/// How round small things are, such as buttons and fields.
const RADIUS: u32 = 9;
/// The same for cards and what floats above the page.
const LARGE_RADIUS: u32 = 14;

/// Colours that the toolkit has no name for.
#[derive(Clone, Copy)]
pub struct Look {
    /// Behind the tabs, and around what they show.
    pub bar: Hsla,
    /// What stands on a page.
    pub card: Hsla,
    /// A card that is pointed at.
    pub raised: Hsla,
    /// The tab and the page in view.
    pub shown: Hsla,
    /// The cursor from the app's icon, which marks what is connected.
    pub live: Hsla,
    /// Behind the letters of a host.
    pub tiles: [Hsla; TILES],
}

pub const TILES: usize = 7;

/// The letters on them are white in both looks.
pub fn on_tile() -> Hsla {
    rgb(0xffffff).into()
}

pub fn look(cx: &App) -> Look {
    let of = |colors: [u32; 5]| {
        let [bar, card, raised, shown, live] = colors.map(|color| rgb(color).into());
        Look {
            bar,
            card,
            raised,
            shown,
            live,
            tiles: [
                0x2458d3, 0x0b7265, 0xa34a1f, 0x7a3d8f, 0x5e6b14, 0xa02f52, 0x3f5876,
            ]
            .map(|color| rgb(color).into()),
        }
    };
    if Theme::global(cx).is_dark() {
        of([0x0c0e13, 0x1f242d, 0x2a313d, 0x2a313d, 0xffb454])
    } else {
        of([0xe4e8ef, 0xffffff, 0xebf0f8, 0xffffff, 0xc26a00])
    }
}

/// Makes both looks known to the toolkit. Call this once, after setting it up.
pub fn init(cx: &mut App) {
    let theme = Theme::global_mut(cx);
    theme.light_theme = Rc::new(adjusted(&theme.light_theme, LIGHT));
    theme.dark_theme = Rc::new(adjusted(&theme.dark_theme, DARK));
}

fn adjusted<T>(theme: &T, changes: &[(&str, &str)]) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let mut json = serde_json::to_value(theme).expect("themes can be written");
    for (name, color) in changes {
        json["colors"][name] = (*color).into();
    }
    json["radius"] = RADIUS.into();
    json["radius.lg"] = LARGE_RADIUS.into();
    serde_json::from_value(json).expect("themes can be read")
}

fn mode(choice: ThemeChoice, system: WindowAppearance) -> ThemeMode {
    match choice {
        ThemeChoice::System => system.into(),
        ThemeChoice::Light => ThemeMode::Light,
        ThemeChoice::Dark => ThemeMode::Dark,
    }
}

/// Shows the look that the settings and the system ask for.
pub fn apply(window: &Window, cx: &mut App) {
    let mode = mode(Settings::get(cx).theme, window.appearance());
    Theme::change(mode, None, cx);
}

/// The same, for when the system changes.
pub fn apply_in(window: &mut Window, cx: &mut App) {
    apply(window, cx);
}

/// The colours of terminals.
pub fn palette(cx: &App) -> Palette {
    let chosen = Settings::get(cx).terminal_theme.as_deref();
    match chosen.and_then(TerminalTheme::find) {
        Some(theme) => theme.palette,
        None => app_palette(cx),
    }
}

/// The colours of terminals that follow the app.
pub fn app_palette(cx: &App) -> Palette {
    if Theme::global(cx).is_dark() {
        Palette::DARK
    } else {
        Palette::LIGHT
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, component::ThemeColor};

    use super::*;

    fn light(color: Hsla) -> f32 {
        let c = color.to_rgb();
        let part = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b) + 0.05
    }

    /// How well two colours can be told apart, from 1 to 21. See WCAG 2.2.
    fn contrast(front: Hsla, behind: Hsla) -> f32 {
        let (a, b) = (light(front), light(behind));
        (a / b).max(b / a)
    }

    #[gpui_kit::test]
    fn everything_is_readable(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(init);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            cx.update(|cx| Theme::change(mode, None, cx));
            let c: ThemeColor = cx.update(|cx| Theme::global(cx).colors);
            let look = cx.update(|cx| look(cx));
            let mut poor = vec![];
            let mut check = |least: f32, name: &str, front, behind| {
                let found = contrast(front, behind);
                if found < least {
                    poor.push(format!("{name}: {found:.2} of {least}"));
                }
            };
            for (place, behind) in [
                ("page", c.background),
                ("sidebar", c.sidebar),
                ("popover", c.popover),
                ("muted", c.muted),
                ("bar", look.bar),
                ("card", look.card),
            ] {
                check(4.5, &format!("text on {place}"), c.foreground, behind);
                check(4.5, &format!("hint on {place}"), c.muted_foreground, behind);
                check(3., &format!("ring on {place}"), c.ring, behind);
                check(3., &format!("dot on {place}"), c.success, behind);
                check(3., &format!("cursor on {place}"), look.live, behind);
                check(3., &format!("failure on {place}"), c.danger, behind);
            }
            for (place, behind) in [("raised", look.raised), ("shown", look.shown)] {
                check(4.5, &format!("text on {place}"), c.foreground, behind);
                check(4.5, &format!("hint on {place}"), c.muted_foreground, behind);
                check(3., &format!("cursor on {place}"), look.live, behind);
            }
            for (at, tile) in look.tiles.into_iter().enumerate() {
                check(4.5, &format!("letters on tile {at}"), on_tile(), tile);
            }
            for (place, behind) in [
                ("page", c.background),
                ("popover", c.popover),
                ("card", look.card),
            ] {
                check(4.5, &format!("error on {place}"), c.danger, behind);
                check(4.5, &format!("link on {place}"), c.link, behind);
            }
            let pairs = [
                ("main button", c.button_primary_foreground, c.button_primary),
                (
                    "main button, pointed at",
                    c.button_primary_foreground,
                    c.button_primary_hover,
                ),
                ("button", c.button_foreground, c.background),
                ("table head", c.table_head_foreground, c.background),
            ];
            for (name, front, behind) in pairs {
                check(4.5, name, front, behind);
            }
            assert!(poor.is_empty(), "{mode:?}: {poor:#?}");
        }
    }

    #[test]
    fn the_system_decides_only_when_asked() {
        use WindowAppearance as System;
        let system = [System::Light, System::Dark, System::VibrantDark];
        let modes = |choice| system.map(|system| mode(choice, system));
        let (light, dark) = (ThemeMode::Light, ThemeMode::Dark);
        assert_eq!(modes(ThemeChoice::System), [light, dark, dark]);
        assert_eq!(modes(ThemeChoice::Light), [light; 3]);
        assert_eq!(modes(ThemeChoice::Dark), [dark; 3]);
    }
}
