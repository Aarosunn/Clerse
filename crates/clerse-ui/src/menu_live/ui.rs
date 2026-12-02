//! Mouse input for the menu, and the UI-only controls (sort, filter dropdowns, side-card tab,
//! model pick). Pure: no gpui, no IO.
//!
//! The view turns a click into a [`Click`] and emits it; the workbench hands it to
//! `Model::menu_click`, which calls [`click`]. A click can only produce what [`click`] returns:
//! an `Action` a key can also produce. Nothing here can answer a permission request: no `Click` variant
//! reaches `decide`, and [`KeyBtn`] has no y / a / n.
//!
//! UI-only state lives in [`MenuUi`] (a field of `MenuState`) behind one reducer,
//! [`MenuUi::apply`]. It is never sent to the daemon and never persisted.

use super::*;
use serde::{Deserialize, Serialize};

/// The models the picker offers (same four as the composer's). UI-only: choosing one sends
/// nothing; `global/model` is written only by the text edit on the settings sheet.
pub const MODELS: [&str; 4] = ["Fable 5.2", "Opus 5.5", "Sonnet 5.5", "Haiku 5.5"];

/// The Home filter chips, in the order they are drawn. Type and Collection are gone (the daemon
/// has neither); Agent is drawn but all rows are Claude Code today.
pub const FILTERS: [&str; 2] = ["Status", "Agent"];
/// Index of the Status chip: the only one that filters.
pub const STATUS: usize = 0;

/// Columns of the workspace table. The agent is a mark before the name, not a column.
pub const COLUMNS: [&str; 5] = ["Name", "Collection", "Chats", "Last active", "Status"];
const LAST_ACTIVE: usize = 3;

/// A dropdown: one of the Home filter chips (by index in [`FILTERS`]), or the settings model row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuKind {
    Filter(usize),
    Model,
}

/// The rows of a dropdown. Filters: "All" first, then the values that really exist.
pub fn options(kind: MenuKind) -> Vec<&'static str> {
    match kind {
        MenuKind::Model => MODELS.to_vec(),
        MenuKind::Filter(0) => vec!["All", "Waiting on you", "Running", "Idle"],
        MenuKind::Filter(_) => vec!["All", AGENT],
    }
}

/// The first click on a column sorts the way a reader expects: names A to Z, counts and times
/// biggest / newest first, status waiting first.
fn natural_asc(col: usize) -> bool {
    !matches!(col, 2 | LAST_ACTIVE)
}

