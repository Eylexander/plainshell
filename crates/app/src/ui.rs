//! Small pieces shared by several screens.

use gpui_kit::{
    AnyElement, App, ClickEvent, IntoElement, Pixels, Role, ScrollHandle, SharedString,
    TestSupportExt, Window,
    component::{
        ActiveTheme, IconName, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    div,
    prelude::*,
    px,
};
use plainshell_vault::Host;

const PAGE_WIDTH: Pixels = px(560.);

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
                .child(div().w_full().max_w(PAGE_WIDTH).p_6().child(fields)),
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
        .rounded(cx.theme().radius)
        .children(rows.into_iter().enumerate().map(|(i, row)| {
            div()
                .px_3()
                .py_2()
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

/// A tab's title, with a button to close it while the usual one is left out.
pub fn tab_with_close(
    title: impl IntoElement,
    busy: bool,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(title)
        .when(busy, |title| {
            title.child(
                Button::new("close-busy")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .accessibility_label("Close")
                    .tab_stop(false)
                    .on_click(close),
            )
        })
        .into_any_element()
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
