//! The table with what is in a folder.

use std::{
    cmp::Ordering,
    collections::HashSet,
    hash::{BuildHasher, Hash, RandomState},
    time::SystemTime,
};

use gpui_kit::{
    App, Context, FocusHandle, IntoElement, Pixels, Role, SharedString, TestSupportExt, Window,
    assets::IconName,
    base::SelectionKey,
    component::{
        ActiveTheme, Icon, Sizable,
        menu::PopupMenu,
        table::{Column, TableDelegate, TableState},
    },
    div,
    prelude::*,
    px, transparent_black,
};
use plainshell_ssh::files::{Entry, Kind};

use crate::{actions::COLUMN, ui};

const SIZE_WIDTH: Pixels = px(84.);
const MODIFIED_WIDTH: Pixels = px(140.);
/// Below this, dates would leave too little room for names.
const WIDE: Pixels = px(440.);
/// What the table adds to the right of the last column.
const EDGE: Pixels = px(14.);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum By {
    Name,
    Size,
    Modified,
}

impl By {
    const ALL: [Self; 3] = [Self::Name, Self::Size, Self::Modified];

    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Size => "Size",
            Self::Modified => "Modified",
        }
    }
}

struct Row<P> {
    entry: Entry<P>,
    key: SelectionKey,
    /// What it is sorted by.
    name: String,
    size: SharedString,
    modified: SharedString,
}

type Menu<P> = dyn Fn(PopupMenu, &Entry<P>, bool) -> PopupMenu;

pub(crate) struct List<P> {
    rows: Vec<Row<P>>,
    /// Which rows are shown, in order.
    shown: Vec<usize>,
    show_hidden: bool,
    by: By,
    descending: bool,
    width: Pixels,
    /// Makes keys that a server cannot predict.
    keys: RandomState,
    /// What the menu's commands are sent to.
    focus: Option<FocusHandle>,
    /// The heads of the columns, for the keyboard.
    heads: Vec<FocusHandle>,
    menu: Box<Menu<P>>,
    /// The selected rows, when there are several.
    several: HashSet<SelectionKey>,
    /// Shown while there is nothing in the list.
    pub empty: SharedString,
}

impl<P: Clone + Eq + Hash + 'static> List<P> {
    /// `menu` adds what can be done with an entry, or with several when that is selected too.
    pub fn new(menu: impl Fn(PopupMenu, &Entry<P>, bool) -> PopupMenu + 'static) -> Self {
        Self {
            rows: vec![],
            shown: vec![],
            show_hidden: false,
            by: By::Name,
            descending: false,
            width: px(0.),
            keys: RandomState::new(),
            focus: None,
            heads: vec![],
            menu: Box::new(menu),
            several: HashSet::new(),
            empty: "".into(),
        }
    }

    pub fn set_focus(&mut self, focus: FocusHandle, cx: &App) {
        self.focus = Some(focus);
        let heads = By::ALL.iter().map(|_| cx.focus_handle().tab_stop(true));
        self.heads = heads.collect();
    }

    /// Told whenever the selection changes, because a menu cannot ask the table itself.
    pub fn set_selected(&mut self, rows: &[usize]) {
        self.several.clear();
        if rows.len() > 1 {
            let keys = rows.iter().filter_map(|row| self.shown.get(*row));
            let keys = keys.map(|row| self.rows[*row].key.clone());
            self.several.extend(keys);
        }
    }

    pub fn set(&mut self, entries: Vec<Entry<P>>) {
        let rows = entries.into_iter().map(|entry| Row {
            key: self.keys.hash_one(&entry.path).into(),
            name: entry.name.to_lowercase(),
            size: entry.size.map(ui::size).unwrap_or_default().into(),
            modified: entry.modified.map(date).unwrap_or_default().into(),
            entry,
        });
        self.rows = rows.collect();
        self.arrange();
    }

    pub fn entry(&self, row: usize) -> Option<&Entry<P>> {
        Some(&self.rows[*self.shown.get(row)?].entry)
    }

    pub fn find(&self, path: &P) -> Option<usize> {
        let is_it = |row: &usize| self.rows[*row].entry.path == *path;
        self.shown.iter().position(is_it)
    }

    pub fn len(&self) -> usize {
        self.shown.len()
    }

    /// How many are left out.
    pub fn hidden(&self) -> usize {
        self.rows.len() - self.shown.len()
    }

    pub fn shows_hidden(&self) -> bool {
        self.show_hidden
    }

    pub fn show_hidden(&mut self, show: bool) {
        self.show_hidden = show;
        self.arrange();
    }

    /// Returns whether this changed anything.
    pub fn set_width(&mut self, width: Pixels) -> bool {
        std::mem::replace(&mut self.width, width) != width
    }

    fn sort_by(&mut self, by: By) {
        // Sizes and dates are mostly wanted with the largest and newest first.
        self.descending = if self.by == by {
            !self.descending
        } else {
            by != By::Name
        };
        self.by = by;
        self.arrange();
    }

    /// Folders always come first, and equal things are in order of name.
    fn arrange(&mut self) {
        let rows = &self.rows;
        let mut shown: Vec<_> = (0..rows.len())
            .filter(|row| self.show_hidden || !rows[*row].entry.hidden)
            .collect();
        shown.sort_by(|a, b| {
            let (a, b) = (&rows[*a], &rows[*b]);
            let folders = b.entry.kind.is_folder().cmp(&a.entry.kind.is_folder());
            let names = || (&a.name, &a.entry.name).cmp(&(&b.name, &b.entry.name));
            let order = match self.by {
                By::Name => names(),
                By::Size => a.entry.size.cmp(&b.entry.size),
                By::Modified => a.entry.modified.cmp(&b.entry.modified),
            };
            let order = if self.descending {
                order.reverse()
            } else {
                order
            };
            folders.then(order).then_with(|| match self.by {
                By::Name => Ordering::Equal,
                _ => names(),
            })
        });
        self.shown = shown;
    }

    fn name_cell(&self, row: &Row<P>, cx: &App) -> gpui_kit::Div {
        let theme = cx.theme();
        let (icon, color) = match row.entry.kind {
            Kind::Folder => (IconName::Folder, theme.primary),
            Kind::FolderLink => (IconName::FolderSymlink, theme.primary),
            Kind::File | Kind::Other => (IconName::File, theme.muted_foreground),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .when(row.entry.hidden, |cell| cell.opacity(0.7))
            .child(Icon::new(icon).small().text_color(color).flex_none())
            .child(div().truncate().child(row.entry.name.clone()))
    }
}