/// A UI-only change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiAction {
    Open(MenuKind),
    Close,
    /// Move the dropdown cursor.
    Move(isize),
    /// Choose row `i` of the open dropdown and close it.
    Pick(usize),
    /// Sort by a column; the same column again reverses.
    Sort(usize),
    SortNext,
    SortFlip,
    /// Side card tab (0 Details, 1 Activity).
    Tab(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuUi {
    /// (column, ascending). Default: last active, newest first.
    pub sort: (usize, bool),
    /// The chosen row of each filter chip; 0 is "All".
    pub filters: [usize; 2],
    /// The open dropdown and its cursor row.
    pub open: Option<(MenuKind, usize)>,
    pub tab: usize,
    /// The model picked in the settings dropdown (index into [`MODELS`]).
    pub model: Option<usize>,
}

impl Default for MenuUi {
    fn default() -> Self {
        Self {
            sort: (LAST_ACTIVE, false),
            filters: [0; 2],
            open: None,
            tab: 0,
            model: None,
        }
    }
}

impl MenuUi {
    /// The row a dropdown shows as chosen.
    pub fn chosen(&self, kind: MenuKind) -> Option<usize> {
        match kind {
            MenuKind::Filter(f) => self.filters.get(f).copied(),
            MenuKind::Model => self.model,
        }
    }

    pub fn apply(&mut self, a: UiAction) {
        match a {
            UiAction::Open(k) => {
                if matches!(k, MenuKind::Filter(f) if f >= FILTERS.len()) {
                    return;
                }
                self.open = Some((k, self.chosen(k).unwrap_or(0)));
            }
            UiAction::Close => self.open = None,
            UiAction::Move(d) => {
                if let Some((k, c)) = self.open {
                    let last = options(k).len() as isize - 1;
                    self.open = Some((k, (c as isize + d).clamp(0, last) as usize));
                }
            }
            UiAction::Pick(i) => {
                if let Some((k, _)) = self.open.take()
                    && i < options(k).len()
                {
                    match k {
                        MenuKind::Filter(f) => self.filters[f] = i,
                        MenuKind::Model => self.model = Some(i),
                    }
                }
            }
            UiAction::Sort(col) if col < COLUMNS.len() => {
                self.sort = if col == self.sort.0 {
                    (col, !self.sort.1)
                } else {
                    (col, natural_asc(col))
                };
            }
            UiAction::Sort(_) => {}
            UiAction::SortNext => {
                let col = (self.sort.0 + 1) % COLUMNS.len();
                self.sort = (col, natural_asc(col));
            }
            UiAction::SortFlip => self.sort.1 = !self.sort.1,
            UiAction::Tab(i) => self.tab = i.min(1),
        }
    }

    /// The Home chip's label: its name, or "Name: choice" once a row is chosen.
    pub fn chip_label(&self, f: usize) -> String {
        match self.filters[f] {
            0 => s(FILTERS[f]),
            i => format!(
                "{}: {}",
                FILTERS[f],
                options(MenuKind::Filter(f)).get(i).unwrap_or(&"")
            ),
        }
    }

    /// "Sorted by last active", "Sorted by name ↑".
    pub fn sort_label(&self) -> String {
        let (col, asc) = self.sort;
        let name = COLUMNS[col].to_lowercase();
        if self.sort == MenuUi::default().sort {
            return format!("Sorted by {name}");
        }
        format!("Sorted by {name} {}", if asc { "↑" } else { "↓" })
    }

    /// Does this workspace pass the chips? Only Status can filter.
    pub(super) fn passes(&self, dot: Dot) -> bool {
        match self.filters[STATUS] {
            1 => dot == Dot::Waiting,
            2 => dot == Dot::Running,
            3 => dot == Dot::Idle,
            _ => true,
        }
    }
}

/// Waiting first, then running, then idle.
fn rank(d: Dot) -> u8 {
    match d {
        Dot::Waiting => 0,
        Dot::Running => 1,
        _ => 2,
    }
}

/// Sort the shown workspaces (indices into `all`) by the chosen column. Stable: ties keep the
/// last-active order they came in.
pub(super) fn sort_shown(all: &[Ws], shown: &mut [usize], (col, asc): (usize, bool)) {
    shown.sort_by(|&a, &b| {
        let (x, y) = (&all[a], &all[b]);
        let o = match col {
            0 => x.p.name.to_lowercase().cmp(&y.p.name.to_lowercase()),
            2 => x.chat_count().cmp(&y.chat_count()),
            LAST_ACTIVE => x.last.cmp(&y.last),
            4 => rank(x.dot).cmp(&rank(y.dot)),
            _ => std::cmp::Ordering::Equal,
        };
        if asc { o } else { o.reverse() }
    });
}

/// The button keys a click may press. The inbox's Allow / Always / Deny (y / a / n, tour v3)
/// press their key, so a click is held and undoable exactly like the key (`decide`); `N` (deny
/// with a reason) stays keys only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyBtn {
    Enter,
    Canvas,
    Reader,
    Allow,
    Always,
    Deny,
}

impl KeyBtn {
    /// A button's keycap ("↵", "c", "r", "y", "a", "n") to the key it stands for; None for any
    /// other keycap.
    pub fn of(keycap: &str) -> Option<Self> {
        match keycap {
            "↵" => Some(Self::Enter),
            "c" => Some(Self::Canvas),
            "r" => Some(Self::Reader),
            "y" => Some(Self::Allow),
            "a" => Some(Self::Always),
            "n" => Some(Self::Deny),
            _ => None,
        }
    }
}

