//! The page with settings. Everything applies at once, except a new master password.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, IntoElement, Render, Role, ScrollHandle,
    SharedString, Subscription, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, IconName, StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
        switch::Switch,
    },
    div,
    prelude::*,
    px,
};
use plainshell_terminal::{Palette, Theme};
use plainshell_vault::{MIN_PASSWORD_CHARS, NewPassword, PasswordChange, Secret, VaultError};

use crate::{
    NAME,
    settings::{Settings, TEXT_SIZES, ThemeChoice},
    sync::SyncSection,
    terminal::{FONT, color},
    theme, ui,
    updates::Updates,
};

pub enum SettingsEvent {
    /// Unlock without the password on this device, or stop doing so.
    Remember(bool),
    Password(Rc<NewPassword>),
    /// Go on with the update.
    Update,
}

pub struct SettingsPage {
    change: PasswordChange,
    remembered: bool,
    sync: Entity<SyncSection>,
    current: Entity<InputState>,
    new: Entity<InputState>,
    repeat: Entity<InputState>,
    busy: bool,
    changed: bool,
    problem: Option<(Field, SharedString)>,
    scroll: ScrollHandle,
    _enter: [Subscription; 3],
    _updates: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Current,
    New,
    Repeat,
}

const THEMES: [(ThemeChoice, &str, &str); 3] = [
    (ThemeChoice::System, "theme-system", "Same as system"),
    (ThemeChoice::Light, "theme-light", "Light"),
    (ThemeChoice::Dark, "theme-dark", "Dark"),
];

impl EventEmitter<SettingsEvent> for SettingsPage {}

