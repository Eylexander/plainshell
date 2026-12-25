//! Creating a vault on first run, and unlocking it afterwards.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    App, Context, Entity, IntoElement, Render, SharedString, Subscription, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, StyledExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    px,
};
use plainshell_vault::{MIN_PASSWORD_CHARS, Secret, Vault, VaultError};

use crate::{device::Device, ui};

type Opened = dyn Fn(Vault, bool, &mut Window, &mut App);

pub struct Gate {
    path: PathBuf,
    store: Rc<dyn Device>,
    opened: Rc<Opened>,
    /// Whether there is no vault yet.
    create: bool,
    password: Entity<InputState>,
    confirm: Entity<InputState>,
    remember: bool,
    busy: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl Gate {
    pub fn new(
        path: PathBuf,
        store: Rc<dyn Device>,
        opened: impl Fn(Vault, bool, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let confirm = cx.new(|cx| InputState::new(window, cx).masked(true));
        password.update(cx, |input, cx| input.focus(window, cx));
        let _subscriptions = [&password, &confirm]
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit(window, cx);
                    }
                })
            })
            .into();
        Self {
            create: !path.exists(),
            remember: store.recall().is_some(),
            path,
            store,
            opened: Rc::new(opened),
            password,
            confirm,
            busy: false,
            error: None,
            _subscriptions,
        }
    }

    /// Opens the vault without asking, if this device remembers it.
    pub fn try_remembered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.create {
            return;
        }
        let Some(key) = self.store.recall() else {
            return;
        };
        self.run(window, cx, move |path| {
            // An old key and a damaged file look the same here. Asking for the password is right
            // for the first, and tells the two apart.
            match Vault::open_with_key(&path, &key) {
                Err(VaultError::Damaged) => Ok(None),
                result => result.map(Some),
            }
        });
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let password = Secret::new(self.password.read(cx).value().to_string());
        if !self.create {
            self.run(window, cx, move |path| {
                Vault::open(&path, &password).map(Some)
            });
            return;
        }
        if password.expose().chars().count() < MIN_PASSWORD_CHARS {
            self.fail(VaultError::WeakPassword.to_string(), window, cx);
        } else if password.expose() != self.confirm.read(cx).value().as_str() {
            self.fail("The passwords do not match.", window, cx);
        } else {
            self.run(window, cx, move |path| {
                Vault::create(&path, &password).map(Some)
            });
        }
    }

    /// Runs away from the interface thread, because deriving a key is slow on purpose.
    /// `None` leaves the screen as it is, waiting for the password.
    fn run(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        open: impl FnOnce(PathBuf) -> Result<Option<Vault>, VaultError> + Send + 'static,
    ) {
        self.busy = true;
        self.error = None;
        cx.notify();
        let path = self.path.clone();
        let work = cx.background_executor().spawn(async move { open(path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Some(vault)) => {
                        let opened = this.opened.clone();
                        let remember = this.remember;
                        // Opening replaces this screen, which must not happen during its update.
                        window.defer(cx, move |window, cx| opened(vault, remember, window, cx));
                    }
                    Ok(None) => {}
                    Err(error) => this.fail(error.to_string(), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn fail(
        &mut self,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = Some(message.into());
        self.password
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }
}

impl Render for Gate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, action) = if self.create {
            ("Create your vault", "Create vault")
        } else {
            ("Unlock your vault", "Unlock")
        };
        let field = |id: &'static str, input| Input::new(input).id(id).disabled(self.busy);

        let form = div()
            .id("gate")
            .test_support()
            .aria_label(title)
            .v_flex()
            .w(px(340.))
            .gap_4()
            .child(ui::logo(px(44.)))
            .child(div().text_xl().font_semibold().child(title))
            .when(self.create, |form| {
                form.child(ui::hint(
                    "Your servers, passwords and keys are encrypted with this password. \
                     It cannot be recovered if you forget it.",
                    cx,
                ))
            })
            .child(ui::field(
                "gate-password",
                "Master password",
                field("gate-password", &self.password).aria_label("Master password"),
                None,
                cx,
            ))
            .when(self.create, |form| {
                form.child(ui::field(
                    "gate-confirm",
                    "Repeat password",
                    field("gate-confirm", &self.confirm).aria_label("Repeat password"),
                    None,
                    cx,
                ))
            })
            .child(
                Checkbox::new("gate-remember")
                    .label("Remember on this device")
                    .checked(self.remember)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.remember = *checked;
                        cx.notify();
                    })),
            )
            .children(
                self.error
                    .clone()
                    .map(|text| ui::error("gate-error", text, cx)),
            )
            .child(
                Button::new("gate-submit")
                    .primary()
                    .label(action)
                    .loading(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            );

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(form)
    }
}
