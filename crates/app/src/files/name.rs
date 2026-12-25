//! Asks for the name of a new folder, or a new name for something.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, Context, Entity, IntoElement, Render, SharedString, Task, Window,
    component::{
        StyledExt, WindowExt,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
};
use plainshell_ssh::files::Answer;

use crate::ui;

type Submit = dyn Fn(&str, &mut App) -> Answer<()>;
type Done = dyn Fn(String, &mut Window, &mut App);

/// The question stays open until the name was accepted.
struct NameForm {
    input: Entity<InputState>,
    error: Option<SharedString>,
    submit: Rc<Submit>,
    done: Rc<Done>,
    waiting: Option<Task<()>>,
    _changed: gpui_kit::Subscription,
}

/// Opens the question. `submit` starts the work, and `done` is called once it has succeeded.
pub fn ask(
    title: impl Into<SharedString>,
    action: &'static str,
    name: &str,
    submit: impl Fn(&str, &mut App) -> Answer<()> + 'static,
    done: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|cx| {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_owned()));
        let _changed = cx.subscribe(&input, |this: &mut NameForm, _, event, cx| {
            if matches!(event, InputEvent::Change) && this.error.take().is_some() {
                cx.notify();
            }
        });
        NameForm {
            input,
            error: None,
            submit: Rc::new(submit),
            done: Rc::new(done),
            waiting: None,
            _changed,
        }
    });
    let title = title.into();
    let just_opened = Cell::new(true);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        if just_opened.replace(false) {
            form.read(cx).input.clone().update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        let submitted = form.clone();
        dialog
            .title(title.clone())
            .child(form.clone())
            .confirm()
            .ok_text(action)
            .on_ok(move |_, window, cx| {
                submitted.update(cx, |form, cx| form.submit(window, cx));
                false
            })
    });
}

impl NameForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting.is_some() {
            return;
        }
        let name = self.input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.error = Some("Enter a name.".into());
            cx.notify();
            return;
        }
        let answer = (self.submit)(&name, cx);
        // Cancelling closes the dialog, which drops this and with it the wait.
        self.waiting = Some(cx.spawn_in(window, async move |this, cx| {
            let result = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.waiting = None;
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        (this.done.clone())(name, window, cx);
                    }
                    Err(error) => {
                        this.error = Some(error.to_string().into());
                        cx.notify();
                    }
                }
            });
        }));
    }
}

impl Render for NameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap_1()
            .child(Input::new(&self.input).id("name").aria_label("Name"))
            .children(
                self.error
                    .as_ref()
                    .map(|text| ui::error("name-error", text.clone(), cx)),
            )
    }
}
