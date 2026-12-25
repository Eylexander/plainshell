//! The main window: a sidebar next to the open tabs, or the page that covers them.

use std::{pin::Pin, rc::Rc, sync::Arc, time::Duration};

use gpui_kit::{
    AnyElement, App, Context, Entity, EntityId, FocusHandle, Focusable, FutureExt, IntoElement,
    Render, Role, ScrollHandle, SharedString, Subscription, TestSupportExt, Window,
    base::{self, Placement},
    component::{
        ActiveTheme, StyledExt, WindowExt,
        button::ButtonVariant,
        dock::{
            DockArea, DockPlacement, DockSkin, InsertTarget, PaneRef, PanelId, PanelStyle,
            panel_handle,
        },
        input::{InputEvent, InputState},
    },
    div,
    prelude::*,
};
use plainshell_ssh::{DEFAULT_TIMEOUT, Identity, SignIn, Target, Zeroizing};
use plainshell_vault::{Auth, Contents, Host, HostId, KeyId, Secret, SnippetId, Vault, by_group};

use crate::{
    NAME,
    actions::{LargerText, NormalText, Palette, SmallerText, Snippets, WORKSPACE},
    connection::SessionEvent,
    device::Device,
    files::FilesView,
    host_form::{HostForm, HostFormEvent},
    keys_page::{KeysEvent, KeysPage},
    palette::Show,
    run::{RunEvent, RunPage, RunView},
    settings::{NORMAL_TEXT, Settings},
    settings_page::{SettingsEvent, SettingsPage, step_text},
    snippets::SnippetForm,
    terminal::TerminalView,
    ui,
};

/// How long closing the window may take.
const PATIENCE: Duration = Duration::from_secs(2);

type Lock = dyn Fn(&mut Window, &mut App);

pub struct Workspace {
    pub(crate) vault: Vault,
    lock: Rc<Lock>,
    device: Rc<dyn Device>,
    pub(crate) search: Entity<InputState>,
    /// The host in the sidebar that was clicked last, and the one under the pointer. Both show
    /// their buttons.
    pub(crate) selected: Option<HostId>,
    pub(crate) hovered: Option<HostId>,
    /// The chosen host in the list has the keyboard through this.
    pub(crate) host_focus: FocusHandle,
    pub(crate) host_scroll: ScrollHandle,
    pub(crate) page: Page,
    dock: Entity<DockArea>,
    _skin: Rc<DockSkin>,
    sessions: Vec<Session>,
    /// The tab used last. New ones open next to it.
    current: Option<EntityId>,
    /// Has the keyboard when nothing else does, so that shortcuts always work.
    idle: FocusHandle,
    _search_changed: Subscription,
    _focus_lost: Subscription,
}

struct Session {
    /// Tabs with several hosts have none of their own.
    host: Option<HostId>,
    view: View,
    _events: Subscription,
}

/// What a tab shows.
#[derive(Clone)]
pub(crate) enum View {
    Terminal(Entity<TerminalView>),
    Files(Entity<FilesView>),
    Run(Entity<RunView>),
}

#[derive(Clone, Copy)]
enum Kind {
    Terminal,
    Files,
}

impl View {
    fn id(&self) -> EntityId {
        match self {
            Self::Terminal(view) => view.entity_id(),
            Self::Files(view) => view.entity_id(),
            Self::Run(view) => view.entity_id(),
        }
    }

    /// How many connections closing it would end.
    fn open(&self, cx: &App) -> usize {
        match self {
            Self::Terminal(view) => view.read(cx).is_open(cx).into(),
            Self::Files(view) => view.read(cx).is_open(cx).into(),
            Self::Run(view) => view.read(cx).open(cx),
        }
    }

    /// How many files are being copied or waiting for that.
    fn unfinished(&self, cx: &App) -> usize {
        match self {
            Self::Files(view) => view.read(cx).unfinished(cx),
            _ => 0,
        }
    }

