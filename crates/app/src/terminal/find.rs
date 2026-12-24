//! The bar for finding text in a terminal and its history.

use gpui_kit::{
    AnyElement, Context, Entity, Focusable, IntoElement, Role, Subscription, TestSupportExt,
    Window,
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    px,
};
use termirust_terminal::Step;

use super::TerminalView;
use crate::{
    actions::{CloseFind, FIND},
    ui,
};

pub(super) struct FindBar {
    text: Entity<InputState>,
    found: bool,
    _events: Subscription,
}

impl TerminalView {
    /// Opens the bar, or goes back to it.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let text = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            let _events = cx.subscribe_in(&text, window, |this, _, event, _, cx| match event {
                InputEvent::Change => this.look(Step::Nearest, cx),
                InputEvent::PressEnter { shift: false, .. } => this.look(Step::Up, cx),
                InputEvent::PressEnter { shift: true, .. } => this.look(Step::Down, cx),
                _ => {}
            });
            self.find = Some(FindBar {
                text,
                found: false,
                _events,
            });
        }
        if let Some(bar) = &self.find {
            bar.text.update(cx, |text, cx| {
                text.focus(window, cx);
                text.select_all(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn is_finding(&self, window: &Window, cx: &Context<Self>) -> bool {
        let bar = self.find.as_ref();
        bar.is_some_and(|bar| bar.text.read(cx).focus_handle(cx).is_focused(window))
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.terminal.clear_find();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The end of the history is the usual place to start, so further back comes first.
    fn look(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else {
            return;
        };
        let text = bar.text.read(cx).value();
        if text.is_empty() {
            self.terminal.clear_find();
            bar.found = false;
        } else {
            bar.found = self.terminal.find(&text, step);
        }
        cx.notify();
    }

    pub(super) fn find_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let bar = self.find.as_ref()?;
        let nothing = !bar.found && !bar.text.read(cx).value().is_empty();
        let step = |id: &'static str, label: &'static str, icon: IconName, step: Step| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .disabled(!bar.found)
                .on_click(cx.listener(move |this, _, _, cx| this.look(step, cx)))
        };
        let bar = div()
            .id("find")
            .key_context(FIND)
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| this.close_find(window, cx)))
            .absolute()
            .occlude()
            .top_2()
            .right_4()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow_md()
            .child(
                div().w(px(180.)).child(
                    Input::new(&bar.text)
                        .id("find-text")
                        .aria_label("Find in this terminal")
                        .small(),
                ),
            )
            .when(nothing, |row| {
                row.child(
                    div()
                        .id("find-none")
                        .role(Role::Status)
                        .test_support()
                        .aria_label("No matches")
                        .px_1()
                        .child(ui::hint("No matches", cx)),
                )
            })
            .child(step(
                "find-up",
                "Previous match",
                IconName::ChevronUp,
                Step::Up,
            ))
            .child(step(
                "find-down",
                "Next match",
                IconName::ChevronDown,
                Step::Down,
            ))
            .child(
                Button::new("find-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip("Close")
                    .accessibility_label("Close")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        Some(bar.into_any_element())
    }
}
