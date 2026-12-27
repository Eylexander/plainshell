//! The open tabs, and the strip at the top of the window that lists them.

use std::{rc::Rc, sync::Arc};

use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, Entity, EntityId, FocusHandle,
    Focusable, IntoElement, Role, SharedString, TestSupportExt, Window,
    assets::IconName,
    base::{self, Placement},
    component::{
        ActiveTheme, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dock::{DockArea, DockPlacement, DockSkin, InsertTarget, panel_handle},
        menu::{DropdownMenu, PopupMenu},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px, transparent_black,
};
use plainshell_ssh::Target;
use plainshell_vault::HostId;

use crate::{
    NAME,
    actions::{Close, LAST_TAB},
    connection::{Mark, SessionEvent},
    files::FilesView,
    palette::Show,
    run::{RunEvent, RunView},
    terminal::TerminalView,
    theme, ui,
    workspace::{Destination, Page, SettingsTab, TabCommand, Workspace, target},
};

/// One connection, or several side by side.
pub(crate) struct Tab {
    /// Lays out what is in it.
    dock: Entity<DockArea>,
    _skin: Rc<DockSkin>,
    /// Never empty.
    sessions: Vec<Session>,
    /// The one used last.
    last: EntityId,
    /// A bell rang since the user last looked.
    rang: bool,
    /// The keyboard is on the tab itself, in the strip.
    focus: FocusHandle,
}

pub(crate) struct Session {
    /// Those with several hosts have none of their own.
    pub host: Option<HostId>,
    pub view: View,
    _events: gpui_kit::Subscription,
}

/// What a tab shows.
#[derive(Clone)]
pub(crate) enum View {
    Terminal(Entity<TerminalView>),
    Files(Entity<FilesView>),
    Run(Entity<RunView>),
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Terminal,
    Files,
}

impl Tab {
    fn view(&self) -> &View {
        let mut views = self.sessions.iter().map(|s| &s.view);
        let last = views.find(|view| view.id() == self.last);
        last.unwrap_or(&self.sessions[0].view)
    }

    /// Tells the terminals whether they share the tab.
    fn tell_panes(&self, cx: &mut App) {
        let split = self.sessions.len() > 1;
        for session in &self.sessions {
            if let View::Terminal(view) = &session.view {
                view.update(cx, |view, cx| view.set_split(split, cx));
            }
        }
    }
}

impl View {
    pub fn id(&self) -> EntityId {
        match self {
            Self::Terminal(view) => view.entity_id(),
            Self::Files(view) => view.entity_id(),
            Self::Run(view) => view.entity_id(),
        }
    }

    /// How many connections closing it would end.
    pub fn open(&self, cx: &App) -> usize {
        match self {
            Self::Terminal(view) => view.read(cx).is_open(cx).into(),
            Self::Files(view) => view.read(cx).is_open(cx).into(),
            Self::Run(view) => view.read(cx).open(cx),
        }
    }

    /// How many files are being copied or waiting for that.
    pub fn unfinished(&self, cx: &App) -> usize {
        match self {
            Self::Files(view) => view.read(cx).unfinished(cx),
            _ => 0,
        }
    }

    /// How many commands are running, or about to.
    pub fn commands(&self, cx: &App) -> usize {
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

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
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

    pub fn name(&self, cx: &App) -> SharedString {
        match self {
            Self::Terminal(view) => view.read(cx).name(cx),
            Self::Files(view) => view.read(cx).name(cx),
            Self::Run(view) => view.read(cx).name(),
        }
    }

    /// What the program in it says it is doing.
    pub fn title(&self, cx: &App) -> Option<SharedString> {
        match self {
            Self::Terminal(view) => view.read(cx).title(),
            _ => None,
        }
    }

    /// Its name, and what is going on there.
    pub fn description(&self, cx: &App) -> SharedString {
        let name = self.name(cx);
        match self.title(cx) {
            Some(title) => format!("{name}, {title}").into(),
            None => name,
        }
    }

    pub fn icon(&self) -> IconName {
        match self {
            Self::Terminal(_) => IconName::SquareTerminal,
            Self::Files(_) => IconName::Folder,
            Self::Run(_) => IconName::Code,
        }
    }

    /// Takes it out of the place where tabs show things.
    fn leave(&self, dock: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
        dock.update(cx, |dock, cx| match self.clone() {
            Self::Terminal(view) => dock.remove_panel(view, window, cx),
            Self::Files(view) => dock.remove_panel(view, window, cx),
            Self::Run(view) => dock.remove_panel(view, window, cx),
        });
    }

    fn mark(&self, cx: &App) -> Mark {
        match self {
            Self::Terminal(view) => view.read(cx).mark(cx),
            Self::Files(view) => view.read(cx).mark(cx),
            Self::Run(view) => view.read(cx).mark(cx),
        }
    }

    fn menu(&self, entries: PopupMenu, cx: &App) -> PopupMenu {
        let entries = match self {
            Self::Terminal(view) => view.read(cx).menu(entries),
            Self::Files(view) => view.read(cx).menu(entries, cx),
            Self::Run(view) => view.read(cx).menu(entries),
        };
        entries.separator().menu("Close", Box::new(Close))
    }
}

impl Workspace {
    pub(crate) fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.tabs.iter().flat_map(|tab| &tab.sessions)
    }

