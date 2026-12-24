//! Runs one connection: its questions, its terminal, and what is left when it ends.

use std::{
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use async_channel::Sender;
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, IntoElement, KeyDownEvent, Pixels, Point, Render, Role, SharedString,
    Subscription, TestSupportExt, UTF16Selection, Window,
    base::Placement,
    component::{
        ActiveTheme, Disableable, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        menu::{ContextMenuExt, PopupMenu},
    },
    div,
    prelude::*,
    px,
};
use termirust_ssh::{Error, Event, Identity, Output, Replier, Reply, Shell, Target, open_shell};
use termirust_terminal::{Feeder, Mode, Notice, Scroll, Size, Terminal, input};
use termirust_vault::KnownServer;

use super::{
    ask::{Answered, AskForm, card, identity},
    find::FindBar,
    grid::{Cells, Grid, PALETTE, color},
    mouse::{Mouse, modifiers},
};
use crate::{
    actions::{
        Close, Copy, Find, LIVE_TERMINAL, NextTab, PageDown, PageUp, Paste, PreviousTab, SESSION,
        SplitDown, SplitRight, TERMINAL,
    },
    ui,
};

/// How much output is shown at once. Small enough to stay smooth when a lot arrives.
const CHUNK_BYTES: usize = 16 * 1024;

pub enum TerminalEvent {
    /// The user accepted this server's identity.
    Trust(KnownServer),
    /// Answered with [`TerminalView::connect`], using what is saved by now.
    Reconnect,
    Edit,
    Split(Placement),
    /// Move to another tab: 1 for the next one, -1 for the one before.
    Step(isize),
    Focused,
    Close,
    Closed,
    /// The connection started, ended or changed.
    Changed,
}

enum State {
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

pub struct TerminalView {
    name: SharedString,
    /// The address and port in use, which can differ from what is saved by now.
    server: (String, u16),
    state: State,
    /// Waits until the size of the terminal is known.
    waiting: Option<Target>,
    size: Option<Size>,
    shell: Option<Shell>,
    pub(super) terminal: Terminal,
    /// The unused start of the terminal's output, until the first connection.
    feeder: Option<Feeder>,
    /// Whether there is text worth keeping on screen.
    was_live: bool,
    shared: Arc<Shared>,
    wake: Sender<()>,
    marked: String,
    pub(super) mouse: Mouse,
    pub(super) find: Option<FindBar>,
    pub(super) focus: FocusHandle,
    whole: FocusHandle,
    _focused: Subscription,
}

/// What the connection's threads and the interface both reach.
#[derive(Default)]
struct Shared {
    replier: Mutex<Option<Replier>>,
    /// Text the server put on the clipboard, until the interface picks it up.
    copied: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Feeds a connection's output to the terminal, and tells the interface to draw it.
struct Screen {
    feeder: Feeder,
    wake: Sender<()>,
}

impl Output for Screen {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(CHUNK_BYTES) {
            self.feeder.feed(chunk);
            // Full means that a redraw is already on its way.
            let _ = self.wake.try_send(());
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.feeder.deadline()
    }

