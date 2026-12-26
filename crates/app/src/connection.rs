//! What every connection shows besides its contents: questions, identity checks and failures.

use async_channel::Receiver;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, IntoElement, Role, SharedString,
    Subscription, TestSupportExt, Window,
    base::Placement,
    component::{
        ActiveTheme, Disableable, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
    },
    div,
    prelude::*,
    px,
};
use plainshell_ssh::{Error, Event, Identity, Reply, Target};
use plainshell_vault::KnownServer;

use crate::{
    NAME,
    ask::{Answered, AskForm, card, identity},
    theme, ui,
};

/// What a tab asks of the window around it.
#[derive(Clone)]
pub enum SessionEvent {
    /// The user accepted this server's identity.
    Trust(KnownServer),
    /// Answered by connecting again, using what is saved by now.
    Reconnect,
    Edit,
    OpenFiles,
    OpenTerminal,
    /// Another terminal next to this one.
    Split(Placement),
    /// Move to another tab: 1 for the next one, -1 for the one before.
    Step(isize),
    Focused,
    Close,
    Closed,
    /// The connection started, ended or changed, or its tab has something else to show.
    Changed,
    /// A program wants to be noticed.
    Bell,
}

pub enum ConnectionEvent {
    Session(SessionEvent),
    /// There is a new state. Says whether the keyboard was in this tab.
    Entered {
        focused: bool,
    },
    /// The user does not want it to connect again by itself.
    StopTrying,
}

pub enum State {
    Connecting,
    UnknownServer {
        identity: Identity,
        accept: Option<Reply<bool>>,
    },
    Ask {
        form: Entity<AskForm>,
        _answered: Subscription,
    },
    Live,
    Ended(Result<(), Error>),
}

pub struct Connection {
    pub name: SharedString,
    /// The address and port in use, which can differ from what is saved by now.
    server: (String, u16),
    state: State,
    /// Whether there is something worth keeping in view.
    was_live: bool,
    /// Whether it connects again by itself until that works.
    pub retrying: bool,
    /// Whether the tab shows other connections too.
    inside_tab: bool,
    /// The whole tab.
    pub whole: FocusHandle,
}

impl EventEmitter<ConnectionEvent> for Connection {}

impl Connection {
    pub fn new(name: impl Into<SharedString>, target: &Target, cx: &mut Context<Self>) -> Self {
        Self {
            name: name.into(),
            server: (target.address.clone(), target.port),
            state: State::Connecting,
            was_live: false,
            retrying: false,
            inside_tab: false,
            whole: cx.focus_handle(),
        }
    }

    /// For a tab with several connections. Closing one of them then only means giving it up.
    pub fn inside_tab(mut self) -> Self {
        self.inside_tab = true;
        self
    }