    pub(crate) fn is_connected(&self, host: HostId, cx: &App) -> bool {
        self.sessions().any(|s| match &s.view {
            View::Terminal(view) => s.host == Some(host) && view.read(cx).is_live(cx),
            View::Files(view) => s.host == Some(host) && view.read(cx).is_live(cx),
            View::Run(view) => view.read(cx).is_live_on(host, cx),
        })
    }

    /// What was used last in the tab that was used last.
    /// The host that something open is connected to, if it is only one.
    pub(crate) fn host_of(&self, id: EntityId) -> Option<HostId> {
        self.sessions().find(|s| s.view.id() == id)?.host
    }

    pub(crate) fn current_view(&self) -> Option<&View> {
        self.tabs.get(self.tab).map(Tab::view)
    }

    pub(crate) fn current_terminal(&self) -> Option<&Entity<TerminalView>> {
        match self.current_view()? {
            View::Terminal(view) => Some(view),
            _ => None,
        }
    }

    pub(crate) fn has_tabs(&self) -> bool {
        !self.tabs.is_empty()
    }

    /// The place of the tab with this view.
    fn tab_of(&self, view: EntityId) -> Option<usize> {
        let has = |tab: &Tab| tab.sessions.iter().any(|s| s.view.id() == view);
        self.tabs.iter().position(has)
    }

    /// Shows a tab and gives it the keyboard.
    pub(crate) fn show_tab(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if at >= self.tabs.len() {
            return;
        }
        self.tab = at;
        self.tabs[at].rang = false;
        self.page = Page::Tab;
        self.strip.scroll_to_item(at);
        self.focus_current(window, cx);
        cx.notify();
    }

    /// Shows something that is open, with the keyboard in it.
    pub(crate) fn show_view(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.tab_of(id) {
            self.tabs[at].last = id;
            self.show_tab(at, window, cx);
        }
    }

    /// Everything that is open, and in which tab.
    pub(crate) fn views(&self) -> impl Iterator<Item = (usize, &View)> {
        let tabs = self.tabs.iter().enumerate();
        tabs.flat_map(|(at, tab)| tab.sessions.iter().map(move |s| (at, &s.view)))
    }

    /// Whether this tab is in front.
    fn is_shown(&self, at: usize) -> bool {
        at == self.tab && matches!(self.page, Page::Tab)
    }

    /// What the title bar and the taskbar show. Only names that the user gave.
    pub(crate) fn window_title(&self, cx: &App) -> String {
        match self.current_view() {
            Some(view) if self.is_shown(self.tab) => format!("{} \u{2013} {NAME}", view.name(cx)),
            _ if matches!(self.page, Page::Settings) => format!("Settings \u{2013} {NAME}"),
            _ => NAME.into(),
        }
    }

    /// Gives the keyboard back to what was used last.
    pub(crate) fn focus_current(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.current_view() {
            view.focus(window, cx);
        }
    }

