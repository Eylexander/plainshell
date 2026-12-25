//! What is shown instead of a terminal: questions before signing in, and failures.

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render,
    Role, SharedString, Subscription, TestSupportExt, Window,
    component::{
        ActiveTheme, StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    px,
};
use plainshell_ssh::{Identity, Prompt, Reply, Zeroizing};

use crate::ui;

/// A centred message with buttons below it.
pub fn card(
    title: impl Into<SharedString>,
    body: impl IntoElement,
    buttons: impl IntoIterator<Item = Button>,
    cx: &App,
) -> AnyElement {
    div()
        .id("card")
        .test_support()
        .absolute()
        .inset_0()
        .occlude()
        .overflow_y_scroll()
        .rounded(ui::PANE_RADIUS - px(1.))
        .bg(cx.theme().background)
        .child(
            div()
                .min_h_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    div()
                        .v_flex()
                        .gap_4()
                        .w_full()
                        .max_w(px(460.))
                        .child(div().text_lg().font_semibold().child(title.into()))
                        .child(body)
                        .child(div().flex().flex_wrap().gap_2().children(buttons)),
                ),
        )
        .into_any_element()
}

/// A server's identity, written out in full so that it can be compared.
pub fn identity(
    id: &'static str,
    label: &'static str,
    identity: &Identity,
    cx: &App,
) -> AnyElement {
    let fingerprint = SharedString::from(identity.fingerprint.clone());
    div()
        .v_flex()
        .gap_1()
        .child(ui::hint(format!("{label} ({})", identity.algorithm), cx))
        .child(
            div()
                .id(id)
                .role(Role::Label)
                .test_support()
                .aria_label(fingerprint.clone())
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .font_family(cx.theme().mono_font_family.clone())
                .text_sm()
                .child(fingerprint),
        )
        .into_any_element()
}

pub struct Answered;

/// The questions a server asks while signing in.
pub struct AskForm {
    text: SharedString,
    fields: Vec<(SharedString, Entity<InputState>)>,
    answer: Option<Reply<Vec<Zeroizing<String>>>>,
    _enter: Vec<Subscription>,
}

impl EventEmitter<Answered> for AskForm {}

impl AskForm {
    pub fn new(
        text: String,
        prompts: Vec<Prompt>,
        answer: Reply<Vec<Zeroizing<String>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields: Vec<_> = prompts
            .into_iter()
            .map(|prompt| {
                let input = cx.new(|cx| InputState::new(window, cx).masked(!prompt.echo));
                (SharedString::from(prompt.text), input)
            })
            .collect();
        let _enter = (0..fields.len())
            .map(|ix| {
                cx.subscribe_in(&fields[ix].1, window, move |this, _, event, window, cx| {
                    if !matches!(event, InputEvent::PressEnter { .. }) {
                        return;
                    }
                    match this.fields.get(ix + 1) {
                        Some((_, next)) => next.update(cx, |next, cx| next.focus(window, cx)),
                        None => this.submit(cx),
                    }
                })
            })
            .collect();
        Self {
            text: text.into(),
            fields,
            answer: Some(answer),
            _enter,
        }
    }

    /// The field to type in first.
    pub fn first(&self, cx: &App) -> Option<FocusHandle> {
        let (_, input) = self.fields.first()?;
        Some(input.read(cx).focus_handle(cx))
    }

    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if let Some(answer) = self.answer.take() {
            let values = self.fields.iter().map(|(_, input)| input.read(cx).value());
            answer.send(values.map(|v| Zeroizing::new(v.to_string())).collect());
            cx.emit(Answered);
        }
    }
}

impl Render for AskForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap_4()
            .when(!self.text.is_empty(), |form| {
                form.child(
                    div()
                        .id("ask-text")
                        .role(Role::Status)
                        .test_support()
                        .aria_label(self.text.clone())
                        .text_sm()
                        .child(self.text.clone()),
                )
            })
            .children(self.fields.iter().enumerate().map(|(ix, (label, input))| {
                div()
                    .v_flex()
                    .gap_1()
                    .child(div().text_sm().font_medium().child(label.clone()))
                    .child(
                        Input::new(input)
                            .id(SharedString::from(format!("ask-{ix}")))
                            .aria_label(label.clone()),
                    )
            }))
            .child(
                Button::new("ask-submit")
                    .primary()
                    .label("Continue")
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
    }
}
