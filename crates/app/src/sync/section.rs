//! The Sync section of the settings.

use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, Render, Role, SharedString, Subscription,
    TestSupportExt, WeakEntity, Window,
    component::{
        Disableable, StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
};
use jiff::{Timestamp, tz::TimeZone};
use plainshell_vault::Secret;

use super::{
    SyncStatus,
    account::Computer,
    form::{Entries, Mode, SyncForm},
};
use crate::{
    settings_page::{card, section},
    ui,
    workspace::Workspace,
};

pub(crate) struct SyncSection {
    workspace: WeakEntity<Workspace>,
    /// While sync is off.
    form: Option<(Entity<SyncForm>, Subscription)>,
    /// To sign in again, or to delete the account.
    password: Entity<InputState>,
    deleting: bool,
    busy: bool,
    problem: Option<SharedString>,
    _enter: Subscription,
    _changes: Subscription,
}

impl SyncSection {
    pub fn new(
        workspace: &Entity<Workspace>,
        syncs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let _enter = cx.subscribe_in(&password, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit(window, cx);
            }
        });
        let _changes = cx.observe_in(workspace, window, |this, workspace, window, cx| {
            let syncs = workspace.read(cx).vault.link().is_some();
            this.show_form(!syncs, window, cx);
            cx.notify();
        });
        let mut this = Self {
            workspace: workspace.downgrade(),
            form: None,
            password,
            deleting: false,
            busy: false,
            problem: None,
            _enter,
            _changes,
        };
        this.show_form(!syncs, window, cx);
        this
    }

    fn show_form(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !show {
            self.form = None;
        } else if self.form.is_none() {
            let form = cx.new(|cx| SyncForm::new(&[Mode::Create, Mode::SignIn], window, cx));
            let events = cx.subscribe_in(&form, window, |this, form, entries, window, cx| {
                this.start(form.downgrade(), entries, window, cx);
            });
            self.form = Some((form, events));
        }
    }

    fn start(
        &mut self,
        form: WeakEntity<SyncForm>,
        entries: &Entries,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = entries.clone();
        let done = move |result, window: &mut Window, cx: &mut App| {
            if let Err(problem) = result {
                let _ = form.update(cx, |form, cx| form.fail(problem, window, cx));
            }
        };
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.start_sync(entries, done, window, cx);
        });
    }

    /// Sends the password, to sign in again or to delete the account.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let password = Secret::new(self.password.read(cx).value().to_string());
        let this = cx.weak_entity();
        let done = move |result: Result<(), SharedString>, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => this.ask_to_delete(false, window, cx),
                    Err(text) => {
                        this.problem = Some(text);
                        this.password
                            .update(cx, |input, cx| input.focus(window, cx));
                    }
                }
                cx.notify();
            });
        };
        let deleting = self.deleting;
        let _ = self.workspace.update(cx, |workspace, cx| {
            if deleting {
                workspace.delete_account(password, done, window, cx);
            } else {
                workspace.sign_in_again(password, done, window, cx);
            }
        });
    }

    /// Shows or hides the question for the password, without what was typed before.
    fn ask_to_delete(&mut self, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.deleting = ask;
        self.problem = None;
        self.password.update(cx, |input, cx| {
            input.set_value("", window, cx);
            if ask {
                input.focus(window, cx);
            }
        });
        cx.notify();
    }

    fn password_field(&self, cx: &Context<Self>) -> AnyElement {
        let (id, label) = ("sync-password", "Master password");
        let control = Input::new(&self.password)
            .id(id)
            .aria_label(label)
            .disabled(self.busy);
        ui::field(id, label, control, self.problem.as_ref(), cx)
    }

    fn turn_off(&self, cx: &Context<Self>) -> Button {
        Button::new("sync-off")
            .label("Turn off sync")
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, window, cx| {
                let _ = this
                    .workspace
                    .update(cx, |workspace, cx| workspace.turn_off_sync(window, cx));
            }))
    }

    fn row(&self, at: usize, computer: Computer, cx: &Context<Self>) -> AnyElement {
        let Computer { id, name, .. } = computer;
        let note = if computer.is_this {
            "this computer".into()
        } else {
            seen(computer.seen, Timestamp::now(), &TimeZone::system())
        };
        let button = (!computer.is_this).then(|| {
            let name = name.clone();
            Button::new(SharedString::from(format!("sync-sign-out-{at}")))
                .ghost()
                .label("Sign out")
                .accessibility_label(format!("Sign out {name}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let _ = this.workspace.update(cx, |workspace, cx| {
                        workspace.confirm(
                            format!("Sign out \u{201c}{name}\u{201d}?"),
                            "It keeps what it already has. If it was lost or stolen, also change \
                             your master password, and replace the keys and passwords on your \
                             servers.",
                            "Sign out",
                            move |workspace, window, cx| {
                                workspace.sign_out_computer(id, window, cx);
                            },
                            window,
                            cx,
                        );
                    });
                }))
        });
        div()
            .id(SharedString::from(format!("sync-computer-{at}")))
            .role(Role::ListItem)
            .test_support()
            .aria_label(format!("{name}, {note}"))
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(name))
                    .child(ui::hint(note, cx)),
            )
            .children(button)
            .into_any_element()
    }

    fn account(&self, workspace: &Workspace, cx: &Context<Self>) -> Option<AnyElement> {
        let link = workspace.vault.link()?;
        let running = workspace.is_syncing();
        let status = &workspace.sync.status;
        let signed_out = matches!(status, SyncStatus::SignedOut);
        let place = link.server.split_once("://").map_or("", |(_, place)| place);
        let title = format!("{} on {place}", link.account);
        let head = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .id("sync-link")
                            .role(Role::Label)
                            .test_support()
                            .aria_label(title.clone())
                            .truncate()
                            .font_medium()
                            .child(title),
                    )
                    .child(status_line(status, running, cx)),
            )
            .when(!signed_out, |head| {
                head.child(
                    Button::new("sync-now")
                        .label("Sync now")
                        .loading(running)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let _ = this
                                .workspace
                                .update(cx, |workspace, cx| workspace.sync(window, cx));
                        })),
                )
            });
        let account = div().v_flex().gap_4().child(head);
        if signed_out {
            let submit = Button::new("sync-again")
                .primary()
                .label("Sign in again")
                .loading(self.busy)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
            let actions = div().flex().gap_2().child(submit).child(self.turn_off(cx));
            let account = account.child(self.password_field(cx)).child(actions);
            return Some(account.into_any_element());
        }
        let computers = workspace.computers();
        let list = (!computers.is_empty()).then(|| {
            let rows = computers.into_iter().enumerate();
            div()
                .v_flex()
                .gap_3()
                .child(div().font_medium().child("Computers"))
                .children(rows.map(|(at, computer)| self.row(at, computer, cx)))
        });
        let account = account.children(list);
        let account = if self.deleting {
            let text = "This deletes the vault on the server and signs out every computer. Each \
                        one keeps its own vault.";
            let delete = Button::new("sync-delete-confirm")
                .danger()
                .label("Delete account")
                .loading(self.busy)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
            let cancel = Button::new("sync-cancel")
                .label("Cancel")
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.ask_to_delete(false, window, cx);
                }));
            account
                .child(ui::hint(text, cx))
                .child(self.password_field(cx))
                .child(div().flex().gap_2().child(delete).child(cancel))
        } else {
            let delete = Button::new("sync-delete")
                .label("Delete account")
                .on_click(cx.listener(|this, _, window, cx| this.ask_to_delete(true, window, cx)));
            account.child(div().flex().gap_2().child(self.turn_off(cx)).child(delete))
        };
        Some(account.into_any_element())
    }
}