impl SettingsPage {
    pub fn new(
        change: PasswordChange,
        remembered: bool,
        sync: Entity<SyncSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = || cx.new(|cx| InputState::new(window, cx).masked(true));
        let (current, new, repeat) = (field(), field(), field());
        let _enter = [&current, &new, &repeat].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit(window, cx);
                }
            })
        });
        Self {
            change,
            remembered,
            sync,
            current,
            new,
            repeat,
            busy: false,
            changed: false,
            problem: None,
            scroll: ScrollHandle::new(),
            _enter,
            _updates: cx.observe(&Updates::of(cx), |_, _, cx| cx.notify()),
        }
    }

    pub fn set_remembered(&mut self, remembered: bool, cx: &mut Context<Self>) {
        self.remembered = remembered;
        cx.notify();
    }

    /// The vault has another password, or started or stopped syncing.
    pub fn refresh(&mut self, change: PasswordChange, remembered: bool, cx: &mut Context<Self>) {
        self.change = change;
        self.set_remembered(remembered, cx);
    }

    /// The vault has the new password, or the reason why not.
    pub fn password_changed(
        &mut self,
        result: Result<(), SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        match result {
            Ok(()) => {
                self.changed = true;
                for input in [&self.current, &self.new, &self.repeat] {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }
            Err(text) => self.fail(Field::Repeat, text, window, cx),
        }
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.problem = None;
        self.changed = false;
        let read = |input: &Entity<InputState>| Secret::new(input.read(cx).value().to_string());
        let (current, new, repeat) = (read(&self.current), read(&self.new), read(&self.repeat));
        if new.expose().chars().count() < MIN_PASSWORD_CHARS {
            self.fail(Field::New, VaultError::WeakPassword.to_string(), window, cx);
            return;
        }
        if new.expose() != repeat.expose() {
            self.fail(Field::Repeat, "The passwords do not match.", window, cx);
            return;
        }
        self.busy = true;
        cx.notify();
        let change = self.change.clone();
        // Deriving keys is slow on purpose, so keep that off the interface thread.
        let work = cx
            .background_executor()
            .spawn(async move { change.prepare(&current, &new) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                // The workspace answers with `password_changed`.
                Ok(new) => cx.emit(SettingsEvent::Password(Rc::new(new))),
                Err(error) => {
                    this.busy = false;
                    let (field, text) = match error {
                        // The vault is open, so its file cannot be the problem.
                        VaultError::WrongPassword => {
                            (Field::Current, "That password is not right.".into())
                        }
                        VaultError::ShortForSync => (Field::New, error.to_string()),
                        error => (Field::Current, error.to_string()),
                    };
                    this.fail(field, text, window, cx);
                }
            });
        })
        .detach();
    }

    fn fail(
        &mut self,
        field: Field,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = Some((field, text.into()));
        let input = match field {
            Field::Current => &self.current,
            Field::New => &self.new,
            Field::Repeat => &self.repeat,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn appearance(&self, cx: &Context<Self>) -> AnyElement {
        let chosen = Settings::get(cx).theme;
        let group = RadioGroup::horizontal("theme")
            .children(
                THEMES
                    .iter()
                    .map(|(_, id, label)| Radio::new(*id).label(*label)),
            )
            .selected_index(THEMES.iter().position(|(theme, ..)| *theme == chosen))
            .on_change(|at, window, cx| {
                let theme = THEMES[*at].0;
                Settings::change_in(window, cx, |settings| settings.theme = theme);
                theme::apply(window, cx);
            });
        let bar = cfg!(target_os = "linux").then(|| {
            div()
                .v_flex()
                .gap_1()
                .child(
                    Switch::new("system-bar")
                        .label("Use the system's title bar")
                        .checked(Settings::get(cx).system_bar)
                        .on_change(|on: &bool, window, cx| {
                            let on = *on;
                            Settings::change_in(window, cx, |s| s.system_bar = on);
                            window.request_decorations(Settings::decorations(cx));
                        }),
                )
                .child(ui::hint(
                    "Adds a row with the buttons that your other windows have. Some desktops, \
                     such as GNOME, may not offer one.",
                    cx,
                ))
        });
        let card = card(cx)
            .child(ui::field("theme", "Theme", group, None, cx))
            .children(bar);
        section("Appearance", card)
    }

    fn terminal(&self, cx: &Context<Self>) -> AnyElement {
        let size = Settings::get(cx).text_size;
        let button = |id: &'static str, label: &'static str, icon, by: i8, end: u8| {
            Button::new(id)
                .icon(icon)
                .accessibility_label(label)
                .tooltip(label)
                .disabled(size == end)
                .on_click(move |_, window, cx| step_text(by, window, cx))
        };
        let palette = theme::palette(cx);
        let sizes = div()
            .flex()
            .items_center()
            .gap_2()
            .child(button(
                "text-smaller",
                "Smaller text",
                IconName::Minus,
                -1,
                *TEXT_SIZES.start(),
            ))
            .child(
                div()
                    .id("text-size")
                    .role(Role::Status)
                    .test_support()
                    .aria_label(format!("Text size {size}"))
                    .w(px(32.))
                    .text_center()
                    .child(size.to_string()),
            )
            .child(button(
                "text-larger",
                "Larger text",
                IconName::Plus,
                1,
                *TEXT_SIZES.end(),
            ));
        let card = card(cx)
            .child(ui::field(
                "terminal-theme",
                "Terminal colors",
                Self::terminal_themes(cx),
                None,
                cx,
            ))
            .child(ui::field("text-size", "Text size", sizes, None, cx))
            .child(
                div()
                    .h(px(56.))
                    .px_3()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(color(palette.background))
                    .font_family(FONT)
                    .text_size(Settings::text_size(cx))
                    .whitespace_nowrap()
                    .children(prompt(&palette, "uptime")),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Switch::new("tab-keys")
                            .label("Use the keys for tabs in terminals too")
                            .checked(Settings::get(cx).tab_keys)
                            .on_change(|on: &bool, window, cx| {
                                let on = *on;
                                Settings::change_in(window, cx, |s| s.tab_keys = on);
                            }),
                    )
                    .child(ui::hint(
                        "Such as Ctrl+T and Ctrl+W. Without this, a terminal sends them to the \
                         server, where Ctrl+W often deletes a word.",
                        cx,
                    )),
            );
        section("Terminal", card)
    }

    /// One row for each theme, in its own colours. They are in the order of [`Theme::all`], after
    /// the one that follows the app.
    fn terminal_themes(cx: &App) -> RadioGroup {
        let chosen = Settings::get(cx).terminal_theme.as_deref();
        let chosen = chosen.and_then(|id| Theme::all().iter().position(|theme| theme.id == id));
        let row = |id: String, name: &'static str, palette: &Palette| {
            Radio::new(SharedString::from(id))
                .accessibility_label(name)
                .w_full()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().w(px(150.)).flex_shrink_0().child(name))
                        .child(sample(palette, cx)),
                )
        };
        let app = theme::app_palette(cx);
        RadioGroup::vertical("terminal-theme")
            .gap_1()
            .child(row("terminal-theme-app".into(), "Same as the app", &app))
            .children(Theme::all().iter().map(|theme| {
                let id = format!("terminal-theme-{}", theme.id);
                row(id, theme.name, &theme.palette)
            }))
            .selected_index(Some(chosen.map_or(0, |at| at + 1)))
            .on_change(|at, window, cx| {
                let theme = at.checked_sub(1).map(|at| Theme::all()[at].id.to_owned());
                Settings::change_in(window, cx, |settings| settings.terminal_theme = theme);
                // This is what open terminals wait for.
                theme::apply(window, cx);
            })
    }

    fn security(&self, cx: &Context<Self>) -> AnyElement {
        let input = |id: &'static str, label: &'static str, state, field| {
            let problem = self.problem.as_ref().filter(|(at, _)| *at == field);
            let control = Input::new(state)
                .id(id)
                .aria_label(label)
                .disabled(self.busy);
            ui::field(id, label, control, problem.map(|(_, text)| text), cx)
        };
        let card = card(cx)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Switch::new("remember")
                            .label("Remember on this device")
                            .checked(self.remembered)
                            .on_change(cx.listener(|_, on: &bool, _, cx| {
                                cx.emit(SettingsEvent::Remember(*on));
                            })),
                    )
                    .child(ui::hint(
                        "Opens the vault without the master password. Anyone who can use your \
                         account on this device can then open it.",
                        cx,
                    )),
            )
            .child(div().font_medium().child("Change the master password"))
            .child(input(
                "password-current",
                "Current password",
                &self.current,
                Field::Current,
            ))
            .child(input("password-new", "New password", &self.new, Field::New))
            .child(input(
                "password-repeat",
                "Repeat new password",
                &self.repeat,
                Field::Repeat,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("password-change")
                            .primary()
                            .label("Change password")
                            .loading(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )
                    .when(self.changed, |row| {
                        let text = "Password changed";
                        row.child(
                            div()
                                .id("password-changed")
                                .role(Role::Status)
                                .test_support()
                                .aria_label(text)
                                .child(ui::hint(text, cx)),
                        )
                    }),
            );
        section("Security", card)
    }

    fn updates(cx: &Context<Self>) -> AnyElement {
        let updates = Updates::of(cx).read(cx);
        let button = Button::new("update-check").disabled(updates.is_busy());
        let button = match updates.label() {
            Some(label) => button
                .primary()
                .label(label)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Update))),
            None => button.label("Check now").on_click(|_, _, cx| {
                Updates::of(cx).update(cx, |updates, cx| updates.check(cx));
            }),
        };
        let row = div()
            .flex()
            .items_center()
            .gap_3()
            .child(button)
            .children(updates.status().map(|text| {
                div()
                    .id("update-status")
                    .role(Role::Status)
                    .test_support()
                    .aria_label(text.clone())
                    .min_w_0()
                    .child(ui::hint(text, cx))
            }));
        let card = card(cx)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Switch::new("updates")
                            .label("Look for updates")
                            .checked(Settings::get(cx).updates)
                            .on_change(|on: &bool, window, cx| {
                                let on = *on;
                                Settings::change_in(window, cx, |s| s.updates = on);
                            }),
                    )
                    .child(ui::hint(
                        "Asks GitHub once a day for a newer version. Nothing about you or your \
                         servers is sent.",
                        cx,
                    )),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Switch::new("download-updates")
                            .label("Download updates by itself")
                            .checked(Settings::get(cx).download_updates)
                            .disabled(!Settings::get(cx).updates)
                            .on_change(|on: &bool, window, cx| {
                                let on = *on;
                                Settings::change_in(window, cx, |s| s.download_updates = on);
                                Updates::of(cx).update(cx, |updates, cx| updates.download_now(cx));
                            }),
                    )
                    .child(ui::hint(
                        "As soon as there is one. Then you only have to choose Restart to update.",
                        cx,
                    )),
            )
            .child(row);
        section("Updates", card)
    }

    fn about(cx: &App) -> AnyElement {
        let name = format!("{NAME} {}", env!("CARGO_PKG_VERSION"));
        let card = card(cx).child(
            div()
                .v_flex()
                .gap_1()
                .child(
                    div()
                        .id("version")
                        .role(Role::Label)
                        .test_support()
                        .aria_label(name.clone())
                        .child(name),
                )
                .child(ui::hint(
                    "Free software under the GNU General Public License, version 3. It comes \
                         with no warranty.",
                    cx,
                )),
        );
        section("About", card)
    }
}

