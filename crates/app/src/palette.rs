//! The command palette, which reaches every host, snippet and action from the keyboard.

use std::rc::Rc;

use gpui_kit::{
    Action, App, Context, Entity, EntityId, IntoElement, Render, Role, SharedString,
    TestSupportExt, WeakEntity, Window,
    assets::IconName,
    component::{
        ActiveTheme, Icon, Placement, Sizable, StyledExt, WindowExt,
        command::{Command, CommandGroup, CommandItem, CommandState},
    },
    div,
    prelude::*,
    px, transparent_black,
};
use plainshell_vault::{Host, HostId, Snippet, SnippetId, search_snippets};

use crate::{
    actions::{
        Close, Find, LargerText, NextTab, NormalText, OpenFiles, OpenTerminal, PreviousTab,
        ReopenTab, SmallerText, SplitDown, SplitRight,
    },
    snippets::first_line,
    tabs::View,
    ui,
    updates::Updates,
    workspace::{Destination, Page, TabCommand, Workspace},
};

/// What the palette lists.
#[derive(Clone, Copy)]
pub(crate) enum Show {
    Everything,
    /// What a new tab can be for.
    NewTab,
    Snippets,
    /// What can be done with one snippet.
    Snippet(SnippetId),
    /// What can be shown next to something that is open.
    Beside(EntityId, Placement),
}

struct Contents {
    placeholder: SharedString,
    /// The snippet to use, shown above the choices.
    snippet: Option<Snippet>,
    /// Nobody is asked if there is only one choice.
    brief: bool,
    groups: Vec<(&'static str, Vec<Entry>)>,
}

impl Contents {
    /// Where to go without asking.
    fn only_choice(&self) -> Option<Destination> {
        if !self.brief {
            return None;
        }
        let mut entries = self.groups.iter().flat_map(|(_, entries)| entries);
        match (entries.next()?.choice, entries.next()) {
            (Choice::Go(to), None) => Some(to),
            _ => None,
        }
    }
}

struct Entry {
    label: SharedString,
    icon: IconName,
    /// Shown after the label.
    detail: Option<SharedString>,
    /// Also found by this.
    keywords: SharedString,
    /// Only used to show its shortcut.
    action: Option<Box<dyn Action>>,
    choice: Choice,
}

#[derive(Clone, Copy)]
enum Choice {
    Go(Destination),
    Snippet(SnippetId),
}

impl Entry {
    fn new(label: impl Into<SharedString>, icon: IconName, to: Destination) -> Self {
        Self {
            label: label.into(),
            icon,
            detail: None,
            keywords: SharedString::default(),
            action: None,
            choice: Choice::Go(to),
        }
    }

    fn tab(label: &'static str, icon: IconName, action: impl Action, to: TabCommand) -> Self {
        Self {
            action: Some(Box::new(action)),
            ..Self::new(label, icon, Destination::Tab(to))
        }
    }

    fn text(label: &'static str, icon: IconName, action: impl Action, by: i8) -> Self {
        Self {
            action: Some(Box::new(action)),
            ..Self::new(label, icon, Destination::Text(by))
        }
    }

    fn host(label: String, icon: IconName, host: &Host, to: Destination) -> Self {
        let place = ui::place(host);
        let group = host.group.as_deref().unwrap_or_default();
        let keywords = format!("{} {place} {group} {}", host.name, host.tags.join(" "));
        Self {
            detail: Some(place.into()),
            keywords: keywords.into(),
            ..Self::new(label, icon, to)
        }
    }

    fn snippet(snippet: &Snippet) -> Self {
        Self {
            label: snippet.name.clone().into(),
            icon: IconName::Code,
            detail: Some(first_line(&snippet.command)),
            keywords: snippet.command.clone().into(),
            action: None,
            choice: Choice::Snippet(snippet.id),
        }
    }

