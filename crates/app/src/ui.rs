//! Small pieces shared by several screens.

use gpui_kit::{
    AnyElement, App, IntoElement, Role, SharedString, TestSupportExt,
    component::{ActiveTheme, StyledExt},
    div,
    prelude::*,
};

/// An error next to the thing that caused it, announced by screen readers.
pub fn error(id: impl Into<SharedString>, text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let text = text.into();
    div()
        .id(id.into())
        .role(Role::Alert)
        .test_support()
        .aria_label(text.clone())
        .text_sm()
        .text_color(cx.theme().danger)
        .child(text)
        .into_any_element()
}

/// A label above a control, with an optional error below it. The error's ID is `{id}-error`.
pub fn field(
    id: &str,
    label: &'static str,
    control: impl IntoElement,
    message: Option<&SharedString>,
    cx: &App,
) -> AnyElement {
    div()
        .v_flex()
        .gap_1()
        .w_full()
        .child(div().text_sm().font_medium().child(label))
        .child(control)
        .children(message.map(|text| error(format!("{id}-error"), text.clone(), cx)))
        .into_any_element()
}

/// Secondary text.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}