/// Changes the size of the text in every terminal.
pub fn step_text(by: i8, window: &mut Window, cx: &mut App) {
    Settings::change_in(window, cx, |settings| {
        settings.text_size = settings.text_size.saturating_add_signed(by);
    });
}

/// A command after a prompt, in the colours that terminals give it.
fn prompt(palette: &Palette, command: &str) -> [Div; 4] {
    let text = |c, text: String| div().text_color(color(c)).child(text);
    [
        text(palette.text[2], "you@server".into()),
        text(palette.foreground, ":".into()),
        text(palette.text[4], "~".into()),
        text(palette.foreground, format!("$ {command}")),
    ]
}

/// A piece of a terminal, with the colours that programs use most.
fn sample(palette: &Palette, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .h(px(26.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .overflow_hidden()
        .rounded(cx.theme().radius * 0.5)
        .border_1()
        .border_color(cx.theme().border)
        .bg(color(palette.background))
        .font_family(FONT)
        .text_size(px(12.))
        .whitespace_nowrap()
        .child(div().flex().flex_shrink_0().children(prompt(palette, "ls")))
        .child(
            div().flex().flex_shrink_0().gap_1().children(
                palette.text[1..7]
                    .iter()
                    .map(|c| div().size(px(10.)).rounded(px(2.)).bg(color(*c))),
            ),
        )
}

pub(crate) fn card(cx: &App) -> Div {
    div()
        .v_flex()
        .gap_4()
        .p_4()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(theme::look(cx).card)
}

pub(crate) fn section(title: &'static str, card: Div) -> AnyElement {
    div()
        .v_flex()
        .gap_3()
        .child(div().font_semibold().child(title))
        .child(card)
        .into_any_element()
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .v_flex()
            .gap_6()
            .child(div().text_xl().font_semibold().child("Settings"))
            .child(self.appearance(cx))
            .child(self.terminal(cx))
            .child(self.security(cx))
            .child(self.sync.clone())
            .child(Self::updates(cx))
            .child(Self::about(cx));
        ui::plain_page(&self.scroll, page)
    }
}