/// What a click asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Click {
    /// Sidebar row (or collapsed icon): 0 Home, 1.. the workspaces.
    Nav(usize),
    /// The top-bar chevron: collapse or expand the sidebar, like `b`.
    Sidebar,
    /// The side card's chevron and its strip's open button: collapse or open it, like `i`.
    Details,
    /// The "Suggested" label: show or hide the cards, like `p`.
    Suggested,
    /// Suggested card `i`: open its chat on the canvas.
    Pickup(usize),
    /// The pinned "Waiting on you" row.
    Waiting,
    /// The "Canvas" row and the top-bar logo: back to the canvas.
    Canvas,
    /// "New" and the Workspaces header's "+": a new workspace, from the folder picker (`ctrl-o`).
    New,
    /// The top search field: `/`.
    Search,
    /// The top-bar settings icon.
    Settings,
    /// A list row: `col` 0 the main list (workspaces, requests), 1 the details card's chats;
    /// row `i` of what that list shows.
    Row {
        col: usize,
        i: usize,
    },
    /// A button that stands for a key.
    Key(KeyBtn),
    /// Inbox chip `i` (0 All, then the kinds that have a waiting request): filter the list.
    Chip(usize),
    /// The "Decided today · n ▸" line: show or hide the decided rows.
    Decided,
    /// A palette row: hover moves the cursor, a click runs it.
    Palette {
        i: usize,
        run: bool,
    },
    /// Slider released: the timeout value, seconds.
    Timeout(u64),
    /// Click outside the palette or the sheet.
    Dismiss,
    Ui(UiAction),
}

/// Carry out a click: the same state changes and `Action`s the keys make.
pub fn click(st: &mut MenuState, live: &Live, c: Click) -> Option<Action> {
    // A toast lasts until the next action, a click as much as a key (`key` clears it too).
    st.toast = None;
    // A click between the two `d`s of `dd` cancels it, as any other key does.
    st.pending_d = false;
    // A click ends text entry, like Enter would (the typed filter stays applied); the palette and
    // the model text belong to their layers.
    if st.editing == Editing::Filter {
        st.editing = Editing::None;
    }
    match c {
        Click::Ui(a) => {
            if matches!(a, UiAction::Open(MenuKind::Model)) && st.editing == Editing::Model {
                st.editing = Editing::None;
                st.text.clear();
            }
            st.ui.apply(a);
            None
        }
        // Anything else first closes an open dropdown (a click outside it).
        _ if st.ui.open.is_some() && !matches!(c, Click::Dismiss) => {
            st.ui.apply(UiAction::Close);
            None
        }
        Click::Dismiss => {
            if st.ui.open.is_some() {
                st.ui.apply(UiAction::Close);
                None
            } else if st.layer != Layer::None {
                key(st, live, "escape")
            } else {
                None
            }
        }
        Click::Nav(i) => nav(st, live, i),
        Click::Waiting => {
            if st.layer == Layer::None {
                go(st, MenuScreen::Inbox);
                pin(st, live);
            }
            None
        }
        Click::Sidebar => {
            st.sidebar_collapsed = !st.sidebar_collapsed;
            None
        }
        Click::Suggested => {
            st.suggested_collapsed = !st.suggested_collapsed;
            None
        }
        Click::Pickup(i) => {
            if st.layer != Layer::None {
                return None;
            }
            let cx = Ctx::new(live, st);
            let (w, th) = *pickup_picks(&cx).get(i)?;
            Some(Action::Open {
                project: w.p.id,
                node: Some(th.leaf()),
                reader: false,
            })
        }
        Click::Details => {
            st.details_collapsed = !st.details_collapsed;
            None
        }
        Click::Canvas => (st.layer == Layer::None).then_some(Action::Close),
        Click::New => Some(Action::PickFolder),
        Click::Search => {
            if st.layer == Layer::None {
                key(st, live, "/")
            } else {
                None
            }
        }
        Click::Settings => {
            if st.layer == Layer::None {
                st.layer = Layer::Settings;
                st.row = 0;
            }
            None
        }
        Click::Row { col, i } => row(st, live, col, i),
        Click::Chip(i) => {
            if st.layer == Layer::None
                && st.screen == MenuScreen::Inbox
                && let Some(&(_, kind, _)) = chips(live, st).get(i)
            {
                st.ikind = kind;
                pin(st, live);
            }
            None
        }
        Click::Decided => {
            if st.layer == Layer::None {
                st.decided_open = !st.decided_open;
            }
            None
        }
        Click::Key(b) => {
            let k = match b {
                KeyBtn::Enter => "enter",
                KeyBtn::Canvas => "c",
                KeyBtn::Reader => "r",
                KeyBtn::Allow => "y",
                KeyBtn::Always => "a",
                KeyBtn::Deny => "n",
            };
            // A decision button is drawn only on the inbox's request pane: elsewhere (or under
            // the palette / a sheet) its key could mean something else, so the click does nothing.
            let decision = matches!(b, KeyBtn::Allow | KeyBtn::Always | KeyBtn::Deny);
            if decision && (st.screen != MenuScreen::Inbox || st.layer != Layer::None) {
                return None;
            }
            key(st, live, k)
        }
        Click::Palette { i, run: exec } => {
            if st.layer != Layer::Palette {
                return None;
            }
            st.row = i.min(matching(&st.text).len().saturating_sub(1));
            if exec {
                st.editing = Editing::None;
                run(st, live)
            } else {
                None
            }
        }
        Click::Timeout(v) => {
            if st.layer != Layer::Settings {
                return None;
            }
            st.row = 0;
            Some(Action::Send(Call::SettingsSet {
                scope: s("global"),
                key: s("permission_timeout_secs"),
                value: json!(v.clamp(1, TIMEOUT_MAX)),
            }))
        }
    }
}