    fn flush(&mut self) {
        self.feeder.flush();
        let _ = self.wake.try_send(());
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // The connection ended, so nothing will complete an update that is being held back.
        if self.feeder.deadline().is_some() {
            self.flush();
        }
    }
}

impl EventEmitter<TerminalEvent> for TerminalView {}
impl EventEmitter<PanelEvent> for TerminalView {}

impl TerminalView {
    /// Connects as soon as the view has been laid out.
    pub fn new(
        name: impl Into<SharedString>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let (wake, woken) = async_channel::bounded(1);
        let size = Size { cols: 80, rows: 24 };
        let (terminal, feeder) = Terminal::new(size, {
            let shared = shared.clone();
            move |notice| match notice {
                Notice::Reply(bytes) => {
                    if let Some(replier) = &*lock(&shared.replier) {
                        replier.send(bytes);
                    }
                }
                Notice::Copy(text) => *lock(&shared.copied) = Some(text),
                Notice::Title(_) | Notice::Bell => {}
            }
        });
        cx.spawn(async move |this, cx| {
            while woken.recv().await.is_ok() {
                let shown = this.update(cx, |this, cx| {
                    if let Some(text) = lock(&this.shared.copied).take() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();

        let whole = cx.focus_handle();
        let _focused = cx.on_focus_in(&whole, window, |_, _, cx| cx.emit(TerminalEvent::Focused));
        Self {
            name: name.into(),
            server: (target.address.clone(), target.port),
            state: State::Connecting,
            waiting: Some(target),
            size: None,
            shell: None,
            terminal,
            feeder: Some(feeder),
            was_live: false,
            shared,
            wake,
            marked: String::new(),
            mouse: Mouse::default(),
            find: None,
            focus: cx.focus_handle(),
            whole,
            _focused,
        }
    }

    /// Whether closing this would end a connection.
    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Ended(_))
    }

    pub fn is_live(&self) -> bool {
        matches!(self.state, State::Live)
    }

    /// Starts again on the same screen, once the last connection has ended.
    pub fn connect(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() {
            return;
        }
        self.server = (target.address.clone(), target.port);
        self.waiting = Some(target);
        self.enter(State::Connecting, window, cx);
        self.start(window, cx);
    }

    /// Called while drawing, whenever the size may have changed.
    pub(super) fn set_cells(&mut self, cells: Cells, window: &mut Window, cx: &mut Context<Self>) {
        self.mouse.cells = Some(cells);
        let size = cells.size();
        if self.size == Some(size) {
            return;
        }
        let first = self.size.replace(size).is_none();
        self.terminal.resize(size);
        if let Some(shell) = &self.shell {
            shell.resize(size.cols, size.rows);
        }
        if first {
            cx.defer_in(window, Self::start);
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(size) = self.size else {
            return;
        };
        let Some(target) = self.waiting.take() else {
            return;
        };
        let feeder = self.feeder.take();
        let feeder = feeder.unwrap_or_else(|| self.terminal.reopen());
        let (shell, events) = open_shell(target, size.cols, size.rows, |replier| {
            *lock(&self.shared.replier) = Some(replier);
            Screen {
                feeder,
                wake: self.wake.clone(),
            }
        });
        self.shell = Some(shell);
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
            Event::Ended(result) => {
                self.shell = None;
                *lock(&self.shared.replier) = None;
                State::Ended(result)
            }
        };
        self.enter(state, window, cx);
    }

    /// Shows a new state, keeping the keyboard here if it was here.
    fn enter(&mut self, state: State, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.whole.contains_focused(window, cx);
        self.state = state;
        self.marked.clear();
        // Someone looking for text can go on while the terminal stays in view.
        let finding = !self.is_covered() && self.is_finding(window, cx);
        if focused && !finding {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.emit(TerminalEvent::Changed);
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
        cx.emit(TerminalEvent::Trust(KnownServer {
            address,
            port,
            algorithm: identity.algorithm,
            fingerprint: identity.fingerprint,
        }));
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
                        cx.emit(TerminalEvent::Reconnect);
                    });
                    true
                })
        });
    }

    /// What the program in the terminal has asked for.
    pub(super) fn mode(&self) -> Mode {
        if self.is_live() {
            self.terminal.mode()
        } else {
            Mode::empty()
        }
    }

