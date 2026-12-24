//! The main window: a sidebar next to the open tabs.

use gpui_kit::{
    Context, FontWeight, IntoElement, Render, Role, TestSupportExt, Window, component::ActiveTheme,
    div, prelude::*, px,
};

const SIDEBAR_WIDTH: f32 = 240.;

#[derive(Default)]
pub struct Workspace;

impl Workspace {
    pub fn new() -> Self {
        Self
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        let sidebar = div()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .p_4()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child("Hosts");

        let empty_state = div()
            .id("hosts-empty")
            .role(Role::Status)
            .test_support()
            .aria_label("No hosts yet")
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("No hosts yet"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Servers you save will appear here."),
            );

        div()
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(empty_state),
            )
    }
}
