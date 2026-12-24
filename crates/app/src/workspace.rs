//! The main window: a sidebar next to the open page.

use std::rc::Rc;

use gpui_kit::{
    App, Context, IntoElement, Render, Role, TestSupportExt, Window,
    component::{
        ActiveTheme, StyledExt,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px,
};
use termirust_vault::Vault;

use crate::ui;

const SIDEBAR_WIDTH: f32 = 240.;

pub struct Workspace {
    _vault: Vault,
    lock: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl Workspace {
    pub fn new(
        vault: Vault,
        lock: impl Fn(&mut Window, &mut App) + 'static,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Self {
        Self {
            _vault: vault,
            lock: Rc::new(lock),
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let lock = self.lock.clone();
        let sidebar = div()
            .v_flex()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .p_3()
            .gap_2()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(Button::new("new-host").primary().label("New host"))
            .child(div().flex_1())
            .child(
                Button::new("lock")
                    .ghost()
                    .label("Lock")
                    .on_click(move |_, window, cx| {
                        let lock = lock.clone();
                        window.defer(cx, move |window, cx| lock(window, cx));
                    }),
            );
        let empty = div()
            .id("hosts-empty")
            .role(Role::Status)
            .test_support()
            .aria_label("No hosts yet")
            .v_flex()
            .items_center()
            .gap_1()
            .child(div().text_lg().font_semibold().child("No hosts yet"))
            .child(ui::hint("Servers you save will appear here.", cx));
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
                    .child(empty),
            )
    }
}