    /// Connects to a host, in a new tab or beside something that is open.
    pub(crate) fn open_session(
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

    /// Shows something new in a tab after the one used last, or beside something in its tab.
    fn add(
        &mut self,
        session: Session,
        beside: Option<(EntityId, Placement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, panel) = (session.view.id(), session.view.panel());
        let beside = beside.and_then(|(other, to)| Some((self.tab_of(other)?, other, to)));
        let at = if let Some((at, other, placement)) = beside {
            let tab = &mut self.tabs[at];
            tab.dock.update(cx, |dock, cx| {
                // It arrives in the first group there is, and moves from there.
                dock.add_panel_view(panel, DockPlacement::Center, None, window, cx);
                let tree = dock.layout(DockPlacement::Center);
                if let Some(node) = tree.and_then(|tree| tree.find_panel_node(other.into())) {
                    let to = InsertTarget::Split {
                        node,
                        placement,
                        size: None,
                    };
                    dock.move_panel(id.into(), to, window, cx);
                }
            });
            tab.sessions.push(session);
            tab.last = id;
            at
        } else {
            let (dock, _skin) = DockSkin::dock_area("panes", None, window, cx);
            _skin.set_toggle_button_visible(false, cx);
            _skin.set_split_divider_line_visible(false, cx);
            dock.update(cx, |dock, cx| {
                dock.set_center_emptiable(true, window, cx);
                dock.add_panel_view(panel, DockPlacement::Center, None, window, cx);
            });
            let tab = Tab {
                dock,
                _skin,
                sessions: vec![session],
                last: id,
                rang: false,
                focus: cx.focus_handle().tab_stop(true),
            };
            let at = self.tabs.len().min(self.tab + 1);
            self.tabs.insert(at, tab);
            at
        };
        self.tabs[at].tell_panes(cx);
        self.show_tab(at, window, cx);
    }

    /// Terminals and files that could move into the tab with this view, and where they are.
    pub(crate) fn in_other_tabs(&self, id: EntityId) -> impl Iterator<Item = (usize, &View)> {
        let own = self.tab_of(id);
        self.views()
            .filter(move |(at, view)| Some(*at) != own && !matches!(view, View::Run(_)))
    }

    /// Moves something from another tab next to something else. It stays connected.
    pub(crate) fn move_beside(
        &mut self,
        id: EntityId,
        other: EntityId,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(from), Some(to)) = (self.tab_of(id), self.tab_of(other)) else {
            return;
        };
        let tab = &mut self.tabs[from];
        let at = tab.sessions.iter().position(|s| s.view.id() == id);
        let Some(at) = at.filter(|_| from != to) else {
            return;
        };
        let session = tab.sessions.remove(at);
        session.view.leave(&tab.dock, window, cx);
        match tab.sessions.last() {
            Some(next) => {
                if tab.last == id {
                    tab.last = next.view.id();
                }
                tab.tell_panes(cx);
            }
            None => {
                self.tabs.remove(from);
            }
        }
        self.add(session, Some((other, placement)), window, cx);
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
        let session = self.sessions().find(|s| s.view.id() == id);
        let Some((own, view)) = session.map(|s| (s.host, s.view.clone())) else {
            return;
        };
        let host = host.or(own);
        match event {
            SessionEvent::Trust(server) => {
                let server = server.clone();
                if let Err(error) = self.change(|c| c.trust(server), window, cx) {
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
                    None => {
                        if let View::Terminal(view) = &view {
                            view.update(cx, |view, cx| view.give_up(cx));
                        }
                        window.push_notification("This host is no longer saved.", cx);
                    }
                }
            }
            SessionEvent::Edit | SessionEvent::OpenFiles | SessionEvent::OpenTerminal => {
                let Some(host) = host else {
                    return;
                };
                let kind = match event {
                    SessionEvent::OpenFiles => Kind::Files,
                    SessionEvent::OpenTerminal => Kind::Terminal,
                    _ => return self.leave_for(Destination::Host(host), window, cx),
                };
                self.open_session(host, kind, None, window, cx);
            }
            SessionEvent::Split(placement) => {
                self.open_palette(Show::Beside(id, *placement), window, cx);
            }
            SessionEvent::Step(by) => self.step(*by, window, cx),
            SessionEvent::Focused => {
                if let Some(at) = self.tab_of(id) {
                    self.tabs[at].last = id;
                    cx.notify();
                }
            }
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
            SessionEvent::Closed => self.forget(id, window, cx),
            SessionEvent::Changed => cx.notify(),
            SessionEvent::Bell => {
                if let Some(at) = self.tab_of(id).filter(|at| !self.is_shown(*at)) {
                    self.tabs[at].rang = true;
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn on_tab(
        &mut self,
        command: TabCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.current_view().map(View::id) else {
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

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let to = (self.tab as isize + by).rem_euclid(self.tabs.len().max(1) as isize);
        self.show_tab(to as usize, window, cx);
    }

    /// The place of the tab with this number, if there is one.
    pub(crate) fn numbered(&self, tab: usize) -> Option<usize> {
        let last = self.tabs.len().checked_sub(1)?;
        match tab {
            LAST_TAB => Some(last),
            tab => (tab <= last).then_some(tab),
        }
    }

    /// Whether a tab was closed that could be opened again.
    pub(crate) fn has_closed(&self) -> bool {
        self.closed.iter().any(|(host, _)| self.is_saved(*host))
    }

    fn is_saved(&self, host: HostId) -> bool {
        self.vault.contents().hosts.iter().any(|h| h.id == host)
    }

    /// Connects again to what was closed last.
    pub(crate) fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some((host, kind)) = self.closed.pop() {
            if self.is_saved(host) {
                self.open_session(host, kind, None, window, cx);
                return;
            }
        }
    }

    /// Closes everything in a tab, after asking if that would stop something.
    fn close_tab(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(at) else {
            return;
        };
        let views: Vec<_> = tab.sessions.iter().map(|s| s.view.id()).collect();
        for view in views {
            self.on_session(view, None, &SessionEvent::Close, window, cx);
        }
    }

    fn close(&mut self, view: &View, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.tab_of(view.id()) else {
            return;
        };
        view.leave(&self.tabs[at].dock, window, cx);
    }

    /// Something has been closed. Its tab goes with the last one in it.
    fn forget(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.tab_of(id) else {
            return;
        };
        // It only left another tab, and is in this one now.
        let tree = self.tabs[at].dock.read(cx).layout(DockPlacement::Center);
        if tree.is_some_and(|tree| tree.find_panel_node(id.into()).is_some()) {
            return;
        }
        let in_front = self.is_shown(at);
        let tab = &mut self.tabs[at];
        let gone = tab.sessions.extract_if(.., |s| s.view.id() == id);
        self.closed.extend(gone.filter_map(|s| match s.view {
            View::Terminal(_) => Some((s.host?, Kind::Terminal)),
            View::Files(_) => Some((s.host?, Kind::Files)),
            // Starting commands again is up to the user.
            View::Run(_) => None,
        }));
        if let Some(other) = tab.sessions.last() {
            if tab.last == id {
                tab.last = other.view.id();
            }
            tab.tell_panes(cx);
        } else {
            self.tabs.remove(at);
            // The one after it takes its place, or the one before if there is none.
            if at < self.tab || self.tab == self.tabs.len() {
                self.tab = self.tab.saturating_sub(1);
            }
        }
        if in_front && self.tabs.is_empty() {
            self.go(Destination::Hosts, window, cx);
        } else if in_front {
            self.show_tab(self.tab, window, cx);
        }
        cx.notify();
    }

    /// What the tab in use shows.
    pub(crate) fn panes(&self, cx: &App) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_1()
            .pb_1()
            .bg(theme::look(cx).bar)
            .children(self.tabs.get(self.tab).map(|tab| tab.dock.clone()))
            .into_any_element()
    }

    /// The top of the window.
    pub(crate) fn strip(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let shows_tab = matches!(self.page, Page::Tab);
        let shows_settings = matches!(self.page, Page::Settings);
        let shows_home = !shows_tab && !shows_settings;
        let home = tab_shape("home".into(), "Home".into(), shows_home, &self.home, cx)
            .on_click(cx.listener(|this, _, window, cx| {
                this.leave_for(Destination::Hosts, window, cx);
            }))
            .child(ui::logo(px(18.)))
            .child("Home");
        let settings = self.settings.as_ref();
        let settings = settings.map(|tab| Self::settings_in_strip(tab, shows_settings, cx));
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(at, tab)| self.tab_in_strip(at, tab, cx))
            .collect();
        let menu = self.current_view().filter(|_| shows_tab).cloned();
        // Whatever can be clicked hides the area that moves the window.
        let solid = || div().flex().flex_none().items_center().occlude();
        let strip = div()
            // Whatever is in it, it never asks the bar for more room than there is.
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .gap_1()
            .child(solid().child(home))
            .children(settings.map(|tab| solid().child(tab)))
            .when(!tabs.is_empty(), |strip| {
                strip.child(
                    div()
                        .id("tabs")
                        .role(Role::TabList)
                        .aria_label("Open tabs")
                        .test_support()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .occlude()
                        .overflow_x_scroll()
                        .track_scroll(&self.strip)
                        .children(tabs),
                )
            })
            .child(
                solid().child(
                    Button::new("new-tab")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .tooltip("New tab")
                        .accessibility_label("New tab")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_palette(Show::NewTab, window, cx);
                        })),
                ),
            )
            // Some room to move the window by, however many tabs there are.
            .child(div().flex_1().min_w(px(32.)))
            .children(menu.map(|view| {
                solid().pr_2().child(
                    Button::new("menu")
                        .ghost()
                        .small()
                        .icon(IconName::Ellipsis)
                        .tooltip("More")
                        .accessibility_label("More")
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |entries, _, cx| {
                            view.menu(entries, cx)
                        }),
                )
            }));
        ui::title_bar(cx).child(div().relative().flex_1().h_full().child(strip))
    }

    /// Next to the first tab and not among the others, whose numbers are keys.
    fn settings_in_strip(tab: &SettingsTab, shown: bool, cx: &Context<Self>) -> AnyElement {
        let id = "settings-tab".into();
        tab_shape(id, "Settings".into(), shown, &tab.focus, cx)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.leave_for(Destination::Settings, window, cx);
            }))
            .on_aux_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                if event.is_middle_click() {
                    this.go(Destination::CloseSettings, window, cx);
                }
            }))
            .child(
                Icon::new(IconName::Settings)
                    .small()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground),
            )
            .child("Settings")
            .when(shown, |tab| {
                tab.pr_1().child(
                    Button::new("close-settings")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("Close")
                        .accessibility_label("Close settings")
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.go(Destination::CloseSettings, window, cx);
                        })),
                )
            })
            .into_any_element()
    }

    fn tab_in_strip(&self, at: usize, tab: &Tab, cx: &Context<Self>) -> AnyElement {
        let view = tab.view();
        let shown = self.is_shown(at);
        let (name, title, mark) = (view.name(cx), view.title(cx), view.mark(cx));
        let whole = view.description(cx);
        let rang = if tab.rang { ", rang the bell" } else { "" };
        let label = format!("{whole}, {}{rang}", mark.words());
        tab_shape(("tab", at).into(), label.into(), shown, &tab.focus, cx)
            .flex_shrink_1()
            .min_w(px(112.))
            .max_w(px(220.))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.leave_for(Destination::ShowTab(at), window, cx);
            }))
            .on_aux_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.is_middle_click() {
                    this.close_tab(at, window, cx);
                }
            }))
            .child(
                Icon::new(view.icon())
                    .small()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().min_w_0().truncate().child(name))
            .children(title.map(|title| {
                div()
                    .min_w_0()
                    // The name of the server is the last to be cut off.
                    .flex_shrink(20.)
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(title)
            }))
            .child(mark.draw(cx))
            .when(tab.rang, |tab| {
                let bell = Icon::new(IconName::Bell).small().flex_none();
                tab.child(bell.text_color(cx.theme().warning))
            })
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
            .when(shown, |tab| {
                tab.pr_1().child(div().flex_1()).child(
                    Button::new("close-tab")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("Close")
                        .accessibility_label("Close tab")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(at, window, cx);
                        })),
                )
            })
            .into_any_element()
    }
}

/// What every tab in the strip has in common.
fn tab_shape(
    id: ElementId,
    label: SharedString,
    shown: bool,
    focus: &FocusHandle,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    let ring = theme.ring;
    div()
        .id(id)
        .role(Role::Tab)
        .test_support()
        .aria_label(label)
        .aria_selected(shown)
        .track_focus(focus)
        .flex()
        .items_center()
        .gap_2()
        .h(px(32.))
        .px_3()
        .rounded(theme.radius)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(move |tab| tab.border_color(ring))
        .text_sm()
        .whitespace_nowrap()
        .map(|tab| ui::choice(tab, shown, cx))
}
