//! Mouse input for the menu, and the UI-only controls (sort, model pick). Pure: no gpui, no IO.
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

/// Columns of the workspace table. The agent is a mark before the name, not a column.
pub const COLUMNS: [&str; 5] = ["Name", "Collection", "Chats", "Last active", "Status"];
const LAST_ACTIVE: usize = 3;

/// The first click on a column sorts the way a reader expects: names A to Z, counts and times
/// biggest / newest first, status waiting first.
fn natural_asc(col: usize) -> bool {
    !matches!(col, 2 | LAST_ACTIVE)
}

/// A UI-only change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiAction {
    /// Open the settings sheet's model dropdown (the Hub's only dropdown).
    Open,
    Close,
    /// Move the dropdown cursor.
    Move(isize),
    /// Choose row `i` of the open dropdown and close it.
    Pick(usize),
    /// Sort by a column; the same column again reverses.
    Sort(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuUi {
    /// (column, ascending). Default: last active, newest first.
    pub sort: (usize, bool),
    /// The model dropdown's cursor row while it is open.
    pub open: Option<usize>,
    /// The model picked in the settings dropdown (index into [`MODELS`]).
    pub model: Option<usize>,
}

impl Default for MenuUi {
    fn default() -> Self {
        Self {
            sort: (LAST_ACTIVE, false),
            open: None,
            model: None,
        }
    }
}

impl MenuUi {
    pub fn apply(&mut self, a: UiAction) {
        match a {
            UiAction::Open => self.open = Some(self.model.unwrap_or(0)),
            UiAction::Close => self.open = None,
            UiAction::Move(d) => {
                if let Some(c) = self.open {
                    let last = MODELS.len() as isize - 1;
                    self.open = Some((c as isize + d).clamp(0, last) as usize);
                }
            }
            UiAction::Pick(i) => {
                if self.open.take().is_some() && i < MODELS.len() {
                    self.model = Some(i);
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
    Allow,
    Always,
    Deny,
}

impl KeyBtn {
    /// A button's keycap ("↵", "y", "a", "n") to the key it stands for; None for any other
    /// keycap.
    pub fn of(keycap: &str) -> Option<Self> {
        match keycap {
            "↵" => Some(Self::Enter),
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
    /// Sidebar nav row (or its icon): 0 Recent, 1 Archive.
    Nav(usize),
    /// Collection row `i` of the sidebar, in list order (0 is the Inbox).
    Collection(usize),
    /// "New collection": open the name field.
    AddCollection,
    /// A press outside the open name field: it closes, nothing added.
    FieldAway,
    /// The top-bar chevron: collapse or expand the sidebar, like `[`.
    Sidebar,
    /// The pinned "Waiting" row.
    Waiting,
    /// The "Canvas" row and the top-bar brand: back to the canvas.
    Canvas,
    /// The daemon card at the sidebar's foot.
    Daemon,
    /// "New": a new workspace, from the folder picker.
    New,
    /// The pointer moved (3 px or more) while the keyboard's focus mark shows: hide it.
    Pointer,
    /// A press on the list's card: the list has the keys.
    List,
    /// The top search field: `/`.
    Search,
    /// The top-bar settings icon.
    Settings,
    /// Row `i` of the screen's list (workspaces, requests).
    Row(usize),
    /// A button that stands for a key.
    Key(KeyBtn),
    /// Inbox chip `i` (0 All, then the kinds that have a waiting request): filter the list.
    Chip(usize),
    /// The "Decided today · n ▸" line: show or hide the decided rows.
    Decided,
    /// Slider released: the timeout value, seconds.
    Timeout(u64),
    /// Click outside the sheet.
    Dismiss,
    Ui(UiAction),
}

/// Carry out a click: the same state changes and `Action`s the keys make.
pub fn click(st: &mut MenuState, live: &Live, c: Click) -> Option<Action> {
    // The pointer is in use: the sidebar's focus mark hides until the next key (menu.js `S.kbd`).
    st.mouse = true;
    if c == Click::Pointer {
        return None;
    }
    // A click between the two keys of `d d` (or `< <`, `> >`) cancels it, as any other key does.
    st.armed = None;
    // A click ends text entry, like Enter would (the typed filter stays applied); the model text
    // belongs to its sheet.
    if st.editing == Editing::Filter {
        st.editing = Editing::None;
    }
    // A press away from the name field closes it, nothing added (menu.js: focusout).
    if c == Click::FieldAway {
        if st.editing == Editing::Collection {
            st.editing = Editing::None;
            st.text.clear();
        }
        return None;
    }
    // A click puts the keys where it lands: a sidebar row, or the list (menu.js `onClick`). Not
    // over the inbox or a sheet, where the sidebar takes no keys.
    if st.screen == MenuScreen::Home && st.layer == Layer::None {
        match side_item(live, &c) {
            Some(f) => {
                st.zone = Zone::Side;
                st.side = Some(f);
            }
            None if matches!(c, Click::List | Click::Row(_)) => st.zone = Zone::List,
            None => {}
        }
    }
    match c {
        Click::Ui(a) => {
            if a == UiAction::Open && st.editing == Editing::Model {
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
        Click::Sidebar => {
            toggle(st);
            None
        }
        Click::New => Some(Action::PickFolder),
        Click::Nav(_)
        | Click::Collection(_)
        | Click::AddCollection
        | Click::Waiting
        | Click::Canvas
        | Click::Daemon => {
            let f = match c {
                Click::Daemon => SideFocus::Daemon,
                _ => side_item(live, &c)?,
            };
            if st.layer != Layer::None {
                return None;
            }
            activate(st, live, f)
        }
        Click::Pointer | Click::FieldAway | Click::List => None,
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
        Click::Row(i) => row(st, live, i),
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
                KeyBtn::Allow => "y",
                KeyBtn::Always => "a",
                KeyBtn::Deny => "n",
            };
            // A decision button is drawn only on the inbox's request pane: elsewhere (or under
            // a sheet) its key could mean something else, so the click does nothing.
            let decision = matches!(b, KeyBtn::Allow | KeyBtn::Always | KeyBtn::Deny);
            if decision && (st.screen != MenuScreen::Inbox || st.layer != Layer::None) {
                return None;
            }
            key(st, live, k)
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

/// The sidebar row a click is on (menu.js `.cm-nav.cm-hit`: New and the daemon card are not
/// rows, so a click on them leaves the keys where they are). None for an index past the list.
fn side_item(live: &Live, c: &Click) -> Option<SideFocus> {
    Some(match *c {
        Click::Nav(i) => SideFocus::View(*HomeView::NAV.get(i)?),
        Click::Collection(i) => SideFocus::View(HomeView::Collection(live.collections.get(i)?.id)),
        Click::AddCollection => SideFocus::AddCollection,
        Click::Waiting => SideFocus::Waiting,
        Click::Canvas => SideFocus::Canvas,
        _ => return None,
    })
}

/// A click on a list row. On the row under the cursor it opens, like Enter (not in the inbox,
/// where Enter's "Open thread" has its own button); elsewhere the cursor moves there.
fn row(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    if st.layer != Layer::None {
        return None;
    }
    let cx = Ctx::new(live, st);
    match st.screen {
        MenuScreen::Home => {
            let id = cx.shown.get(i).map(|&j| cx.all[j].p.id)?;
            let same = cx.sel.map(|j| cx.all[j].p.id) == Some(id);
            drop(cx);
            if same {
                return open(st, live);
            }
            st.ws = Some(id);
        }
        MenuScreen::Inbox => {
            let id = cx.pending().get(i)?.request_id.clone();
            drop(cx);
            st.request = Some(id);
        }
    }
    None
}

/// Keys while a dropdown is open: it owns them. j / k and the arrows move, Enter chooses, Esc
/// closes; everything else is ignored so no canvas or list key fires behind it.
pub(super) fn menu_key(st: &mut MenuState, key: &str) {
    match key {
        "j" | "down" => st.ui.apply(UiAction::Move(1)),
        "k" | "up" => st.ui.apply(UiAction::Move(-1)),
        "enter" => {
            if let Some(c) = st.ui.open {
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