    fn item(&self) -> CommandItem {
        let item = CommandItem::new()
            .label(self.label.clone())
            .icon(self.icon)
            .keywords([self.keywords.clone()]);
        let item = match &self.action {
            Some(action) => item.action(action.boxed_clone()),
            None => item,
        };
        let Some(detail) = self.detail.clone() else {
            return item;
        };
        let (icon, label) = (self.icon, self.label.clone());
        item.child(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).size_4().flex_none().text_color(muted))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(300.))
                        .truncate()
                        .child(label.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .text_xs()
                        .text_color(muted)
                        .child(detail.clone()),
                )
        })
    }
}

struct Palette {
    workspace: WeakEntity<Workspace>,
    contents: Rc<Contents>,
    list: Entity<CommandState>,
    focused: bool,
}

impl Palette {
    fn new(
        workspace: WeakEntity<Workspace>,
        contents: Contents,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            workspace,
            contents: Rc::new(contents),
            list: cx.new(|cx| CommandState::new(window, cx)),
            focused: false,
        }
    }

    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let next = match choice {
            Choice::Snippet(id) => Some(Show::Snippet(id)),
            Choice::Go(Destination::Tab(TabCommand::SplitRight)) => {
                workspace.read(cx).beside(Placement::Right)
            }
            Choice::Go(Destination::Tab(TabCommand::SplitDown)) => {
                workspace.read(cx).beside(Placement::Bottom)
            }
            Choice::Go(_) => None,
        };
        match (next, choice) {
            (None, Choice::Snippet(_)) => {}
            (None, Choice::Go(to)) => {
                window.close_dialog(cx);
                workspace.update(cx, |workspace, cx| workspace.leave_for(to, window, cx));
            }
            (Some(show), _) => {
                let contents = workspace.read(cx).contents(show, cx);
                if let Some(to) = contents.only_choice() {
                    self.choose(Choice::Go(to), window, cx);
                    return;
                }
                // A new list, so that nothing typed for the last one can choose from this one.
                *self = Self::new(self.workspace.clone(), contents, window, cx);
                cx.notify();
            }
        }
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            self.focused = true;
            self.list.update(cx, |list, cx| list.focus(window, cx));
        }
        let contents = self.contents.clone();
        let this = cx.weak_entity();
        let chosen = contents.clone();
        let groups = contents.groups.iter().map(|(title, entries)| {
            CommandGroup::new()
                .label(*title)
                .items(entries.iter().map(Entry::item))
        });
        let list = groups.fold(Command::new(&self.list), Command::group);
        div()
            .v_flex()
            .children(contents.snippet.as_ref().map(|s| preview(s, cx)))
            .child(
                list.large()
                    // The dialog has its own, with round corners.
                    .bg(transparent_black())
                    .bordered(false)
                    .placeholder(contents.placeholder.clone())
                    .aria_label(contents.placeholder.clone())
                    .on_confirm(move |at, window, cx| {
                        let choice = chosen.groups[at.section].1[at.row].choice;
                        let _ = this.update(cx, |this, cx| this.choose(choice, window, cx));
                    }),
            )
    }
}

/// The start of the command that is about to be used.
fn preview(snippet: &Snippet, cx: &App) -> impl IntoElement + use<> {
    const LINES: usize = 4;
    let more = snippet.command.lines().count().saturating_sub(LINES);
    let lines: Vec<_> = snippet.command.lines().take(LINES).collect();
    div()
        .id("palette-snippet")
        .role(Role::Label)
        .test_support()
        .aria_label(snippet.command.clone())
        .v_flex()
        .gap_1()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().truncate().font_medium().child(snippet.name.clone()))
        .child(
            div()
                .v_flex()
                .text_sm()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .children(lines.into_iter().map(|line| {
                    // Keeps the height of empty lines.
                    let line = if line.is_empty() { " " } else { line };
                    div().truncate().child(line.to_owned())
                }))
                .when(more > 0, |lines| lines.child(format!("and {more} more"))),
        )
}

impl Workspace {
    pub(crate) fn open_palette(&mut self, show: Show, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let contents = self.contents(show, cx);
        if let Some(to) = contents.only_choice() {
            self.leave_for(to, window, cx);
            return;
        }
        let workspace = cx.weak_entity();
        let palette = cx.new(|cx| Palette::new(workspace, contents, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let palette = palette.clone();
            dialog
                .w(px(560.))
                .margin_top(px(48.))
                .p_0()
                .close_button(false)
                .content(move |content, _, _| content.child(palette.clone()))
        });
    }