    /// Sends something that is not typed, so it neither scrolls nor ends a selection.
    pub(super) fn send_quietly(&self, bytes: Vec<u8>) {
        if let Some(shell) = self.shell.as_ref().filter(|_| self.is_live()) {
            shell.send(bytes);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_live() || text.is_empty() {
            return;
        }
        if !input::paste_runs_commands(&text, self.mode()) {
            self.send(input::paste(&text, self.mode()), cx);
            return;
        }
        let text = SharedString::from(text);
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, pasted) = (this.clone(), text.clone());
            alert
                .title("Paste several lines?")
                .description(preview(&text, cx))
                .confirm()
                .ok_text("Paste")
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.focus.focus(window, cx);
                        this.send(input::paste(&pasted, this.mode()), cx);
                    });
                    true
                })
        });
    }

    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if !self.is_live() {
            return;
        }
        self.send_quietly(bytes);
        self.terminal.clear_selection();
        self.terminal.scroll(Scroll::Bottom);
        cx.notify();
    }

    fn scroll(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        self.terminal.scroll(scroll);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if !self.is_open() && key.key == "enter" {
            cx.emit(TerminalEvent::Reconnect);
            cx.stop_propagation();
            return;
        }
        // Characters typed with AltGr or a dead key arrive as text instead.
        if !self.is_live() || event.prefer_character_input || key.modifiers.platform {
            return;
        }
        let modifiers = modifiers(key.modifiers);
        if let Some(bytes) = input::key(&key.key, modifiers, self.terminal.mode()) {
            self.send(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn screen(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let live = self.is_live();
        let mouse_taken = self.program_has_mouse();
        let grid = Grid {
            view: cx.entity(),
            terminal: self.terminal.clone(),
            focus: self.focus.clone(),
            live,
            mouse_taken,
            marked: self.marked.clone().into(),
        };
        let screen = div()
            .id("terminal")
            .role(Role::Terminal)
            .aria_label(self.name.clone())
            .when(window.is_a11y_active(), |screen| {
                screen.aria_value(self.terminal.text())
            })
            .test_support()
            .track_focus(&self.focus)
            .key_context(if live { LIVE_TERMINAL } else { TERMINAL })
            .on_key_down(cx.listener(Self::key_down))
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(Self::wheel))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.paste_text(text, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll(Scroll::PageUp, cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll(Scroll::PageDown, cx)))
            .flex_1()
            .min_h_0()
            .w_full()
            .px_2()
            .py_1()
            .bg(color(PALETTE.background))
            .child(grid);
        if mouse_taken {
            return screen.into_any_element();
        }
        let focus = self.focus.clone();
        screen
            .context_menu(move |entries, _, _| menu(entries, &focus))
            .into_any_element()
    }

    fn close_button(&self, label: &'static str, cx: &Context<Self>) -> Button {
        Button::new("session-close")
            .ghost()
            .label(label)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Close)))
    }

    fn reconnect_button(&self, label: &'static str, cx: &Context<Self>) -> Button {
        Button::new("reconnect")
            .primary()
            .label(label)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Reconnect)))
    }

    fn is_covered(&self) -> bool {
        match &self.state {
            State::Live => false,
            State::Connecting | State::Ended(_) => !self.was_live || self.server_changed(),
            State::UnknownServer { .. } | State::Ask { .. } => true,
        }
    }

    /// Covers the terminal while there is something else to deal with.
    fn cover(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.is_covered() {
            return None;
        }
        let name = &self.name;
        Some(match &self.state {
            State::Live => return None,
            State::Connecting => card(
                format!("Connecting to {name}\u{2026}"),
                ui::hint(format!("{}, port {}", self.server.0, self.server.1), cx),
                [self.close_button("Cancel", cx)],
                cx,
            ),
            State::UnknownServer {
                identity: shown, ..
            } => card(
                format!("First connection to {name}"),
                div()
                    .v_flex()
                    .gap_4()
                    .child(div().text_sm().child(
                        "Is this the right server? Compare this fingerprint with one from \
                         whoever runs it. TermiRust remembers it and warns you if it changes.",
                    ))
                    .child(identity("server-fingerprint", "Fingerprint", shown, cx)),
                [
                    Button::new("server-accept")
                        .primary()
                        .label("Trust and connect")
                        .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    self.close_button("Cancel", cx),
                ],
                cx,
            ),
            State::Ask { form, .. } => card(
                format!("Sign in to {name}"),
                form.clone(),
                [self.close_button("Cancel", cx)],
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
                    self.close_button("Close", cx).primary(),
                    Button::new("server-replace")
                        .ghost()
                        .label("Trust the new identity\u{2026}")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.ask_to_replace(window, cx)),
                        ),
                ],
                cx,
            ),
            State::Ended(result) => card(
                format!("Could not connect to {name}"),
                reason(result, cx),
                [
                    self.reconnect_button("Try again", cx),
                    Button::new("session-edit")
                        .label("Edit host")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Edit))),
                    self.close_button("Close", cx),
                ],
                cx,
            ),
        })
    }

    fn server_changed(&self) -> bool {
        matches!(self.state, State::Ended(Err(Error::ServerChanged { .. })))
    }

    /// Sits below the text of a session that has ended.
    fn bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.was_live || self.server_changed() {
            return None;
        }
        let (text, busy) = match &self.state {
            State::Ended(result) => (reason(result, cx), false),
            State::Connecting => (ui::hint("Connecting\u{2026}", cx), true),
            _ => return None,
        };
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(div().flex_1().min_w_0().child(text))
            .child(
                self.reconnect_button("Reconnect", cx)
                    .small()
                    .disabled(busy),
            )
            .child(self.close_button("Close", cx).small());
        Some(bar.into_any_element())
    }
}

