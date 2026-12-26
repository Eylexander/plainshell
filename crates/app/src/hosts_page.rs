//! The saved hosts, as cards.

use std::{collections::HashMap, net::Ipv4Addr};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Hsla, IntoElement, Role, SharedString, TestSupportExt,
    Window,
    assets::IconName,
    component::{
        ActiveTheme, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    div,
    prelude::*,
    px,
};
use plainshell_vault::{Host, HostId, by_group, search};

use crate::{
    actions::{
        ConnectHost, FirstHost, HOSTS, HostLeft, HostRight, LastHost, NextHost, PreviousHost,
        SEARCH, ToHosts,
    },
    menu::MENU_WIDTH,
    theme::{self, TILES},
    ui,
    workspace::{Destination, Workspace},
};

const CARD_WIDTH: f32 = 300.;
const CARD_HEIGHT: f32 = 64.;
const GAP: f32 = 12.;
/// Around everything on the page.
const EDGE: f32 = 24.;

enum Row<'a> {
    Group { name: &'a str, hosts: usize },
    Cards(Vec<&'a Host>),
}

#[derive(Clone, Copy)]
enum Step {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

/// How many cards fit next to each other in a window.
fn columns(window: f32) -> usize {
    let room = window - MENU_WIDTH - 2. * EDGE;
    (((room + GAP) / (CARD_WIDTH + GAP)) as usize).max(1)
}

/// The place to go to in rows of these lengths. `None` is above the first one.
fn step(rows: &[usize], (row, column): (usize, usize), step: Step) -> Option<(usize, usize)> {
    let last = rows.len() - 1;
    let end = |row: usize| (row, rows[row] - 1);
    let in_row = |row: usize| (row, column.min(rows[row] - 1));
    Some(match step {
        Step::Left if column > 0 => (row, column - 1),
        Step::Left if row > 0 => end(row - 1),
        Step::Right if column + 1 < rows[row] => (row, column + 1),
        Step::Right if row < last => (row + 1, 0),
        Step::Up if row == 0 => return None,
        Step::Up => in_row(row - 1),
        Step::Down if row < last => in_row(row + 1),
        Step::First => (0, 0),
        Step::Last => end(last),
        Step::Left | Step::Right | Step::Down => (row, column),
    })
}

/// Two letters to recognise a host by, or the end of its address.
fn initials(name: &str) -> String {
    if let Ok(address) = name.parse::<Ipv4Addr>() {
        return address.octets()[3].to_string();
    }
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty());
    let first = words.next().unwrap_or(name);
    let letters: Vec<char> = match words.next() {
        Some(second) => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
        None => first.chars().take(2).collect(),
    };
    letters.into_iter().flat_map(char::to_uppercase).collect()
}

/// The colour that a name asks for. It never changes, not even between versions.
fn wish(name: &str) -> usize {
    let hash = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    hash as usize % TILES
}

/// A colour for each group. No two have the same one while there are enough.
fn group_colors<'a>(groups: impl IntoIterator<Item = &'a str>) -> HashMap<&'a str, usize> {
    let mut colors = HashMap::new();
    let mut taken = [0; TILES];
    for group in groups {
        let least = taken.iter().min().copied().unwrap_or_default();
        let wish = wish(group);
        let next = (0..TILES).map(|by| (wish + by) % TILES);
        let color = next.clone().find(|at| taken[*at] == least).unwrap_or(wish);
        taken[color] += 1;
        colors.insert(group, color);
    }
    colors
}

impl Workspace {
    /// The hosts that match the search, in groups.
    fn found(&self, cx: &App) -> Vec<(Option<&str>, Vec<&Host>)> {
        by_group(search(
            &self.vault.contents().hosts,
            &self.search.read(cx).value(),
        ))
    }

