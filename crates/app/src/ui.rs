//! Small pieces shared by several screens.

use gpui_kit::{
    AnyElement, App, Decorations, Div, Entity, IntoElement, Pixels, Role, ScrollHandle,
    SharedString, TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, StyledExt, TitleBar,
        button::{Button, ButtonVariants},
        input::{Input, InputState},
        scroll::ScrollableElement,
    },
    div,
    prelude::*,
    px, rgb,
};
use plainshell_vault::Host;

use crate::{actions::CloseWindow, theme};

const PAGE_WIDTH: Pixels = px(608.);
const TOOL_HEIGHT: Pixels = px(40.);
const TOOL_RADIUS: Pixels = px(11.);

/// How round what a tab shows is.
pub const PANE_RADIUS: Pixels = px(12.);

/// The top of the window, with room for tabs.
pub fn title_bar(cx: &App) -> TitleBar {
    TitleBar::new()
        .h(px(48.))
        .bg(theme::look(cx).bar)
        // Only Linux needs this. The others ask the window by themselves.
        .on_close_window(|_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx))
}

/// Whether the desktop draws a title bar of its own above the window.
pub fn has_system_bar(window: &Window) -> bool {
    // Elsewhere the answer means something else.
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server)
}

/// The app's icon: two lines, or two hosts, and the cursor.
pub fn logo(size: Pixels) -> impl IntoElement {
    // In the units of `packaging/icon.svg`.
    let part = |x: f32, y: f32, width: f32, height: f32, color: u32| {
        div()
            .absolute()
            .left(size * ((x - 8.) / 240.))
            .top(size * ((y - 8.) / 240.))
            .w(size * (width / 240.))
            .h(size * (height / 240.))
            .rounded(size * (12. / 240.))
            .bg(rgb(color))
    };
    div()
        .relative()
        .flex_none()
        .size(size)
        .rounded(size * (52. / 240.))
        .bg(rgb(0x2458d3))
        .child(part(48., 72., 160., 40., 0xffffff))
        .child(part(48., 144., 80., 40., 0xffffff))
        .child(part(152., 136., 56., 56., 0xffb454))
}

/// One of several things to go to, and whether it is the one in view.
pub fn choice<E: InteractiveElement + Styled>(item: E, shown: bool, cx: &App) -> E {
    let (behind, theme) = (theme::look(cx).shown, cx.theme());
    let text = theme.foreground;
    // The one in view has a style for the pointer too. Without, the toolkit would still think it
    // is pointed at once another one is in view.
    if shown {
        item.bg(behind)
            .text_color(text)
            .hover(move |item| item.bg(behind))
    } else {
        item.text_color(theme.muted_foreground)
            .hover(move |item| item.bg(behind.opacity(0.5)).text_color(text))
    }
}

/// The frame around what a tab shows, or a part of it.
pub fn pane(cx: &App) -> Div {
    div()
        .relative()
        .v_flex()
        .size_full()
        .overflow_hidden()
        .rounded(PANE_RADIUS)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

/// What a page offers, above its list.
pub fn toolbar(search: impl IntoElement, button: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_6()
        .pt_6()
        .pb_4()
        .child(search)
        .child(button)
}

pub fn search(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    cx: &App,
) -> Input {
    let input = Input::new(state).id(id).aria_label(label);
    // The field has a method of the same name, for text with several lines.
    Styled::h(input, TOOL_HEIGHT)
        .rounded(TOOL_RADIUS)
        .bg(theme::look(cx).card)
        .cleanable(true)
        .prefix(Icon::new(IconName::Search).text_color(cx.theme().muted_foreground))
}

/// The one thing that a page is most often opened for.
pub fn main_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .primary()
        .icon(IconName::Plus)
        .label(label)
        .h(TOOL_HEIGHT)
        .px_4()
        .rounded(TOOL_RADIUS)
}

/// Next to the main one.
pub fn second_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .label(label)
        .h(TOOL_HEIGHT)
        .px_4()
        .rounded(TOOL_RADIUS)
}

/// Stands in for a list with nothing in it, with a way to change that if there is one.
pub fn nothing(
    id: &'static str,
    title: &'static str,
    text: &'static str,
    action: Option<Button>,
    cx: &App,
) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id(id)
                .role(Role::Status)
                .test_support()
                .aria_label(title)
                .v_flex()
                .items_center()
                .gap_1()
                .child(div().text_lg().font_semibold().child(title))
                .child(hint(text, cx))
                .children(action.map(|button| div().pt_3().child(button))),
        )
        .into_any_element()
}

/// A page whose fields scroll while its actions stay in reach at the bottom.
pub fn page(
    scroll: &ScrollHandle,
    fields: impl IntoElement,
    actions: impl IntoElement,
    cx: &App,
) -> AnyElement {
    div()
        .v_flex()
        .size_full()
        .child(plain_page(scroll, fields))
        .child(
            div()
                .flex_none()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .w_full()
                        .max_w(PAGE_WIDTH)
                        .px_6()
                        .py_3()
                        .child(actions),
                ),
        )
        .into_any_element()
}

/// A page without actions.
pub fn plain_page(scroll: &ScrollHandle, fields: impl IntoElement) -> AnyElement {
    scrolled(scroll, div().max_w(PAGE_WIDTH).p_6().child(fields))
}

/// What is below a toolbar.
pub fn wide_page(scroll: &ScrollHandle, list: impl IntoElement) -> AnyElement {
    scrolled(scroll, div().px_6().pb_6().child(list))
}

fn scrolled(scroll: &ScrollHandle, content: Div) -> AnyElement {
    div()
        .relative()
        .flex_1()
        .w_full()
        .h_full()
        .min_h_0()
        .child(
            div()
                .id("page")
                .test_support()
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(content.w_full()),
        )
        .vertical_scrollbar(scroll)
        .into_any_element()
}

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

/// Rows with lines between them, in a frame.
pub fn rows(rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> AnyElement {
    div()
        .v_flex()
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius_lg)
        .bg(theme::look(cx).card)
        .children(rows.into_iter().enumerate().map(|(i, row)| {
            div()
                .px_4()
                .py_3()
                .when(i > 0, |row| {
                    row.border_t_1().border_color(cx.theme().border)
                })
                .child(row)
        }))
        .into_any_element()
}

/// A number of bytes, short enough to compare at a glance.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64 / 1024.;
    let mut unit = 0;
    // Rounding must not give 1024 of anything.
    while size >= 1023.5 && unit + 1 < UNITS.len() {
        size /= 1024.;
        unit += 1;
    }
    let decimals = usize::from(size < 9.95);
    format!("{size:.decimals$} {}", UNITS[unit])
}

/// Where a host is, short enough for a list. The port only shows when it is an unusual one.
pub fn place(host: &Host) -> String {
    match host.port {
        22 => format!("{}@{}", host.username, host.address),
        port => format!("{}@{}, port {port}", host.username, host.address),
    }
}

/// Secondary text.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_are_short() {
        let shown = [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KB"),
            (1536, "1.5 KB"),
            (10 * 1024, "10 KB"),
            (1024 * 1024 - 1, "1.0 MB"),
            (3 << 30, "3.0 GB"),
            (u64::MAX, "16384 PB"),
        ];
        for (bytes, text) in shown {
            assert_eq!(size(bytes), text);
        }
    }
}
