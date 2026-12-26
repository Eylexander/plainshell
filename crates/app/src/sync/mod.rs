//! Keeps the vault the same as on the user's other computers. Only the network runs in the
//! background; the vault stays with the window that has it open.

mod account;
pub(crate) mod form;
mod section;

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::component::WindowExt;
use gpui_kit::{AsyncWindowContext, Context, SharedString, WeakEntity, Window};
use jiff::Timestamp;
use plainshell_sync::{Error, Server, protocol::Device};
use plainshell_vault::{Contents, NewPassword, SyncError, VaultError};

use crate::{
    background::ask,
    workspace::{Page, Workspace},
};

pub(crate) use section::SyncSection;

/// How often to look for changes on other computers.
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// How long to leave it alone after a look, however often the user comes back to the window.
const REST: Duration = Duration::from_secs(10);
/// How often others may be faster before this one gives up until the next time.
const PATIENCE: usize = 5;

#[derive(Default)]
pub(crate) struct Sync {
    pub status: SyncStatus,
    running: bool,
    /// When the last round ended that worked.
    worked: Option<Instant>,
    /// Something changed during the round.
    again: bool,
    /// Waits for the round to end.
    password: Option<Rc<NewPassword>>,
    /// The computers that the server knew last.
    devices: Vec<Device>,
}

/// How the last round went.
#[derive(Clone, Debug, Default)]
pub(crate) enum SyncStatus {
    /// There was none yet.
    #[default]
    Waiting,
    Done(Timestamp),
    Failed(SharedString),
    /// By another computer, or because the password changed there.
    SignedOut,
    /// Another computer uses a newer app.
    NeedsUpdate,
}

/// Why a round ended early.
enum Trouble {
    /// The vault was locked, or belongs to another account by now.
    Gone,
    /// The connection broke while the password changed, so the server has the old or the new one.
    Unsure(String),
    Server(Error),
    Vault(SyncError),
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        Self::Server(error)
    }
}

impl From<SyncError> for Trouble {
    fn from(error: SyncError) -> Self {
        Self::Vault(error)
    }
}

impl SyncStatus {
    /// Whether another round makes no sense before the user has done something.
    fn is_final(&self) -> bool {
        matches!(self, Self::SignedOut | Self::NeedsUpdate)
    }
}

