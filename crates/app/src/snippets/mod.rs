//! Saved commands: the list, and adding and editing one.

mod form;
mod page;

use gpui_kit::{Context, Window, component::input::InputState, prelude::*};
use plainshell_vault::SnippetId;

pub use form::SnippetForm;
use form::SnippetFormEvent;
pub use page::first_line;

use crate::workspace::{Destination, Page, Workspace};

impl Workspace {
    pub(crate) fn open_snippets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search snippets"));
        let _changed = cx.observe(&search, |_, _, cx| cx.notify());
        if !self.vault.contents().snippets.is_empty() {
            search.update(cx, |search, cx| search.focus(window, cx));
        }
        self.page = Page::Snippets {
            search,
            scroll: Default::default(),
            _changed,
        };
    }

    pub(crate) fn open_snippet_form(
        &mut self,
        id: Option<SnippetId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snippets = &self.vault.contents().snippets;
        let snippet = id.and_then(|id| snippets.iter().find(|s| s.id == id));
        let form = cx.new(|cx| SnippetForm::new(snippet, window, cx));
        let _events = cx.subscribe_in(&form, window, |this, form, event, window, cx| match event {
            SnippetFormEvent::Save(snippet) => {
                let snippet = snippet.clone();
                match this.change(|c| c.upsert_snippet(snippet), window, cx) {
                    Ok(()) => this.go(Destination::Snippets, window, cx),
                    Err(error) => {
                        form.update(cx, |form, cx| form.show_error(error.to_string(), cx));
                    }
                }
            }
            SnippetFormEvent::Cancel => this.leave_for(Destination::Snippets, window, cx),
            SnippetFormEvent::Delete(id) => this.ask_to_delete_snippet(*id, window, cx),
        });
        self.page = Page::Snippet { form, _events };
    }

    fn ask_to_delete_snippet(
        &mut self,
        id: SnippetId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snippets = &self.vault.contents().snippets;
        let Some(snippet) = snippets.iter().find(|s| s.id == id) else {
            return;
        };
        self.confirm(
            format!("Delete \u{201c}{}\u{201d}?", snippet.name),
            "This removes the saved command. It cannot be recovered.",
            "Delete",
            move |this, window, cx| match this.change(|c| c.remove_snippet(id), window, cx) {
                Ok(()) => this.go(Destination::Snippets, window, cx),
                Err(error) => {
                    if let Page::Snippet { form, .. } = &this.page {
                        form.update(cx, |form, cx| form.show_error(error.to_string(), cx));
                    }
                }
            },
            window,
            cx,
        );
    }
}