    fn contents(&self, show: Show, cx: &App) -> Contents {
        let saved = self.vault.contents();
        let snippets = || {
            let snippets = search_snippets(&saved.snippets, "");
            snippets.into_iter().map(Entry::snippet).collect()
        };
        let (placeholder, snippet, groups) = match show {
            Show::Everything => {
                let hosts = |label: fn(&Host) -> String, icon, to: fn(_) -> Destination| {
                    self.hosts()
                        .map(|h| Entry::host(label(h), icon, h, to(h.id)))
                        .collect()
                };
                let groups = vec![
                    (
                        "Hosts",
                        hosts(
                            |h| h.name.clone(),
                            IconName::SquareTerminal,
                            Destination::Connect,
                        ),
                    ),
                    ("Open tabs", self.open_tabs(cx)),
                    ("Snippets", snippets()),
                    ("Actions", self.actions(cx)),
                    (
                        "Files",
                        hosts(
                            |h| format!("Files on {}", h.name),
                            IconName::Folder,
                            Destination::Files,
                        ),
                    ),
                ];
                (
                    "Search hosts, tabs, snippets and actions".into(),
                    None,
                    groups,
                )
            }
            Show::NewTab => {
                let view = self
                    .current_view()
                    .filter(|_| matches!(self.page, Page::Tab));
                let own = view.and_then(|view| self.host_of(view.id()));
                let connect = self.own_first(own).map(|host| {
                    let to = Destination::Connect(host.id);
                    Entry::host(host.name.clone(), IconName::SquareTerminal, host, to)
                });
                let new = Entry::new("New host", IconName::Plus, Destination::NewHost);
                let groups = vec![("Connect to", connect.collect()), ("Actions", vec![new])];
                ("What to open in a new tab".into(), None, groups)
            }
            Show::Snippets => {
                let new = Entry::new("New snippet", IconName::Plus, Destination::NewSnippet);
                let groups = vec![("Snippets", snippets()), ("Actions", vec![new])];
                ("Search snippets".into(), None, groups)
            }
            Show::Snippet(id) => {
                let snippet = saved.snippets.iter().find(|s| s.id == id).cloned();
                let groups = vec![("Use this snippet", self.uses(id, cx))];
                ("What to do with it".into(), snippet, groups)
            }
            Show::Beside(id, placement) => {
                let groups = self.neighbours(id, placement, cx);
                ("What to show next to it".into(), None, groups)
            }
        };
        Contents {
            placeholder,
            snippet,
            brief: matches!(show, Show::Snippet(_) | Show::Beside(..)),
            groups,
        }
    }

    fn open_tabs(&self, cx: &App) -> Vec<Entry> {
        self.views()
            .map(|(tab, view)| {
                let label = format!("Tab {}: {}", tab + 1, view.description(cx));
                Entry::new(label, view.icon(), Destination::Show(view.id()))
            })
            .collect()
    }

    /// What splitting the terminal used last has to ask.
    fn beside(&self, placement: Placement) -> Option<Show> {
        let view = self.current_view()?;
        Some(Show::Beside(view.id(), placement))
    }

    /// All hosts, starting with this one.
    fn own_first(&self, own: Option<HostId>) -> impl Iterator<Item = &Host> {
        let (same, others): (Vec<_>, Vec<_>) = self.hosts().partition(|h| Some(h.id) == own);
        same.into_iter().chain(others)
    }

