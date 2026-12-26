//! Runs one connection: its questions, its terminal, and what is left when it ends.

use std::{
    ops::Range,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Instant,
};

use async_channel::Sender;
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, IntoElement, KeyDownEvent, Pixels, Point, Render, Role, SharedString,
    Subscription, TestSupportExt, UTF16Selection, Window,
    base::Placement,
    component::{
        ActiveTheme, StyledExt, Theme, WindowExt,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
};
use plainshell_ssh::{Output, Replier, Shell, Target, open_shell};
use plainshell_terminal::{Feeder, Mode, Notice, Scroll, Size, Terminal, input};

use super::{
    find::FindBar,
    grid::{Cells, Grid, color},
    mouse::{Mouse, modifiers},
    retry::Retry,
    title,
};
use crate::{
    actions::{
        Close, Copy, Find, GREEDY_TERMINAL, LIVE_TERMINAL, NextTab, OpenFiles, PageDown, PageUp,
        Paste, PreviousTab, SESSION, Snippets, SplitDown, SplitRight, TERMINAL,
    },
    connection::{Connection, ConnectionEvent, Mark, SessionEvent},
    settings::Settings,
    theme, ui,
};

/// How much output is shown at once. Small enough to stay smooth when a lot arrives.
const CHUNK_BYTES: usize = 16 * 1024;

pub struct TerminalView {
    connection: Entity<Connection>,
    /// Waits until the size of the terminal is known.
    waiting: Option<Target>,
    size: Option<Size>,
    shell: Option<Shell>,
    pub(super) terminal: Terminal,
    /// The unused start of the terminal's output, until the first connection.
    feeder: Option<Feeder>,
    shared: Arc<Shared>,
    wake: Sender<()>,
    /// What the program in the terminal says it is doing.
    title: Option<SharedString>,
    marked: String,
    pub(super) mouse: Mouse,
    pub(super) find: Option<FindBar>,
    retry: Retry,
    pub(super) focus: FocusHandle,
    split: bool,
    _events: [Subscription; 3],
}

