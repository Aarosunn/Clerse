//! Mouse input for the menu. Pure: no gpui, no IO.
//!
//! The view turns a click into a [`Click`] and emits it; the workbench hands it to
//! `Model::menu_click`, which calls [`click`]. A click can only produce what [`click`] returns:
//! an `Action` a key can also produce. Waiting's buttons press their key ([`KeyBtn`]), so a
//! click on Allow is held and undoable exactly like `y`, and only over Waiting.
//! ([`Click::RemoveRule`] only takes an always-allowed tool away: it asks again.)

use super::*;
use serde::{Deserialize, Serialize};

/// Columns of the canvas list (menu.js `COLS`), newest first and not sortable. The agent is a
/// mark before the name, not a column.
pub const COLUMNS: [&str; 5] = ["Name", "Collection", "Chats", "Last active", "Status"];

/// The button keys a click may press (menu.js 437-441: a `[data-k]` button, the `.more` line
/// and the Copy button run their key). Waiting's decisions press their key, so a click is held
/// and undoable exactly like the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyBtn {
    Enter,
    Allow,
    Always,
    Deny,
    /// `N`: deny and say why (opens the reply box).
    Why,
    /// `c`: the code box's Copy button.
    Copy,
    /// `e`: "Show all n lines" / "Show less".
    Expand,
    /// `?`: Waiting's header "? keys".
    Keys,
}

impl KeyBtn {
    /// A button's keycap ("↵", "y", "a", "n", "N", "c", "e", "?") to the key it stands for; None
    /// for any other keycap.
    pub fn of(keycap: &str) -> Option<Self> {
        match keycap {
            "↵" => Some(Self::Enter),
            "y" => Some(Self::Allow),
            "a" => Some(Self::Always),
            "n" => Some(Self::Deny),
            "N" => Some(Self::Why),
            "c" => Some(Self::Copy),
            "e" => Some(Self::Expand),
            "?" => Some(Self::Keys),
            _ => None,
        }
    }

    /// It answers a request, and the next one takes its place.
    pub fn answers(self) -> bool {
        matches!(self, Self::Allow | Self::Always | Self::Deny)
    }