    /// Whether closing this would end a connection.
    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Ended(_))
    }

    pub fn is_live(&self) -> bool {
        matches!(self.state, State::Live)
    }

    /// Whether there has been something worth keeping in view.
    pub fn was_live(&self) -> bool {
        self.was_live
    }

    pub fn needs_answer(&self) -> bool {
        matches!(self.state, State::UnknownServer { .. } | State::Ask { .. })
    }

    /// How the connection ended, if it has.
    pub fn result(&self) -> Option<&Result<(), Error>> {
        match &self.state {
            State::Ended(result) => Some(result),
            _ => None,
        }
    }

    /// The connection was ended from this side, which it does not report itself.
    pub fn cancelled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() {
            self.enter(State::Ended(Err(Error::Cancelled)), window, cx);
        }
    }

    /// Goes back to the start, once the last connection has ended.
    pub fn begin(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        self.server = (target.address.clone(), target.port);
        self.enter(State::Connecting, window, cx);
    }

    /// Shows what happens until the connection ends.
    pub fn follow(&self, events: Receiver<Event>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let seen = this.update_in(cx, |this, window, cx| this.happened(event, window, cx));
                if seen.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn happened(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let state = match event {
            Event::UnknownServer { identity, accept } => State::UnknownServer {
                identity,
                accept: Some(accept),
            },
            Event::Ask {
                text,
                prompts,
                answer,
            } => {
                let form = cx.new(|cx| AskForm::new(text, prompts, answer, window, cx));
                let _answered =
                    cx.subscribe_in(&form, window, |this, _, _: &Answered, window, cx| {
                        this.enter(State::Connecting, window, cx);
                    });
                State::Ask { form, _answered }
            }
            Event::Connected => {
                self.was_live = true;
                State::Live
            }
            Event::Ended(result) => State::Ended(result),
        };
        self.enter(state, window, cx);
    }

    fn enter(&mut self, state: State, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.whole.contains_focused(window, cx);
        self.state = state;
        cx.emit(ConnectionEvent::Entered { focused });
        cx.notify();
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::UnknownServer { identity, accept } = &mut self.state else {
            return;
        };
        let (identity, accept) = (identity.clone(), accept.take());
        self.trust(identity, cx);
        if let Some(accept) = accept {
            accept.send(true);
        }
        self.enter(State::Connecting, window, cx);
    }

    fn trust(&self, identity: Identity, cx: &mut Context<Self>) {
        let (address, port) = self.server.clone();
        cx.emit(ConnectionEvent::Session(SessionEvent::Trust(KnownServer {
            address,
            port,
            algorithm: identity.algorithm,
            fingerprint: identity.fingerprint,
        })));
    }

    fn ask_to_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::Ended(Err(Error::ServerChanged { offered, .. })) = &self.state else {
            return;
        };
        let offered = offered.clone();
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, offered) = (this.clone(), offered.clone());
            alert
                .title("Trust the new identity?")
                .description(
                    "Only do this if you know why it changed, for example because the server \
                     was reinstalled.",
                )
                .confirm()
                .ok_text("Trust and connect")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.trust(offered.clone(), cx);
                        cx.emit(ConnectionEvent::Session(SessionEvent::Reconnect));
                    });
                    true
                })
        });
    }

    /// The field to type in, if a question is waiting.
    pub fn field(&self, cx: &App) -> Option<FocusHandle> {
        match &self.state {
            State::Ask { form, .. } => form.read(cx).first(cx),
            _ => None,
        }
    }

    /// Sums up the state.
    pub fn mark(&self) -> Mark {
        match self.state {
            State::Live => Mark::Live,
            State::Connecting => Mark::Busy,
            State::UnknownServer { .. } | State::Ask { .. } => Mark::Asks,
            State::Ended(Ok(())) => Mark::Ended,
            State::Ended(Err(_)) => Mark::Failed,
        }
    }

    fn button(
        id: &'static str,
        label: &'static str,
        event: SessionEvent,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .label(label)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ConnectionEvent::Session(event.clone()));
            }))
    }

    fn close_button(label: &'static str, cx: &Context<Self>) -> Button {
        Self::button("session-close", label, SessionEvent::Close, cx).ghost()
    }

    fn reconnect_button(label: &'static str, cx: &Context<Self>) -> Button {
        Self::button("reconnect", label, SessionEvent::Reconnect, cx).primary()
    }

    /// Whether the contents are hidden because there is something else to deal with.
    pub fn is_covered(&self) -> bool {
        match &self.state {
            State::Live => false,
            State::Connecting | State::Ended(_) => !self.was_live || self.server_changed(),
            State::UnknownServer { .. } | State::Ask { .. } => true,
        }
    }

    /// What covers the contents, if anything does.
    pub fn cover(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.is_covered() {
            return None;
        }
        let name = &self.name;
        Some(match &self.state {
            State::Live => return None,
            State::Connecting => card(
                format!("Connecting to {name}\u{2026}"),
                ui::hint(format!("{}, port {}", self.server.0, self.server.1), cx),
                [Self::close_button("Cancel", cx)],
                cx,
            ),
            State::UnknownServer {
                identity: shown, ..
            } => card(
                format!("First connection to {name}"),
                div()
                    .v_flex()
                    .gap_4()
                    .child(div().text_sm().child(format!(
                        "Is this the right server? Compare this fingerprint with one from \
                         whoever runs it. {NAME} remembers it and warns you if it changes.",
                    )))
                    .child(identity("server-fingerprint", "Fingerprint", shown, cx)),
                [
                    Button::new("server-accept")
                        .primary()
                        .label("Trust and connect")
                        .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    Self::close_button("Cancel", cx),
                ],
                cx,
            ),
            State::Ask { form, .. } => card(
                format!("Sign in to {name}"),
                form.clone(),
                [Self::close_button("Cancel", cx)],
                cx,
            ),
            State::Ended(Err(Error::ServerChanged { saved, offered })) => card(
                format!("{name} has a different identity"),
                div()
                    .id("server-changed")
                    .role(Role::Alert)
                    .test_support()
                    .aria_label("The server's identity has changed. The connection was blocked.")
                    .v_flex()
                    .gap_4()
                    .child(div().text_sm().child(
                        "The connection was blocked and nothing was sent. The server may have \
                         been reinstalled, or someone may be pretending to be it. Ask whoever \
                         runs the server before going on.",
                    ))
                    .child(identity("saved-fingerprint", "Expected", saved, cx))
                    .child(identity("offered-fingerprint", "Received", offered, cx)),
                [
                    (!self.inside_tab).then(|| Self::close_button("Close", cx).primary()),
                    Some(
                        Button::new("server-replace")
                            .ghost()
                            .label("Trust the new identity\u{2026}")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.ask_to_replace(window, cx)),
                            ),
                    ),
                ]
                .into_iter()
                .flatten(),
                cx,
            ),
            State::Ended(result) => card(
                match result {
                    Err(Error::NoCommand) => format!("The command did not run on {name}"),
                    _ => format!("Could not connect to {name}"),
                },
                reason(result, cx),
                [
                    Some(Self::reconnect_button("Try again", cx)),
                    Some(Self::button(
                        "session-edit",
                        "Edit host",
                        SessionEvent::Edit,
                        cx,
                    )),
                    (!self.inside_tab).then(|| Self::close_button("Close", cx)),
                ]
                .into_iter()
                .flatten(),
                cx,
            ),
        })
    }

    fn server_changed(&self) -> bool {
        matches!(self.state, State::Ended(Err(Error::ServerChanged { .. })))
    }

    /// Sits below the contents of a connection that has ended.
    pub fn bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.was_live || self.server_changed() {
            return None;
        }
        let (text, busy) = match &self.state {
            State::Ended(result) => (reason(result, cx), false),
            State::Connecting => (ui::hint("Connecting\u{2026}", cx), true),
            _ => return None,
        };
        let buttons = div()
            .flex()
            .flex_none()
            .gap_2()
            .when(self.retrying, |row| {
                row.child(
                    Button::new("stop-trying")
                        .small()
                        .label("Stop trying")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectionEvent::StopTrying))),
                )
            })
            .child(
                Self::reconnect_button("Reconnect", cx)
                    .small()
                    .disabled(busy),
            )
            .child(Self::close_button("Close", cx).small());
        let bar = div()
            .flex()
            .flex_none()
            // In a narrow pane, the buttons go below the text.
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            // As round as the pane it is at the bottom of.
            .rounded_b(ui::PANE_RADIUS - px(1.))
            .bg(cx.theme().background)
            .child(div().flex_1().min_w(px(160.)).child(text))
            .child(buttons);
        Some(bar.into_any_element())
    }
}

