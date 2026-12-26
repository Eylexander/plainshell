//! The list of snippets.

use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, ScrollHandle, SharedString, TestSupportExt,
    component::{
        ActiveTheme, StyledExt,
        button::{Button, ButtonVariants},
        input::InputState,
    },
    div,
    prelude::*,
};
use plainshell_vault::{Snippet, search_snippets};

use crate::{
    palette::Show,
    ui,
    workspace::{Destination, Workspace},
};

impl Workspace {
    pub(crate) fn snippets_page(
        &self,
        search: &Entity<InputState>,
        scroll: &ScrollHandle,
        cx: &Context<Self>,
    ) -> AnyElement {
        let snippets = &self.vault.contents().snippets;
        let found = search_snippets(snippets, &search.read(cx).value());
        let nothing = match (snippets.is_empty(), found.is_empty()) {
            (true, _) => Some((
                "No snippets yet",
                "Save a command to use it again on any host.",
            )),
            (_, true) => Some(("No matching snippets", "Names and commands are searched.")),
            _ => None,
        };
        let list = match nothing {
            Some((label, text)) => ui::nothing("snippets-empty", label, text, None, cx),
            None => ui::wide_page(
                scroll,
                ui::rows(found.into_iter().map(|s| self.snippet_row(s, cx)), cx),
            ),
        };
        let search = div()
            .flex_1()
            .min_w_0()
            .when(!snippets.is_empty(), |place| {
                place.child(ui::search("snippet-search", "Search snippets", search, cx))
            });
        let new = ui::main_button("new-snippet", "New snippet").on_click(cx.listener(
            |this, _, window, cx| {
                this.leave_for(Destination::NewSnippet, window, cx);
            },
        ));
        div()
            .v_flex()
            .size_full()
            .child(ui::toolbar(search, new))
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }

    fn snippet_row(&self, snippet: &Snippet, cx: &Context<Self>) -> AnyElement {
        let id = snippet.id;
        let row_id = SharedString::from(format!("snippet-{id}"));
        div()
            .id(row_id)
            .test_support()
            .aria_label(snippet.name.clone())
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_medium().child(snippet.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(cx.theme().muted_foreground)
                            .child(first_line(&snippet.command)),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("snippet-run-{id}")))
                    .ghost()
                    .label("Run\u{2026}")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_palette(Show::Snippet(id), window, cx);
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("snippet-edit-{id}")))
                    .ghost()
                    .label("Edit")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.leave_for(Destination::Snippet(id), window, cx);
                    })),
            )
            .into_any_element()
    }
}

/// Enough of a command to recognise it.
pub fn first_line(command: &str) -> SharedString {
    match command.split_once('\n') {
        Some((first, _)) => format!("{first} \u{2026}").into(),
        None => command.to_owned().into(),
    }
}
