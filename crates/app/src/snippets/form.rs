//! Adding and editing one snippet.

use gpui_kit::{
    Context, Entity, EventEmitter, IntoElement, Render, ScrollHandle, SharedString, Subscription,
    TestSupportExt, Window,
    component::{
        ActiveTheme, StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
    },
    div,
    prelude::*,
};
use plainshell_vault::{Snippet, SnippetId};

use crate::ui;

pub enum SnippetFormEvent {
    Save(Snippet),
    Cancel,
    Delete(SnippetId),
}

#[derive(Default)]
struct Problems {
    name: Option<SharedString>,
    command: Option<SharedString>,
    form: Option<SharedString>,
}

pub struct SnippetForm {
    editing: Option<SnippetId>,
    name: Entity<InputState>,
    command: Entity<TextareaState>,
    problems: Problems,
    /// Used to notice unsaved changes.
    original: [SharedString; 2],
    scroll: ScrollHandle,
    _enter: Subscription,
}

impl EventEmitter<SnippetFormEvent> for SnippetForm {}

impl SnippetForm {
    pub fn new(snippet: Option<&Snippet>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = snippet.map(|s| s.name.clone()).unwrap_or_default();
        let command = snippet.map(|s| s.command.clone()).unwrap_or_default();
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Free disk space")
                .default_value(name)
        });
        let command = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 10)
                .placeholder("df -h")
                .default_value(command)
        });
        let _enter = cx.subscribe_in(&name, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save(window, cx);
            }
        });
        name.update(cx, |input, cx| input.focus(window, cx));
        let mut form = Self {
            editing: snippet.map(|s| s.id),
            name,
            command,
            problems: Problems::default(),
            original: Default::default(),
            scroll: ScrollHandle::new(),
            _enter,
        };
        form.original = form.texts(cx);
        form
    }

    fn texts(&self, cx: &Context<Self>) -> [SharedString; 2] {
        [self.name.read(cx).value(), self.command.read(cx).value()]
    }

    pub fn has_changes(&self, cx: &Context<Self>) -> bool {
        self.texts(cx) != self.original
    }

    /// Shows why saving failed and keeps what was typed.
    pub fn show_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.problems.form = Some(message.into());
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [name, command] = self.texts(cx);
        let name = name.trim().to_owned();
        // Text from Windows ends lines in a way that shells take for part of the command.
        let command = command.replace("\r\n", "\n").trim().to_owned();
        self.problems = Problems::default();
        if command.is_empty() {
            self.problems.command = Some("Enter a command.".into());
            self.command.update(cx, |input, cx| input.focus(window, cx));
        }
        if name.is_empty() {
            self.problems.name = Some("Enter a name.".into());
            self.name.update(cx, |input, cx| input.focus(window, cx));
        }
        if !name.is_empty() && !command.is_empty() {
            cx.emit(SnippetFormEvent::Save(Snippet {
                id: self.editing.unwrap_or_else(SnippetId::new),
                name,
                command,
            }));
        }
        cx.notify();
    }
}

impl Render for SnippetForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problems = &self.problems;
        let form = div()
            .v_flex()
            .gap_4()
            .child(div().text_xl().font_semibold().child(match self.editing {
                Some(_) => "Edit snippet",
                None => "New snippet",
            }))
            .child(ui::field(
                "snippet-name",
                "Name",
                Input::new(&self.name).id("snippet-name").aria_label("Name"),
                problems.name.as_ref(),
                cx,
            ))
            .child(ui::field(
                "snippet-command",
                "Command",
                div()
                    .id("snippet-command")
                    .test_support()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(Textarea::new(&self.command).aria_label("Command")),
                problems.command.as_ref(),
                cx,
            ))
            .child(ui::hint(
                "Do not save passwords in a command. Other people on the server may be able to \
                 see commands while they run.",
                cx,
            ));
        let actions = div()
            .v_flex()
            .gap_2()
            .children(
                problems
                    .form
                    .clone()
                    .map(|text| ui::error("snippet-error", text, cx)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("snippet-save")
                            .primary()
                            .label("Save")
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .child(
                        Button::new("snippet-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SnippetFormEvent::Cancel))),
                    )
                    .child(div().flex_1())
                    .children(self.editing.map(|id| {
                        Button::new("snippet-delete")
                            .danger()
                            .outline()
                            .label("Delete")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SnippetFormEvent::Delete(id));
                            }))
                    })),
            );
        ui::page(&self.scroll, form, actions, cx)
    }
}
