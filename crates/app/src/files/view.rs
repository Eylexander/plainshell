//! A tab with this computer's files on the left and a server's on the right.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, ExternalPaths, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, Render, SharedString, Subscription, TestSupportExt, Window,
    assets::IconName,
    component::{
        ActiveTheme, StyledExt, WindowExt,
        button::ButtonVariant,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        menu::PopupMenu,
    },
    div,
    prelude::*,
    px,
};
use plainshell_ssh::{
    Target,
    files::{Copy, Entry, Files, Kind, RemotePath, local, open_files, shown},
};

use super::{
    Local,
    pane::{Pane, PaneEvent, Words},
    queue::{Direction, Queue, QueueEvent, some_of},
};
use crate::{
    actions::{Close, NextTab, OpenTerminal, PreviousTab, SESSION},
    connection::{Connection, ConnectionEvent, Mark, SessionEvent},
    theme, ui,
};

pub struct FilesView {
    connection: Entity<Connection>,
    /// Holds the connection open.
    files: Files,
    local: Entity<Pane<Local>>,
    remote: Entity<Pane<Files>>,
    queue: Entity<Queue>,
    /// When each side was last shown again because something arrived.
    updated: [Option<Instant>; 2],
    /// Whether something arrived on each side that is not shown yet.
    late: [bool; 2],
    /// Whether the keyboard was on the server's side last.
    on_remote: bool,
    _events: [Subscription; 8],
}

impl EventEmitter<SessionEvent> for FilesView {}
impl EventEmitter<PanelEvent> for FilesView {}

