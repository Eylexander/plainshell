//! Turning sync on and off, and everything else that concerns the whole account.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::{App, AsyncWindowContext, Context, SharedString, WeakEntity, Window};
use plainshell_sync::{Error, Server, protocol::Device};
use plainshell_vault::{Account, Link, NewPassword, Outgoing, Secret, SyncError, VaultError};
use uuid::Uuid;

use super::{
    PATIENCE, SyncStatus, Trouble,
    form::{Entries, Mode, Problem, broken, create, sign_in, sign_out},
    network, on, round,
};
use crate::{
    background::{ask, in_background},
    workspace::{SettingsTab, Workspace},
};

/// What the server gave to a new computer.
enum Start {
    Created(Link, Outgoing),
    SignedIn(Account, Link),
}

/// One of the computers that use the account.
pub(crate) struct Computer {
    pub id: Uuid,
    pub name: SharedString,
    /// In seconds since 1970.
    pub seen: u64,
    pub is_this: bool,
}

impl Workspace {
    /// Creates an account for this vault, or joins one. `done` hears how it went.
    pub(crate) fn start_sync(
        &mut self,
        entries: Entries,
        done: impl FnOnce(Result<(), Problem>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // To the server, this computer stays the same one.
        let device = self
            .vault
            .link()
            .map_or_else(Uuid::new_v4, |link| link.device);
        let name = self.device.computer();
        let change = self.vault.password_change();
        let first = match entries.mode {
            Mode::Create => Some(self.vault.first_upload(device, &name)),
            Mode::SignIn => None,
        };
        let work = ask(move || match first {
            Some(first) => {
                let first = first.map_err(broken)?;
                let link = create(&entries, &change, &first, device)?;
                Ok(Start::Created(link, first))
            }
            None => {
                let (account, link) = sign_in(&entries, device)?;
                Ok(Start::SignedIn(account, link))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let start = work
                .await
                .unwrap_or_else(|| Err(broken(SyncError::Damaged)));
            let _ = this.update_in(cx, |this, window, cx| {
                let result = start.and_then(|start| this.started(start, &name, window, cx));
                done(result, window, cx);
            });
        })
        .detach();
    }

    fn started(
        &mut self,
        start: Start,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let remembered = self.is_remembered();
        let result = match start {
            Start::Created(link, first) => self.vault.start_sync(link, first),
            Start::SignedIn(account, link) => {
                let result = self.vault.join(account, link.clone(), name);
                if result.is_err() {
                    in_background::<()>(move |_| sign_out(&link));
                }
                result
            }
        };
        result.map_err(broken)?;
        self.keep_key(remembered, window, cx);
        self.sync.status = SyncStatus::Waiting;
        self.refresh_settings(cx);
        self.show_news(cx);
        self.sync(window, cx);
        Ok(())
    }

    /// With the password of the account, which another computer may have changed.
    pub(crate) fn sign_in_again(
        &mut self,
        password: Secret,
        done: impl FnOnce(Result<(), SharedString>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.vault.link() else {
            return;
        };
        let entries = Entries {
            mode: Mode::SignIn,
            server: link.server.clone(),
            account: link.account.clone(),
            invitation: String::new(),
            password,
        };
        let done = move |result: Result<(), Problem>, window: &mut Window, cx: &mut App| {
            done(result.map_err(|(_, text)| text), window, cx);
        };
        self.start_sync(entries, done, window, cx);
    }

    /// Keeps the vault, and forgets the account.
    pub(crate) fn turn_off_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.vault.link().cloned() else {
            return;
        };
        if let Err(error) = self.forget_account(cx) {
            window.push_notification(error.to_string(), cx);
            return;
        }
        in_background::<()>(move |_| sign_out(&link));
    }

    fn forget_account(&mut self, cx: &mut Context<Self>) -> Result<(), VaultError> {
        self.vault.stop_sync()?;
        self.sync.status = SyncStatus::Waiting;
        self.sync.devices.clear();
        self.refresh_settings(cx);
        Ok(())
    }

    /// Every computer keeps its own vault.
    pub(crate) fn delete_account(
        &mut self,
        password: Secret,
        done: impl FnOnce(Result<(), SharedString>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.vault.link().cloned() else {
            return;
        };
        let change = self.vault.password_change();
        let token = link.token.clone();
        let work = ask(move || {
            let proof = change.proof(&password).map_err(SyncError::from)?;
            let server = Server::new(&link.server)?;
            Ok(server.delete_account(link.token.expose(), proof.expose())?)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<(), Trouble> = work.await.unwrap_or(Err(Trouble::Gone));
            let _ = this.update_in(cx, |this, window, cx| {
                let result = result
                    .and_then(|()| this.is_for(token.expose()))
                    .and_then(|()| Ok(this.forget_account(cx).map_err(SyncError::from)?));
                done(result.map_err(|trouble| trouble.text()), window, cx);
            });
        })
        .detach();
    }

    /// The computers that use the account, this one first.
    pub(crate) fn computers(&self) -> Vec<Computer> {
        let Some(link) = self.vault.link() else {
            return vec![];
        };
        let names = self.vault.devices();
        let devices = self.sync.devices.iter();
        let mut computers: Vec<_> = devices
            .map(|device| Computer {
                id: device.id,
                name: match names.get(&device.id) {
                    Some(name) => name.clone().into(),
                    None => "Unknown computer".into(),
                },
                seen: device.seen,
                is_this: device.id == link.device,
            })
            .collect();
        computers.sort_by_key(|c| (!c.is_this, c.name.to_lowercase(), c.id));
        computers
    }

    /// Asks the server for the computers, to show them in the settings.
    pub(crate) fn load_computers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_server(
            Server::devices,
            |this, devices: Vec<Device>, _, cx| {
                this.sync.devices = devices;
                cx.notify();
            },
            // The status tells what is wrong with the connection.
            |_, _, _, _| (),
            window,
            cx,
        );
    }

    pub(crate) fn sign_out_computer(
        &mut self,
        device: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_server(
            move |server, token| server.sign_out(token, device),
            |this, (), window, cx| this.load_computers(window, cx),
            |_, error, window, cx| window.push_notification(error.to_string(), cx),
            window,
            cx,
        );
    }

    /// Asks the server, and does something with the answer if the account is still the same.
    fn with_server<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Server, &str) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        failed: impl FnOnce(&mut Self, Error, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.vault.link().cloned() else {
            return;
        };
        let token = link.token.clone();
        let work = ask(move || work(&Server::new(&link.server)?, link.token.expose()));
        cx.spawn_in(window, async move |this, cx| {
            let Some(answer) = work.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.is_for(token.expose()).is_err() {
                    return;
                }
                match answer {
                    Ok(answer) => then(this, answer, window, cx),
                    Err(error) => failed(this, error, window, cx),
                }
            });
        })
        .detach();
    }

    /// Changes the password here and, if the vault syncs, on the server.
    pub(crate) fn change_password(
        &mut self,
        new: Rc<NewPassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.vault.link().cloned() else {
            let result = self.apply(&new, window, cx);
            self.password_changed(result.map_err(|e| e.to_string().into()), window, cx);
            return;
        };
        if self.sync.running {
            self.sync.password = Some(new);
            return;
        }
        self.sync.running = true;
        cx.notify();
        let token = link.token.expose().to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let result = match Server::new(&link.server) {
                Ok(server) => send_password(&this, &server, &token, &new, cx).await,
                Err(error) => Err(error.into()),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                // By now the server has it. Without sync, the change still counts.
                let same = this.vault.link().is_none() || this.is_for(&token).is_ok();
                let result =
                    result.and_then(|sent| if same { Ok(sent) } else { Err(Trouble::Gone) });
                let (status, answer) = match result {
                    Ok(sent) => this.accept_password(&new, sent, window, cx),
                    Err(Trouble::Unsure(error)) => {
                        let text = Trouble::Unsure(String::new()).text();
                        (Err(Error::Connection(error).into()), Err(text))
                    }
                    Err(trouble) => {
                        let text = match &trouble {
                            Trouble::Server(Error::Connection(_)) => {
                                "The sync server could not be reached, so the password stays as \
                                 it was."
                                    .into()
                            }
                            trouble => trouble.text(),
                        };
                        (Err(trouble), Err(text))
                    }
                };
                this.password_changed(answer, window, cx);
                this.round_ended(&token, status, window, cx);
            });
        })
        .detach();
    }

    /// The server has the new password. Gives how the round went, and what the user hears.
    fn accept_password(
        &mut self,
        new: &NewPassword,
        sent: Outgoing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Result<(), Trouble>, Result<(), SharedString>) {
        if let Err(error) = self.apply(new, window, cx) {
            let text = format!(
                "{error} The sync server has the new password already. Sign in to sync again \
                 with it."
            );
            // The next round would find out too.
            return (Err(SyncError::WrongPassword.into()), Err(text.into()));
        }
        (self.vault.sent(sent).map_err(Into::into), Ok(()))
    }

    /// Protects the vault on this computer with a new password.
    fn apply(
        &mut self,
        new: &NewPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), VaultError> {
        let remembered = self.is_remembered();
        self.vault.apply(new)?;
        self.keep_key(remembered, window, cx);
        Ok(())
    }

    /// The vault has another key now. A device that remembers it needs the new one.
    fn keep_key(&self, remembered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if remembered && let Err(message) = self.device.store(self.vault.data_key()) {
            window.push_notification(message, cx);
        }
    }

    fn password_changed(
        &mut self,
        result: Result<(), SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_settings(cx);
        if let Some(SettingsTab { page, .. }) = &self.settings {
            page.update(cx, |page, cx| page.password_changed(result, window, cx));
        }
    }

    /// The settings show, among others, whether the vault syncs.
    fn refresh_settings(&self, cx: &mut Context<Self>) {
        if let Some(SettingsTab { page, .. }) = &self.settings {
            let (change, remembered) = (self.vault.password_change(), self.is_remembered());
            page.update(cx, |page, cx| page.refresh(change, remembered, cx));
        }
        cx.notify();
    }
}