/// The sidebar's nav rows before the workspaces: Home, Starred, Archive, Trash.
const NAV_ROWS: usize = 4;

/// Sidebar row `i`: a Home view, or an active workspace. A workspace row is navigation, not a
/// list row: one click switches to that workspace's canvas (the Hub keeps it under the cursor,
/// its chat list open, for the next visit). List rows keep cursor-then-open (`row`).
fn nav(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    if st.layer != Layer::None {
        return None;
    }
    match i {
        0..NAV_ROWS => {
            st.home_view = [
                HomeView::All,
                HomeView::Starred,
                HomeView::Archive,
                HomeView::Trash,
            ][i];
            st.ws = None;
            go(st, MenuScreen::Home);
        }
        n => {
            let id = workspaces(live)
                .iter()
                .filter(|w| w.p.state == ItemState::Active)
                .nth(n - NAV_ROWS)
                .map(|w| w.p.id)?;
            st.home_view = HomeView::All;
            go(st, MenuScreen::Home);
            st.ws = Some(id);
            st.thread = None;
            // Its chats: the details card's list takes the cursor (as `l` would).
            st.chats = true;
            st.details_collapsed = false;
            return Some(Action::Open {
                project: id,
                node: None,
                reader: false,
            });
        }
    }
    None
}

/// A deferred change to the menu state (the row click's effect, applied once the borrow ends).
type Apply = Box<dyn FnOnce(&mut MenuState)>;

/// A click on a list row. On the row under the cursor it opens, like Enter (not in the inbox,
/// where Enter's "Open thread" has its own button); elsewhere the cursor moves there.
fn row(st: &mut MenuState, live: &Live, col: usize, i: usize) -> Option<Action> {
    if st.layer != Layer::None {
        return None;
    }
    let cx = Ctx::new(live, st);
    let (same, apply): (bool, Apply) = match (st.screen, col) {
        (MenuScreen::Home, 1) => {
            let w = cx.ws()?;
            let head = w.threads[*cx.chats().get(i)?].head;
            let same = st.chats && cx.chat().map(|t| w.threads[t].head) == Some(head);
            (
                same,
                Box::new(move |st| {
                    st.chats = true;
                    st.thread = Some(head);
                }),
            )
        }
        (MenuScreen::Home, _) => {
            let id = cx.shown.get(i).map(|&j| cx.all[j].p.id)?;
            let same = !st.chats && cx.sel.map(|j| cx.all[j].p.id) == Some(id);
            (
                same,
                Box::new(move |st| {
                    st.ws = Some(id);
                    st.thread = None;
                    st.chats = false;
                }),
            )
        }
        (MenuScreen::Inbox, _) => {
            let id = cx.pending().get(i)?.request_id.clone();
            drop(cx);
            st.request = Some(id);
            return None;
        }
    };
    drop(cx);
    if same {
        return open(st, live, false);
    }
    apply(st);
    None
}

