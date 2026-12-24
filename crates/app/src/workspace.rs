//! The main window: a sidebar next to the open terminals, or the page that covers them.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, Entity, EntityId, Focusable, IntoElement, Render, Role, SharedString,
    Subscription, TestSupportExt, Window,
    base::Placement,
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
use termirust_ssh::{DEFAULT_TIMEOUT, Identity, SignIn, Target, Zeroizing};
use termirust_vault::{Auth, Contents, Host, HostId, KeyId, Secret, Vault};

use crate::{
    connection::SessionEvent,
    host_form::{HostForm, HostFormEvent},
    keys_page::{KeysEvent, KeysPage},
    terminal::TerminalView,
    ui,
};

type Lock = dyn Fn(&mut Window, &mut gpui_kit::App);

pub struct Workspace {
    pub(crate) vault: Vault,
    lock: Rc<Lock>,
    pub(crate) search: Entity<InputState>,
    /// The host in the sidebar that was clicked last, and the one under the pointer. Both show
    /// their buttons.
    pub(crate) selected: Option<HostId>,
    pub(crate) hovered: Option<HostId>,
    pub(crate) page: Page,
    dock: Entity<DockArea>,
    _skin: Rc<DockSkin>,
    sessions: Vec<Session>,
    /// The terminal used last. New ones open next to it.
    current: Option<EntityId>,
    _search_changed: Subscription,
}

struct Session {
    host: HostId,
    view: Entity<TerminalView>,
    _events: Subscription,
}

pub(crate) enum Page {
    /// The open terminals, or a hint when there are none.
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
}

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    Home,
    NewHost,
    Host(HostId),
    Connect(HostId),
    Keys,
    Lock,
}

impl Workspace {
    pub fn new(
        vault: Vault,
        lock: impl Fn(&mut Window, &mut gpui_kit::App) + 'static,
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

        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        Self {
            vault,
            lock: Rc::new(lock),
            search,
            selected: None,
            hovered: None,
            page: Page::Home,
            dock,
            _skin: skin,
            sessions: vec![],
            current: None,
            _search_changed,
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
            Page::Host { form, .. } => form.update(cx, |form, cx| form.has_changes(cx)),
            _ => false,
        };
        if !unsaved {
            self.go(to, window, cx);
            return;
        }
        self.confirm(
            "Discard your changes?",
            "This host has changes that are not saved.",
            "Discard",
            move |this, window, cx| this.go(to, window, cx),
            window,
            cx,
        );
    }

    fn go(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            Destination::Home => {
                self.page = Page::Home;
                self.focus_current(window, cx);
            }
            Destination::NewHost => self.open_form(None, window, cx),
            Destination::Host(id) => self.open_form(Some(id), window, cx),
            Destination::Connect(id) => {
                self.page = Page::Home;
                self.open_terminal(id, None, window, cx);
            }
            Destination::Keys => self.open_keys(window, cx),
            Destination::Lock => match self.open_connections(cx) {
                0 => self.lock_now(window, cx),
                open => self.confirm(
                    "Lock the vault?",
                    ends(open),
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

    fn open_connections(&self, cx: &Context<Self>) -> usize {
        let open = self.sessions.iter().filter(|s| s.view.read(cx).is_open(cx));
        open.count()
    }

    pub(crate) fn is_connected(&self, host: HostId, cx: &Context<Self>) -> bool {
        let mut sessions = self.sessions.iter().filter(|s| s.host == host);
        sessions.any(|s| s.view.read(cx).is_live(cx))
    }

    /// Whether the window can close now. If not, the user has been asked.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.open_connections(cx);
        if open > 0 && !window.has_active_dialog(cx) {
            self.confirm(
                "Close TermiRust?",
                ends(open),
                "Close",
                |_, window, _| window.remove_window(),
                window,
                cx,
            );
        }
        open == 0
    }

    /// Connects to a host, in a new tab or beside another terminal.
    fn open_terminal(
        &mut self,
        id: HostId,
        beside: Option<(EntityId, Placement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let contents = self.vault.contents();
        let Some(host) = contents.hosts.iter().find(|h| h.id == id) else {
            return;
        };
        let (name, target) = (host.name.clone(), target(contents, host));
        let view = cx.new(|cx| TerminalView::new(name, target, window, cx));
        let _events = cx.subscribe_in(&view, window, Self::on_terminal);

        let panel = PanelId::from(view.entity_id());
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
            dock.add_panel_view(
                panel_handle(view.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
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
        self.current = Some(view.entity_id());
        self.sessions.push(Session {
            host: id,
            view,
            _events,
        });
        self.focus_current(window, cx);
        cx.notify();
    }

    fn on_terminal(
        &mut self,
        view: &Entity<TerminalView>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = view.entity_id();
        let session = self.sessions.iter().find(|s| s.view == *view);
        let Some(host) = session.map(|s| s.host) else {
            return;
        };
        match event {
            SessionEvent::Trust(server) => {
                let server = server.clone();
                if let Err(error) = self.vault.update(|c| c.trust(server)) {
                    window.push_notification(error.to_string(), cx);
                }
            }
            SessionEvent::Reconnect => {
                let contents = self.vault.contents();
                match contents.hosts.iter().find(|h| h.id == host) {
                    Some(host) => {
                        let target = target(contents, host);
                        view.update(cx, |view, cx| view.connect(target, window, cx));
                    }
                    None => window.push_notification("This host is no longer saved.", cx),
                }
            }
            SessionEvent::Edit => self.leave_for(Destination::Host(host), window, cx),
            SessionEvent::Split(placement) => {
                self.open_terminal(host, Some((id, *placement)), window, cx);
            }
            SessionEvent::Step(by) => self.step(id, *by, window, cx),
            SessionEvent::Focused => self.current = Some(id),
            SessionEvent::Close => {
                let view = view.clone();
                self.dock
                    .update(cx, |dock, cx| dock.remove_panel(view, window, cx));
            }
            SessionEvent::Closed => {
                self.sessions.retain(|s| s.view != *view);
                if self.current == Some(id) {
                    self.current = None;
                }
                cx.notify();
            }
            SessionEvent::Changed => cx.notify(),
        }
    }

    /// Gives the keyboard back to the terminal used last.
    fn focus_current(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mut views = self.sessions.iter().map(|s| &s.view);
        if let Some(view) = views.find(|v| Some(v.entity_id()) == self.current) {
            view.focus_handle(cx).focus(window, cx);
        }
    }

    /// Shows another tab of the group that a terminal is in.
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
        let mut views = self.sessions.iter().map(|s| s.view.entity_id());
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

    fn confirm(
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
                "Double-click one in the list to connect.",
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
        };
        div()
            .size_full()
            .flex()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().child(page))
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
fn target(contents: &Contents, host: &Host) -> Target {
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
