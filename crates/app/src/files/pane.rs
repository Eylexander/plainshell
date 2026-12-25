//! One side of a files tab: a folder, and what can be done with what is in it.

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render,
    Role, SharedString, Subscription, Task, TestSupportExt, Window,
    assets::IconName,
    base::{ElementExt, SelectionChange},
    component::{
        ActiveTheme, Disableable, Icon, Sizable, StyledExt, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenu},
        table::{DataTable, TableEvent, TableState},
    },
    div,
    prelude::*,
};
use plainshell_ssh::files::{Answer, Entry, FileError, Kind};

use super::{Disk, list::List, name};
use crate::{
    actions::{Delete, FILES, FolderUp, NewFolder, OpenEntry, Refresh, Rename, Send, ToggleHidden},
    ui,
};

/// How long opening a folder may take before that is mentioned.
const PATIENCE: Duration = Duration::from_millis(300);

type Table<D> = TableState<List<<D as Disk>::Path>>;

pub(crate) enum PaneEvent<P> {
    /// Copy these to the other side.
    Send(Vec<Entry<P>>),
}

/// How a side is described, which depends on what it is.
#[derive(Clone)]
pub(crate) struct Words {
    pub title: SharedString,
    /// The button that copies to the other side.
    pub send: &'static str,
    pub send_icon: IconName,
    /// Completes "Delete it from ...".
    pub place: SharedString,
}

pub(crate) struct Pane<D: Disk> {
    disk: D,
    words: Words,
    /// `None` until a folder has been opened.
    folder: Option<D::Path>,
    table: Entity<Table<D>>,
    path: Entity<InputState>,
    /// The folder being opened. Replacing it means that its answer no longer matters.
    opening: Option<Task<()>>,
    slow: bool,
    /// Whether something changed after the folder that is being opened was read.
    outdated: bool,
    deleting: Option<Task<()>>,
    problem: Option<SharedString>,
    _events: [Subscription; 3],
}

impl<D: Disk> EventEmitter<PaneEvent<D::Path>> for Pane<D> {}