/// Keys while a dropdown is open: it owns them. j / k and the arrows move, Enter chooses, Esc
/// closes; everything else is ignored so no canvas or list key fires behind it.
pub(super) fn menu_key(st: &mut MenuState, key: &str) {
    match key {
        "j" | "down" => st.ui.apply(UiAction::Move(1)),
        "k" | "up" => st.ui.apply(UiAction::Move(-1)),
        "enter" => {
            if let Some((_, c)) = st.ui.open {
                st.ui.apply(UiAction::Pick(c));
            }
        }
        "escape" => st.ui.apply(UiAction::Close),
        _ => {}
    }
}

// ---- the sheet's own state (view-side) ---------------------------------------------------------

/// The timeout-action dropdown of the sheet (fixture mode only: SPEC §7.7 has no source for it).
pub const WHEN: [&str; 3] = [
    "Deny and keep going",
    "Deny and stop the turn",
    "Keep waiting",
];

/// What the settings sheet remembers by itself: nothing here goes through the model. Fixture
/// controls (section, toggles, the timeout action) and the slider while it is dragged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetUi {
    /// Nav row shown, when not the scene's own.
    pub section: Option<usize>,
    /// Toggles flipped from the scene's value.
    pub flipped: std::collections::BTreeSet<usize>,
    pub when: Option<usize>,
    pub when_open: bool,
    /// The slider's value while it is held, and after release until the model catches up.
    pub drag: Option<u32>,
    pub dragging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetAction {
    Section(usize),
    Toggle(usize),
    WhenOpen(bool),
    WhenPick(usize),
    DragTo(u32),
    DragEnd,
}

impl SheetUi {
    pub fn apply(&mut self, a: SheetAction) {
        match a {
            SheetAction::Section(i) => self.section = Some(i),
            SheetAction::Toggle(i) => {
                if !self.flipped.remove(&i) {
                    self.flipped.insert(i);
                }
            }
            SheetAction::WhenOpen(o) => self.when_open = o,
            SheetAction::WhenPick(i) => {
                if i < WHEN.len() {
                    self.when = Some(i);
                }
                self.when_open = false;
            }
            SheetAction::DragTo(v) => {
                self.drag = Some(v);
                self.dragging = true;
            }
            SheetAction::DragEnd => self.dragging = false,
        }
    }

    /// The model sent a new scene: a released slider value is done once the model shows it or
    /// shows something else (the daemon refused or another change won).
    pub fn scene_changed(&mut self, shown: u32, before: u32) {
        if !self.dragging && (self.drag == Some(shown) || shown != before) {
            self.drag = None;
        }
    }

    /// `sheet` as this sheet shows it.
    pub fn apply_to(&self, sheet: &mut Settings) {
        for &i in &self.flipped {
            if let Some(t) = sheet.toggles.get_mut(i) {
                t.on = !t.on;
            }
        }
        if let Some(i) = self.when {
            sheet.when_passes.value = s(WHEN[i]);
        }
        if let Some(v) = self.drag {
            sheet.timeout.value = v.clamp(sheet.timeout.min, sheet.timeout.max);
        }
        if let Some(i) = self.section.filter(|&i| i < sheet.nav.len()) {
            let shown = sheet.nav.iter().position(|n| n.current);
            if shown != Some(i) {
                for (j, n) in sheet.nav.iter_mut().enumerate() {
                    n.current = j == i;
                }
                sheet.title = sheet.nav[i].label.clone();
                sheet.subtitle = String::new();
                sheet.empty = true;
            }
        }
    }
}

/// The slider value at `fraction` (0..=1) along its track.
pub fn slider_value(fraction: f32, min: u32, max: u32) -> u32 {
    let f = fraction.clamp(0., 1.);
    min + (f * (max - min) as f32).round() as u32
}

/// How far along a slider track (0..=1) a pointer at `x` is. The track is `width` px wide on
/// screen and `design_w` in design px; the knob (`thumb` design px wide) cannot pass the ends,
/// so its centre travels `design_w - thumb`.
pub fn track_fraction(x: f32, left: f32, width: f32, design_w: f32, thumb: f32) -> f32 {
    if width <= 0. {
        return 0.;
    }
    let scale = width / design_w;
    (((x - left) / scale - thumb / 2.) / (design_w - thumb)).clamp(0., 1.)
}