    /// How many commands are running, or about to.
    fn commands(&self, cx: &App) -> usize {
        match self {
            Self::Run(view) => view.read(cx).open(cx),
            _ => 0,
        }
    }

    fn connect(&self, host: HostId, target: Target, window: &mut Window, cx: &mut App) {
        match self {
            Self::Terminal(view) => view.update(cx, |view, cx| view.connect(target, window, cx)),
            Self::Files(view) => view.update(cx, |view, cx| view.connect(target, window, cx)),
            Self::Run(view) => view.update(cx, |view, cx| view.again(host, target, window, cx)),
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Terminal(view) => view.focus_handle(cx).focus(window, cx),
            Self::Files(view) => view.update(cx, |view, cx| view.focus(window, cx)),
            Self::Run(view) => view.update(cx, |view, cx| view.focus(window, cx)),
        }
    }

    fn panel(&self) -> Arc<dyn base::dock::PanelView> {
        match self {
            Self::Terminal(view) => panel_handle(view.clone()),
            Self::Files(view) => panel_handle(view.clone()),
            Self::Run(view) => panel_handle(view.clone()),
        }
    }
}

pub(crate) enum Page {
    /// The open tabs, or a hint when there are none.
    Home,
    Host {
        id: Option<HostId>,
        form: Entity<HostForm>,
        _events: Subscription,
    },
    Keys {
        page: Entity<KeysPage>,
        _events: Subscription,
    },
    Snippets {
        search: Entity<InputState>,
        scroll: ScrollHandle,
        _changed: Subscription,
    },
    Snippet {
        form: Entity<SnippetForm>,
        _events: Subscription,
    },
    Run(RunPage),
    Settings {
        page: Entity<SettingsPage>,
        _events: Subscription,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    Home,
    NewHost,
    Host(HostId),
    Connect(HostId),
    Files(HostId),
    Keys,
    Snippets,
    NewSnippet,
    Snippet(SnippetId),
    /// Into the terminal used last.
    Insert(SnippetId),
    Run(SnippetId),
    ChooseHosts(SnippetId),
    /// Does something with the tab used last.
    Tab(TabCommand),
    /// Makes the text in terminals larger or smaller, or `0` for the usual size.
    Text(i8),
    Settings,
    Lock,
}

#[derive(Clone, Copy)]
pub(crate) enum TabCommand {
    Find,
    SplitRight,
    SplitDown,
    OpenFiles,
    OpenTerminal,
    Next,
    Previous,
    Close,
}

impl Workspace {
    pub fn new(
        vault: Vault,
        device: Rc<dyn Device>,
        lock: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let _search_changed =
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(id) = this.first_match(cx) {
                        this.leave_for(Destination::Connect(id), window, cx);
                    }
                }
                _ => {}
            });
        let (dock, skin) = DockSkin::dock_area("terminals", None, window, cx);
        skin.set_panel_style(PanelStyle::TabBar, cx);
        skin.set_close_button_visible(true, cx);
        skin.set_toggle_button_visible(false, cx);
        dock.update(cx, |dock, cx| dock.set_center_emptiable(true, window, cx));

        let idle = cx.focus_handle();
        idle.focus(window, cx);
        let _focus_lost = cx.on_focus_lost(window, Self::focus_lost);

        Self {
            vault,
            lock: Rc::new(lock),
            device,
            search,
            selected: None,
            hovered: None,
            host_focus: cx.focus_handle().tab_stop(true),
            host_scroll: ScrollHandle::new(),
            page: Page::Home,
            dock,
            _skin: skin,
            sessions: vec![],
            current: None,
            idle,
            _search_changed,
            _focus_lost,
        }
    }

    /// Goes somewhere else, after checking that no edits would be lost.
    pub(crate) fn leave_for(
        &mut self,
        to: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unsaved = match &self.page {
            Page::Host { form, .. } => form
                .update(cx, |form, cx| form.has_changes(cx))
                .then_some("This host has changes that are not saved."),
            Page::Snippet { form, .. } => form
                .update(cx, |form, cx| form.has_changes(cx))
                .then_some("This snippet has changes that are not saved."),
            _ => None,
        };
        let Some(unsaved) = unsaved else {
            self.go(to, window, cx);
            return;
        };
        self.confirm(
            "Discard your changes?",
            unsaved,
            "Discard",
            move |this, window, cx| this.go(to, window, cx),
            window,
            cx,
        );
    }

    pub(crate) fn go(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            Destination::Home => {
                self.page = Page::Home;
                self.focus_current(window, cx);
            }
            Destination::NewHost => self.open_form(None, window, cx),
            Destination::Host(id) => self.open_form(Some(id), window, cx),
            Destination::Connect(id) => {
                self.page = Page::Home;
                self.open_session(id, Kind::Terminal, None, window, cx);
            }
            Destination::Files(id) => {
                self.page = Page::Home;
                self.open_session(id, Kind::Files, None, window, cx);
            }
            Destination::Keys => self.open_keys(window, cx),
            Destination::Snippets => self.open_snippets(window, cx),
            Destination::NewSnippet => self.open_snippet_form(None, window, cx),
            Destination::Snippet(id) => self.open_snippet_form(Some(id), window, cx),
            Destination::Insert(id) | Destination::Run(id) => {
                self.page = Page::Home;
                self.focus_current(window, cx);
                let snippets = &self.vault.contents().snippets;
                let snippet = snippets.iter().find(|s| s.id == id);
                if let (Some(snippet), Some(terminal)) = (snippet, self.current_terminal()) {
                    let command = snippet.command.clone();
                    terminal.clone().update(cx, |terminal, cx| match to {
                        Destination::Run(_) => terminal.run(&command, cx),
                        _ => terminal.insert(command, window, cx),
                    });
                }
            }
            Destination::ChooseHosts(id) => self.choose_hosts(id, window, cx),
            Destination::Tab(command) => {
                self.page = Page::Home;
                self.focus_current(window, cx);
                self.on_tab(command, window, cx);
            }
            Destination::Text(by) => resize_text(by, window, cx),
            Destination::Settings => self.open_settings(window, cx),
            Destination::Lock => match self.open_connections(cx) {
                0 => self.lock_now(window, cx),
                open => self.confirm(
                    "Lock the vault?",
                    self.losses(open, cx),
                    "Lock",
                    |this, window, cx| this.lock_now(window, cx),
                    window,
                    cx,
                ),
            },
        }
        cx.notify();
    }

    fn lock_now(&self, window: &mut Window, cx: &mut Context<Self>) {
        let lock = self.lock.clone();
        // Locking replaces this view, which must not happen during its update.
        window.defer(cx, move |window, cx| lock(window, cx));
    }

    /// What closing everything would interrupt, in words.
    fn losses(&self, open: usize, cx: &App) -> String {
        let copying: usize = self.sessions.iter().map(|s| s.view.unfinished(cx)).sum();
        let mut text = ends(open);
        if copying > 0 {
            text += " Files that are still being copied will not arrive.";
        }
        if self.sessions.iter().any(|s| s.view.commands(cx) > 0) {
            text += " Commands that are still running are stopped.";
        }
        text
    }

    fn open_connections(&self, cx: &Context<Self>) -> usize {
        self.sessions.iter().map(|s| s.view.open(cx)).sum()
    }

    pub(crate) fn is_connected(&self, host: HostId, cx: &Context<Self>) -> bool {
        self.sessions.iter().any(|s| match &s.view {
            View::Terminal(view) => s.host == Some(host) && view.read(cx).is_live(cx),
            View::Files(view) => s.host == Some(host) && view.read(cx).is_live(cx),
            View::Run(view) => view.read(cx).is_live_on(host, cx),
        })
    }

    /// Whether the window can close now. If not, the user has been asked.
    pub(crate) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.open_connections(cx);
        if open > 0 && !window.has_active_dialog(cx) {
            self.confirm(
                format!("Close {NAME}?"),
                self.losses(open, cx),
                "Close",
                |this, window, cx| this.close_window(window, cx),
                window,
                cx,
            );
        }
        open == 0
    }

    /// Connects to a host, in a new tab or beside another one.
    fn open_session(
        &mut self,
        id: HostId,
        kind: Kind,
        beside: Option<(EntityId, Placement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contents = self.vault.contents();
        let Some(host) = contents.hosts.iter().find(|h| h.id == id) else {
            return;
        };
        let (name, target) = (host.name.clone(), target(contents, host));
        let (view, _events) = match kind {
            Kind::Terminal => {
                let view = cx.new(|cx| TerminalView::new(name, target, window, cx));
                let events = cx.subscribe_in(&view, window, |this, view, event, window, cx| {
                    this.on_session(view.entity_id(), None, event, window, cx);
                });
                (View::Terminal(view), events)
            }
            Kind::Files => {
                let home = self.device.home();
                let view = cx.new(|cx| FilesView::new(name, target, home, window, cx));
                let events = cx.subscribe_in(&view, window, |this, view, event, window, cx| {
                    this.on_session(view.entity_id(), None, event, window, cx);
                });
                (View::Files(view), events)
            }
        };
        let session = Session {
            host: Some(id),
            view,
            _events,
        };
        self.add(session, beside, window, cx);
    }

    pub(crate) fn open_run(
        &mut self,
        view: Entity<RunView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _events = cx.subscribe_in(&view, window, |this, view, event, window, cx| {
            let RunEvent { host, event } = event;
            this.on_session(view.entity_id(), *host, event, window, cx);
        });
        let session = Session {
            host: None,
            view: View::Run(view),
            _events,
        };
        self.add(session, None, window, cx);
    }

    /// Shows a new tab next to the one used last, or beside another one.
    fn add(
        &mut self,
        session: Session,
        beside: Option<(EntityId, Placement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = &session.view;
        let panel = PanelId::from(view.id());
        let current = self.current.map(PanelId::from);
        self.dock.update(cx, |dock, cx| {
            let tree = dock.layout(DockPlacement::Center);
            let node = |panel| tree.and_then(|tree| tree.find_panel_node(panel));
            let to = match beside {
                Some((other, placement)) => node(other.into()).map(|node| InsertTarget::Split {
                    node,
                    placement,
                    size: None,
                }),
                None => current.and_then(node).map(|node| InsertTarget::Tabs {
                    node,
                    ix: None,
                    activate: true,
                }),
            };
            // Panels always arrive in the first group, which changes the tab it shows.
            let shown = shown_panels(dock);
            dock.add_panel_view(view.panel(), DockPlacement::Center, None, window, cx);
            let Some(to) = to else {
                return;
            };
            dock.move_panel(panel, to, window, cx);
            let tree = dock.layout(DockPlacement::Center);
            let home = tree.and_then(|tree| tree.find_panel_node(panel));
            for other in shown {
                let tree = dock.layout(DockPlacement::Center);
                if tree.and_then(|tree| tree.find_panel_node(other)) != home {
                    dock.select_panel(other, window, cx);
                }
            }
        });
        self.current = Some(view.id());
        self.sessions.push(session);
        self.focus_current(window, cx);
        cx.notify();
    }

    /// `host` is the one in question, for a tab with several.
    fn on_session(
        &mut self,
        id: EntityId,
        host: Option<HostId>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.sessions.iter().find(|s| s.view.id() == id);
        let Some((own, view)) = session.map(|s| (s.host, s.view.clone())) else {
            return;
        };
        let host = host.or(own);
        match event {
            SessionEvent::Trust(server) => {
                let server = server.clone();
                if let Err(error) = self.vault.update(|c| c.trust(server)) {
                    window.push_notification(error.to_string(), cx);
                }
            }
            SessionEvent::Reconnect => {
                let contents = self.vault.contents();
                match contents.hosts.iter().find(|h| Some(h.id) == host) {
                    Some(host) => {
                        let target = target(contents, host);
                        view.connect(host.id, target, window, cx);
                    }
                    None => window.push_notification("This host is no longer saved.", cx),
                }
            }
            SessionEvent::Edit
            | SessionEvent::OpenFiles
            | SessionEvent::OpenTerminal
            | SessionEvent::Split(_) => {
                let Some(host) = host else {
                    return;
                };
                let (kind, beside) = match event {
                    SessionEvent::OpenFiles => (Kind::Files, None),
                    SessionEvent::OpenTerminal => (Kind::Terminal, None),
                    SessionEvent::Split(placement) => (Kind::Terminal, Some((id, *placement))),
                    _ => return self.leave_for(Destination::Host(host), window, cx),
                };
                self.open_session(host, kind, beside, window, cx);
            }
            SessionEvent::Step(by) => self.step(id, *by, window, cx),
            SessionEvent::Focused => self.current = Some(id),
            SessionEvent::Close if view.unfinished(cx) > 0 => self.confirm(
                "Stop copying?",
                "Not everything has been copied yet. Files that are complete stay.",
                "Close",
                move |this, window, cx| this.close(&view, window, cx),
                window,
                cx,
            ),
            SessionEvent::Close if view.commands(cx) > 0 => self.confirm(
                "Stop the command?",
                match view.commands(cx) {
                    1 => "It is still running on 1 host.".into(),
                    n => format!("It is still running on {n} hosts."),
                },
                "Stop and close",
                move |this, window, cx| this.close(&view, window, cx),
                window,
                cx,
            ),
            SessionEvent::Close => self.close(&view, window, cx),
            SessionEvent::Closed => {
                self.sessions.retain(|s| s.view.id() != id);
                if self.current == Some(id) {
                    self.current = None;
                    // The tabs are still being changed.
                    cx.defer_in(window, |this, _, cx| {
                        let shown = shown_panels(this.dock.read(cx));
                        let mut ids = this.sessions.iter().map(|s| s.view.id());
                        if this.current.is_none() {
                            this.current = ids.find(|id| shown.contains(&PanelId::from(*id)));
                        }
                    });
                }
                cx.notify();
            }
            SessionEvent::Changed => cx.notify(),
        }
    }

    fn on_tab(&mut self, command: TabCommand, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.current else {
            return;
        };
        let event = match command {
            TabCommand::Find => {
                if let Some(terminal) = self.current_terminal().cloned() {
                    terminal.update(cx, |terminal, cx| terminal.open_find(window, cx));
                }
                return;
            }
            TabCommand::SplitRight => SessionEvent::Split(Placement::Right),
            TabCommand::SplitDown => SessionEvent::Split(Placement::Bottom),
            TabCommand::OpenFiles => SessionEvent::OpenFiles,
            TabCommand::OpenTerminal => SessionEvent::OpenTerminal,
            TabCommand::Next => SessionEvent::Step(1),
            TabCommand::Previous => SessionEvent::Step(-1),
            TabCommand::Close => SessionEvent::Close,
        };
        self.on_session(id, None, &event, window, cx);
    }

    fn close(&mut self, view: &View, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |dock, cx| match view.clone() {
            View::Terminal(view) => dock.remove_panel(view, window, cx),
            View::Files(view) => dock.remove_panel(view, window, cx),
            View::Run(view) => dock.remove_panel(view, window, cx),
        });
    }

    /// Closes the window, after giving copies and commands a moment to end properly.
    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Settings::remember_window(window, cx);
        let mut stopping: Vec<Pin<Box<dyn Future<Output = ()>>>> = vec![];
        for session in &self.sessions {
            match &session.view {
                View::Files(view) if session.view.unfinished(cx) > 0 => {
                    stopping.push(Box::pin(view.update(cx, |view, cx| view.stop(cx))));
                }
                View::Run(view) if session.view.commands(cx) > 0 => {
                    stopping.push(Box::pin(view.update(cx, |view, _| view.end())));
                }
                _ => {}
            }
        }
        if stopping.is_empty() {
            window.remove_window();
            return;
        }
        let stopped = async move {
            for stopping in stopping {
                stopping.await;
            }
        };
        let stopped = stopped.with_timeout(PATIENCE, cx.background_executor());
        cx.spawn_in(window, async move |_, cx| {
            let _ = stopped.await;
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
    }

    /// Gives the keyboard back to the tab used last.
    fn focus_current(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.current_view() {
            view.focus(window, cx);
        }
    }

    /// What had the keyboard is gone, so something else needs it.
    fn focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        match self.current_view() {
            Some(view) if matches!(self.page, Page::Home) => view.focus(window, cx),
            _ => self.idle.focus(window, cx),
        }
    }

    pub(crate) fn current_view(&self) -> Option<&View> {
        let mut views = self.sessions.iter().map(|s| &s.view);
        views.find(|v| Some(v.id()) == self.current)
    }

    /// The saved hosts, in the order of the sidebar.
    pub(crate) fn hosts(&self) -> impl Iterator<Item = &Host> {
        let groups = by_group(self.vault.contents().hosts.iter().collect());
        groups.into_iter().flat_map(|(_, hosts)| hosts)
    }

    pub(crate) fn has_tabs(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub(crate) fn current_terminal(&self) -> Option<&Entity<TerminalView>> {
        match self.current_view()? {
            View::Terminal(view) => Some(view),
            _ => None,
        }
    }

    /// Shows another tab of the same group.
    fn step(&mut self, from: EntityId, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let from = PanelId::from(from);
        let dock = self.dock.read(cx);
        let next = dock.layout(DockPlacement::Center).and_then(|tree| {
            let group = tree.find_node(tree.find_panel_node(from)?)?;
            let PaneRef::Tabs { panels, .. } = group.kind() else {
                return None;
            };
            let at = panels.iter().position(|p| *p == from)? as isize;
            Some(panels[(at + by).rem_euclid(panels.len() as isize) as usize])
        });
        let Some(next) = next else {
            return;
        };
        self.dock
            .update(cx, |dock, cx| dock.select_panel(next, window, cx));
        let mut views = self.sessions.iter().map(|s| s.view.id());
        self.current = views.find(|id| PanelId::from(*id) == next);
        self.focus_current(window, cx);
    }

    fn open_form(&mut self, id: Option<HostId>, window: &mut Window, cx: &mut Context<Self>) {
        let contents = self.vault.contents();
        let host = id.and_then(|id| contents.hosts.iter().find(|h| h.id == id));
        let form = cx.new(|cx| HostForm::new(host, &contents.keys, window, cx));
        let _events = cx.subscribe_in(&form, window, |this, form, event, window, cx| match event {
            HostFormEvent::Save(host) => {
                let host = host.clone();
                match this.vault.update(|c| c.upsert_host(host)) {
                    Ok(()) => this.go(Destination::Home, window, cx),
                    Err(error) => {
                        form.update(cx, |form, cx| form.show_error(error.to_string(), cx));
                    }
                }
            }
            HostFormEvent::Cancel => this.leave_for(Destination::Home, window, cx),
            HostFormEvent::Delete(id) => this.ask_to_delete_host(*id, window, cx),
        });
        self.page = Page::Host { id, form, _events };
    }

    fn ask_to_delete_host(&mut self, id: HostId, window: &mut Window, cx: &mut Context<Self>) {
        let hosts = &self.vault.contents().hosts;
        let Some(host) = hosts.iter().find(|h| h.id == id) else {
            return;
        };
        self.confirm(
            format!("Delete \u{201c}{}\u{201d}?", host.name),
            "This removes the saved host. Nothing changes on the server.",
            "Delete",
            move |this, window, cx| match this.vault.update(|c| c.remove_host(id)) {
                Ok(()) => this.go(Destination::Home, window, cx),
                Err(error) => {
                    if let Page::Host { form, .. } = &this.page {
                        form.update(cx, |form, cx| form.show_error(error.to_string(), cx));
                    }
                }
            },
            window,
            cx,
        );
    }

    fn open_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.new(|cx| KeysPage::new(&self.vault.contents().keys, window, cx));
        let _events = cx.subscribe_in(&page, window, |this, _, event, window, cx| match event {
            KeysEvent::Import(key) => {
                let key = key.clone();
                let result = this.vault.update(|c| c.upsert_key(key));
                this.show_key_result(result.map_err(|e| e.to_string()), window, cx);
            }
            KeysEvent::Delete(id) => this.ask_to_delete_key(*id, window, cx),
        });
        self.page = Page::Keys { page, _events };
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let change = self.vault.password_change();
        let remembered = self.is_remembered();
        let page = cx.new(|cx| SettingsPage::new(change, remembered, window, cx));
        let _events = cx.subscribe_in(&page, window, |this, page, event, window, cx| match event {
            SettingsEvent::Remember(on) => {
                let result = if *on {
                    this.device.store(this.vault.data_key())
                } else {
                    this.device.forget()
                };
                if let Err(message) = result {
                    window.push_notification(message, cx);
                }
                let remembered = this.is_remembered();
                page.update(cx, |page, cx| page.set_remembered(remembered, cx));
            }
            SettingsEvent::Password(new) => {
                let remembered = this.is_remembered();
                let result = this.vault.apply(new);
                // The key that this device remembers has changed too.
                if result.is_ok()
                    && remembered
                    && let Err(message) = this.device.store(this.vault.data_key())
                {
                    window.push_notification(message, cx);
                }
                let result = result.map(|()| this.vault.password_change());
                let remembered = this.is_remembered();
                page.update(cx, |page, cx| {
                    page.set_remembered(remembered, cx);
                    page.password_changed(result, window, cx);
                });
            }
        });
        self.page = Page::Settings { page, _events };
    }

    /// Whether this device opens the vault without the password.
    fn is_remembered(&self) -> bool {
        self.device.recall().as_ref() == Some(self.vault.data_key())
    }

    fn ask_to_delete_key(&mut self, id: KeyId, window: &mut Window, cx: &mut Context<Self>) {
        let contents = self.vault.contents();
        // Checked first, so nobody confirms something that cannot be done.
        if let Err(in_use) = contents.clone().remove_key(id) {
            self.show_key_result(Err(in_use.to_string()), window, cx);
            return;
        }
        let Some(key) = contents.keys.iter().find(|k| k.id == id) else {
            return;
        };
        self.confirm(
            format!("Delete \u{201c}{}\u{201d}?", key.name),
            "If you have no other copy of this key, it cannot be recovered.",
            "Delete",
            move |this, window, cx| {
                let result = match this.vault.update(|c| c.remove_key(id)) {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(in_use)) => Err(in_use.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                this.show_key_result(result, window, cx);
            },
            window,
            cx,
        );
    }

    fn show_key_result(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Page::Keys { page, .. } = &self.page else {
            return;
        };
        page.update(cx, |page, cx| match result {
            Ok(()) => page.saved(&self.vault.contents().keys, window, cx),
            Err(message) => page.show_error(message, cx),
        });
    }

    pub(crate) fn confirm(
        &self,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        action: &'static str,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, text) = (title.into(), text.into());
        let then = Rc::new(then);
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, then) = (this.clone(), then.clone());
            alert
                .title(title.clone())
                .description(text.clone())
                .confirm()
                .ok_text(action)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| then(this, window, cx));
                    true
                })
        });
    }

    fn home(&self, cx: &Context<Self>) -> AnyElement {
        let empty = self.vault.contents().hosts.is_empty();
        let (id, title, text) = if empty {
            (
                "hosts-empty",
                "No hosts yet",
                "Add a server to get started.",
            )
        } else {
            (
                "home",
                "Choose a host",
                if cfg!(target_os = "macos") {
                    "Double-click one in the list. \u{2318}\u{21e7}P finds hosts and everything else."
                } else {
                    "Double-click one in the list. Ctrl+Shift+P finds hosts and everything else."
                },
            )
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id(id)
                    .role(Role::Status)
                    .test_support()
                    .aria_label(title)
                    .v_flex()
                    .items_center()
                    .gap_1()
                    .child(div().text_lg().font_semibold().child(title))
                    .child(ui::hint(text, cx)),
            )
            .into_any_element()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match &self.page {
            Page::Home if self.sessions.is_empty() => self.home(cx),
            Page::Home => self.dock.clone().into_any_element(),
            Page::Host { form, .. } => form.clone().into_any_element(),
            Page::Keys { page, .. } => page.clone().into_any_element(),
            Page::Snippets { search, scroll, .. } => self.snippets_page(search, scroll, cx),
            Page::Snippet { form, .. } => form.clone().into_any_element(),
            Page::Run(page) => self.run_page(page, cx),
            Page::Settings { page, .. } => page.clone().into_any_element(),
        };
        div()
            .key_context(WORKSPACE)
            .on_action(cx.listener(|this, _: &Palette, window, cx| {
                this.open_palette(Show::Everything, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Snippets, window, cx| {
                this.open_palette(Show::Snippets, window, cx);
            }))
            .on_action(|_: &LargerText, window, cx| resize_text(1, window, cx))
            .on_action(|_: &SmallerText, window, cx| resize_text(-1, window, cx))
            .on_action(|_: &NormalText, window, cx| resize_text(0, window, cx))
            .size_full()
            .flex()
            // Takes no space. Around everything it would take the keyboard with every click.
            .child(div().track_focus(&self.idle))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().child(page))
    }
}