impl<P: Clone + Eq + Hash + 'static> TableDelegate for List<P> {
    fn columns_count(&self, _: &App) -> usize {
        if self.width < WIDE { 2 } else { 3 }
    }

    fn rows_count(&self, _: &App) -> usize {
        self.shown.len()
    }

    fn column(&self, ix: usize, cx: &App) -> Column {
        let by = By::ALL[ix];
        let others = match self.columns_count(cx) {
            2 => SIZE_WIDTH,
            _ => SIZE_WIDTH + MODIFIED_WIDTH,
        };
        let width = match by {
            By::Name => (self.width - others - EDGE).max(px(80.)),
            By::Size => SIZE_WIDTH,
            By::Modified => MODIFIED_WIDTH,
        };
        Column::new(by.label(), by.label())
            .width(width)
            .resizable(false)
            .movable(false)
    }

    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let by = By::ALL[ix];
        let sorted = self.by == by;
        let arrow = if self.descending {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        let label = match (sorted, self.descending) {
            (false, _) => format!("Sort by {}", by.label().to_lowercase()),
            (true, false) => format!("{}, ascending", by.label()),
            (true, true) => format!("{}, descending", by.label()),
        };
        div()
            .id(("sort", ix))
            .role(Role::Button)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|head| head.border_color(cx.theme().ring))
            .test_support()
            .key_context(COLUMN)
            .when_some(self.heads.get(ix), |head, focus| head.track_focus(focus))
            .aria_label(label)
            .flex()
            .items_center()
            .gap_1()
            .size_full()
            .cursor_pointer()
            .child(by.label())
            .when(sorted, |head| head.child(Icon::new(arrow).xsmall()))
            .on_click(cx.listener(move |table, _, _, cx| {
                table.delegate_mut().sort_by(by);
                table.refresh(cx);
                cx.notify();
            }))
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let row = &self.rows[self.shown[row]];
        let muted = cx.theme().muted_foreground;
        match By::ALL[col] {
            By::Name => self.name_cell(row, cx),
            By::Size => div().truncate().text_color(muted).child(row.size.clone()),
            By::Modified => div()
                .truncate()
                .text_color(muted)
                .child(row.modified.clone()),
        }
    }

    fn row_label(&self, row: usize, _: &App) -> Option<SharedString> {
        let row = &self.rows[*self.shown.get(row)?];
        let name = &row.entry.name;
        Some(match row.entry.kind {
            Kind::Folder => format!("{name}, folder").into(),
            Kind::FolderLink => format!("{name}, link to a folder").into(),
            Kind::File if !row.size.is_empty() => format!("{name}, {}", row.size).into(),
            Kind::File | Kind::Other => name.clone().into(),
        })
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        let row = &self.rows[*self.shown.get(row)?];
        Some(match By::ALL[col] {
            By::Name => row.entry.name.clone().into(),
            By::Size => row.size.clone(),
            By::Modified => row.modified.clone(),
        })
    }

    fn row_key(&self, row: usize, _: &App) -> Option<SelectionKey> {
        Some(self.rows[*self.shown.get(row)?].key.clone())
    }

    fn context_menu(
        &mut self,
        row: usize,
        menu: PopupMenu,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        // An open menu has the keyboard, so its commands must be told where to go.
        match (&self.focus, self.entry(row)) {
            (Some(focus), Some(entry)) => {
                // Clicking outside the selection replaces it, but only after this.
                let several = self.several.contains(&self.rows[self.shown[row]].key);
                (self.menu)(menu.action_context(focus.clone()), entry, several)
            }
            _ => menu,
        }
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .justify_center()
            .pt_8()
            .child(ui::hint(self.empty.clone(), cx))
    }
}

/// When something changed, in this computer's time zone.
fn date(time: SystemTime) -> String {
    let Ok(time) = jiff::Timestamp::try_from(time) else {
        return String::new();
    };
    let time = time.to_zoned_datetime(jiff::tz::TimeZone::system());
    time.strftime("%Y-%m-%d %H:%M").to_string()
}
