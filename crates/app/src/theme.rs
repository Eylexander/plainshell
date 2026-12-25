//! The light and the dark look.

use std::rc::Rc;

use gpui_kit::{
    App, Window, WindowAppearance,
    component::{Theme, ThemeMode},
};
use plainshell_terminal::Palette;

use crate::settings::{Settings, ThemeChoice};

/// Changes to the toolkit's own themes: one accent colour, and text that is easy to read.
const LIGHT: &[(&str, &str)] = &[
    ("primary.background", "#1f5fc4"),
    ("primary.hover.background", "#1a52ab"),
    ("primary.active.background", "#164592"),
    ("primary.foreground", "#ffffff"),
    ("ring", "#1f5fc4"),
    ("link", "#1f5fc4"),
    ("link.hover", "#1a52ab"),
    ("link.active", "#164592"),
    ("list.active.border", "#1f5fc4"),
    ("table.active.border", "#1f5fc4"),
    ("muted.foreground", "#5c5c5c"),
    ("table.head.foreground", "#5c5c5c"),
    ("danger.background", "#c62828"),
    ("danger.foreground", "#ffffff"),
    ("success.background", "#1e8a3c"),
    ("success.foreground", "#ffffff"),
];
const DARK: &[(&str, &str)] = &[
    ("background", "#111317"),
    ("list.background", "#111317"),
    ("table.background", "#111317"),
    ("tab.active.background", "#111317"),
    ("popover.background", "#1a1d22"),
    ("sidebar.background", "#16181d"),
    ("title_bar.background", "#16181d"),
    ("tab_bar.background", "#1a1d22"),
    ("primary.background", "#79b0ff"),
    ("primary.hover.background", "#93c0ff"),
    ("primary.active.background", "#5f9ff7"),
    ("primary.foreground", "#0c1a2e"),
    ("ring", "#79b0ff"),
    ("link", "#79b0ff"),
    ("link.hover", "#93c0ff"),
    ("link.active", "#5f9ff7"),
    ("list.active.border", "#79b0ff"),
    ("table.active.border", "#79b0ff"),
    ("table.head.foreground", "#a3a3a3"),
    ("danger.background", "#ff8080"),
    ("danger.foreground", "#2b0a0a"),
    ("success.background", "#4ade80"),
    ("success.foreground", "#06240f"),
];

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
    if Theme::global(cx).is_dark() {
        Palette::DARK
    } else {
        Palette::LIGHT
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Hsla, TestAppContext, component::ThemeColor};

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
            ] {
                check(4.5, &format!("text on {place}"), c.foreground, behind);
                check(4.5, &format!("hint on {place}"), c.muted_foreground, behind);
                check(3., &format!("ring on {place}"), c.ring, behind);
                check(3., &format!("dot on {place}"), c.success, behind);
            }
            for (place, behind) in [("page", c.background), ("popover", c.popover)] {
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
                ("tab", c.tab_foreground, c.tab_bar),
                ("shown tab", c.tab_active_foreground, c.tab_active),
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
