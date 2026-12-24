//! The main window: a sidebar next to the open page.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, Render, Role, SharedString, Subscription,
    TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        input::{Input, InputEvent, InputState},
        list::ListItem,
        scroll::ScrollableElement,
    },
    div,
    prelude::*,
    px,
};
use termirust_vault::{Host, HostId, KeyId, Vault, by_group, search};

use crate::{
    host_form::{HostForm, HostFormEvent},
    keys_page::{KeysEvent, KeysPage},
    ui,
};

const SIDEBAR_WIDTH: f32 = 240.;

type Lock = dyn Fn(&mut Window, &mut App);

pub struct Workspace {
    vault: Vault,
    lock: Rc<Lock>,
    search: Entity<InputState>,
    page: Page,
    _search_changed: Subscription,
}

enum Page {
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
enum Destination {
    Home,
    NewHost,
    Host(HostId),
    Keys,
    Lock,
}

impl Workspace {
    pub fn new(
        vault: Vault,
        lock: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let _search_changed = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            vault,
            lock: Rc::new(lock),
            search,
            page: Page::Home,
            _search_changed,
        }
    }

    /// Goes somewhere else, after checking that no edits would be lost.
    fn leave_for(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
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
            Destination::Home => self.page = Page::Home,
            Destination::NewHost => self.open_form(None, window, cx),
            Destination::Host(id) => self.open_form(Some(id), window, cx),
            Destination::Keys => self.open_keys(window, cx),
            Destination::Lock => {
                let lock = self.lock.clone();
                // Locking replaces this view, which must not happen during its update.
                window.defer(cx, move |window, cx| lock(window, cx));
            }
        }
        cx.notify();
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
        text: &'static str,
        action: &'static str,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = title.into();
        let then = Rc::new(then);
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, then) = (this.clone(), then.clone());
            alert
                .title(title.clone())
                .description(text)
                .confirm()
                .ok_text(action)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| then(this, window, cx));
                    true
                })
        });
    }

    fn host_row(&self, host: &Host, cx: &Context<Self>) -> AnyElement {
        let id = host.id;
        let open = matches!(self.page, Page::Host { id: Some(open), .. } if open == id);
        let row_id = SharedString::from(format!("host-{id}"));
        div()
            .id(row_id.clone())
            .test_support()
            .child(
                ListItem::new(SharedString::from(format!("{row_id}-item")))
                    .selected(open)
                    .rounded(cx.theme().radius)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.leave_for(Destination::Host(id), window, cx);
                    }))
                    .child(
                        div()
                            .v_flex()
                            .min_w_0()
                            .child(div().truncate().text_sm().child(host.name.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{}@{}", host.username, host.address)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn host_list(&self, cx: &Context<Self>) -> AnyElement {
        let hosts = &self.vault.contents().hosts;
        let found = search(hosts, &self.search.read(cx).value());
        if found.is_empty() && !hosts.is_empty() {
            return div()
                .id("no-matches")
                .role(Role::Status)
                .test_support()
                .aria_label("No matching hosts")
                .p_2()
                .child(ui::hint("No matching hosts", cx))
                .into_any_element();
        }
        let groups = by_group(found);
        let only_ungrouped = groups.iter().all(|(group, _)| group.is_none());
        div()
            .v_flex()
            .gap_3()
            .children(groups.into_iter().map(|(group, hosts)| {
                let heading = group.map_or("Other".into(), |g| SharedString::from(g.to_owned()));
                div()
                    .v_flex()
                    .when(!only_ungrouped, |section| {
                        section.child(
                            div()
                                .px_2()
                                .pb_1()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child(heading),
                        )
                    })
                    .children(hosts.into_iter().map(|host| self.host_row(host, cx)))
            }))
            .into_any_element()
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let link =
            |id: &'static str, label: &'static str, to: Destination| {
                Button::new(id).ghost().small().label(label).on_click(
                    cx.listener(move |this, _, window, cx| this.leave_for(to, window, cx)),
                )
            };
        div()
            .v_flex()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .p_3()
                    .child(
                        Input::new(&self.search)
                            .id("search")
                            .aria_label("Search hosts")
                            .small()
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
                    )
                    .child(
                        Button::new("new-host")
                            .primary()
                            .small()
                            .icon(IconName::Plus)
                            .label("New host")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.leave_for(Destination::NewHost, window, cx);
                            })),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .size_full()
                        .px_2()
                        .child(self.host_list(cx))
                        .overflow_y_scrollbar(),
                ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .p_2()
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(link("keys", "Keys", Destination::Keys))
                    .child(link("lock", "Lock", Destination::Lock)),
            )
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
                "Pick one from the list to edit it.",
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
            Page::Home => self.home(cx),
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