impl<D: Disk> Pane<D> {
    pub fn new(disk: D, words: Words, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let path = cx.new(|cx| InputState::new(window, cx));
        let send = words.send;
        let table = cx.new(|cx| {
            let menu = move |menu, entry: &Entry<D::Path>, several| {
                row_menu(menu, entry.kind.is_folder(), several, send)
            };
            let mut table = TableState::new(List::new(menu), window, cx)
                .multiple(true)
                .loop_selection(false)
                .col_selectable(false)
                .col_movable(false)
                .col_resizable(false);
            let focus = table.focus_handle(cx);
            table.delegate_mut().set_focus(focus, cx);
            table
        });
        let selection = table.read(cx).selection_events().clone();
        let _events = [
            cx.subscribe_in(&path, window, |this, path, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = path.read(cx).value().to_string();
                    this.open_typed(text, window, cx);
                }
                // Switching to another app also ends up here, but then typing goes on later.
                InputEvent::Blur if !path.focus_handle(cx).is_focused(window) => {
                    this.show_path(window, cx);
                }
                _ => {}
            }),
            cx.subscribe_in(
                &table,
                window,
                |this, table, event, window, cx| match event {
                    TableEvent::DoubleClickedRow(row) => this.activate(vec![*row], window, cx),
                    // The menu is about what was clicked, or everything selected if that is part of it.
                    TableEvent::RightClickedRow(Some(row)) => table.update(cx, |table, cx| {
                        if !table.is_row_selected(*row, cx) {
                            table.set_selected_rows([*row], cx);
                        }
                    }),
                    _ => {}
                },
            ),
            cx.subscribe(&selection, |this, _, _: &SelectionChange, cx| {
                this.table.update(cx, |table, cx| {
                    let rows = table.selected_rows(cx);
                    table.delegate_mut().set_selected(&rows);
                });
                cx.notify();
            }),
        ];
        Self {
            disk,
            words,
            folder: None,
            table,
            path,
            opening: None,
            slow: false,
            outdated: false,
            deleting: None,
            problem: None,
            _events,
        }
    }

    /// Shows the same folder of a new connection, or the first one.
    pub fn start(&mut self, disk: D, window: &mut Window, cx: &mut Context<Self>) {
        self.disk = disk;
        let folder = self.folder.clone().unwrap_or_else(|| self.disk.home());
        self.open(folder, None, window, cx);
    }

    pub fn folder(&self) -> Option<&D::Path> {
        self.folder.as_ref()
    }

    /// Whether things can be added to the folder that is open.
    pub fn can_change(&self) -> bool {
        self.folder.as_ref().is_some_and(D::can_change)
    }

    fn selected(&self, cx: &App) -> Vec<Entry<D::Path>> {
        let table = self.table.read(cx);
        let rows = table.selected_rows(cx);
        let entries = rows.iter().filter_map(|row| table.delegate().entry(*row));
        entries.cloned().collect()
    }

    fn open(
        &mut self,
        folder: D::Path,
        select: Option<D::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder: Answer<D::Path> = Box::pin(std::future::ready(Ok(folder)));
        self.go(folder, select, window, cx);
    }

    fn open_typed(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let folder = self.folder.clone().unwrap_or_else(|| self.disk.home());
        self.go(self.disk.find(text, &folder), None, window, cx);
    }

    /// Opens a folder and then selects something in it. Until it has arrived, the last one stays.
    fn go(
        &mut self,
        folder: Answer<D::Path>,
        select: Option<D::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disk = self.disk.clone();
        self.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let late = cx.background_executor().timer(PATIENCE);
            let _late = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    late.await;
                    let _ = this.update(cx, |this, cx| {
                        this.slow = true;
                        this.show_empty("Opening\u{2026}", cx);
                        cx.notify();
                    });
                }
            });
            let mut opened = None;
            let result = async {
                let folder = folder.await?;
                opened = Some(folder.clone());
                disk.list(&folder).await
            }
            .await;
            drop(_late);
            let _ = this.update_in(cx, |this, window, cx| {
                this.opening = None;
                this.slow = false;
                this.arrived(opened, result, select, window, cx);
                if std::mem::take(&mut this.outdated) {
                    this.update(window, cx);
                }
            });
        }));
    }

    fn arrived(
        &mut self,
        folder: Option<D::Path>,
        result: Result<Vec<Entry<D::Path>>, FileError>,
        select: Option<D::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = match (result, &folder) {
            (Ok(entries), Some(_)) => entries,
            (result, _) => {
                let reason = result.err().map(|e| e.to_string()).unwrap_or_default();
                self.show_problem(format!("Could not open the folder. {reason}"), cx);
                if self.folder.is_none() {
                    self.folder = folder;
                    self.show_path(window, cx);
                }
                return;
            }
        };
        let moved = self.folder != folder;
        self.folder = folder;
        self.show_empty("This folder is empty.", cx);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set(entries);
            if moved {
                table.clear_selection(cx);
            }
            table.refresh(cx);
            let row = select.and_then(|path| table.delegate().find(&path));
            if let Some(row) = row {
                table.set_selected_rows([row], cx);
            }
            if (moved || row.is_some()) && table.delegate().len() > 0 {
                table.scroll_to_row(row.unwrap_or(0), cx);
            }
            cx.notify();
        });
        self.show_path(window, cx);
        cx.notify();
    }

    fn show_empty(&self, text: &'static str, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.delegate_mut().empty = text.into();
            cx.notify();
        });
    }

    /// Replaces whatever was typed with the folder that is open.
    fn show_path(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.folder.as_ref().map(D::text).unwrap_or_default();
        self.path.update(cx, |path, cx| {
            if path.value() != text {
                path.set_value(text, window, cx);
            }
        });
    }

    pub fn show_problem(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.problem = Some(text.into());
        cx.notify();
    }

    fn focus_table(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.table.focus_handle(cx).focus(window, cx);
    }

    /// Opens a folder, or copies files.
    fn activate(&mut self, rows: Vec<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let list = self.table.read(cx).delegate();
        let entries: Vec<_> = rows.iter().filter_map(|r| list.entry(*r)).collect();
        match entries[..] {
            [] => {}
            [one] if one.kind.is_folder() => self.open(one.path.clone(), None, window, cx),
            _ => {
                let entries = entries.into_iter().cloned().collect();
                cx.emit(PaneEvent::Send(entries));
            }
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let entries = self.selected(cx);
        if !entries.is_empty() {
            cx.emit(PaneEvent::Send(entries));
        }
    }

    fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        if let Some(parent) = self.folder.as_ref().and_then(D::parent) {
            self.open(parent, self.folder.clone(), window, cx);
        }
    }

    /// Shows what is in the folder by now, and leaves everything else as it is.
    pub fn update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.opening.is_some() {
            self.outdated = true;
        } else if let Some(folder) = self.folder.clone() {
            self.open(folder, None, window, cx);
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.update(window, cx);
    }

    /// Shows the folder again, with something in it selected, if it is still open.
    fn show_changed(
        &mut self,
        folder: &D::Path,
        path: Option<D::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder.as_ref() == Some(folder) {
            self.open(folder.clone(), path, window, cx);
        }
    }

    fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            let show = !table.delegate().shows_hidden();
            table.delegate_mut().show_hidden(show);
            table.refresh(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone().filter(D::can_change) else {
            return;
        };
        let (disk, inside) = (self.disk.clone(), folder.clone());
        self.ask_name(
            "New folder",
            "Create",
            "",
            move |name| disk.create_folder(&inside, name),
            folder,
            window,
            cx,
        );
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone().filter(D::can_change) else {
            return;
        };
        let [entry] = &self.selected(cx)[..] else {
            return;
        };
        let (disk, path) = (self.disk.clone(), entry.path.clone());
        self.ask_name(
            format!("Rename \u{201c}{}\u{201d}", entry.name),
            "Rename",
            &entry.name,
            move |name| disk.rename(&path, name),
            folder,
            window,
            cx,
        );
    }

    #[expect(clippy::too_many_arguments)]
    fn ask_name(
        &self,
        title: impl Into<SharedString>,
        action: &'static str,
        name: &str,
        submit: impl Fn(&str) -> Answer<()> + 'static,
        folder: D::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let done = move |name: String, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                let path = D::child(&folder, &name);
                this.show_changed(&folder, Some(path), window, cx);
                this.focus_table(window, cx);
            });
        };
        name::ask(
            title,
            action,
            name,
            move |name, _| submit(name),
            done,
            window,
            cx,
        );
    }

    fn ask_to_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.selected(cx);
        if entries.is_empty() || !self.can_change() || self.deleting.is_some() {
            return;
        }
        let title = match &entries[..] {
            [one] => format!("Delete \u{201c}{}\u{201d}?", one.name),
            several => format!("Delete {} items?", several.len()),
        };
        let folders = entries.iter().any(|e| e.kind == Kind::Folder);
        let text = format!(
            "This deletes {} from {} for good{}. It cannot be undone.",
            if entries.len() == 1 { "it" } else { "them" },
            self.words.place,
            if folders {
                ", with everything inside"
            } else {
                ""
            },
        );
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, entries) = (this.clone(), entries.clone());
            alert
                .title(title.clone())
                .description(text.clone())
                .confirm()
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.focus_table(window, cx);
                        this.delete(entries.clone(), window, cx);
                    });
                    true
                })
        });
    }

    /// One after another, since each can be a folder with a lot in it.
    fn delete(
        &mut self,
        entries: Vec<Entry<D::Path>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disk = self.disk.clone();
        let folder = self.folder.clone();
        self.problem = None;
        self.deleting = Some(cx.spawn_in(window, async move |this, cx| {
            let mut failed = vec![];
            for entry in entries {
                if let Err(error) = disk.delete(&entry.path).await {
                    failed.push(format!("\u{201c}{}\u{201d}. {error}", entry.name));
                    if matches!(error, FileError::Lost | FileError::TimedOut) {
                        break;
                    }
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.deleting = None;
                if let Some(folder) = &folder {
                    this.show_changed(folder, None, window, cx);
                }
                if let [first, others @ ..] = &failed[..] {
                    let more = match others.len() {
                        0 => String::new(),
                        n => format!(" Neither could {n} more."),
                    };
                    let text = format!("Could not delete {first}{more}");
                    this.show_problem(text, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn icon_button(
        &self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .icon(icon)
            .tooltip(label)
            .accessibility_label(label)
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let has_parent = self.folder.as_ref().and_then(D::parent).is_some();
        let focus = self.table.focus_handle(cx);
        let table = self.table.clone();
        let can_change = self.can_change();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                self.icon_button(
                    "up",
                    "Folder above",
                    IconName::CornerLeftUp,
                    |this, window, cx| {
                        this.up(window, cx);
                        this.focus_table(window, cx);
                    },
                    cx,
                )
                .disabled(!has_parent),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.path)
                        .id("path")
                        .aria_label(format!("Folder on {}", self.words.place))
                        .small(),
                ),
            )
            .child(
                self.icon_button(
                    "new-folder",
                    "New folder",
                    IconName::FolderPlus,
                    Self::new_folder,
                    cx,
                )
                .disabled(!can_change),
            )
            .child(
                Button::new("more")
                    .ghost()
                    .small()
                    .icon(IconName::Ellipsis)
                    .tooltip("More")
                    .accessibility_label("More")
                    .dropdown_menu(move |menu, _, cx| {
                        let list = table.read(cx);
                        let selected = list.selected_row_count(cx);
                        let shows_hidden = list.delegate().shows_hidden();
                        menu.action_context(focus.clone())
                            .menu("Refresh", Box::new(Refresh))
                            .menu_with_check(
                                "Show hidden files",
                                shows_hidden,
                                Box::new(ToggleHidden),
                            )
                            .separator()
                            .menu_with_disabled(
                                "Rename",
                                Box::new(Rename),
                                selected != 1 || !can_change,
                            )
                            .menu_with_disabled(
                                "Delete",
                                Box::new(Delete),
                                selected == 0 || !can_change,
                            )
                    }),
            )
    }

    /// What is in the folder, in words.
    fn summary(&self, cx: &App) -> String {
        if self.deleting.is_some() {
            return "Deleting\u{2026}".into();
        }
        if self.slow {
            return "Opening\u{2026}".into();
        }
        let table = self.table.read(cx);
        let (count, hidden) = (table.delegate().len(), table.delegate().hidden());
        let mut text = match (table.selected_row_count(cx), count) {
            (0, 1) => "1 item".into(),
            (0, count) => format!("{count} items"),
            (selected, count) => format!("{selected} of {count} selected"),
        };
        if hidden > 0 {
            text += &format!(", {hidden} hidden");
        }
        text
    }

    fn footer(&self, cx: &Context<Self>) -> AnyElement {
        let summary = SharedString::from(self.summary(cx));
        let selected = self.table.read(cx).selected_row_count(cx);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("summary")
                    .role(Role::Status)
                    .test_support()
                    .aria_label(summary.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .child(
                Button::new("send")
                    .small()
                    .icon(Icon::new(self.words.send_icon))
                    .label(self.words.send)
                    .disabled(selected == 0 || !self.can_change())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send(cx);
                        this.focus_table(window, cx);
                    })),
            )
            .into_any_element()
    }
}

/// What can be done with the selection, for a row's menu.
fn row_menu(menu: PopupMenu, folder: bool, several: bool, send: &'static str) -> PopupMenu {
    menu.when(folder && !several, |menu| {
        menu.menu("Open", Box::new(OpenEntry))
    })
    .menu(send, Box::new(Send))
    .separator()
    .menu_with_disabled("Rename", Box::new(Rename), several)
    .menu("Delete", Box::new(Delete))
}

impl<D: Disk> Focusable for Pane<D> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }
}

