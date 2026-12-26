//! Importing and creating private keys, and the list of those already saved.

use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, IntoElement, PathPromptOptions, Render, Role,
    ScrollHandle, SharedString, TestSupportExt, Window,
    component::{
        StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputState, Textarea, TextareaState},
    },
    div,
    prelude::*,
};
use plainshell_ssh::keys::{KeyError, KeyInfo, create, inspect};
use plainshell_vault::{KeyId, Secret, StoredKey};

use crate::ui;

/// Private keys are a few kilobytes. Anything much larger was chosen by mistake.
const MAX_KEY_FILE_BYTES: u64 = 64 * 1024;

pub enum KeysEvent {
    /// Save a key, imported or new.
    Save(StoredKey),
    CopyPublic(KeyId),
    Delete(KeyId),
}

/// What the list shows about a key. The private part stays in the vault.
struct KeyRow {
    id: KeyId,
    name: String,
    algorithm: String,
    fingerprint: String,
}

#[derive(Default)]
struct Problems {
    private: Option<SharedString>,
    passphrase: Option<SharedString>,
    page: Option<SharedString>,
}

pub struct KeysPage {
    keys: Vec<KeyRow>,
    name: Entity<InputState>,
    private: Entity<TextareaState>,
    passphrase: Entity<InputState>,
    wants_passphrase: bool,
    busy: bool,
    problems: Problems,
    scroll: ScrollHandle,
}

impl EventEmitter<KeysEvent> for KeysPage {}

impl KeysPage {
    pub fn new(keys: &[StoredKey], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            keys: vec![],
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Laptop key")),
            private: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(4, 8)
                    .placeholder("Paste the private key here")
            }),
            passphrase: cx.new(|cx| InputState::new(window, cx).masked(true)),
            wants_passphrase: false,
            busy: false,
            problems: Problems::default(),
            scroll: ScrollHandle::new(),
        };
        page.set_keys(keys);
        page
    }

    fn set_keys(&mut self, keys: &[StoredKey]) {
        self.keys = keys
            .iter()
            .map(|k| KeyRow {
                id: k.id,
                name: k.name.clone(),
                algorithm: k.algorithm.clone(),
                fingerprint: k.fingerprint.clone(),
            })
            .collect();
    }

    /// Shows other keys, and leaves what the user is typing alone.
    pub fn refresh(&mut self, keys: &[StoredKey], cx: &mut Context<Self>) {
        self.set_keys(keys);
        cx.notify();
    }

    /// Shows the saved keys and clears the form.
    pub fn saved(&mut self, keys: &[StoredKey], window: &mut Window, cx: &mut Context<Self>) {
        self.set_keys(keys);
        self.problems = Problems::default();
        self.wants_passphrase = false;
        for input in [&self.name, &self.passphrase] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.private
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub fn show_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.problems.page = Some(message.into());
        cx.notify();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let read = cx.background_executor().spawn(async move {
                let size = std::fs::metadata(&path)?.len();
                if size > MAX_KEY_FILE_BYTES {
                    return Err(std::io::Error::other("file too large"));
                }
                std::fs::read_to_string(path).map(Secret::new)
            });
            let text = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.problems = Problems::default();
                match text {
                    Ok(text) => {
                        this.private.update(cx, |input, cx| {
                            input.set_value(text.expose().to_owned(), window, cx);
                        });
                        if this.name.read(cx).value().is_empty() {
                            this.name
                                .update(cx, |input, cx| input.set_value(name, window, cx));
                        }
                    }
                    // Binary and oversized files are not keys either.
                    Err(_) => {
                        this.problems.private = Some(KeyError::NotAPrivateKey.to_string().into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problems = Problems::default();
        let private = Secret::new(self.private.read(cx).value().to_string());
        let passphrase = Secret::new(self.passphrase.read(cx).value().to_string());
        // Encrypted keys are slow to open on purpose, so keep that off the interface thread.
        let work = cx.background_executor().spawn(async move {
            let info = inspect(private.expose(), Some(passphrase.expose()));
            (info, private, passphrase)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (info, private, passphrase) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match info {
                    Ok(info) => {
                        if let Some(key) =
                            this.keys.iter().find(|k| k.fingerprint == info.fingerprint)
                        {
                            this.problems.private = Some(
                                format!(
                                    "This key is already saved as \u{201c}{}\u{201d}.",
                                    key.name
                                )
                                .into(),
                            );
                        } else {
                            let passphrase = Some(passphrase).filter(|p| !p.expose().is_empty());
                            this.save(info, private, passphrase, cx);
                        }
                    }
                    Err(error @ (KeyError::NeedsPassphrase | KeyError::WrongPassphrase)) => {
                        this.wants_passphrase = true;
                        // The field is the last one, and only exists from the next frame on.
                        this.scroll.scroll_to_bottom();
                        this.problems.passphrase = Some(error.to_string().into());
                        this.passphrase
                            .update(cx, |input, cx| input.focus(window, cx));
                    }
                    Err(error) => this.problems.private = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save(
        &self,
        info: KeyInfo,
        private: Secret,
        passphrase: Option<Secret>,
        cx: &mut Context<Self>,
    ) {
        let name = self.name.read(cx).value().trim().to_owned();
        cx.emit(KeysEvent::Save(StoredKey {
            id: KeyId::new(),
            name: if name.is_empty() {
                info.algorithm.clone()
            } else {
                name
            },
            algorithm: info.algorithm,
            fingerprint: info.fingerprint,
            private,
            passphrase,
        }));
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.problems = Problems::default();
        if self.private.read(cx).value().trim().is_empty() {
            let created = create().and_then(|key| Ok((inspect(&key, None)?, key)));
            match created {
                Ok((info, key)) => self.save(info, Secret::new(key.to_string()), None, cx),
                Err(error) => self.problems.page = Some(error.to_string().into()),
            }
        } else {
            // Saving clears the form, and this may be the only copy.
            self.problems.private = Some("To create a new key instead, clear this field.".into());
        }
        cx.notify();
    }

    fn list(&self, cx: &Context<Self>) -> AnyElement {
        if self.keys.is_empty() {
            return div()
                .id("keys-empty")
                .role(Role::Status)
                .test_support()
                .aria_label("No keys yet")
                .child(ui::hint("No keys yet. Add one below.", cx))
                .into_any_element();
        }
        let rows = self.keys.iter().map(|key| {
            let id = key.id;
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_medium().child(key.name.clone()))
                        .child(ui::hint(key.algorithm.clone(), cx))
                        // Never shortened, because people compare all of it.
                        .child(ui::hint(key.fingerprint.clone(), cx)),
                )
                .child(
                    Button::new(SharedString::from(format!("key-copy-{id}")))
                        .label("Copy public key")
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(KeysEvent::CopyPublic(id))),
                        ),
                )
                .child(
                    Button::new(SharedString::from(format!("key-delete-{id}")))
                        .ghost()
                        .label("Delete")
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(KeysEvent::Delete(id)))),
                )
                .into_any_element()
        });
        ui::rows(rows, cx)
    }
}

