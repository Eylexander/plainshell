//! The form that signs in to an account or creates one, and what happens with its entries.

use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, IntoElement, Render, SharedString, Subscription,
    Window,
    component::{
        Disableable, StyledExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
    },
    div,
    prelude::*,
};
use plainshell_sync::{Error, Server};
use plainshell_vault::{
    Account, Link, Outgoing, PasswordChange, Secret, SignIn, SyncError, VaultError,
};
use uuid::Uuid;

use crate::ui;

/// The address that the form starts with. Set it once the main server is open to everyone.
pub(crate) const MAIN_SERVER: Option<&str> = None;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Create,
    SignIn,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Server,
    Account,
    Invitation,
    Password,
}

pub(crate) type Problem = (Field, SharedString);

#[derive(Clone)]
pub(crate) struct Entries {
    pub mode: Mode,
    pub server: String,
    pub account: String,
    pub invitation: String,
    pub password: Secret,
}

/// Only asks and shows problems. Whoever has the vault does the work, and calls `fail` or
/// replaces it.
pub(crate) struct SyncForm {
    modes: &'static [Mode],
    mode: Mode,
    server: Entity<InputState>,
    account: Entity<InputState>,
    invitation: Entity<InputState>,
    password: Entity<InputState>,
    /// Whether to open the vault without its password from now on. Only asked at the first start.
    pub remember: Option<bool>,
    busy: bool,
    problem: Option<Problem>,
    _enter: [Subscription; 4],
}

impl EventEmitter<Entries> for SyncForm {}

impl SyncForm {
    /// Starts with the first of the modes.
    pub fn new(modes: &'static [Mode], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let server = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("sync.example.com")
                .default_value(MAIN_SERVER.unwrap_or_default())
        });
        let account = cx.new(|cx| InputState::new(window, cx));
        let invitation =
            cx.new(|cx| InputState::new(window, cx).placeholder("If the server asks for one"));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let _enter = [&server, &account, &invitation, &password].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit(cx);
                }
            })
        });
        Self {
            modes,
            mode: modes[0],
            server,
            account,
            invitation,
            password,
            remember: None,
            busy: false,
            problem: None,
            _enter,
        }
    }

    /// Puts the keyboard in the first field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.server.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn fail(&mut self, problem: Problem, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        let input = match problem.0 {
            Field::Server => &self.server,
            Field::Account => &self.account,
            Field::Invitation => &self.invitation,
            Field::Password => &self.password,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
        self.problem = Some(problem);
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        let read = |input: &Entity<InputState>| input.read(cx).value().to_string();
        cx.emit(Entries {
            mode: self.mode,
            server: read(&self.server),
            account: read(&self.account),
            invitation: read(&self.invitation),
            password: Secret::new(read(&self.password)),
        });
        cx.notify();
    }

    fn input(
        &self,
        id: &'static str,
        label: &'static str,
        state: &Entity<InputState>,
        field: Field,
        cx: &Context<Self>,
    ) -> AnyElement {
        let problem = self.problem.as_ref().filter(|(at, _)| *at == field);
        let control = Input::new(state)
            .id(id)
            .aria_label(label)
            .disabled(self.busy);
        ui::field(id, label, control, problem.map(|(_, text)| text), cx)
    }
}