/// What the connection's threads and the interface both reach.
#[derive(Default)]
struct Shared {
    replier: Mutex<Option<Replier>>,
    /// Text the server put on the clipboard, until the interface picks it up.
    copied: Mutex<Option<String>>,
    /// The name that the program gave its window, or took back, until the interface picks it up.
    title: Mutex<Option<Option<String>>>,
    rang: AtomicBool,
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

impl EventEmitter<SessionEvent> for TerminalView {}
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
                Notice::Title(title) => *lock(&shared.title) = Some(title),
                Notice::Bell => shared.rang.store(true, Relaxed),
            }
        });
        cx.spawn(async move |this, cx| {
            while woken.recv().await.is_ok() {
                let shown = this.update(cx, |this, cx| {
                    this.pick_up(cx);
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();

        terminal.set_palette(theme::palette(cx));
        let connection = cx.new(|cx| Connection::new(name, &target, cx));
        let whole = connection.read(cx).whole.clone();
        let _events = [
            // Also while the tab is hidden, because programs ask for the background then too.
            cx.observe_global::<Theme>(|this, cx| {
                this.terminal.set_palette(theme::palette(cx));
            }),
            cx.on_focus_in(&whole, window, |_, _, cx| cx.emit(SessionEvent::Focused)),
            cx.subscribe_in(
                &connection,
                window,
                |this, _, event, window, cx| match event {
                    ConnectionEvent::Session(event) => cx.emit(event.clone()),
                    ConnectionEvent::Entered { focused } => this.entered(*focused, window, cx),
                    ConnectionEvent::StopTrying => this.stop_trying(window, cx),
                },
            ),
        ];
        Self {
            connection,
            waiting: Some(target),
            size: None,
            shell: None,
            terminal,
            feeder: Some(feeder),
            shared,
            wake,
            title: None,
            marked: String::new(),
            mouse: Mouse::default(),
            find: None,
            retry: Retry::default(),
            focus: cx.focus_handle(),
            split: false,
            _events,
        }
    }

    /// Takes what the connection's threads have left for the interface.
    fn pick_up(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = lock(&self.shared.copied).take() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        let title = lock(&self.shared.title).take();
        if let Some(title) = title {
            self.set_title(title.as_deref().and_then(title::clean), cx);
        }
        if self.shared.rang.swap(false, Relaxed) {
            cx.emit(SessionEvent::Bell);
        }
    }

    fn set_title(&mut self, title: Option<SharedString>, cx: &mut Context<Self>) {
        if self.title != title {
            self.title = title;
            cx.emit(SessionEvent::Changed);
        }
    }

    pub fn title(&self) -> Option<SharedString> {
        self.title.clone()
    }

    /// Whether closing this would end a connection.
    pub fn is_open(&self, cx: &App) -> bool {
        self.connection.read(cx).is_open()
    }

    /// Whether there are others next to it, so that it shows which one has the keyboard.
    pub fn set_split(&mut self, split: bool, cx: &mut Context<Self>) {
        self.split = split;
        cx.notify();
    }

    pub fn mark(&self, cx: &App) -> Mark {
        self.connection.read(cx).mark()
    }

    pub fn menu(&self, entries: PopupMenu) -> PopupMenu {
        menu(entries, &self.focus)
    }

    pub fn is_live(&self, cx: &App) -> bool {
        self.connection.read(cx).is_live()
    }

    /// Starts again on the same screen, once the last connection has ended.
    pub fn connect(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(cx) {
            return;
        }
        self.retry.waiting = None;
        let connection = &self.connection;
        connection.update(cx, |it, cx| it.begin(&target, window, cx));
        self.waiting = Some(target);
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
        self.connection
            .update(cx, |it, cx| it.follow(events, window, cx));
    }

    fn entered(&mut self, focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open(cx) {
            self.shell = None;
            *lock(&self.shared.replier) = None;
            *lock(&self.shared.title) = None;
            self.title = None;
        }
        self.try_again(window, cx);
        self.marked.clear();
        // Someone looking for text can go on while the terminal stays in view.
        let finding = !self.connection.read(cx).is_covered() && self.is_finding(window, cx);
        if focused && !finding {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.emit(SessionEvent::Changed);
        cx.notify();
    }

    /// Connects again after a while if the connection was lost.
    fn try_again(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let wait = self.retry.after(self.connection.read(cx), now);
        let trying = self.retry.trying;
        self.connection.update(cx, |it, _| it.retrying = trying);
        self.retry.waiting = wait.map(|wait| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |_, cx| cx.emit(SessionEvent::Reconnect));
            })
        });
    }

    /// Does not connect again by itself any more.
    pub fn give_up(&mut self, cx: &mut Context<Self>) {
        self.retry = Retry::default();
        self.connection.update(cx, |it, cx| {
            it.retrying = false;
            cx.notify();
        });
    }

    fn stop_trying(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.give_up(cx);
        self.shell = None;
        let connection = &self.connection;
        connection.update(cx, |it, cx| it.cancelled(window, cx));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// What the program in the terminal has asked for.
    pub(super) fn mode(&self, cx: &App) -> Mode {
        if self.is_live(cx) {
            self.terminal.mode()
        } else {
            Mode::empty()
        }
    }

    /// Sends something that is not typed, so it neither scrolls nor ends a selection.
    pub(super) fn send_quietly(&self, bytes: Vec<u8>, cx: &App) {
        if let Some(shell) = self.shell.as_ref().filter(|_| self.is_live(cx)) {
            shell.send(bytes);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub fn name(&self, cx: &App) -> SharedString {
        self.connection.read(cx).name.clone()
    }

    /// Types a command and runs it.
    pub fn run(&mut self, command: &str, cx: &mut Context<Self>) {
        let mut bytes = input::paste(command, self.mode(cx));
        bytes.push(b'\r');
        self.send(bytes, cx);
    }

    /// Pastes text, after asking if that would run something.
    pub fn insert(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_live(cx) || text.is_empty() {
            return;
        }
        if !input::paste_runs_commands(&text, self.mode(cx)) {
            self.send(input::paste(&text, self.mode(cx)), cx);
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
                        this.send(input::paste(&pasted, this.mode(cx)), cx);
                    });
                    true
                })
        });
    }

    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if !self.is_live(cx) {
            return;
        }
        self.send_quietly(bytes, cx);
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
        if !self.is_open(cx) && key.key == "enter" {
            cx.emit(SessionEvent::Reconnect);
            cx.stop_propagation();
            return;
        }
        // Characters typed with AltGr or a dead key arrive as text instead.
        if !self.is_live(cx) || event.prefer_character_input || key.modifiers.platform {
            return;
        }
        let modifiers = modifiers(key.modifiers);
        if let Some(bytes) = input::key(&key.key, modifiers, self.terminal.mode()) {
            self.send(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn screen(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let live = self.is_live(cx);
        let mouse_taken = self.program_has_mouse(cx);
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
            .aria_label(self.connection.read(cx).name.clone())
            .when(window.is_a11y_active(), |screen| {
                screen.aria_value(self.terminal.text())
            })
            .test_support()
            .track_focus(&self.focus)
            .key_context(match (live, Settings::get(cx).tab_keys) {
                (true, true) => LIVE_TERMINAL,
                (true, false) => GREEDY_TERMINAL,
                (false, _) => TERMINAL,
            })
            .on_key_down(cx.listener(Self::key_down))
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(Self::wheel))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.insert(text, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll(Scroll::PageUp, cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll(Scroll::PageDown, cx)))
            .flex_1()
            .min_h_0()
            .w_full()
            .px_2()
            .py_1()
            .child(grid);
        if mouse_taken {
            return screen.into_any_element();
        }
        let (view, focus) = (cx.entity(), self.focus.clone());
        screen
            .context_menu(move |entries, window, cx| {
                let link = view.read(cx).link_at(window.mouse_position());
                let entries = match link {
                    Some((link, _)) => link_menu(entries, link.address),
                    None => entries,
                };
                menu(entries, &focus)
            })
            .into_any_element()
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

/// What can be done with a link in a terminal.
fn link_menu(entries: PopupMenu, address: String) -> PopupMenu {
    let copied = address.clone();
    entries
        .item(PopupMenuItem::new("Open link").on_click(move |_, _, cx| cx.open_url(&address)))
        .item(PopupMenuItem::new("Copy link").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        }))
        .separator()
}

