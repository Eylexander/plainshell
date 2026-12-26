//! The page that shows what a file has, before any of it is saved.

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, Context, EventEmitter, IntoElement, PathPromptOptions, Render, Role, ScrollHandle,
    SharedString, TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, StyledExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
    },
    div,
    prelude::*,
};
use plainshell_vault::{Auth, Host, HostId, StoredKey};

use super::{Candidate, Known, Loaded, Person, load};
use crate::ui;

pub enum ImportEvent {
    Import {
        hosts: Vec<Host>,
        /// Those that the hosts use and the vault does not have.
        keys: Vec<StoredKey>,
    },
    Cancel,
}

pub struct ImportPage {
    person: Person,
    known: Arc<Known>,
    /// The user has a configuration for `ssh`.
    has_config: bool,
    busy: bool,
    loaded: Option<Loaded>,
    chosen: HashSet<HostId>,
    problem: Option<SharedString>,
    scroll: ScrollHandle,
}

impl EventEmitter<ImportEvent> for ImportPage {}

impl ImportPage {
    pub fn new(person: Person, known: Known) -> Self {
        Self {
            has_config: person.has_ssh_config(),
            person,
            known: Arc::new(known),
            busy: false,
            loaded: None,
            chosen: HashSet::new(),
            problem: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn show_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.problem = Some(message.into());
        self.scroll.set_offset(Default::default());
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
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.open(path, cx));
            }
        })
        .detach();
    }

    /// Reads the user's own configuration for `ssh`.
    pub fn open_config(&mut self, cx: &mut Context<Self>) {
        self.open(self.person.ssh_config(), cx);
    }

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        let (person, known) = (self.person.clone(), self.known.clone());
        let work = cx
            .background_executor()
            .spawn(async move { load(&path, &person, &known) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(loaded) => {
                        let new = loaded.hosts.iter().filter(|c| c.new);
                        this.chosen = new.map(|c| c.host.id).collect();
                        this.loaded = Some(loaded);
                    }
                    Err(problem) => {
                        this.loaded = None;
                        this.chosen.clear();
                        this.problem = Some(problem.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let chosen = loaded.hosts.iter().map(|c| &c.host);
        let hosts: Vec<_> = chosen
            .filter(|h| self.chosen.contains(&h.id))
            .cloned()
            .collect();
        if hosts.is_empty() {
            return;
        }
        let used = |key: &&StoredKey| hosts.iter().any(|h| h.auth == Auth::Key(key.id));
        let keys = loaded.keys.iter().filter(used).cloned().collect();
        cx.emit(ImportEvent::Import { hosts, keys });
    }

    fn choose(&mut self, id: HostId, chosen: bool, cx: &mut Context<Self>) {
        if chosen {
            self.chosen.insert(id);
        } else {
            self.chosen.remove(&id);
        }
        cx.notify();
    }

    fn choose_all(&mut self, chosen: bool, cx: &mut Context<Self>) {
        self.chosen.clear();
        if chosen && let Some(loaded) = &self.loaded {
            self.chosen.extend(loaded.hosts.iter().map(|c| c.host.id));
        }
        cx.notify();
    }

    fn sources(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .gap_2()
            .when(self.has_config, |row| {
                row.child(
                    Button::new("import-config")
                        .label("Use my SSH config")
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.open_config(cx))),
                )
            })
            .child(
                Button::new("import-file")
                    .label("Choose a file\u{2026}")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
            )
            .into_any_element()
    }

    fn list(&self, loaded: &Loaded, cx: &Context<Self>) -> AnyElement {
        let all = self.chosen.len() == loaded.hosts.len();
        let found = match loaded.hosts.len() {
            1 => "1 host found".into(),
            n => format!("{n} hosts found"),
        };
        let skipped = match loaded.skipped {
            0 => None,
            1 => Some("1 other entry cannot be used.".to_owned()),
            n => Some(format!("{n} other entries cannot be used.")),
        };
        div()
            .v_flex()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("import-found")
                            .role(Role::Status)
                            .test_support()
                            .aria_label(found.clone())
                            .font_semibold()
                            .child(found),
                    )
                    .child(
                        Button::new("import-all")
                            .label(if all { "Choose none" } else { "Choose all" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_all(!all, cx);
                            })),
                    ),
            )
            .child(ui::rows(
                loaded
                    .hosts
                    .iter()
                    .map(|c| self.row(c, cx))
                    .collect::<Vec<_>>(),
                cx,
            ))
            .children(skipped.map(|text| {
                div()
                    .id("import-skipped")
                    .role(Role::Status)
                    .test_support()
                    .aria_label(text.clone())
                    .child(ui::hint(text, cx))
            }))
            .into_any_element()
    }

    fn row(&self, candidate: &Candidate, cx: &Context<Self>) -> AnyElement {
        let host = &candidate.host;
        let id = host.id;
        let muted = cx.theme().muted_foreground;
        let mut detail = candidate.sign_in.clone();
        if let Some(group) = &host.group {
            detail = format!("{group} \u{b7} {detail}");
        }
        let small = || div().pl_6().text_xs();
        div()
            .id(SharedString::from(format!("import-row-{}", host.name)))
            .role(Role::ListItem)
            .test_support()
            .aria_label(format!("{detail}. {}", candidate.notes.join(" ")))
            .v_flex()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            Checkbox::new(SharedString::from(format!("import-{}", host.name)))
                                .label(host.name.clone())
                                .checked(self.chosen.contains(&id))
                                .on_click(cx.listener(move |this, chosen: &bool, _, cx| {
                                    this.choose(id, *chosen, cx);
                                })),
                        ),
                    )
                    .child(
                        div()
                            .max_w_1_2()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(ui::place(host)),
                    ),
            )
            .child(small().text_color(muted).child(detail))
            .children(
                candidate
                    .notes
                    .iter()
                    .map(|note| small().child(note.clone())),
            )
            .into_any_element()
    }
}

impl Render for ImportPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fields = div()
            .v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child("Import hosts"))
            .child(ui::hint(
                "From an SSH config file, or a CSV file with the same columns as in Termius. You \
                 choose what to keep before anything is saved.",
                cx,
            ))
            .child(self.sources(cx))
            .children(
                self.problem
                    .clone()
                    .map(|text| ui::error("import-error", text, cx)),
            )
            .children(self.loaded.as_ref().map(|loaded| self.list(loaded, cx)));
        let label = match self.chosen.len() {
            0 => "Import".into(),
            1 => "Import 1 host".into(),
            n => format!("Import {n} hosts"),
        };
        let actions = div()
            .flex()
            .gap_2()
            .child(
                Button::new("import-start")
                    .primary()
                    .label(label)
                    .disabled(self.chosen.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
            )
            .child(
                Button::new("import-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Cancel))),
            );
        ui::page(&self.scroll, fields, actions, cx)
    }
}
