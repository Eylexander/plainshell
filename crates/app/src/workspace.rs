//! The main window: tabs at the top, and below them what is open or a menu with its page.

use std::{pin::Pin, rc::Rc, time::Duration};

use gpui_kit::{
    App, ClipboardItem, Context, Entity, EntityId, FocusHandle, FutureExt, IntoElement, Render,
    ScrollHandle, SharedString, Subscription, Window,
    component::{
        ActiveTheme, Placement, StyledExt, WindowExt,
        button::ButtonVariant,
        input::{InputEvent, InputState},
    },
    div,
    prelude::*,
};
use plainshell_ssh::{DEFAULT_TIMEOUT, Identity, SignIn, Target, Zeroizing, keys};
use plainshell_vault::{Auth, Contents, Host, HostId, KeyId, Secret, SnippetId, Vault, by_group};

use crate::{
    NAME,
    actions::{
        Close, Home, LargerText, NewTab, NextTab, NormalText, Palette, PreviousTab, ReopenTab,
        SETTINGS, SelectTab, SmallerText, Snippets, WORKSPACE,
    },
    device::Device,
    host_form::{HostForm, HostFormEvent},
    import::{ImportEvent, ImportPage, Known, Person},
    keys_page::{KeysEvent, KeysPage},
    menu::MENU,
    palette::Show,
    run::RunPage,
    settings::{NORMAL_TEXT, Settings},
    settings_page::{SettingsEvent, SettingsPage, step_text},
    snippets::SnippetForm,
    sync::{Sync, SyncSection},
    tabs::{Kind, Tab, View},
    updates::{Next, Updates},
};

/// How long closing the window may take.
const PATIENCE: Duration = Duration::from_secs(2);

type Lock = dyn Fn(&mut Window, &mut App);

pub struct Workspace {
    pub(crate) vault: Vault,
    pub(crate) sync: Sync,
    lock: Rc<Lock>,
    pub(crate) device: Rc<dyn Device>,
    pub(crate) search: Entity<InputState>,
    /// The host that was clicked last, and the one under the pointer. Both show their buttons.
    pub(crate) selected: Option<HostId>,
    pub(crate) hovered: Option<HostId>,
    /// The chosen host in the list has the keyboard through this.
    pub(crate) host_focus: FocusHandle,
    pub(crate) host_scroll: ScrollHandle,
    pub(crate) page: Page,
    pub(crate) tabs: Vec<Tab>,
    /// The place of the tab used last. New ones open after it.
    pub(crate) tab: usize,
    /// The tab with the settings, if it is open.
    pub(crate) settings: Option<SettingsTab>,
    /// What was closed, the last one at the end.
    pub(crate) closed: Vec<(HostId, Kind)>,
    /// How far the tabs have been scrolled.
    pub(crate) strip: ScrollHandle,
    /// The first tab, and the items of the menu.
    pub(crate) home: FocusHandle,
    pub(crate) menu: [FocusHandle; MENU],
    /// What the title bar of the desktop shows now.
    title: String,
    /// Has the keyboard when nothing else does, so that shortcuts always work.
    idle: FocusHandle,
    _search_changed: Subscription,
    _focus_lost: Subscription,
    _updates: Subscription,
}

pub(crate) enum Page {
    Hosts,
    /// One of the open tabs.
    Tab,
    Host {
        form: Entity<HostForm>,
        _events: Subscription,
    },
    Import {
        page: Entity<ImportPage>,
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
    /// The tab with the settings.
    Settings,
}

pub(crate) struct SettingsTab {
    pub page: Entity<SettingsPage>,
    /// The keyboard is on the tab itself, in the strip.
    pub focus: FocusHandle,
    /// Around the page, so that its shortcuts work wherever the keyboard is in it.
    whole: FocusHandle,
    /// Where closing it leads.
    back: Destination,
    _events: Subscription,
}

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    Hosts,
    /// The tab used last.
    Tabs,
    /// The tab at this place.
    ShowTab(usize),
    /// Something that is open.
    Show(EntityId),
    /// The tab that was closed last.
    Reopen,
    NewHost,
    Host(HostId),
    Connect(HostId),
    Files(HostId),
    /// A terminal next to something that is open.
    Beside(HostId, EntityId, Placement),
    /// Moves the first one, from another tab, next to the second one.
    Move(EntityId, EntityId, Placement),
    Import,
    /// The hosts from the user's own configuration for `ssh`.
    ImportConfig,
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
    CloseSettings,
    Lock,
    /// Does the next step towards the newer version.
    Update,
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
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search hosts"));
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
        let idle = cx.focus_handle();
        idle.focus(window, cx);
        let _focus_lost = cx.on_focus_lost(window, Self::focus_lost);
        let _updates = cx.observe(&Updates::of(cx), |_, _, cx| cx.notify());
        Self::sync_regularly(window, cx);

