//! Adding and editing one host.

use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, IntoElement, Render, ScrollHandle, SharedString,
    Subscription, Window,
    component::{
        IndexPath, StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
        searchable_list::SearchableListItem,
        select::{Select, SelectState},
    },
    div,
    prelude::*,
    px,
};
use plainshell_vault::{Auth, Host, HostId, KeyId, Secret, StoredKey};

use crate::ui;

pub enum HostFormEvent {
    Save { host: Host, connect: bool },
    Cancel,
    Delete(HostId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Password,
    Key,
    Interactive,
}

const METHODS: [(Method, &str, &str); 3] = [
    (Method::Password, "auth-password", "Password"),
    (Method::Key, "auth-key", "Private key"),
    (Method::Interactive, "auth-interactive", "Server prompts"),
];

#[derive(Clone)]
struct KeyChoice {
    id: KeyId,
    name: SharedString,
}

impl SearchableListItem for KeyChoice {
    type Value = KeyId;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &KeyId {
        &self.id
    }
}

/// What is wrong with each field, if anything.
#[derive(Default)]
struct Problems {
    address: Option<SharedString>,
    port: Option<SharedString>,
    username: Option<SharedString>,
    key: Option<SharedString>,
    form: Option<SharedString>,
}

/// Everything typed so far, used to notice unsaved changes.
#[derive(PartialEq)]
struct Snapshot {
    texts: [SharedString; 7],
    method: Method,
    key: Option<KeyId>,
}

pub struct HostForm {
    editing: Option<HostId>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    port: Entity<InputState>,
    username: Entity<InputState>,
    group: Entity<InputState>,
    tags: Entity<InputState>,
    password: Entity<InputState>,
    key: Entity<SelectState<Vec<KeyChoice>>>,
    has_keys: bool,
    method: Method,
    problems: Problems,
    original: Snapshot,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<HostFormEvent> for HostForm {}

impl HostForm {
    pub fn new(
        host: Option<&Host>,
        keys: &[StoredKey],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |value: String, hint: &'static str, masked: bool| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
                    .masked(masked)
            })
        };
        let text = |get: fn(&Host) -> String| host.map(get).unwrap_or_default();

        let name = input(text(|h| h.name.clone()), "Same as address", false);
        let address = input(text(|h| h.address.clone()), "server.example.com", false);
        let port = input(host.map_or(22, |h| h.port).to_string(), "22", false);
        let username = input(text(|h| h.username.clone()), "root", false);
        let group = input(
            text(|h| h.group.clone().unwrap_or_default()),
            "Optional",
            false,
        );
        let tags = input(text(|h| h.tags.join(", ")), "Separate with commas", false);
        let saved_password = match host.map(|h| &h.auth) {
            Some(Auth::Password(Some(password))) => password.expose().to_owned(),
            _ => String::new(),
        };
        let password = input(saved_password, "Leave empty to ask when connecting", true);

        let (method, chosen) = match host.map(|h| &h.auth) {
            Some(Auth::Key(id)) => (Method::Key, keys.iter().position(|k| k.id == *id)),
            Some(Auth::Interactive) => (Method::Interactive, Some(0)),
            Some(Auth::Password(_)) | None => (Method::Password, Some(0)),
        };
        let choices: Vec<_> = keys
            .iter()
            .map(|k| KeyChoice {
                id: k.id,
                name: k.name.clone().into(),
            })
            .collect();
        let has_keys = !choices.is_empty();
        let selected = chosen
            .filter(|_| has_keys)
            .map(|row| IndexPath::default().row(row));
        let key = cx.new(|cx| SelectState::new(choices, selected, window, cx));

