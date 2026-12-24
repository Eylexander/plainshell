//! Choosing where to run a command. Nothing runs before this page has shown both.

use std::collections::HashSet;

use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, Role, ScrollHandle, SharedString, Subscription,
    TestSupportExt, Window,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputState},
    },
    div,
    prelude::*,
};
use termirust_vault::{Host, HostId, Snippet, SnippetId, by_group, search};

use super::RunView;
use crate::{
    ui,
    workspace::{Destination, Page, Workspace, target},
};

pub struct RunPage {
    snippet: Snippet,
    search: Entity<InputState>,
    chosen: HashSet<HostId>,
    scroll: ScrollHandle,
    _changed: Subscription,
}

impl Workspace {
    pub(crate) fn choose_hosts(
        &mut self,
        id: SnippetId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snippets = &self.vault.contents().snippets;
        let Some(snippet) = snippets.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let _changed = cx.observe(&search, |_, _, cx| cx.notify());
        search.update(cx, |search, cx| search.focus(window, cx));
        self.page = Page::Run(RunPage {
            snippet,
            search,
            chosen: HashSet::new(),
            scroll: ScrollHandle::new(),
            _changed,
        });
    }

    fn run_on_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Run(page) = &self.page else {
            return;
        };
        let contents = self.vault.contents();
        let hosts = by_group(search(&contents.hosts, "")).into_iter();
        let hosts: Vec<_> = hosts
            .flat_map(|(_, hosts)| hosts)
            .filter(|h| page.chosen.contains(&h.id))
            .map(|h| (h.id, h.name.clone().into(), target(contents, h)))
            .collect();
        if hosts.is_empty() {
            return;
        }
        let snippet = page.snippet.clone();
        let view = cx.new(|cx| RunView::new(snippet, hosts, window, cx));
        self.page = Page::Home;
        self.open_run(view, window, cx);
    }

    fn choose(&mut self, hosts: &[HostId], chosen: bool, cx: &mut Context<Self>) {
        if let Page::Run(page) = &mut self.page {
            for host in hosts {
                if chosen {
                    page.chosen.insert(*host);
                } else {
                    page.chosen.remove(host);
                }
            }
            cx.notify();
        }
    }

    pub(crate) fn run_page(&self, page: &RunPage, cx: &Context<Self>) -> AnyElement {
        let saved = &self.vault.contents().hosts;
        let query = page.search.read(cx).value();
        let found: HashSet<_> = search(saved, &query).into_iter().map(|h| h.id).collect();
        // Chosen hosts stay in view, so nobody forgets one.
        let shown = saved
            .iter()
            .filter(|h| found.contains(&h.id) || page.chosen.contains(&h.id));
        let shown: Vec<_> = by_group(shown.collect())
            .into_iter()
            .flat_map(|(_, hosts)| hosts)
            .collect();

        let list = if saved.is_empty() {
            empty("No hosts yet", cx)
        } else if shown.is_empty() {
            empty("No matching hosts", cx)
        } else {
            ui::rows(shown.iter().map(|h| host_row(h, page, cx)), cx)
        };
        let ids: Vec<_> = shown.iter().map(|h| h.id).collect();
        let all = !ids.is_empty() && ids.iter().all(|id| page.chosen.contains(id));
        let fields = div()
            .v_flex()
            .gap_4()
            .child(
                div()
                    .text_xl()
                    .font_semibold()
                    .child(format!("Run \u{201c}{}\u{201d}", page.snippet.name)),
            )
            .child(command(&page.snippet.command, cx))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&page.search)
                                .id("run-search")
                                .aria_label("Search hosts")
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .child(
                        Button::new("run-all")
                            .label(if all { "Choose none" } else { "Choose all" })
                            .disabled(ids.is_empty())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose(&ids, !all, cx);
                            })),
                    ),
            )
            .child(list);
        let label = match page.chosen.len() {
            0 => "Choose a host".into(),
            1 => "Run on 1 host".into(),
            n => format!("Run on {n} hosts"),
        };
        let actions = div()
            .flex()
            .gap_2()
            .child(
                Button::new("run-start")
                    .primary()
                    .label(label)
                    .disabled(page.chosen.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.run_on_chosen(window, cx))),
            )
            .child(
                Button::new("run-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.leave_for(Destination::Snippets, window, cx);
                    })),
            );
        ui::page(&page.scroll, fields, actions, cx)
    }
}

fn empty(text: &'static str, cx: &Context<Workspace>) -> AnyElement {
    div()
        .id("run-empty")
        .role(Role::Status)
        .test_support()
        .aria_label(text)
        .child(ui::hint(text, cx))
        .into_any_element()
}

/// All of the command, because this is where people check it.
fn command(command: &str, cx: &Context<Workspace>) -> AnyElement {
    div()
        .id("run-command")
        .role(Role::Label)
        .test_support()
        .aria_label(SharedString::from(command.to_owned()))
        .p_3()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
        .font_family(cx.theme().mono_font_family.clone())
        .text_sm()
        .child(command.to_owned())
        .into_any_element()
}

fn host_row(host: &Host, page: &RunPage, cx: &Context<Workspace>) -> AnyElement {
    let id = host.id;
    let mut detail = format!("{}@{}", host.username, host.address);
    if let Some(group) = &host.group {
        detail += &format!(", {group}");
    }
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div().flex_1().min_w_0().child(
                Checkbox::new(SharedString::from(format!("run-on-{id}")))
                    .label(host.name.clone())
                    .checked(page.chosen.contains(&id))
                    .on_click(cx.listener(move |this, chosen: &bool, _, cx| {
                        this.choose(&[id], *chosen, cx);
                    })),
            ),
        )
        .child(
            div()
                .max_w_1_2()
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(detail),
        )
        .into_any_element()
}