impl FilesView {
    pub fn new(
        name: impl Into<SharedString>,
        target: Target,
        home: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = name.into();
        let connection = cx.new(|cx| Connection::new(name.clone(), &target, cx));
        let (files, events) = open_files(target);
        connection.update(cx, |it, cx| it.follow(events, window, cx));

        let disk = Local {
            home,
            background: cx.background_executor().clone(),
        };
        let words = Words {
            title: "This computer".into(),
            send: "Upload",
            send_icon: IconName::Upload,
            place: "this computer".into(),
        };
        let local = cx.new(|cx| Pane::new(disk.clone(), words, window, cx));
        local.update(cx, |pane, cx| pane.start(disk, window, cx));
        let words = Words {
            title: name.clone(),
            send: "Download",
            send_icon: IconName::Download,
            place: name,
        };
        let remote = cx.new(|cx| Pane::new(files.clone(), words, window, cx));

        let queue = cx.new(|_| Queue::new());

        let whole = connection.read(cx).whole.clone();
        let _events = [
            cx.on_focus_in(&whole, window, |_, _, cx| cx.emit(SessionEvent::Focused)),
            cx.on_focus(&whole, window, |this, window, cx| this.focus(window, cx)),
            cx.on_focus_in(&local.focus_handle(cx), window, |this, _, _| {
                this.on_remote = false;
            }),
            cx.on_focus_in(&remote.focus_handle(cx), window, |this, _, _| {
                this.on_remote = true;
            }),
            cx.subscribe_in(&local, window, |this, _, event, window, cx| {
                let PaneEvent::Send(entries) = event;
                let files = entries.iter().map(|e| (e.name.clone(), e.path.clone()));
                this.upload(files.collect(), window, cx);
            }),
            cx.subscribe_in(&remote, window, |this, _, event, window, cx| {
                let PaneEvent::Send(entries) = event;
                this.download(entries, window, cx);
            }),
            cx.subscribe_in(&queue, window, |this, _, event, window, cx| match event {
                QueueEvent::Arrived(direction) => {
                    this.late[*direction as usize] = true;
                    this.show_arrived(window, cx);
                }
                QueueEvent::Changed => {
                    this.show_arrived(window, cx);
                    cx.emit(SessionEvent::Changed);
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &connection,
                window,
                |this, _, event, window, cx| match event {
                    ConnectionEvent::Session(event) => cx.emit(event.clone()),
                    // Only terminals connect again by themselves.
                    ConnectionEvent::StopTrying => {}
                    ConnectionEvent::Entered { focused } => this.entered(*focused, window, cx),
                },
            ),
        ];
        Self {
            connection,
            files,
            local,
            remote,
            queue,
            updated: [None; 2],
            late: [false; 2],
            on_remote: true,
            _events,
        }
    }

    /// Whether closing this would end a connection.
    pub fn is_open(&self, cx: &App) -> bool {
        self.connection.read(cx).is_open()
    }

    pub fn name(&self, cx: &App) -> SharedString {
        format!("{} files", self.connection.read(cx).name).into()
    }

    pub fn mark(&self, cx: &App) -> Mark {
        self.connection.read(cx).mark()
    }

    pub fn menu(&self, entries: PopupMenu, cx: &App) -> PopupMenu {
        entries
            .action_context(self.connection.read(cx).whole.clone())
            .menu("Open terminal", Box::new(OpenTerminal))
    }

    pub fn is_live(&self, cx: &App) -> bool {
        self.connection.read(cx).is_live()
    }

    /// Starts again in the same folders, once the last connection has ended.
    pub fn connect(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(cx) {
            return;
        }
        let connection = self.connection.clone();
        connection.update(cx, |it, cx| it.begin(&target, window, cx));
        let (files, events) = open_files(target);
        self.files = files;
        connection.update(cx, |it, cx| it.follow(events, window, cx));
    }

    fn entered(&mut self, focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_live(cx) {
            let files = self.files.clone();
            self.remote
                .update(cx, |pane, cx| pane.start(files.clone(), window, cx));
            self.queue
                .update(cx, |queue, cx| queue.connected(files, cx));
        } else {
            self.queue.update(cx, |queue, cx| queue.disconnected(cx));
        }
        if focused {
            self.focus(window, cx);
        }
        cx.emit(SessionEvent::Changed);
        cx.notify();
    }

    /// How many copies are running or waiting.
    pub fn unfinished(&self, cx: &App) -> usize {
        self.queue.read(cx).unfinished()
    }

    /// Stops copying. The result completes once nothing unfinished is left behind.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        self.queue.update(cx, |queue, cx| queue.stop(cx));
        self.files.idle()
    }

    /// Whether files can be dropped on the server's side now.
    fn takes_files(&self, window: &mut Window, cx: &mut App) -> bool {
        self.is_live(cx) && self.remote.read(cx).can_change() && !window.has_active_dialog(cx)
    }

    /// Copies files from another program to the folder in view.
    fn dropped(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if !self.takes_files(window, cx) {
            return;
        }
        let named = files.paths().iter().map(|path| {
            // Only a whole drive has no name of its own.
            let name = path.file_name().unwrap_or(path.as_os_str());
            (shown(&name.to_string_lossy()), path.clone())
        });
        self.upload(named.collect(), window, cx);
    }

    /// Takes names to show, and where the files are.
    fn upload(
        &mut self,
        files: Vec<(String, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.remote.read(cx).folder().cloned() else {
            return;
        };
        let mut unusable = vec![];
        let mut copies = vec![];
        for (name, path) in files {
            let name = SharedString::from(name);
            match path.file_name().and_then(|name| name.to_str()) {
                Some(real) => {
                    let to = folder.join(real);
                    copies.push((name, path, to));
                }
                None => unusable.push(name),
            }
        }
        if !unusable.is_empty() {
            let text = format!("Cannot copy {}: the name is not text.", some_of(&unusable));
            self.local
                .update(cx, |pane, cx| pane.show_problem(text, cx));
        }
        let targets = copies.iter().map(|(_, _, to)| to.clone()).collect();
        let existing = self.files.existing(targets);
        cx.spawn_in(window, async move |this, cx| {
            // If this fails, copying will too, and says why. It never replaces unasked.
            let existing = existing.await.unwrap_or_default();
            let copies = copies.into_iter().map(|(name, from, to)| {
                let exists = existing.contains(&to);
                (name, Copy::Upload { from, to }, exists)
            });
            let copies = copies.collect();
            let _ = this.update_in(cx, |this, window, cx| this.add(copies, window, cx));
        })
        .detach();
    }

    fn download(
        &mut self,
        entries: &[Entry<RemotePath>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.local.read(cx);
        let Some(folder) = pane.folder().filter(|_| pane.can_change()).cloned() else {
            let text = "Open a folder on this computer first, to copy to.";
            self.local
                .update(cx, |pane, cx| pane.show_problem(text, cx));
            return;
        };
        let mut unusable = vec![];
        let mut copies = vec![];
        for entry in entries {
            let name = SharedString::from(entry.name.clone());
            match local::place_for(&folder, &entry.path) {
                Some(to) if entry.kind != Kind::Other => {
                    copies.push((name, entry.path.clone(), to));
                }
                Some(_) | None => unusable.push(name),
            }
        }
        if !unusable.is_empty() {
            let text = format!(
                "Cannot copy {}. This computer cannot have a file like that.",
                some_of(&unusable)
            );
            self.remote
                .update(cx, |pane, cx| pane.show_problem(text, cx));
        }
        let copies = cx.background_executor().spawn(async move {
            let copies = copies.into_iter().map(|(name, from, to)| {
                let exists = local::exists(&to);
                (name, Copy::Download { from, to }, exists)
            });
            copies.collect()
        });
        cx.spawn_in(window, async move |this, cx| {
            let copies = copies.await;
            let _ = this.update_in(cx, |this, window, cx| this.add(copies, window, cx));
        })
        .detach();
    }

    /// Queues copies, after asking about those that would replace something.
    fn add(
        &mut self,
        copies: Vec<(SharedString, Copy, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = copies.iter().filter(|(_, _, exists)| *exists);
        let existing: Vec<_> = existing.map(|(name, _, _)| name.clone()).collect();
        if existing.is_empty() {
            self.queue.update(cx, |queue, cx| queue.add(copies, cx));
            return;
        }
        let title = match &existing[..] {
            [one] => format!("Replace \u{201c}{one}\u{201d}?"),
            several => format!("Replace {} items?", several.len()),
        };
        let place = match copies[0].1 {
            Copy::Upload { .. } => self.connection.read(cx).name.clone(),
            Copy::Download { .. } => "This computer".into(),
        };
        let text = format!(
            "{place} already has {}. Files with the same name are replaced, also inside folders.",
            some_of(&existing)
        );
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, copies) = (this.clone(), copies.clone());
            alert
                .title(title.clone())
                .description(text.clone())
                .confirm()
                .ok_text("Replace")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        let copies = copies.clone();
                        this.queue.update(cx, |queue, cx| queue.add(copies, cx));
                        this.focus(window, cx);
                    });
                    true
                })
        });
    }

    /// Shows what arrived. Many small files in a row do not each need that at once.
    fn show_arrived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const OFTEN: Duration = Duration::from_secs(1);
        for direction in [Direction::Up, Direction::Down] {
            let side = direction as usize;
            let recently = self.updated[side].is_some_and(|at| at.elapsed() < OFTEN);
            let more = self.queue.read(cx).unfinished_in(direction) > 0;
            if !self.late[side] || (recently && more) {
                continue;
            }
            self.late[side] = false;
            self.updated[side] = Some(Instant::now());
            match direction {
                Direction::Up => self.remote.update(cx, |pane, cx| pane.update(window, cx)),
                Direction::Down => self.local.update(cx, |pane, cx| pane.update(window, cx)),
            }
        }
    }

    /// Gives the keyboard to the files, or to what is shown instead of them.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let connection = self.connection.read(cx);
        let focus = if let Some(field) = connection.field(cx) {
            field
        } else if connection.is_covered() {
            // Files that cannot be seen must not react to keys.
            connection.whole.clone()
        } else if self.on_remote {
            self.remote.focus_handle(cx)
        } else {
            self.local.focus_handle(cx)
        };
        focus.focus(window, cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let whole = &self.connection.read(cx).whole;
        if event.keystroke.key == "enter" && whole.is_focused(window) && !self.is_open(cx) {
            cx.emit(SessionEvent::Reconnect);
            cx.stop_propagation();
        }
    }
}

