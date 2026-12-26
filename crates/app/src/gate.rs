//! Creating a vault on first run or getting it from an account, and unlocking it afterwards.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, Render, ScrollHandle, SharedString,
    Subscription, TestSupportExt, Window,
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
use plainshell_vault::{MIN_PASSWORD_CHARS, Secret, SyncError, Vault, VaultError};
use uuid::Uuid;

use crate::{
    background::ask,
    device::Device,
    sync::form::{Entries, Mode, SyncForm, broken, sign_in, sign_out},
    ui,
};

type Opened = dyn Fn(Vault, bool, &mut Window, &mut App);

pub struct Gate {
    path: PathBuf,
    store: Rc<dyn Device>,
    opened: Rc<Opened>,
    /// Whether there is no vault yet.
    create: bool,
    password: Entity<InputState>,
    confirm: Entity<InputState>,
    /// Instead of the rest, for someone who has an account.
    sync: Option<(Entity<SyncForm>, Subscription)>,
    remember: bool,
    busy: bool,
    error: Option<SharedString>,
    scroll: ScrollHandle,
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
            sync: None,
            busy: false,
            error: None,
            scroll: ScrollHandle::new(),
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
                    Ok(Some(vault)) => this.open(vault, window, cx),
                    Ok(None) => {}
                    Err(error) => this.fail(error.to_string(), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open(&self, vault: Vault, window: &mut Window, cx: &mut Context<Self>) {
        let (opened, remember) = (self.opened.clone(), self.remember);
        // Opening replaces this screen, which must not happen during its update.
        window.defer(cx, move |window, cx| opened(vault, remember, window, cx));
    }

    fn show_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| SyncForm::new(&[Mode::SignIn], window, cx));
        form.update(cx, |form, cx| {
            form.remember = Some(self.remember);
            form.focus(window, cx);
        });
        let events = cx.subscribe_in(&form, window, |this, form, entries, window, cx| {
            this.sign_in(form.clone(), entries.clone(), window, cx);
        });
        self.sync = Some((form, events));
        cx.notify();
    }

    fn hide_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync = None;
        self.password
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Creates the vault with what is in the account.
    fn sign_in(
        &mut self,
        form: Entity<SyncForm>,
        entries: Entries,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        cx.notify();
        let (path, name) = (self.path.clone(), self.store.computer());
        let work = ask(move || {
            let (account, link) = sign_in(&entries, Uuid::new_v4())?;
            Vault::create_from(&path, account, link.clone(), &name).map_err(|error| {
                sign_out(&link);
                broken(error)
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work
                .await
                .unwrap_or_else(|| Err(broken(SyncError::Damaged)));
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(vault) => {
                        this.remember = form.read(cx).remember.unwrap_or_default();
                        this.open(vault, window, cx);
                    }
                    Err(problem) => {
                        form.update(cx, |form, cx| form.fail(problem, window, cx));
                    }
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

impl Gate {
    /// The way from creating a vault to signing in, or back.
    fn other_way(
        &self,
        id: &'static str,
        label: &'static str,
        go: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .label(label)
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, window, cx| go(this, window, cx)))
    }

    fn sync_form(&self, form: &Entity<SyncForm>, cx: &Context<Self>) -> AnyElement {
        let title = "Sign in to sync";
        div()
            .id("gate")
            .test_support()
            .aria_label(title)
            .v_flex()
            .w(px(340.))
            .gap_4()
            .child(div().text_xl().font_semibold().child(title))
            .child(form.clone())
            .child(self.other_way(
                "gate-create",
                "Create a new vault instead",
                Self::hide_sync,
                cx,
            ))
            .into_any_element()
    }

    fn password_form(&self, cx: &Context<Self>) -> AnyElement {
        let (title, action) = if self.create {
            ("Create your vault", "Create vault")
        } else {
            ("Unlock your vault", "Unlock")
        };
        let field = |id: &'static str, input| Input::new(input).id(id).disabled(self.busy);

        div()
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
            )
            .when(self.create, |form| {
                form.child(self.other_way(
                    "gate-sync",
                    "Sign in to sync instead",
                    Self::show_sync,
                    cx,
                ))
            })
            .into_any_element()
    }
}

impl Render for Gate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = match &self.sync {
            Some((form, _)) => self.sync_form(form, cx),
            None => self.password_form(cx),
        };
        // Long messages may need more than the smallest window has.
        div()
            .id("page")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .min_h_full()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(form),
            )
    }
}