impl Workspace {
    /// Changes the vault and saves it, here and for the other computers.
    pub(crate) fn change<R>(
        &mut self,
        change: impl FnOnce(&mut Contents) -> R,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<R, VaultError> {
        let result = self.vault.update(change)?;
        self.sync_if_useful(window, cx);
        Ok(result)
    }

    /// Syncs now, every few minutes, and when the user comes back to the window, as long as the
    /// vault is open.
    pub(crate) fn sync_regularly(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            while this.update_in(cx, Self::sync_if_useful).is_ok() {
                cx.background_executor().timer(PAUSE).await;
            }
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            let now = cx.background_executor().now();
            let rests = this.sync.worked.is_some_and(|at| now - at < REST);
            if window.is_window_active() && !this.sync.running && !rests {
                this.sync_if_useful(window, cx);
            }
        })
        .detach();
    }

    fn sync_if_useful(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sync.status.is_final() {
            self.sync(window, cx);
        }
    }

    /// Gets what is new, and sends what the server does not have.
    pub(crate) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.vault.link() else {
            return;
        };
        if self.sync.running {
            self.sync.again = true;
            return;
        }
        let (address, token) = (link.server.clone(), link.token.expose().to_owned());
        self.sync.running = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match Server::new(&address) {
                Ok(server) => round(&this, &server, &token, cx).await,
                Err(error) => Err(error.into()),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.round_ended(&token, result, window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn is_syncing(&self) -> bool {
        self.sync.running
    }

    fn round_ended(
        &mut self,
        token: &str,
        result: Result<(), Trouble>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync.running = false;
        cx.notify();
        let again = std::mem::take(&mut self.sync.again);
        // Signing out also ends rounds, but then nobody wants to hear about it.
        let result = self.is_for(token).and(result);
        self.sync.status = match result {
            Ok(()) => SyncStatus::Done(Timestamp::now()),
            Err(Trouble::Gone) => SyncStatus::Waiting,
            Err(Trouble::Server(Error::SignedOut) | Trouble::Vault(SyncError::WrongPassword)) => {
                let text = "This computer was signed out of sync. Sign in again in the settings.";
                window.push_notification(text, cx);
                SyncStatus::SignedOut
            }
            Err(Trouble::Vault(error @ SyncError::NewerVersion)) => {
                window.push_notification(error.to_string(), cx);
                SyncStatus::NeedsUpdate
            }
            Err(Trouble::Unsure(error)) => {
                SyncStatus::Failed(Error::Connection(error).to_string().into())
            }
            Err(Trouble::Server(error)) => SyncStatus::Failed(error.to_string().into()),
            Err(Trouble::Vault(error)) => SyncStatus::Failed(error.to_string().into()),
        };
        if matches!(self.sync.status, SyncStatus::Done(_)) {
            self.sync.worked = Some(cx.background_executor().now());
            if matches!(self.page, Page::Settings { .. }) {
                self.load_computers(window, cx);
            }
        }
        if let Some(new) = self.sync.password.take() {
            self.change_password(new, window, cx);
        } else if again {
            self.sync_if_useful(window, cx);
        }
    }

    /// Whether this is still the vault that a round with this token is for.
    fn is_for(&self, token: &str) -> Result<(), Trouble> {
        let link = self.vault.link().ok_or(Trouble::Gone)?;
        if link.token.expose() == token {
            Ok(())
        } else {
            Err(Trouble::Gone)
        }
    }

    /// Something from another computer is in the vault now. Forms that are open stay as they are.
    fn show_news(&mut self, cx: &mut Context<Self>) {
        if let Page::Keys { page, .. } = &self.page {
            let keys = &self.vault.contents().keys;
            page.update(cx, |page, cx| page.refresh(keys, cx));
        }
        cx.notify();
    }
}

async fn round(
    this: &WeakEntity<Workspace>,
    server: &Server,
    token: &str,
    cx: &mut AsyncWindowContext,
) -> Result<(), Trouble> {
    let mut conflicts = 0;
    loop {
        let have = on(this, token, cx, |this, _| Ok(this.vault.version()))?;
        let have = have.ok_or(Trouble::Gone)?;
        let news = network(server, token, move |server, token| server.get(token, have)).await?;
        let mut sent = on(this, token, cx, |this, cx| {
            if let Some(data) = news
                && this.vault.receive(&data)?
            {
                this.show_news(cx);
            }
            Ok(this.vault.outgoing()?)
        })?;
        // As long as nobody else is faster, there is nothing new to get in between.
        loop {
            let Some(outgoing) = sent else {
                return Ok(());
            };
            let (outgoing, result) = network(server, token, move |server, token| {
                let after = outgoing.after.unwrap_or_default();
                let result = server.put(token, after, outgoing.version, &outgoing.data);
                Ok((outgoing, result))
            })
            .await?;
            match result {
                Err(Error::Conflict) if conflicts < PATIENCE => {
                    conflicts += 1;
                    break;
                }
                result => result?,
            }
            sent = on(this, token, cx, |this, _| {
                this.vault.sent(outgoing)?;
                Ok(this.vault.outgoing()?)
            })?;
        }
    }
}

/// Does something with the vault, if it is still there.
fn on<T>(
    this: &WeakEntity<Workspace>,
    token: &str,
    cx: &mut AsyncWindowContext,
    work: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> Result<T, Trouble>,
) -> Result<T, Trouble> {
    this.update(cx, |this, cx| {
        this.is_for(token)?;
        work(this, cx)
    })
    .unwrap_or(Err(Trouble::Gone))
}

/// Asks the server in the background.
async fn network<T: Send + 'static>(
    server: &Server,
    token: &str,
    work: impl FnOnce(&Server, &str) -> Result<T, Error> + Send + 'static,
) -> Result<T, Trouble> {
    let (server, token) = (server.clone(), token.to_owned());
    let answer = ask(move || work(&server, &token)).await;
    Ok(answer.ok_or(Trouble::Gone)??)
}