impl Render for KeysPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = |id: &'static str, label: &'static str, state, problem: Option<_>| {
            let control = Input::new(state).id(id).aria_label(label);
            ui::field(id, label, control, problem, cx)
        };
        let page = div()
            .v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child("Keys"))
            .child(self.list(cx))
            .children(
                self.problems
                    .page
                    .clone()
                    .map(|text| ui::error("key-error", text, cx)),
            )
            .child(div().pt_2().font_semibold().child("Add a key"))
            .child(ui::hint(
                "Import a key that you have, or create one that exists only in this vault.",
                cx,
            ))
            .child(input("key-name", "Name", &self.name, None))
            .child(ui::field(
                "key-private",
                "Private key",
                div()
                    .id("key-private")
                    .test_support()
                    .child(Textarea::new(&self.private).aria_label("Private key")),
                self.problems.private.as_ref(),
                cx,
            ))
            .when(self.wants_passphrase, |page| {
                page.child(input(
                    "key-passphrase",
                    "Passphrase",
                    &self.passphrase,
                    self.problems.passphrase.as_ref(),
                ))
            });
        let actions = div()
            .flex()
            .gap_2()
            .child(
                Button::new("key-import")
                    .primary()
                    .label("Import")
                    .loading(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
            )
            .child(
                Button::new("key-file")
                    .label("Choose file")
                    .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
            )
            .child(
                Button::new("key-create")
                    .label("Create a new key")
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            );
        ui::page(&self.scroll, page, actions, cx)
    }
}