impl<D: Disk> Render for Pane<D> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let measured = self.table.clone();
        div()
            .id(D::ID)
            .test_support()
            .key_context(FILES)
            .on_action(cx.listener(|this, _: &OpenEntry, window, cx| {
                let rows = this.table.read(cx).selected_rows(cx);
                this.activate(rows, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Send, _, cx| this.send(cx)))
            .on_action(cx.listener(|this, _: &FolderUp, window, cx| this.up(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| this.refresh(window, cx)))
            .on_action(cx.listener(|this, _: &NewFolder, window, cx| this.new_folder(window, cx)))
            .on_action(cx.listener(|this, _: &Rename, window, cx| this.rename(window, cx)))
            .on_action(cx.listener(|this, _: &Delete, window, cx| this.ask_to_delete(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleHidden, _, cx| this.toggle_hidden(cx)))
            .v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2()
            .p_2()
            .child(
                div()
                    .truncate()
                    .px_1()
                    .text_sm()
                    .font_semibold()
                    .child(self.words.title.clone()),
            )
            .child(self.toolbar(cx))
            .children(
                self.problem
                    .as_ref()
                    .map(|text| ui::error("files-problem", text.clone(), cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .on_prepaint(move |bounds, window, cx| {
                        let width = bounds.size.width;
                        let changed =
                            measured.update(cx, |table, _| table.delegate_mut().set_width(width));
                        if changed {
                            // Columns only have fixed widths, so they follow a frame later.
                            let table = measured.clone();
                            window.on_next_frame(move |_, cx| {
                                table.update(cx, |table, cx| {
                                    table.refresh(cx);
                                    cx.notify();
                                });
                            });
                        }
                    })
                    .child(
                        DataTable::new(&self.table)
                            .accessibility_label(self.words.title.clone())
                            .scrollbar_visible(true, false)
                            .small(),
                    ),
            )
            .child(self.footer(cx))
    }
}