    /// What can be shown next to something. The same host comes first.
    fn neighbours(
        &self,
        id: EntityId,
        placement: Placement,
        cx: &App,
    ) -> Vec<(&'static str, Vec<Entry>)> {
        let own = self.host_of(id);
        let connect = self.own_first(own).map(|host| {
            let to = Destination::Beside(host.id, id, placement);
            Entry::host(host.name.clone(), IconName::SquareTerminal, host, to)
        });
        let open = self.in_other_tabs(id).map(|(tab, view)| Entry {
            detail: Some(format!("Tab {}", tab + 1).into()),
            ..Entry::new(
                format!("Move {} here", view.name(cx)),
                view.icon(),
                Destination::Move(view.id(), id, placement),
            )
        });
        let groups = [
            ("Connect to", connect.collect::<Vec<_>>()),
            ("Already open", open.collect()),
        ];
        let some = |(_, entries): &(_, Vec<_>)| !entries.is_empty();
        groups.into_iter().filter(some).collect()
    }

    fn uses(&self, id: SnippetId, cx: &App) -> Vec<Entry> {
        let mut uses = vec![];
        if let Some(terminal) = self.current_terminal().filter(|t| t.read(cx).is_live(cx)) {
            let name = terminal.read(cx).name(cx);
            // First, because it runs nothing by itself.
            uses.push(Entry::new(
                format!("Insert in {name}"),
                IconName::TextCursorInput,
                Destination::Insert(id),
            ));
            uses.push(Entry::new(
                format!("Run in {name}"),
                IconName::Play,
                Destination::Run(id),
            ));
        }
        uses.push(Entry::new(
            "Run on hosts\u{2026}",
            IconName::Server,
            Destination::ChooseHosts(id),
        ));
        uses
    }

    fn actions(&self, cx: &App) -> Vec<Entry> {
        let mut actions = vec![];
        if !matches!(self.page, Page::Tab) && self.has_tabs() {
            let to = Destination::Tabs;
            actions.push(Entry::new("Back to tabs", IconName::ArrowLeft, to));
        }
        actions.extend([
            Entry::new("Hosts", IconName::Server, Destination::Hosts),
            Entry::new("New host", IconName::Plus, Destination::NewHost),
            Entry::new("Import hosts", IconName::Download, Destination::Import),
            Entry::new("New snippet", IconName::Plus, Destination::NewSnippet),
            Entry::new("Snippets", IconName::Code, Destination::Snippets),
            Entry::new("Keys", IconName::KeyRound, Destination::Keys),
            Entry::new("Settings", IconName::Settings, Destination::Settings),
            Entry::new("Lock", IconName::Lock, Destination::Lock),
        ]);
        if let Some(label) = Updates::of(cx).read(cx).label() {
            actions.push(Entry::new(label, IconName::Download, Destination::Update));
        }
        if self.current_terminal().is_some() {
            use TabCommand as To;
            actions.extend([
                Entry::tab("Find", IconName::Search, Find, To::Find),
                Entry::tab(
                    "Split right",
                    IconName::PanelRight,
                    SplitRight,
                    To::SplitRight,
                ),
                Entry::tab(
                    "Split down",
                    IconName::PanelBottom,
                    SplitDown,
                    To::SplitDown,
                ),
                Entry::tab("Open files", IconName::Folder, OpenFiles, To::OpenFiles),
                Entry::text("Larger text", IconName::Plus, LargerText, 1),
                Entry::text("Smaller text", IconName::Minus, SmallerText, -1),
                Entry::text("Normal text size", IconName::Type, NormalText, 0),
            ]);
        }
        if matches!(self.current_view(), Some(View::Files(_))) {
            actions.push(Entry::tab(
                "Open terminal",
                IconName::SquareTerminal,
                OpenTerminal,
                TabCommand::OpenTerminal,
            ));
        }
        if self.current_view().is_some() {
            use TabCommand as To;
            actions.extend([
                Entry::tab("Next tab", IconName::ArrowRight, NextTab, To::Next),
                Entry::tab(
                    "Previous tab",
                    IconName::ArrowLeft,
                    PreviousTab,
                    To::Previous,
                ),
                Entry::tab("Close tab", IconName::Close, Close, To::Close),
            ]);
        }
        if self.has_closed() {
            actions.push(Entry {
                action: Some(Box::new(ReopenTab)),
                ..Entry::new(
                    "Reopen closed tab",
                    IconName::RotateCcw,
                    Destination::Reopen,
                )
            });
        }
        actions
    }
}