        let _subscriptions = [&name, &address, &port, &username, &group, &tags, &password]
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        // Like the main button.
                        this.save(this.editing.is_none(), window, cx);
                    }
                })
            })
            .into();
        address.update(cx, |input, cx| input.focus(window, cx));

        let mut form = Self {
            editing: host.map(|h| h.id),
            name,
            address,
            port,
            username,
            group,
            tags,
            password,
            key,
            has_keys,
            method,
            problems: Problems::default(),
            original: Snapshot {
                texts: Default::default(),
                method,
                key: None,
            },
            scroll: ScrollHandle::new(),
            _subscriptions,
        };
        form.original = form.snapshot(cx);
        form
    }

    fn snapshot(&self, cx: &Context<Self>) -> Snapshot {
        Snapshot {
            texts: [
                &self.name,
                &self.address,
                &self.port,
                &self.username,
                &self.group,
                &self.tags,
                &self.password,
            ]
            .map(|input| input.read(cx).value()),
            method: self.method,
            key: self.key.read(cx).selected_value().copied(),
        }
    }

    pub fn has_changes(&self, cx: &Context<Self>) -> bool {
        self.snapshot(cx) != self.original
    }

    /// Shows why saving failed and keeps what was typed.
    pub fn show_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.problems.form = Some(message.into());
        cx.notify();
    }

    fn save(&mut self, connect: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.read(cx) {
            Ok(host) => {
                self.problems = Problems::default();
                cx.emit(HostFormEvent::Save { host, connect });
            }
            Err(problems) => {
                self.problems = problems;
                self.show_first_problem(window, cx);
            }
        }
        cx.notify();
    }

    /// The fields that can be wrong are all near the top, so bring that into view.
    fn show_first_problem(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll.set_offset(Default::default());
        let fields = [
            (&self.problems.address, &self.address),
            (&self.problems.port, &self.port),
            (&self.problems.username, &self.username),
        ];
        if let Some((_, input)) = fields.into_iter().find(|(problem, _)| problem.is_some()) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn read(&self, cx: &Context<Self>) -> Result<Host, Problems> {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut problems = Problems::default();

        let address = text(&self.address);
        if address.is_empty() || address.contains(char::is_whitespace) {
            problems.address = Some("Enter a host name or IP address.".into());
        }
        let port = text(&self.port).parse().ok().filter(|port| *port != 0);
        if port.is_none() {
            problems.port = Some("Use a number from 1 to 65535.".into());
        }
        let username = text(&self.username);
        if username.is_empty() {
            problems.username = Some("Enter a username.".into());
        }
        let auth = match self.method {
            Method::Password => {
                // Spaces can be part of a password, so this one is not trimmed.
                let password = self.password.read(cx).value();
                let saved = (!password.is_empty()).then(|| Secret::new(password.to_string()));
                Some(Auth::Password(saved))
            }
            Method::Interactive => Some(Auth::Interactive),
            Method::Key => self.key.read(cx).selected_value().copied().map(Auth::Key),
        };
        if auth.is_none() {
            problems.key = Some("Choose a key.".into());
        }

        let clean = problems.address.is_none() && problems.username.is_none();
        let (Some(port), Some(auth), true) = (port, auth, clean) else {
            return Err(problems);
        };
        let or_none = |text: String| (!text.is_empty()).then_some(text);
        Ok(Host {
            id: self.editing.unwrap_or_else(HostId::new),
            name: or_none(text(&self.name)).unwrap_or_else(|| address.clone()),
            address,
            port,
            username,
            auth,
            group: or_none(text(&self.group)),
            tags: text(&self.tags)
                .split(',')
                .map(|tag| tag.trim().to_owned())
                .filter(|tag| !tag.is_empty())
                .collect(),
        })
    }

    fn method_fields(&self, cx: &Context<Self>) -> AnyElement {
        match self.method {
            Method::Password => ui::field(
                "host-password",
                "Password",
                Input::new(&self.password)
                    .id("host-password")
                    .aria_label("Password"),
                None,
                cx,
            ),
            Method::Key if self.has_keys => ui::field(
                "host-key",
                "Key",
                Select::new(&self.key).id("host-key"),
                self.problems.key.as_ref(),
                cx,
            ),
            Method::Key => ui::field(
                "host-key",
                "Key",
                ui::hint("Add a key on the Keys page first.", cx),
                self.problems.key.as_ref(),
                cx,
            ),
            Method::Interactive => ui::hint(
                "The server asks its own questions when you connect, such as a one-time code.",
                cx,
            ),
        }
    }
}

impl Render for HostForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = |id: &'static str, label: &'static str, state, problem: Option<_>| {
            let control = Input::new(state).id(id).aria_label(label);
            ui::field(id, label, control, problem, cx)
        };
        let row = || div().flex().items_start().gap_4().w_full();
        let methods = RadioGroup::horizontal("host-auth")
            .children(METHODS.map(|(_, id, label)| Radio::new(id).label(label)))
            .selected_index(METHODS.iter().position(|(it, ..)| *it == self.method))
            .on_change(cx.listener(|this, at: &usize, _, cx| {
                this.method = METHODS[*at].0;
                this.problems.key = None;
                cx.notify();
            }));
        let problems = &self.problems;
        let new = self.editing.is_none();

        let form = div()
            .v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child(match self.editing {
                Some(_) => "Edit host",
                None => "New host",
            }))
            .child(
                row()
                    .child(div().flex_1().child(input(
                        "host-address",
                        "Address",
                        &self.address,
                        problems.address.as_ref(),
                    )))
                    .child(div().w(px(110.)).child(input(
                        "host-port",
                        "Port",
                        &self.port,
                        problems.port.as_ref(),
                    ))),
            )
            .child(input(
                "host-username",
                "Username",
                &self.username,
                problems.username.as_ref(),
            ))
            .child(ui::field("host-auth", "Sign in with", methods, None, cx))
            .child(self.method_fields(cx))
            .child(input("host-name", "Name", &self.name, None))
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .child(input("host-group", "Group", &self.group, None)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(input("host-tags", "Tags", &self.tags, None)),
                    ),
            );
        let actions = div()
            .v_flex()
            .gap_2()
            .children(
                problems
                    .form
                    .clone()
                    .map(|text| ui::error("host-error", text, cx)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(new, |row| {
                        row.child(
                            Button::new("host-connect")
                                .primary()
                                .label("Save and connect")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.save(true, window, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("host-save")
                            .when(!new, |save| save.primary())
                            .label("Save")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("host-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(HostFormEvent::Cancel))),
                    )
                    .child(div().flex_1())
                    .children(self.editing.map(|id| {
                        Button::new("host-delete")
                            .danger()
                            .outline()
                            .label("Delete")
                            .on_click(
                                cx.listener(move |_, _, _, cx| cx.emit(HostFormEvent::Delete(id))),
                            )
                    })),
            );
        ui::page(&self.scroll, form, actions, cx)
    }
}