impl FilesView {
    /// Files from other programs can be dropped on it.
    fn server_side(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        side(self.remote.clone(), cx)
            .can_drop(move |_, window, cx| {
                let this = this.upgrade();
                this.is_some_and(|this| this.update(cx, |it, cx| it.takes_files(window, cx)))
            })
            .drag_over(|side, _: &ExternalPaths, _, cx| {
                side.bg(cx.theme().ring).rounded(ui::PANE_RADIUS + px(4.))
            })
            .on_drop(cx.listener(|this, files, window, cx| this.dropped(files, window, cx)))
    }
}

impl Focusable for FilesView {
    /// The dock puts this on the frame around the tab as well. A Tab stop would then come before
    /// all else in the tab, and the Tab key would skip what is above the real one.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.connection.read(cx).whole.clone()
    }
}

impl BasePanel for FilesView {
    fn panel_name(&self) -> &'static str {
        "files"
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }

    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SessionEvent::Closed);
    }
}

impl Panel for FilesView {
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

impl Render for FilesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (whole, bar, cover) = self.connection.update(cx, |connection, cx| {
            let whole = connection.whole.clone();
            (whole, connection.bar(cx), connection.cover(cx))
        });
        div()
            .id(("files", cx.entity_id()))
            .test_support()
            .key_context(SESSION)
            .track_focus(&whole)
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(SessionEvent::Close)))
            .on_action(
                cx.listener(|_, _: &OpenTerminal, _, cx| cx.emit(SessionEvent::OpenTerminal)),
            )
            .on_action(cx.listener(|_, _: &NextTab, _, cx| cx.emit(SessionEvent::Step(1))))
            .on_action(cx.listener(|_, _: &PreviousTab, _, cx| cx.emit(SessionEvent::Step(-1))))
            .v_flex()
            .size_full()
            .bg(theme::look(cx).bar)
            // Without a connection nothing here can be used, so it is not drawn at all.
            .map(|tab| match cover {
                Some(cover) => tab.p_1().child(ui::pane(cx).child(cover)),
                None => tab
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(side(self.local.clone(), cx))
                            .child(self.server_side(cx)),
                    )
                    .when(!self.queue.read(cx).is_empty(), |tab| {
                        tab.child(below(self.queue.clone(), cx))
                    }),
            })
            .children(bar.map(|bar| below(bar, cx)))
    }
}

fn side(files: impl IntoElement, cx: &App) -> Div {
    let pane = ui::pane(cx).child(files);
    div().flex_1().min_w_0().h_full().p_1().child(pane)
}

fn below(content: impl IntoElement, cx: &App) -> impl IntoElement {
    let pane = ui::pane(cx).h_auto().child(content);
    div().flex_none().w_full().p_1().child(pane)
}