/// The state of a tab, shown as the cursor from the app's icon.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Live,
    Busy,
    Asks,
    Done,
    Failed,
    Ended,
}

impl Mark {
    pub fn words(self) -> &'static str {
        match self {
            Self::Live => "connected",
            Self::Busy => "in progress",
            Self::Asks => "needs an answer",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Ended => "ended",
        }
    }

    pub fn draw(self, cx: &App) -> AnyElement {
        let (theme, live) = (cx.theme(), theme::look(cx).live);
        let (color, filled) = match self {
            Self::Live => (live, true),
            Self::Busy => (live, false),
            Self::Asks => (theme.link, true),
            Self::Done => (theme.success, true),
            Self::Failed => (theme.danger, true),
            Self::Ended => (theme.muted_foreground, false),
        };
        div()
            .flex_none()
            .w(px(6.))
            .h(px(12.))
            .rounded(px(1.5))
            .border_1()
            .border_color(color)
            .when(filled, |mark| mark.bg(color))
            .into_any_element()
    }
}

/// Why a session ended.
fn reason(result: &Result<(), Error>, cx: &App) -> AnyElement {
    match result {
        Ok(()) => {
            let text = "The session has ended.";
            div()
                .id("session-ended")
                .role(Role::Status)
                .test_support()
                .aria_label(text)
                .child(ui::hint(text, cx))
                .into_any_element()
        }
        Err(error) => ui::error("session-ended", error.to_string(), cx),
    }
}