impl Render for SyncForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let modes = (self.modes.len() > 1).then(|| {
            let radios = self.modes.iter().map(|mode| match mode {
                Mode::Create => Radio::new("sync-mode-create").label("Create an account"),
                Mode::SignIn => Radio::new("sync-mode-sign-in").label("Sign in"),
            });
            RadioGroup::horizontal("sync-mode")
                .children(radios)
                .selected_index(self.modes.iter().position(|mode| *mode == self.mode))
                .disabled(self.busy)
                .on_change(cx.listener(|this, at: &usize, _, cx| {
                    this.mode = this.modes[*at];
                    this.problem = None;
                    cx.notify();
                }))
        });
        let creates = self.mode == Mode::Create;
        // At the first start, when there is no vault yet.
        let only = self.modes.len() == 1;
        let hint = match self.mode {
            Mode::Create => "The server stores your vault encrypted and cannot read it.",
            Mode::SignIn if only => "The server never sees your password.",
            Mode::SignIn => {
                "This vault and the one in your account are put together. From then on, the \
                 account's master password opens the vault on this computer."
            }
        };
        let submit = Button::new("sync-submit")
            .primary()
            .label(if only { "Sign in" } else { "Turn on sync" })
            .loading(self.busy)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        div()
            .v_flex()
            .gap_4()
            .children(modes)
            .child(self.input(
                "sync-server",
                "Server address",
                &self.server,
                Field::Server,
                cx,
            ))
            .child(self.input(
                "sync-account",
                "Account name",
                &self.account,
                Field::Account,
                cx,
            ))
            .when(creates, |form| {
                form.child(self.input(
                    "sync-invitation",
                    "Invitation code",
                    &self.invitation,
                    Field::Invitation,
                    cx,
                ))
            })
            .child(self.input(
                "sync-password",
                "Master password",
                &self.password,
                Field::Password,
                cx,
            ))
            .child(ui::hint(hint, cx))
            .children(self.remember.map(|remember| {
                Checkbox::new("gate-remember")
                    .label("Remember on this device")
                    .checked(remember)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.remember = Some(*checked);
                        cx.notify();
                    }))
            }))
            .child(if only {
                submit.into_any_element()
            } else {
                div().flex().child(submit).into_any_element()
            })
    }
}

/// Gets the vault of an account. Blocks, so it runs in the background.
pub(crate) fn sign_in(entries: &Entries, device: Uuid) -> Result<(Account, Link), Problem> {
    let server = Server::new(&entries.server).map_err(refused)?;
    let start = server.start(&entries.account).map_err(refused)?;
    let prepared = SignIn::prepare(&start, &entries.password).map_err(broken)?;
    let proof = prepared.proof();
    let answer = server.sign_in(&entries.account, proof.expose(), device);
    let answer = answer.map_err(refused)?;
    let link = link(&server, entries, device, answer.token);
    let account = prepared.open(&answer.data).map_err(|error| {
        sign_out(&link);
        broken(error)
    })?;
    Ok((account, link))
}

/// For a computer that does not sync after all. Without a connection, the server keeps a token
/// that nobody has any more. Blocks, so it runs in the background.
pub(crate) fn sign_out(link: &Link) {
    if let Ok(server) = Server::new(&link.server) {
        let _ = server.sign_out(link.token.expose(), link.device);
    }
}

/// Creates an account with `first`, the vault as it is now. Blocks, so it runs in the background.
pub(crate) fn create(
    entries: &Entries,
    change: &PasswordChange,
    first: &Outgoing,
    device: Uuid,
) -> Result<Link, Problem> {
    let server = Server::new(&entries.server).map_err(refused)?;
    let proof = change
        .proof(&entries.password)
        .map_err(|error| match error {
            error @ VaultError::ShortForSync => {
                (Field::Password, format!("{error} Change it first.").into())
            }
            error => broken(error.into()),
        })?;
    let code = entries.invitation.trim();
    let code = (!code.is_empty()).then_some(code);
    let (account, proof) = (&entries.account, proof.expose());
    let token = server.create(account, proof, device, code, first.version, &first.data);
    Ok(link(&server, entries, device, token.map_err(refused)?))
}

fn link(server: &Server, entries: &Entries, device: Uuid, token: String) -> Link {
    Link {
        server: server.address().into(),
        // The way the server writes it.
        account: entries.account.trim().to_ascii_lowercase(),
        device,
        token: Secret::new(token),
    }
}

/// Where an answer of the server belongs.
fn refused(error: Error) -> Problem {
    let field = match error {
        Error::Name | Error::NameTaken => Field::Account,
        Error::NotInvited | Error::SignUpClosed => Field::Invitation,
        Error::WrongSignIn | Error::TooManyTries => Field::Password,
        Error::Address
        | Error::Insecure
        | Error::Connection(_)
        | Error::NotASyncServer
        | Error::SignedOut
        | Error::Conflict
        | Error::TooLarge
        | Error::Answer(_) => Field::Server,
    };
    (field, error.to_string().into())
}

pub(crate) fn broken(error: SyncError) -> Problem {
    let field = match error {
        SyncError::WrongPassword | SyncError::Vault(_) => Field::Password,
        SyncError::WeakServer | SyncError::Damaged | SyncError::NewerVersion => Field::Server,
    };
    (field, error.to_string().into())
}