/// The start of what is about to be pasted.
fn preview(text: &SharedString, cx: &App) -> AnyElement {
    const LINES: usize = 8;
    let lines: Vec<_> = text.lines().collect();
    let more = lines.len().saturating_sub(LINES);
    div()
        .v_flex()
        .gap_2()
        .child("The server runs each line as soon as it arrives.")
        .child(
            div()
                .id("paste-preview")
                .role(Role::Label)
                .test_support()
                .aria_label(text.clone())
                .v_flex()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .font_family(cx.theme().mono_font_family.clone())
                .children(lines.iter().take(LINES).map(|line| {
                    // Keeps the height of empty lines.
                    let line = if line.is_empty() { " " } else { line };
                    div().truncate().child(line.to_owned())
                })),
        )
        .when(more > 0, |preview| {
            preview.child(format!("and {more} more"))
        })
        .into_any_element()
}

/// What can be done with a terminal, for its menus.
fn menu(entries: PopupMenu, terminal: &FocusHandle) -> PopupMenu {
    entries
        // An open menu has the keyboard, so its commands must be told where to go.
        .action_context(terminal.clone())
        .menu("Copy", Box::new(Copy))
        .menu("Paste", Box::new(Paste))
        .menu("Find", Box::new(Find))
        .separator()
        .menu("Split right", Box::new(SplitRight))
        .menu("Split down", Box::new(SplitDown))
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

impl Focusable for TerminalView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.state {
            State::Ask { form, .. } => form.read(cx).first(cx),
            _ => None,
        }
        .unwrap_or_else(|| self.focus.clone())
    }
}

impl BasePanel for TerminalView {
    fn panel_name(&self) -> &'static str {
        "terminal"
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }

    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TerminalEvent::Closed);
    }
}

impl Panel for TerminalView {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dot = match self.state {
            State::Live => cx.theme().success,
            State::Ended(_) => cx.theme().muted_foreground,
            _ => cx.theme().warning,
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_none().size(px(6.)).rounded_full().bg(dot))
            .child(self.name.clone())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn dropdown_menu(
        &mut self,
        entries: PopupMenu,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> PopupMenu {
        menu(entries, &self.focus)
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(("session", cx.entity_id()))
            .key_context(SESSION)
            .track_focus(&self.whole)
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(TerminalEvent::Close)))
            .on_action(cx.listener(|_, _: &SplitRight, _, cx| {
                cx.emit(TerminalEvent::Split(Placement::Right));
            }))
            .on_action(cx.listener(|_, _: &SplitDown, _, cx| {
                cx.emit(TerminalEvent::Split(Placement::Bottom));
            }))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|_, _: &NextTab, _, cx| cx.emit(TerminalEvent::Step(1))))
            .on_action(cx.listener(|_, _: &PreviousTab, _, cx| cx.emit(TerminalEvent::Step(-1))))
            .relative()
            .v_flex()
            .size_full()
            .child(self.screen(window, cx))
            .children(self.bar(cx))
            .children(self.find_bar(cx))
            .children(self.cover(cx))
    }
}

/// Receives typed text, including from input methods. The terminal has no text to edit, so most
/// questions about it have no answer.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let len = self.marked.encode_utf16().count();
        (len > 0).then_some(0..len)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.paste_text(text, window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        if text.is_empty() {
            cx.notify();
        } else {
            self.send(text.as_bytes().to_vec(), cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        cursor: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(cursor)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