fn status_line(status: &SyncStatus, running: bool, cx: &App) -> AnyElement {
    let (text, wrong): (SharedString, _) = match status {
        _ if running => ("Syncing\u{2026}".into(), false),
        SyncStatus::Waiting => ("Not synced yet".into(), false),
        SyncStatus::Done(time) => {
            let time = time.to_zoned_datetime(TimeZone::system());
            (
                format!("Synced at {}", time.strftime("%H:%M")).into(),
                false,
            )
        }
        SyncStatus::Failed(text) => (text.clone(), true),
        SyncStatus::SignedOut => ("This computer was signed out of sync.".into(), true),
        SyncStatus::NeedsUpdate => (
            "Another computer uses a newer version of the app. Update this one to go on syncing."
                .into(),
            true,
        ),
    };
    if wrong {
        return ui::error("sync-status", text, cx);
    }
    div()
        .id("sync-status")
        .role(Role::Status)
        .test_support()
        .aria_label(text.clone())
        .child(ui::hint(text, cx))
        .into_any_element()
}

/// When a computer was last there, as precisely as the server tells.
fn seen(seconds: u64, now: Timestamp, zone: &TimeZone) -> SharedString {
    let time = i64::try_from(seconds).ok();
    let Some(time) = time.and_then(|s| Timestamp::from_second(s).ok()) else {
        return "seen at an unknown time".into();
    };
    let day = time.to_zoned_datetime(zone.clone()).date();
    let today = now.to_zoned_datetime(zone.clone()).date();
    // Its clock may be ahead of this one.
    if day >= today {
        "seen today".into()
    } else if day.tomorrow().is_ok_and(|next| next == today) {
        "seen yesterday".into()
    } else {
        format!("seen on {day}").into()
    }
}

impl Render for SyncSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.form {
            Some((form, _)) => Some(form.clone().into_any_element()),
            None => self
                .workspace
                .upgrade()
                .and_then(|workspace| self.account(workspace.read(cx), cx)),
        };
        section("Sync", card(cx).children(content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_named() {
        let now: Timestamp = "2026-12-26T09:00:00Z".parse().unwrap();
        let shown = |time: &str| {
            let time: Timestamp = time.parse().unwrap();
            seen(time.as_second().unsigned_abs(), now, &TimeZone::UTC)
        };
        assert_eq!(shown("2026-12-26T00:00:01Z"), "seen today");
        assert_eq!(shown("2026-12-26T23:00:00Z"), "seen today");
        assert_eq!(shown("2026-12-25T23:59:59Z"), "seen yesterday");
        assert_eq!(shown("2026-12-01T12:00:00Z"), "seen on 2026-12-01");
        assert_eq!(
            seen(u64::MAX, now, &TimeZone::UTC),
            "seen at an unknown time"
        );
    }
}