/// `0` goes back to the usual size.
fn resize_text(by: i8, window: &mut Window, cx: &mut App) {
    match by {
        0 => Settings::change_in(window, cx, |s| s.text_size = NORMAL_TEXT),
        by => step_text(by, window, cx),
    }
}

fn ends(connections: usize) -> String {
    match connections {
        1 => "This ends the open connection.".into(),
        n => format!("This ends {n} open connections."),
    }
}

/// The tab that each group shows.
fn shown_panels(dock: &DockArea) -> Vec<PanelId> {
    let mut shown = vec![];
    if let Some(tree) = dock.layout(DockPlacement::Center) {
        tree.root().walk(&mut |node| {
            if let PaneRef::Tabs { panels, active_ix } = node.kind() {
                shown.extend(panels.get(active_ix));
            }
        });
    }
    shown
}

/// Everything needed to connect to a host, as it is saved now.
pub(crate) fn target(contents: &Contents, host: &Host) -> Target {
    let secret = |s: &Secret| Zeroizing::new(s.expose().to_owned());
    let sign_in = match &host.auth {
        Auth::Password(saved) => SignIn::Password(saved.as_ref().map(secret)),
        Auth::Key(id) => match contents.keys.iter().find(|k| k.id == *id) {
            Some(key) => SignIn::Key {
                private: secret(&key.private),
                passphrase: key.passphrase.as_ref().map(secret),
            },
            // Cannot happen, since a key that is in use cannot be deleted.
            None => SignIn::Interactive,
        },
        Auth::Interactive => SignIn::Interactive,
    };
    let known = contents.known_server(&host.address, host.port);
    Target {
        address: host.address.clone(),
        port: host.port,
        username: host.username.clone(),
        sign_in,
        known: known.map(|server| Identity {
            algorithm: server.algorithm.clone(),
            fingerprint: server.fingerprint.clone(),
        }),
        timeout: DEFAULT_TIMEOUT,
    }
}
