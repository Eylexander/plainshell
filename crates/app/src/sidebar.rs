//! The list of hosts, next to whatever is open.

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, IntoElement, Role, SharedString, TestSupportExt, Window,
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        input::Input,
        list::ListItem,
        scroll::ScrollableElement,
    },
    div,
    prelude::*,
    px, transparent_black,
};
use plainshell_vault::{Host, HostId, by_group, search};

use crate::{
    actions::{ConnectHost, FirstHost, HOSTS, LastHost, NextHost, PreviousHost, SEARCH, ToHosts},
    ui,
    workspace::{Destination, Page, Workspace},
};

const SIDEBAR_WIDTH: f32 = 240.;

enum Row<'a> {
    Group(&'a str),
    Host(&'a Host),
}

impl Workspace {
    fn host_row(&self, host: &Host, cx: &Context<Self>) -> AnyElement {
        let id = host.id;
        let selected = self.selected == Some(id)
            || matches!(self.page, Page::Host { id: Some(open), .. } if open == id);
        let row_id = SharedString::from(format!("host-{id}"));
        div()
            .id(row_id.clone())
            .role(Role::ListItem)
            .test_support()
            .aria_label(host.name.clone())
            .aria_selected(selected)
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(transparent_black())
            // Only one of them, so that Tab stops here once and the arrows do the rest.
            .when(self.host_with_focus(cx) == Some(id), |row| {
                let ring = cx.theme().ring;
                row.key_context(HOSTS)
                    .track_focus(&self.host_focus)
                    .focus_visible(|row| row.border_color(ring))
                    .on_action(cx.listener(|this, _: &NextHost, window, cx| {
                        this.step_host(|at, _| Some(at + 1), window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &PreviousHost, window, cx| {
                        this.step_host(|at, _| at.checked_sub(1), window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &FirstHost, window, cx| {
                        this.step_host(|_, _| Some(0), window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &LastHost, window, cx| {
                        this.step_host(|_, last| Some(last), window, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &ConnectHost, window, cx| {
                        if this.host_focus.is_focused(window) {
                            this.leave_for(Destination::Connect(id), window, cx);
                        } else {
                            // One of the buttons has the keyboard.
                            cx.propagate();
                        }
                    }))
            })
            .on_hover(cx.listener(move |this, hovered, _, cx| {
                if *hovered {
                    this.hovered = Some(id);
                } else if this.hovered == Some(id) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(
                ListItem::new(SharedString::from(format!("{row_id}-item")))
                    .selected(selected)
                    .rounded(cx.theme().radius)
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.leave_for(Destination::Connect(id), window, cx);
                        } else {
                            this.selected = Some(id);
                            this.host_focus.focus(window, cx);
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .w_full()
                            .child(self.host_label(host, cx))
                            .when(selected || self.hovered == Some(id), |row| {
                                row.children(self.host_buttons(id, cx))
                            }),
                    ),
            )
            .into_any_element()
    }

    fn host_label(&self, host: &Host, cx: &Context<Self>) -> impl IntoElement {
        let connected = self.is_connected(host.id, cx);
        div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().truncate().text_sm().child(host.name.clone()))
                    .when(connected, |name| {
                        name.child(
                            div()
                                .id("connected")
                                .role(Role::Status)
                                .test_support()
                                .aria_label("Connected")
                                .flex_none()
                                .size(px(6.))
                                .rounded_full()
                                .bg(cx.theme().success),
                        )
                    }),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(ui::place(host)),
            )
    }

    /// These show before anything is clicked, so a double-click never lands on something new.
    fn host_buttons(&self, id: HostId, cx: &Context<Self>) -> [Button; 3] {
        let button = |name: &str, label: &'static str, icon: IconName, to: Destination| {
            Button::new(SharedString::from(format!("{name}-{id}")))
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // The row would take the keyboard from what this opens.
                    cx.stop_propagation();
                    if event.click_count() == 1 {
                        this.leave_for(to, window, cx);
                    }
                }))
        };
        let terminal = IconName::SquareTerminal;
        [
            button("connect", "Connect", terminal, Destination::Connect(id)),
            button("files", "Files", IconName::Folder, Destination::Files(id)),
            button("edit", "Edit", IconName::Settings2, Destination::Host(id)),
        ]
    }

    /// The hosts in the list, in order.
    fn listed(&self, cx: &App) -> Vec<HostId> {
        let found = search(&self.vault.contents().hosts, &self.search.read(cx).value());
        let groups = by_group(found).into_iter();
        groups
            .flat_map(|(_, hosts)| hosts)
            .map(|host| host.id)
            .collect()
    }

    /// The chosen host, or the first one while that is not in the list.
    fn host_with_focus(&self, cx: &App) -> Option<HostId> {
        let listed = self.listed(cx);
        let chosen = self.selected.filter(|id| listed.contains(id));
        chosen.or(listed.first().copied())
    }

    /// Chooses another host, given the place of this one and of the last. `None` goes up to the
    /// search field.
    fn step_host(
        &mut self,
        to: impl Fn(usize, usize) -> Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let listed = self.listed(cx);
        let now = self.host_with_focus(cx);
        let Some(at) = listed.iter().position(|id| Some(*id) == now) else {
            return;
        };
        let last = listed.len() - 1;
        match to(at, last) {
            Some(to) => self.choose_host(listed[to.min(last)], window, cx),
            None => self
                .search
                .update(cx, |search, cx| search.focus(window, cx)),
        }
    }

    /// Gives a host in the list the keyboard.
    fn choose_host(&mut self, id: HostId, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.host_focus.focus(window, cx);
        let at = self.host_rows(cx).iter().position(|row| match row {
            Row::Host(host) => host.id == id,
            Row::Group(_) => false,
        });
        if let Some(at) = at {
            self.host_scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    /// The host at the top of the list while searching.
    pub(crate) fn first_match(&self, cx: &App) -> Option<HostId> {
        self.listed(cx).first().copied()
    }

    fn host_rows(&self, cx: &App) -> Vec<Row<'_>> {
        let hosts = &self.vault.contents().hosts;
        let groups = by_group(search(hosts, &self.search.read(cx).value()));
        let only_ungrouped = groups.iter().all(|(group, _)| group.is_none());
        let mut rows = vec![];
        for (group, hosts) in groups {
            if !only_ungrouped {
                rows.push(Row::Group(group.unwrap_or("Other")));
            }
            rows.extend(hosts.into_iter().map(Row::Host));
        }
        rows
    }

    fn host_list(&self, cx: &Context<Self>) -> AnyElement {
        let rows = self.host_rows(cx);
        if rows.is_empty() && !self.vault.contents().hosts.is_empty() {
            return div()
                .id("no-matches")
                .role(Role::Status)
                .test_support()
                .aria_label("No matching hosts")
                .px_4()
                .py_2()
                .child(ui::hint("No matching hosts", cx))
                .into_any_element();
        }
        // Each row is a child of its own, so that the list can scroll to it.
        let rows = rows.into_iter().enumerate().map(|(i, row)| match row {
            Row::Host(host) => self.host_row(host, cx),
            Row::Group(name) => div()
                .flex_none()
                .px_2()
                .pb_1()
                .when(i > 0, |heading| heading.pt_3())
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(name.to_owned()))
                .into_any_element(),
        });
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("hosts")
                    .role(Role::List)
                    .test_support()
                    .aria_label("Hosts")
                    .v_flex()
                    .size_full()
                    .px_2()
                    .overflow_y_scroll()
                    .track_scroll(&self.host_scroll)
                    .children(rows),
            )
            .vertical_scrollbar(&self.host_scroll)
            .into_any_element()
    }

    pub(crate) fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let link =
            |id: &'static str, label: &'static str, to: Destination| {
                Button::new(id).ghost().small().label(label).on_click(
                    cx.listener(move |this, _, window, cx| this.leave_for(to, window, cx)),
                )
            };
        let small = |id: &'static str, label: &'static str, icon: IconName, to: Destination| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, window, cx| this.leave_for(to, window, cx)))
        };
        div()
            .v_flex()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .key_context(SEARCH)
                            .on_action(cx.listener(|this, _: &ToHosts, window, cx| {
                                if let Some(first) = this.first_match(cx) {
                                    this.choose_host(first, window, cx);
                                }
                            }))
                            .child(
                                Input::new(&self.search)
                                    .id("search")
                                    .aria_label("Search hosts")
                                    .small()
                                    .cleanable(true)
                                    .prefix(Icon::new(IconName::Search).small()),
                            ),
                    )
                    .child(
                        Button::new("new-host")
                            .primary()
                            .small()
                            .icon(IconName::Plus)
                            .label("New host")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.leave_for(Destination::NewHost, window, cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.host_list(cx)))
            .child(
                div()
                    .v_flex()
                    .p_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border)
                    .when(
                        !matches!(self.page, Page::Home) && self.has_tabs(),
                        |links| {
                            links.child(
                                div().flex().child(
                                    link("back-to-tabs", "Back to tabs", Destination::Home)
                                        .icon(IconName::ArrowLeft),
                                ),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(link("snippets", "Snippets", Destination::Snippets))
                            .child(link("keys", "Keys", Destination::Keys))
                            .child(div().flex_1())
                            .child(small(
                                "settings",
                                "Settings",
                                IconName::Settings,
                                Destination::Settings,
                            ))
                            .child(small("lock", "Lock", IconName::Lock, Destination::Lock)),
                    ),
            )
    }
}