    fn rows(&self, columns: usize, cx: &App) -> Vec<Row<'_>> {
        let groups = self.found(cx);
        let only_ungrouped = groups.iter().all(|(group, _)| group.is_none());
        let mut rows = vec![];
        for (group, hosts) in groups {
            if !only_ungrouped {
                rows.push(Row::Group {
                    name: group.unwrap_or("Other"),
                    hosts: hosts.len(),
                });
            }
            rows.extend(hosts.chunks(columns).map(|row| Row::Cards(row.to_vec())));
        }
        rows
    }

    /// The host at the top of the page while searching.
    pub(crate) fn first_match(&self, cx: &App) -> Option<HostId> {
        let groups = self.found(cx);
        groups.first()?.1.first().map(|host| host.id)
    }

    /// The chosen host, or the first one while that is not on the page.
    fn host_with_focus(&self, cx: &App) -> Option<HostId> {
        let found = search(&self.vault.contents().hosts, &self.search.read(cx).value());
        let chosen = self.selected.filter(|id| found.iter().any(|h| h.id == *id));
        chosen.or_else(|| self.first_match(cx))
    }

    /// Chooses another host. Above the first ones is the search field.
    fn step_host(&mut self, by: Step, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(columns(window.viewport_size().width.into()), cx);
        let cards: Vec<Vec<HostId>> = rows
            .into_iter()
            .filter_map(|row| match row {
                Row::Cards(hosts) => Some(hosts.iter().map(|h| h.id).collect()),
                Row::Group { .. } => None,
            })
            .collect();
        let now = self.host_with_focus(cx);
        let at = cards.iter().enumerate().find_map(|(row, hosts)| {
            let column = hosts.iter().position(|id| Some(*id) == now)?;
            Some((row, column))
        });
        let Some(at) = at else {
            return;
        };
        let lengths: Vec<_> = cards.iter().map(Vec::len).collect();
        match step(&lengths, at, by) {
            Some((row, column)) => self.choose_host(cards[row][column], window, cx),
            None => {
                self.host_scroll.scroll_to_item(0);
                self.search
                    .update(cx, |search, cx| search.focus(window, cx));
            }
        }
    }

    /// Gives a host on the page the keyboard.
    fn choose_host(&mut self, id: HostId, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.host_focus.focus(window, cx);
        let rows = self.rows(columns(window.viewport_size().width.into()), cx);
        let at = rows.iter().position(|row| match row {
            Row::Cards(hosts) => hosts.iter().any(|h| h.id == id),
            Row::Group { .. } => false,
        });
        if let Some(at) = at {
            // With the name of its group, if that is right above it.
            let heading = at > 0 && matches!(rows[at - 1], Row::Group { .. });
            if heading {
                self.host_scroll.scroll_to_item(at - 1);
            }
            self.host_scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    pub(crate) fn hosts_page(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let search = div()
            .flex_1()
            .min_w_0()
            .key_context(SEARCH)
            .on_action(cx.listener(|this, _: &ToHosts, window, cx| {
                if let Some(first) = this.first_match(cx) {
                    this.choose_host(first, window, cx);
                }
            }))
            .child(ui::search("search", "Search hosts", &self.search, cx));
        let import =
            ui::second_button("import", "Import").on_click(cx.listener(|this, _, window, cx| {
                this.leave_for(Destination::Import, window, cx);
            }));
        let new =
            ui::main_button("new-host", "New host").on_click(cx.listener(|this, _, window, cx| {
                this.leave_for(Destination::NewHost, window, cx);
            }));
        div()
            .v_flex()
            .size_full()
            .child(ui::toolbar(
                search,
                div().flex().gap_2().child(import).child(new),
            ))
            .child(div().flex_1().min_h_0().child(self.host_list(window, cx)))
            .into_any_element()
    }

    fn host_list(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let saved = &self.vault.contents().hosts;
        if saved.is_empty() {
            let config = self.person().has_ssh_config().then(|| {
                Button::new("use-ssh-config")
                    .label("Use my SSH config")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.leave_for(Destination::ImportConfig, window, cx);
                    }))
            });
            return ui::nothing(
                "hosts-empty",
                "No hosts yet",
                "Add a server to get started, or import those you have elsewhere.",
                config,
                cx,
            );
        }
        let columns = columns(window.viewport_size().width.into());
        let rows = self.rows(columns, cx);
        if rows.is_empty() {
            return ui::nothing(
                "no-matches",
                "No matching hosts",
                "Names, addresses, groups and tags are searched.",
                None,
                cx,
            );
        }
        let groups = by_group(saved.iter().collect());
        let colors = group_colors(groups.iter().filter_map(|(group, _)| *group));
        let with_focus = self.host_with_focus(cx);
        // Each row is a child of its own, so that the list can scroll to it.
        let rows = rows.into_iter().enumerate().map(|(at, row)| match row {
            Row::Group { name, hosts } => div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .when(at > 0, |heading| heading.pt_3())
                .child(
                    div()
                        .truncate()
                        .font_semibold()
                        .child(SharedString::from(name.to_owned())),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(hosts.to_string()),
                )
                .into_any_element(),
            Row::Cards(hosts) => {
                let empty = columns - hosts.len();
                let cards = hosts.into_iter().map(|host| {
                    let group = host.group.as_deref();
                    let color = group.and_then(|group| colors.get(group).copied());
                    let color = color.unwrap_or_else(|| wish(&host.name));
                    let color = theme::look(cx).tiles[color];
                    self.card(host, color, with_focus == Some(host.id), cx)
                });
                div()
                    .flex()
                    .flex_none()
                    .gap(px(GAP))
                    .children(cards)
                    // Keeps the last cards as wide as the others.
                    .children((0..empty).map(|_| div().flex_1().min_w_0().px_3().border_1()))
                    .into_any_element()
            }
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
                    .gap(px(GAP))
                    .size_full()
                    .px(px(EDGE))
                    .pb(px(EDGE))
                    .overflow_y_scroll()
                    .track_scroll(&self.host_scroll)
                    .children(rows),
            )
            .vertical_scrollbar(&self.host_scroll)
            .into_any_element()
    }

    fn card(&self, host: &Host, color: Hsla, has_focus: bool, cx: &Context<Self>) -> AnyElement {
        let id = host.id;
        let selected = self.selected == Some(id);
        let pointed = self.hovered == Some(id);
        let (theme, look) = (cx.theme(), theme::look(cx));
        let ring = theme.ring;
        let behind = if pointed { look.raised } else { look.card };
        div()
            .id(SharedString::from(format!("host-{id}")))
            .role(Role::ListItem)
            .test_support()
            .aria_label(host.name.clone())
            .aria_selected(selected)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_3()
            .h(px(CARD_HEIGHT))
            .px_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(if selected {
                theme.link.opacity(0.6)
            } else {
                theme.border
            })
            .bg(behind)
            // Only one of them, so that Tab stops here once and the arrows do the rest.
            .when(has_focus, |card| {
                let step = |by: Step| {
                    move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        this.step_host(by, window, cx);
                    }
                };
                let (left, right) = (step(Step::Left), step(Step::Right));
                let (up, down) = (step(Step::Up), step(Step::Down));
                let (first, last) = (step(Step::First), step(Step::Last));
                card.key_context(HOSTS)
                    .track_focus(&self.host_focus)
                    .focus_visible(move |card| card.border_color(ring))
                    .on_action(cx.listener(move |this, _: &HostLeft, w, cx| left(this, w, cx)))
                    .on_action(cx.listener(move |this, _: &HostRight, w, cx| right(this, w, cx)))
                    .on_action(cx.listener(move |this, _: &PreviousHost, w, cx| up(this, w, cx)))
                    .on_action(cx.listener(move |this, _: &NextHost, w, cx| down(this, w, cx)))
                    .on_action(cx.listener(move |this, _: &FirstHost, w, cx| first(this, w, cx)))
                    .on_action(cx.listener(move |this, _: &LastHost, w, cx| last(this, w, cx)))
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
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.leave_for(Destination::Connect(id), window, cx);
                } else {
                    this.selected = Some(id);
                    this.host_focus.focus(window, cx);
                    cx.notify();
                }
            }))
            .child(self.tile(host, color, behind, cx))
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_medium().child(host.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(ui::place(host)),
                    ),
            )
            // These show before anything is clicked, so a double-click never lands on something
            // new.
            .when(selected || pointed, |card| {
                card.child(div().flex().flex_none().children(self.host_buttons(id, cx)))
            })
            .into_any_element()
    }

    /// `behind` is the colour of the card.
    fn tile(&self, host: &Host, color: Hsla, behind: Hsla, cx: &Context<Self>) -> impl IntoElement {
        let connected = self.is_connected(host.id, cx);
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(40.))
            .rounded(px(10.))
            .bg(color)
            .text_color(theme::on_tile())
            .text_sm()
            .font_semibold()
            .font_family(cx.theme().mono_font_family.clone())
            .child(initials(&host.name))
            .when(connected, |tile| {
                tile.child(
                    div()
                        .id("connected")
                        .role(Role::Status)
                        .test_support()
                        .aria_label("Connected")
                        .absolute()
                        .right(px(-4.))
                        .bottom(px(-4.))
                        .w(px(11.))
                        .h(px(17.))
                        .rounded(px(4.))
                        .border_2()
                        .border_color(behind)
                        .bg(theme::look(cx).live),
                )
            })
    }

    fn host_buttons(&self, id: HostId, cx: &Context<Self>) -> [Button; 3] {
        let button = |name: &str, label: &'static str, icon: IconName, to: Destination| {
            Button::new(SharedString::from(format!("{name}-{id}")))
                .ghost()
                .small()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // The card would take the keyboard from what this opens.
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_short() {
        for (name, letters) in [
            ("web-1", "W1"),
            ("nas", "NA"),
            ("Mail server (old)", "MS"),
            ("db.example.com", "DE"),
            ("192.0.2.17", "17"),
            ("x", "X"),
            ("\u{e9}t\u{e9}", "\u{c9}T"),
            ("--", "--"),
        ] {
            assert_eq!(initials(name), letters, "{name}");
        }
    }

    #[test]
    fn groups_differ_and_keep_their_colour() {
        let names: Vec<_> = (0..TILES).map(|n| format!("group {n}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let colors = group_colors(names.iter().copied());
        let mut used: Vec<_> = colors.values().collect();
        used.sort();
        used.dedup();
        assert_eq!(used.len(), TILES);
        assert_eq!(colors, group_colors(names.iter().copied()));
        // More than there are colours is fine too.
        let more = names.iter().copied().chain(["one more"]);
        assert_eq!(group_colors(more).len(), TILES + 1);
        assert_eq!((wish("Work"), wish("Home")), (wish("Work"), wish("Home")));
    }

    #[test]
    fn cards_fill_the_window() {
        assert_eq!(columns(720.), 1);
        assert_eq!(columns(100.), 1);
        let two = MENU_WIDTH + 2. * EDGE + 2. * CARD_WIDTH + GAP;
        assert_eq!((columns(two - 1.), columns(two)), (1, 2));
        assert_eq!(columns(1920.), 5);
    }

    #[test]
    fn arrows_follow_what_is_seen() {
        // Two groups: three and one, then two.
        let rows = [3, 1, 2];
        let go = |at, by| step(&rows, at, by);
        assert_eq!(go((0, 0), Step::Left), Some((0, 0)));
        assert_eq!(go((0, 2), Step::Right), Some((1, 0)));
        assert_eq!(go((1, 0), Step::Left), Some((0, 2)));
        assert_eq!(go((0, 2), Step::Down), Some((1, 0)));
        assert_eq!(go((2, 1), Step::Down), Some((2, 1)));
        assert_eq!(go((2, 1), Step::Right), Some((2, 1)));
        assert_eq!(go((2, 1), Step::Up), Some((1, 0)));
        assert_eq!(go((0, 1), Step::Up), None);
        assert_eq!(go((1, 0), Step::First), Some((0, 0)));
        assert_eq!(go((0, 0), Step::Last), Some((2, 1)));
    }
}
