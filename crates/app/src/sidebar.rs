//! The list of hosts, next to whatever is open.

use gpui_kit::{
    AnyElement, ClickEvent, Context, IntoElement, Role, SharedString, TestSupportExt,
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
    px,
};
use termirust_vault::{Host, HostId, by_group, search};

use crate::{
    ui,
    workspace::{Destination, Page, Workspace},
};

const SIDEBAR_WIDTH: f32 = 240.;

impl Workspace {
    fn host_row(&self, host: &Host, cx: &Context<Self>) -> AnyElement {
        let id = host.id;
        let selected = self.selected == Some(id)
            || matches!(self.page, Page::Host { id: Some(open), .. } if open == id);
        let row_id = SharedString::from(format!("host-{id}"));
        div()
            .id(row_id.clone())
            .test_support()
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

    /// The host at the top of the list while searching.
    pub(crate) fn first_match(&self, cx: &Context<Self>) -> Option<HostId> {
        let found = search(&self.vault.contents().hosts, &self.search.read(cx).value());
        let (_, hosts) = by_group(found).into_iter().next()?;
        Some(hosts.first()?.id)
    }

    fn host_list(&self, cx: &Context<Self>) -> AnyElement {
        let hosts = &self.vault.contents().hosts;
        let found = search(hosts, &self.search.read(cx).value());
        if found.is_empty() && !hosts.is_empty() {
            return div()
                .id("no-matches")
                .role(Role::Status)
                .test_support()
                .aria_label("No matching hosts")
                .p_2()
                .child(ui::hint("No matching hosts", cx))
                .into_any_element();
        }
        let groups = by_group(found);
        let only_ungrouped = groups.iter().all(|(group, _)| group.is_none());
        div()
            .v_flex()
            .gap_3()
            .children(groups.into_iter().map(|(group, hosts)| {
                let heading = group.map_or("Other".into(), |g| SharedString::from(g.to_owned()));
                div()
                    .v_flex()
                    .when(!only_ungrouped, |section| {
                        section.child(
                            div()
                                .px_2()
                                .pb_1()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child(heading),
                        )
                    })
                    .children(hosts.into_iter().map(|host| self.host_row(host, cx)))
            }))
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
                        Input::new(&self.search)
                            .id("search")
                            .aria_label("Search hosts")
                            .small()
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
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
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .size_full()
                        .px_2()
                        .child(self.host_list(cx))
                        .overflow_y_scrollbar(),
                ),
            )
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