/// What can be done with a terminal, for its menus.
fn menu(entries: PopupMenu, terminal: &FocusHandle) -> PopupMenu {
    entries
        // An open menu has the keyboard, so its commands must be told where to go.
        .action_context(terminal.clone())
        .menu("Copy", Box::new(Copy))
        .menu("Paste", Box::new(Paste))
        .menu("Find", Box::new(Find))
        .menu("Snippets\u{2026}", Box::new(Snippets))
        .separator()
        .menu("Split right", Box::new(SplitRight))
        .menu("Split down", Box::new(SplitDown))
        .menu("Open files", Box::new(OpenFiles))
}

impl Focusable for TerminalView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let field = self.connection.read(cx).field(cx);
        field.unwrap_or_else(|| self.focus.clone())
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
        cx.emit(SessionEvent::Closed);
    }
}

impl Panel for TerminalView {
    /// The tabs at the top of the window do that.
    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (whole, bar, cover) = self.connection.update(cx, |connection, cx| {
            let whole = connection.whole.clone();
            (whole, connection.bar(cx), connection.cover(cx))
        });
        let in_use = self.split && whole.contains_focused(window, cx);
        let pane = ui::pane(cx)
            .bg(color(self.terminal.palette().background))
            .when(in_use, |pane| pane.border_color(cx.theme().ring))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .child(self.screen(window, cx)),
            )
            .children(bar)
            .children(self.find_bar(cx))
            .children(cover);
        div()
            .id(("session", cx.entity_id()))
            .key_context(SESSION)
            .track_focus(&whole)
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(SessionEvent::Close)))
            .on_action(cx.listener(|_, _: &SplitRight, _, cx| {
                cx.emit(SessionEvent::Split(Placement::Right));
            }))
            .on_action(cx.listener(|_, _: &SplitDown, _, cx| {
                cx.emit(SessionEvent::Split(Placement::Bottom));
            }))
            .on_action(cx.listener(|_, _: &OpenFiles, _, cx| cx.emit(SessionEvent::OpenFiles)))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|_, _: &NextTab, _, cx| cx.emit(SessionEvent::Step(1))))
            .on_action(cx.listener(|_, _: &PreviousTab, _, cx| cx.emit(SessionEvent::Step(-1))))
            .size_full()
            .p_1()
            .bg(theme::look(cx).bar)
            .child(pane)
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
            self.insert(text, window, cx);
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