    /// The key it presses.
    pub fn key(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Allow => "y",
            Self::Always => "a",
            Self::Deny => "n",
            Self::Why => "N",
            Self::Copy => "c",
            Self::Expand => "e",
            Self::Keys => "?",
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
    /// The button beside the reason there is no daemon: "Restart now" or "Try again".
    RestartDaemon,
    /// The pointer moved (3 px or more) while the keyboard's focus mark shows: hide it.
    Pointer,
    /// A press on the list's card: the list has the keys.
    List,
    /// The top search field: `/`.
    Search,
    /// The top-bar settings icon.
    Settings,
    /// Section `s` of the open settings sheet.
    Section(Section),
    /// The settings sheet's "? keys" footer, and a press on any keys sheet's dim: show or hide
    /// the keys.
    SheetKeys,
    /// Row `i` of the list on top: the canvases, or Waiting's requests.
    Row(usize),
    /// A drag started on row `i` of the canvas list.
    DragStart(usize),
    /// The drag was dropped on collection row `i` of the sidebar, in list order (0 is the
    /// Inbox), as for [`Click::Collection`].
    Drop(usize),
    /// A button that stands for a key.
    Key(KeyBtn),
    /// Slider released: the timeout value, seconds.
    Timeout(u64),
    /// "Questions" in Settings: they wait until the user answers (true), or not.
    QuestionsWait(bool),
    /// The "When the timeout passes" button: open (true) or close its list.
    When(bool),
    /// Option `i` of that list.
    WhenPick(usize),
    /// The `x` of an always-allowed tool: the daemon's rule id.
    RemoveRule(i64),
    /// Stop on a command that runs in the background.
    StopShell(clerse_protocol::ShellId),
    /// The answer about a folder's own Claude settings: turn it round.
    Folder(ProjectId),
    /// Row `i` of the Permissions page (the card's rows, then the rules): the keys go there.
    PageRow(usize),
    /// Click outside the sheet (or outside Waiting's keys sheet: that one closes).
    Dismiss,
    /// An account's header on Settings > Usage: fold or open its card (menu.js `ufold`).
    UsageFold(AccountId),
    /// A double click on an account's name there: edit it.
    AccountName(AccountId),
    /// "Add a Claude account" under the accounts: open its fields.
    AddAccount,
    /// One of those fields: it takes the keys.
    AccountField(AccountField),
    /// Settings > Cost "Where it went" segmented control (menu.js `cby`).
    CostBy(CostBy),
}

/// Carry out a click: the same state changes and `Action`s the keys make.
pub fn click(st: &mut MenuState, live: &Live, c: Click) -> Option<Action> {
    // The pointer is in use: the sidebar's focus mark hides until the next key (menu.js `S.kbd`).
    st.mouse = true;
    if c == Click::Pointer {
        return None;
    }
    // The list's keys sheet is modal (menu.css 369: it covers the list and the icon sidebar):
    // only its dim's click, which closes it, gets through.
    if st.layer == Layer::None && st.keys && c != Click::SheetKeys {
        return None;
    }
    // A click between the two keys of `d d` (or `< <`, `> >`) cancels it, as any other key does.
    st.armed = None;
    // A rule removed before this click has finished collapsing (see `SheetState::leaving`).
    st.sheet.leaving = None;
    // A click ends text entry, like Enter would (the typed filter stays applied); the model text
    // belongs to its sheet.
    if st.editing == Editing::Filter {
        st.editing = Editing::None;
    }
    // A press away from the name field closes it, nothing added (menu.js: focusout); an account's
    // name is saved, as every rename is.
    if c == Click::FieldAway {
        match st.editing {
            Editing::Collection => st.text.clear(),
            Editing::Account(id) => {
                st.editing = Editing::None;
                return rename_account(st, live, id);
            }
            _ => return None,
        }
        st.editing = Editing::None;
        return None;
    }
    // A drag moves no cursor and gives no pane the keys: it only carries canvases to a drop.
    match c {
        Click::DragStart(i) => {
            drag::start(st, live, i);
            return None;
        }
        Click::Drop(i) => return drag::drop_on(st, live, i),
        _ => {}
    }
    // A click puts the keys where it lands: a sidebar row, or the list (menu.js `onClick`). Not
    // under a sheet, where the sidebar takes no keys.
    if st.layer == Layer::None {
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
        Click::Dismiss => {
            if st.sheet.when.is_some() || st.sheet.adding.is_some() {
                st.drop_open_choice();
                None
            } else if st.layer == Layer::Settings {
                close_settings(st);
                None
            } else if st.layer == Layer::Waiting {
                key(st, live, "escape")
            } else {
                None
            }
        }
        Click::Sidebar => {
            toggle(st);
            None
        }
        Click::RestartDaemon => Some(Action::RestartDaemon),
        Click::New => can_add(st).then_some(Action::PickFolder),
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
        // Answered above.
        Click::Pointer | Click::FieldAway | Click::List | Click::DragStart(_) | Click::Drop(_) => {
            None
        }
        // The box opens the filter like `/`, but keeps what was typed (menu.js: a click focuses
        // the input; only `/` empties it).
        Click::Search => {
            if st.layer == Layer::None {
                st.filter.get_or_insert_default();
                st.editing = Editing::Filter;
            }
            None
        }
        Click::Settings => {
            if st.layer == Layer::None {
                open_settings(st, None);
            }
            None
        }
        Click::Section(section) => {
            if st.layer == Layer::Settings {
                st.sheet.section = section;
                focus_sheet(st, false);
            }
            None
        }
        Click::SheetKeys => {
            if st.layer == Layer::Settings {
                st.sheet.keys = !st.sheet.keys;
                // Keys go to the sheet now, not to a field or list that was open under it.
                if st.sheet.keys {
                    st.drop_open_choice();
                }
            } else {
                // The list's and Waiting's sheets: only their dim sends this, to close them.
                st.keys = false;
            }
            None
        }
        Click::StopShell(shell_id) => Some(Action::Send(Call::ShellStop { shell_id })),
        Click::Row(i) => row(st, live, i),
        Click::Key(b) => {
            // Waiting's buttons are drawn only there: elsewhere their key could mean something
            // else, so the click does nothing. Under the keys sheet only `?` works (modal).
            let waiting_btn = b != KeyBtn::Enter;
            if waiting_btn && st.layer != Layer::Waiting {
                return None;
            }
            match st.editing {
                Editing::Why => {
                    if beside_reply(st, live, b) {
                        return None;
                    }
                }
                Editing::Spill => st.editing = Editing::None,
                _ => {}
            }
            key(st, live, b.key())
        }
        Click::Timeout(v) => {
            if !on_permissions(st) {
                return None;
            }
            st.sheet.zone = SheetZone::Page;
            st.row = ROW_TIMEOUT;
            Some(timeout_set(v.clamp(*SLIDER.start(), *SLIDER.end())))
        }
        Click::QuestionsWait(waits) => on_permissions(st)
            .then(|| set_questions_wait(live, waits))
            .flatten(),
        Click::When(open) => {
            if !on_permissions(st) {
                return None;
            }
            st.sheet.zone = SheetZone::Page;
            st.row = ROW_WHEN;
            st.sheet.when = open.then(|| when_index(live));
            None
        }
        Click::WhenPick(i) => {
            if !on_permissions(st) {
                return None;
            }
            pick_when(st, live, i)
        }
        Click::RemoveRule(id) => {
            let i = live.allow_rules.iter().position(|r| r.id == id)?;
            if !on_permissions(st) {
                return None;
            }
            st.sheet.zone = SheetZone::Page;
            st.row = FIRST_RULE + i;
            remove_rule(st, live, i)
        }
        Click::Folder(id) => on_permissions(st).then(|| turn_folder(live, id)).flatten(),
        Click::PageRow(i) => {
            // menu.js: a click on the page hands it the keys, on that row, and closes an open
            // choice.
            if on_permissions(st) {
                st.sheet.zone = SheetZone::Page;
                st.row = i.min(last_row(live));
                st.sheet.when = None;
            }
            None
        }
        Click::UsageFold(id) => {
            // menu.js 984: a click on an account's header puts the keys on it and folds.
            let row = live.accounts.iter().position(|a| a.id == id)?;
            if st.layer == Layer::Settings && st.sheet.section == Section::Usage {
                st.sheet.zone = SheetZone::Page;
                st.row = row;
                st.sheet.fold_usage(id);
            }
            None
        }
        Click::AccountName(_) | Click::AddAccount | Click::AccountField(_)
            if st.layer != Layer::Settings || st.sheet.section != Section::Usage =>
        {
            None
        }
        Click::AccountName(id) => {
            open_account_name(st, live, id);
            None
        }
        Click::AddAccount => {
            open_new_account(st, live, AccountField::Name);
            None
        }
        Click::AccountField(f) => {
            open_new_account(st, live, f);
            None
        }
        Click::CostBy(by) => {
            // menu.js 983: Cost is read-only (no page zone); pill clicks switch the table view.
            if st.layer == Layer::Settings && st.sheet.section == Section::Cost {
                st.sheet.cost_by = by;
            }
            None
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

/// A click on a list row. On the canvas under the cursor it opens, like Enter; elsewhere the
/// cursor moves there. Over Waiting it selects the request (menu.js `select`: its "open
/// thread" has its own button), unless the keys sheet is up.
fn row(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    match st.layer {
        Layer::Waiting if !st.keys => {
            select(st, live, i);
            return None;
        }
        Layer::None => {}
        _ => return None,
    }
    let cx = Ctx::new(live, st);
    let id = cx.shown.get(i).map(|&j| cx.all[j].p.id)?;
    let same = cx.sel.map(|j| cx.all[j].p.id) == Some(id);
    drop(cx);
    if same {
        return open(st, live);
    }
    st.ws = Some(id);
    None
}

// ---- the sheet's own state (view-side) ---------------------------------------------------------

/// What the settings sheet remembers by itself: nothing here goes through the model. The slider
/// while it is dragged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetUi {
    /// The slider's value while it is held, and after release until the model catches up.
    pub drag: Option<u32>,
    pub dragging: bool,
    /// Settings > Cost daily chart: hovered column index (view-only, never in the model).
    pub cost_hover: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetAction {
    DragTo(u32),
    DragEnd,
    CostHover(Option<usize>),
}

impl SheetUi {
    pub fn apply(&mut self, a: SheetAction) {
        match a {
            SheetAction::DragTo(v) => {
                self.drag = Some(v);
                self.dragging = true;
            }
            SheetAction::DragEnd => self.dragging = false,
            SheetAction::CostHover(i) => self.cost_hover = i,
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
        let Page::Permissions(p) = &mut sheet.page else {
            return;
        };
        if let Some(v) = self.drag {
            p.timeout.value = v.clamp(p.timeout.min, p.timeout.max);
            p.timeout.shown = p.timeout.value;
        }
    }
}

/// The slider value at `fraction` (0..=1) along its track, on the `step` grid from `min`
/// (menu.js `sliderTo`: `round((10 + f * 110) / 5) * 5`).
pub fn slider_value(fraction: f32, min: u32, max: u32, step: u32) -> u32 {
    let f = fraction.clamp(0., 1.);
    let step = step.max(1);
    let steps = (f * (max - min) as f32 / step as f32).round() as u32;
    (min + steps * step).min(max)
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