/// Gets everything first, so that nothing is missing in what is encrypted for the new password.
async fn send_password(
    this: &WeakEntity<Workspace>,
    server: &Server,
    token: &str,
    new: &Rc<NewPassword>,
    cx: &mut AsyncWindowContext,
) -> Result<Outgoing, Trouble> {
    for _ in 0..PATIENCE {
        round(this, server, token, cx).await?;
        let sent = on(this, token, cx, |this, _| {
            Ok(this.vault.outgoing_for(new)?)
        })?;
        let proofs = [new.old_proof(), new.new_proof()];
        let [old, new] = proofs.map(|proof| Secret::new(proof.expose().into()));
        let (sent, result) = network(server, token, move |server, token| {
            let after = sent.after.unwrap_or_default();
            let (old, new) = (old.expose(), new.expose());
            let result = server.change_password(token, old, new, after, sent.version, &sent.data);
            Ok((sent, result))
        })
        .await?;
        match result {
            Err(Error::Conflict) => {}
            Err(Error::Connection(error)) => return Err(Trouble::Unsure(error)),
            result => return Ok(result.map(|()| sent)?),
        }
    }
    Err(Error::Conflict.into())
}

/// Shown where the user asked for something.
impl Trouble {
    pub(super) fn text(&self) -> SharedString {
        match self {
            Self::Gone => "Something else changed at the same time. Try again.".into(),
            Self::Unsure(_) => "The sync server did not answer in time. If sync asks you to sign \
                                in again, use the new password."
                .into(),
            Self::Server(error) => error.to_string().into(),
            Self::Vault(error) => error.to_string().into(),
        }
    }
}