        Self {
            vault,
            sync: Sync::default(),
            lock: Rc::new(lock),
            device,
            search,
            selected: None,
            hovered: None,
            host_focus: cx.focus_handle().tab_stop(true),
            host_scroll: ScrollHandle::new(),
            page: Page::Hosts,
            tabs: vec![],
            tab: 0,
            settings: None,
            closed: vec![],
            strip: ScrollHandle::new(),
            home: cx.focus_handle().tab_stop(true),
            menu: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            title: String::new(),
            idle,
            _search_changed,
            _focus_lost,
            _updates,
        }
    }

    /// Goes somewhere else, after checking that no edits would be lost.
    pub(crate) fn leave_for(
        &mut self,
        to: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // That one stays on the page, and asks by itself when it is time to restart.
        let unsaved = match to {
            Destination::Update => None,
            _ => self.unsaved(cx),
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

    /// What would be lost by leaving the page, in words.
    fn unsaved(&self, cx: &mut Context<Self>) -> Option<&'static str> {
        match &self.page {
            Page::Host { form, .. } => form
                .update(cx, |form, cx| form.has_changes(cx))
                .then_some("This host has changes that are not saved."),
            Page::Snippet { form, .. } => form
                .update(cx, |form, cx| form.has_changes(cx))
                .then_some("This snippet has changes that are not saved."),
            _ => None,
        }
    }

    pub(crate) fn go(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            Destination::Hosts => {
                self.page = Page::Hosts;
                self.idle.focus(window, cx);
            }
            Destination::Tabs if !self.has_tabs() => self.go(Destination::Hosts, window, cx),
            Destination::Tabs => self.show_tab(self.tab, window, cx),
            Destination::ShowTab(at) => self.show_tab(at, window, cx),
            Destination::Show(id) => self.show_view(id, window, cx),
            Destination::Reopen => self.reopen(window, cx),
            Destination::NewHost => self.open_form(None, window, cx),
            Destination::Host(id) => self.open_form(Some(id), window, cx),
            Destination::Connect(id) => {
                self.open_session(id, Kind::Terminal, None, window, cx);
            }
            Destination::Files(id) => {
                self.open_session(id, Kind::Files, None, window, cx);
            }
            Destination::Beside(id, other, placement) => {
                let beside = Some((other, placement));
                self.open_session(id, Kind::Terminal, beside, window, cx);
            }
            Destination::Move(id, other, placement) => {
                self.move_beside(id, other, placement, window, cx);
            }
            Destination::Import => self.open_import(window, cx),
            Destination::ImportConfig => {
                self.open_import(window, cx);
                if let Page::Import { page, .. } = &self.page {
                    page.update(cx, |page, cx| page.open_config(cx));
                }
            }
            Destination::Keys => self.open_keys(window, cx),
            Destination::Snippets => self.open_snippets(window, cx),
            Destination::NewSnippet => self.open_snippet_form(None, window, cx),
            Destination::Snippet(id) => self.open_snippet_form(Some(id), window, cx),
            Destination::Insert(id) | Destination::Run(id) => {
                self.show_tab(self.tab, window, cx);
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
                self.show_tab(self.tab, window, cx);
                self.on_tab(command, window, cx);
            }
            Destination::Text(by) => resize_text(by, window, cx),
            Destination::Settings => self.open_settings(window, cx),
            Destination::CloseSettings => self.close_settings(window, cx),
            Destination::Update => self.update_app(window, cx),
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
        let copying: usize = self.sessions().map(|s| s.view.unfinished(cx)).sum();
        let mut text = ends(open);
        if copying > 0 {
            text += " Files that are still being copied will not arrive.";
        }
        if self.sessions().any(|s| s.view.commands(cx) > 0) {
            text += " Commands that are still running are stopped.";
        }
        text
    }

    fn open_connections(&self, cx: &Context<Self>) -> usize {
        self.sessions().map(|s| s.view.open(cx)).sum()
    }

    /// Whether the window can close now. If not, the user has been asked.
    pub(crate) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.open_connections(cx);
        if open > 0 && !window.has_active_dialog(cx) {
            self.confirm(
                format!("Close {NAME}?"),
                self.losses(open, cx),
                "Close",
                |this, window, cx| this.close_window(false, window, cx),
                window,
                cx,
            );
        }
        open == 0
    }

    fn update_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ready = match Updates::of(cx).update(cx, |updates, cx| updates.go_on(cx)) {
            Next::Nothing => return,
            Next::Page(address) => {
                cx.open_url(&address);
                return;
            }
            Next::Restart => {
                self.restart_to_update(window, cx);
                return;
            }
            Next::Wait(ready) => ready,
        };
        cx.spawn_in(window, async move |this, cx| {
            // Fails if the vault was locked meanwhile. Then the menu still offers to restart, but
            // doing so now could open the vault again, if this device remembers it.
            let _ = match ready.recv().await {
                Ok(Ok(())) => this.update_in(cx, Self::restart_to_update),
                Ok(Err(Some(problem))) => this.update_in(cx, |_, window, cx| {
                    window.push_notification(problem, cx);
                }),
                _ => return,
            };
        })
        .detach();
    }

    /// Closes the app and opens the new version, after asking if something would be lost.
    fn restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The menu offers it again.
        if window.has_active_dialog(cx) {
            return;
        }
        let open = self.open_connections(cx);
        let mut losses = vec![];
        losses.extend(self.unsaved(cx).map(String::from));
        losses.extend((open > 0).then(|| self.losses(open, cx)));
        if losses.is_empty() {
            self.close_window(true, window, cx);
            return;
        }
        self.confirm(
            "Restart to update?",
            losses.join(" "),
            "Restart",
            |this, window, cx| this.close_window(true, window, cx),
            window,
            cx,
        );
    }

    /// Closes the window, after giving copies and commands a moment to end properly.
    /// With `update`, the new version opens afterwards.
    fn close_window(&mut self, update: bool, window: &mut Window, cx: &mut Context<Self>) {
        let close = move |window: &mut Window, cx: &mut App| {
            if update && let Err(problem) = Updates::restart(cx) {
                window.push_notification(problem, cx);
                return;
            }
            window.remove_window();
        };
        Settings::remember_window(window, cx);
        let mut stopping: Vec<Pin<Box<dyn Future<Output = ()>>>> = vec![];
        for session in self.sessions() {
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
            close(window, cx);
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
            let _ = cx.update(close);
        })
        .detach();
    }

    /// What had the keyboard is gone, so something else needs it.
    fn focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        match self.current_view() {
            Some(view) if matches!(self.page, Page::Tab) => view.focus(window, cx),
            _ => match &self.settings {
                Some(tab) if matches!(self.page, Page::Settings) => tab.whole.focus(window, cx),
                _ => self.idle.focus(window, cx),
            },
        }
    }

    /// The saved hosts, in the order of their page.
    pub(crate) fn hosts(&self) -> impl Iterator<Item = &Host> {
        let groups = by_group(self.vault.contents().hosts.iter().collect());
        groups.into_iter().flat_map(|(_, hosts)| hosts)
    }

    fn open_form(&mut self, id: Option<HostId>, window: &mut Window, cx: &mut Context<Self>) {
        let back = match self.page {
            Page::Tab => Destination::Tabs,
            _ => Destination::Hosts,
        };
        let contents = self.vault.contents();
        let host = id.and_then(|id| contents.hosts.iter().find(|h| h.id == id));
        let form = cx.new(|cx| HostForm::new(host, &contents.keys, window, cx));
        let _events =
            cx.subscribe_in(
                &form,
                window,
                move |this, form, event, window, cx| match event {
                    HostFormEvent::Save { host, connect } => {
                        let host = host.clone();
                        let next = if *connect {
                            Destination::Connect(host.id)
                        } else {
                            back
                        };
                        // Sync can take one away while the form is open.
                        let keys = &this.vault.contents().keys;
                        if let Auth::Key(id) = host.auth
                            && !keys.iter().any(|key| key.id == id)
                        {
                            let text = "This key was deleted on another computer. Choose another \
                                        one.";
                            form.update(cx, |form, cx| form.show_error(text.into(), cx));
                            return;
                        }
                        match this.change(|c| c.upsert_host(host), window, cx) {
                            Ok(()) => this.go(next, window, cx),
                            Err(error) => {
                                form.update(cx, |form, cx| form.show_error(error.to_string(), cx));
                            }
                        }
                    }
                    HostFormEvent::Cancel => this.leave_for(back, window, cx),
                    HostFormEvent::Delete(id) => this.ask_to_delete_host(*id, window, cx),
                },
            );
        self.page = Page::Host { form, _events };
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
            move |this, window, cx| match this.change(|c| c.remove_host(id), window, cx) {
                Ok(()) => this.go(Destination::Hosts, window, cx),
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

    pub(crate) fn person(&self) -> Person {
        Person {
            home: self.device.home(),
            username: self.device.username(),
        }
    }

    fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let person = self.person();
        let known = Known::new(self.vault.contents());
        let page = cx.new(|_| ImportPage::new(person, known));
        let _events = cx.subscribe_in(&page, window, |this, page, event, window, cx| match event {
            ImportEvent::Import { hosts, keys } => {
                let add = |contents: &mut Contents| {
                    contents.keys.extend(keys.iter().cloned());
                    contents.hosts.extend(hosts.iter().cloned());
                };
                let result = this.change(add, window, cx);
                if let Err(error) = result {
                    page.update(cx, |page, cx| page.show_error(error.to_string(), cx));
                    return;
                }
                let text = match hosts.len() {
                    1 => "1 host imported.".into(),
                    n => format!("{n} hosts imported."),
                };
                this.go(Destination::Hosts, window, cx);
                window.push_notification(text, cx);
            }
            ImportEvent::Cancel => this.go(Destination::Hosts, window, cx),
        });
        self.page = Page::Import { page, _events };
    }

    fn open_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.new(|cx| KeysPage::new(&self.vault.contents().keys, window, cx));
        let _events = cx.subscribe_in(&page, window, |this, _, event, window, cx| match event {
            KeysEvent::CopyPublic(id) => this.copy_public_key(*id, window, cx),
            KeysEvent::Save(key) => {
                let key = key.clone();
                let result = this.change(|c| c.upsert_key(key), window, cx);
                this.show_key_result(result.map_err(|e| e.to_string()), window, cx);
            }
            KeysEvent::Delete(id) => this.ask_to_delete_key(*id, window, cx),
        });
        self.page = Page::Keys { page, _events };
    }

    /// Shows the tab with the settings, which there is only one of.
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = match self.page {
            Page::Tab => Destination::Tabs,
            _ => Destination::Hosts,
        };
        if !matches!(self.page, Page::Settings) {
            self.page = Page::Settings;
            if let Some(tab) = &mut self.settings {
                tab.back = back;
                tab.whole.focus(window, cx);
            }
        }
        self.load_computers(window, cx);
        if self.settings.is_some() {
            return;
        }
        let change = self.vault.password_change();
        let remembered = self.is_remembered();
        let (this, syncs) = (cx.entity(), self.vault.link().is_some());
        let sync = cx.new(|cx| SyncSection::new(&this, syncs, window, cx));
        let page = cx.new(|cx| SettingsPage::new(change, remembered, sync, window, cx));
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
            SettingsEvent::Update => this.leave_for(Destination::Update, window, cx),
            SettingsEvent::Password(new) => this.change_password(new.clone(), window, cx),
        });
        let whole = cx.focus_handle();
        whole.focus(window, cx);
        self.settings = Some(SettingsTab {
            page,
            focus: cx.focus_handle().tab_stop(true),
            whole,
            back,
            _events,
        });
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.settings.take() else {
            return;
        };
        if matches!(self.page, Page::Settings) {
            self.go(tab.back, window, cx);
        }
    }

    /// Whether this device opens the vault without the password.
    pub(crate) fn is_remembered(&self) -> bool {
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
                let result = match this.change(|c| c.remove_key(id), window, cx) {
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

    fn copy_public_key(&self, id: KeyId, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &self.vault.contents().keys;
        let Some(key) = keys.iter().find(|k| k.id == id).cloned() else {
            return;
        };
        // Encrypted keys are slow to open on purpose, so keep that off the interface thread.
        let work = cx.background_executor().spawn(async move {
            let passphrase = key.passphrase.as_ref().map(|p| p.expose());
            keys::public(key.private.expose(), passphrase, &key.name)
        });
        cx.spawn_in(window, async move |this, cx| {
            let public = work.await;
            let _ = this.update_in(cx, |this, window, cx| match public {
                Ok(public) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(public));
                    window.push_notification(
                        "Copied. Add it as a line to ~/.ssh/authorized_keys on your server.",
                        cx,
                    );
                }
                Err(error) => this.show_key_result(Err(error.to_string()), window, cx),
            });
        })
        .detach();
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
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.window_title(cx);
        if self.title != title {
            window.set_window_title(&title);
            self.title = title;
        }
        let page = match &self.page {
            Page::Tab | Page::Settings => None,
            Page::Hosts => Some(self.hosts_page(window, cx)),
            Page::Host { form, .. } => Some(form.clone().into_any_element()),
            Page::Import { page, .. } => Some(page.clone().into_any_element()),
            Page::Keys { page, .. } => Some(page.clone().into_any_element()),
            Page::Snippets { search, scroll, .. } => Some(self.snippets_page(search, scroll, cx)),
            Page::Snippet { form, .. } => Some(form.clone().into_any_element()),
            Page::Run(page) => Some(self.run_page(page, cx)),
        };
        let settings = self.settings.as_ref();
        let settings = settings.filter(|_| matches!(self.page, Page::Settings));
        let below = match page {
            None if let Some(tab) = settings => div()
                .key_context(SETTINGS)
                .track_focus(&tab.whole)
                .on_action(cx.listener(|this, _: &Close, window, cx| {
                    this.go(Destination::CloseSettings, window, cx);
                }))
                .flex_1()
                .min_h_0()
                .w_full()
                .child(tab.page.clone())
                .into_any_element(),
            None => self.panes(cx),
            Some(page) => div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(self.menu(cx))
                .child(div().flex_1().min_w_0().h_full().child(page))
                .into_any_element(),
        };
        div()
            .key_context(WORKSPACE)
            .on_action(cx.listener(|this, _: &Palette, window, cx| {
                this.open_palette(Show::Everything, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Snippets, window, cx| {
                this.open_palette(Show::Snippets, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                this.open_palette(Show::NewTab, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReopenTab, window, cx| {
                if this.has_closed() {
                    this.leave_for(Destination::Reopen, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Home, window, cx| {
                this.leave_for(Destination::Hosts, window, cx);
            }))
            .on_action(cx.listener(|this, tab: &SelectTab, window, cx| {
                if let Some(at) = this.numbered(tab.0) {
                    this.leave_for(Destination::ShowTab(at), window, cx);
                }
            }))
            .on_action(|_: &LargerText, window, cx| resize_text(1, window, cx))
            .on_action(|_: &SmallerText, window, cx| resize_text(-1, window, cx))
            .on_action(|_: &NormalText, window, cx| resize_text(0, window, cx))
            // Tabs handle these themselves, so this is for the pages.
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.leave_for(Destination::Tabs, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.leave_for(Destination::Tabs, window, cx);
            }))
            .size_full()
            .v_flex()
            // Takes no space. Around everything it would take the keyboard with every click.
            .child(div().track_focus(&self.idle))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.strip(cx))
            .child(below)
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
            // Cannot happen, since a key that is in use is neither deleted nor lost by a merge.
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
