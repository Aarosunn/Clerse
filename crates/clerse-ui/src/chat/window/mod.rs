//! One canvas window: an entity per scene window (keyed by `WinId` in the workbench), so its
//! scroll state survives scene changes. Draws the scene's `Win` with the theme components and
//! records line anchors (probes) during prepaint.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use clerse_theme::{
    Icon,
    components::{
        self as ui, AttachKind, ComposerHit, DotState, FullComposer, Pill, StackTab, TabLead,
    },
    tokens::*,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, IntoElement, MouseButton, Pixels, Render,
    ScrollHandle, SharedString, Window, canvas, div, point, prelude::*, px,
};

use crate::app::ui_state::ComposerView;
use crate::canvas::paint::{ZoomScope, scale_of};
use crate::canvas::scene::{
    Body, Composer, DiffKind, Item, Span, TabStatus, Want, Win, WinId, WinKind,
};
use crate::canvas::select::{OptionRole, WinView, option_role};
use crate::chat::input::{Submitted, TextInput};
use crate::chat::items::*;
use crate::chat::live::TurnTime;
use crate::chat::note_editor::{CHAT_MAX_H, COMPOSER_LINE, NoteEditor};
use crate::chat::pane::{Arrows, Look, Rows, WindowKind};
use crate::markdown::text_len;

/// Where a line can attach, recorded in screen space each frame.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Anchor {
    /// A message that a branch leaves from: its bounds (the line uses the top).
    Msg(WinId, usize),
    /// A margin attachment button: (window, item, attachment index).
    Icon(WinId, usize, usize),
    /// The visible scroll area of a window (outside the scroll container): the clamp rect.
    Body(WinId),
}

/// Screen-space bounds of every probe painted this frame. Cleared by the workbench each render.
pub type Anchors = Rc<RefCell<HashMap<Anchor, Bounds<Pixels>>>>;

/// Messages keep a reading column, as Claude does full screen (UX page `.cwin:not(.empty)
/// .cwin-msgs`): at most `READ_MAX` px wide, centred, with margins of at least `READ_PAD`; the
/// margins grow instead. In full screen (`.cwin.maxed`) each margin is `FULL_SIDE` of the body: a
/// share, so the text fills the screen at any zoom.
const READ_MAX: f32 = 680.;
const READ_PAD: f32 = 30.;
const FULL_SIDE: f32 = 0.1;
/// The right margin never gets narrower than the margin icons need (11 px gap, the 26 px icon
/// and room to the edge), so a narrow window keeps them inside its body.
const ICON_LANE: f32 = 59.;

/// The mark at the thread's end (ux.html `dBox`: 30 px, 26 px above the list's bottom padding).
const TAIL_MARK: f32 = 30.;
const TAIL_MARK_BELOW: f32 = 26.;

/// How a window lays out its messages: the list's left and right padding and the text column
/// between them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReadingColumn {
    left: f32,
    column: f32,
    right: f32,
}

/// The reading column of a body `w` px wide inside its border, of a window in full screen
/// (`full`) or not.
fn reading_column(w: f32, full: bool) -> ReadingColumn {
    let side = if full {
        w * FULL_SIDE
    } else {
        (w - READ_MAX) / 2.
    };
    let left = side.max(READ_PAD);
    let column = (w - left - left.max(ICON_LANE)).max(40.);
    ReadingColumn {
        left,
        column,
        right: (w - left - column).max(READ_PAD),
    }
}

/// A window in full screen whose body is `w` px wide: its composer's width, as wide as the text
/// and its own 16 px sides (artifact `.cwin.maxed .ccomposer`).
fn full_composer_width(w: f32) -> f32 {
    (w - 32.).min(w * (1. - 2. * FULL_SIDE) + 32.)
}

/// A window `w` px wide: its composer's width, 16 px in from each side and at most 712 px, centred
/// (artifact `.cwin:not(.empty) .ccomposer`).
fn composer_width(w: f32) -> f32 {
    (w - 32.).min(COMPOSER_MAX)
}

/// The composer card of a chat with nothing in it, `w` px wide: at most 540 px, 28 px in from
/// each side (artifact `.cwin.empty .ccomposer`).
fn empty_composer_width(w: f32) -> f32 {
    (w - 56.).min(EMPTY_COMPOSER_MAX)
}

const COMPOSER_MAX: f32 = 712.;
const EMPTY_COMPOSER_MAX: f32 = 540.;

/// An invisible element filling its parent that records the parent's screen bounds in prepaint.
fn probe(anchors: &Anchors, key: Anchor) -> impl IntoElement {
    let anchors = anchors.clone();
    canvas(
        move |b, _, _| {
            anchors.borrow_mut().insert(key, b);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Whether enough of a request card shows for a key to answer it, one way: `seen` of its `len`, in
/// `room` px. All of it (the command and the buttons); where that and the `spare` round it have no
/// room, half of what can show.
pub(crate) fn shows_enough(seen: f32, len: f32, room: f32, spare: f32) -> bool {
    let need = match len + spare <= room {
        true => len - 1., // the layout rounds
        false => len.min(room) / 2.,
    };
    seen > 0. && seen >= need
}

/// What the mouse asks of the workbench. Each one is what a key already does (`app::bind_keys`),
/// on an explicit window instead of the selected one.
#[derive(Clone, Debug, PartialEq)]
pub enum WinEvent {
    /// Mouse down anywhere on the window: select it.
    Select(WinId),
    /// Mouse down in this window's box, on none of its controls: select it and type there.
    Type(WinId),
    /// Mouse down on message `item`: the message cursor goes there (j / k).
    Message(WinId, usize),
    /// The `–` control, or the square it is on a folded chat: fold / unfold (p).
    Park(WinId),
    /// The maximise control of a branch or View, or a double click on the tab: focus stage (z).
    Focus(WinId),
    /// The description row was clicked (or Enter on it): the workbench opens its field.
    AboutEdit(WinId),
    /// The field's "Let Claude write it": ask the daemon for a description.
    AboutHand(WinId),
    /// A press on a chip in this window's head, or on the head of this agents or shells window.
    Side(WinId, SideHit),
    /// A chat's arrows control: full screen, or back from it (C12, artifact `#win-max`).
    Expand(WinId),
    /// Margin attachment icon `k` of message `item`: that one tool's View.
    Attachment(WinId, usize, usize),
    /// A full-composer control (Enter for send; the rest is UI-only state).
    Composer(ComposerHit),
    /// An option of a request's card at message `item`: the request, whatever stands there by now, and
    /// the decision key (y / a / n / d).
    Decide(WinId, usize, String, &'static str),
    /// Show all of the change on the request card at (window, item).
    AskMore(WinId, usize),
    /// An answer on the card about what the folder brings along for that CLI; `None`: "Not now".
    Folder(
        WinId,
        clerse_protocol::Driver,
        Option<clerse_protocol::FolderChoice>,
    ),
    /// Answer `k` of the question message `item` shows: the chat's next message.
    Answer(WinId, usize, usize),
    /// The copy button under the user's message `item`.
    Copy(WinId, usize),
    /// The edit button under the user's message `item`: the bubble becomes an editor whose
    /// Save sends a `turn.resend` with the new text (it takes the message's place, ADR 0024).
    Edit(WinId, usize),
    /// The retry button under the user's message `item`: `turn.resend` of it, unchanged.
    Retry(WinId, usize),
    /// The branch button under the user's message `item`: a new branch window beside it.
    Branch(WinId, usize),
    /// The copy button under assistant reply `item`.
    ReplyCopy(WinId, usize),
    /// The hide button under assistant reply `item` (M24, M25).
    ReplyHide(WinId, usize),
    /// Click on a hidden reply's 2 px line to open it (M25).
    ReplyUnhide(WinId, usize),
    /// The edit button under assistant reply `item` (M24, M26).
    ReplyEdit(WinId, usize),
    /// The edit mark toggle under an edited reply: flip between edit and original (M26).
    ReplyToggleOriginal(WinId, usize),
    /// Cancel or Save / Send of the message editor open in this window.
    EditEnd(WinId, clerse_theme::components::EditEnd),
    /// An arrow of counter `k` (outer first) beside the user's message `item`: show the version next
    /// to the shown one.
    Attempt(WinId, usize, usize, clerse_theme::components::AttemptsHit),
    /// Mouse down on the `n/N` of counter `k` beside the user's message `item`, at this screen
    /// point: a drag of a branch out of it may start (M21).
    VersionGrab(WinId, usize, usize, gpui::Point<gpui::Pixels>),
    /// Ctrl + mouse down on message or reply `item`, at this screen point: a drag of it out of
    /// the window may start (M22, M23).
    MessageGrab(WinId, usize, gpui::Point<gpui::Pixels>),
    /// The branch point chip in a branch's tab: go to the message it forks (M51).
    BranchPoint(WinId),
    /// A click on a tool line of message `item`.
    Tool(WinId, usize, ToolClick),
    /// Mouse down on a Viewer's tab at this screen point: a drag of the window starts. The count
    /// is the press's click count (a tiled card's double-click, released in place, fills its
    /// Views window).
    Grab(WinId, gpui::Point<gpui::Pixels>, usize),
    /// A Viewer's `-` (fold it to tab + base), or a click on its folded tab (restore).
    Minimise(WinId),
    /// A double click on a branch or Viewer window's title text: open its rename field.
    Rename(WinId),
    /// The Choose button of an empty image or file card: pick the file that fills it.
    Choose(WinId),
    /// The permission-mode pill in a chat or branch window's head: ask for the next mode.
    Mode(WinId, PillClick),
    /// A chat's x (close it: off the canvas) or a branch's bin (delete it). No confirm; `u`.
    Close(WinId),
    /// Own item `i` of a View's progress tab: tick or untick it.
    ProgressItem(WinId, usize),
    /// A step submitted in a View's progress tab input (`ThreadWindow::take_progress_step` has it).
    ProgressAdd(WinId),
    /// A left press on a hit zone of a chat, branch or View at this screen point: on a resize
    /// handle a resize starts, on a chat or branch's head a move (`canvas::drag::Hold`).
    Hold(
        WinId,
        clerse_theme::components::HitZone,
        gpui::Point<gpui::Pixels>,
    ),
    /// A left press on a chat's folder tab at this screen point: in its section the chat moves
    /// to the other end of the row (`canvas::drag`); elsewhere it is a press on its head.
    TabHold(WinId, gpui::Point<gpui::Pixels>),
    /// Double-click on a chat, branch or View's resize handle: back to the default size.
    ResetSize(WinId),
    /// The note editor of tab (id) changed its text (`ThreadWindow::note_text` has it).
    NoteEdited(WinId),
    /// The window (id) made the editor of a note tab it had not shown before.
    NoteMade(WinId),
    /// The note editor of tab (id) lost focus.
    NoteBlurred(WinId),
    /// An image tab's Replace button was clicked (active tab id).
    ReplaceImage(WinId),
    /// External files dropped onto a chat window (M60: they become chips) or onto an image or
    /// empty card (V20: the first one fills it).
    DropFiles(WinId, Vec<std::path::PathBuf>),
    /// Back button in the permission card's deny-reason box (M36).
    PermReplyBack(WinId),
    /// "Send and deny" button in the permission card's deny-reason box (M36).
    PermReplySend(WinId),
}

/// What a press on an agents or shells window's head, or a chip, landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SideHit {
    /// A chat's or branch's chip: its list opens or closes.
    List(crate::state::side_windows::SideKind),
    Tab(clerse_theme::components::TabRowHit),
    /// The dash: the shown tab goes back to the list, the last one folds the window.
    Dash,
    /// The x: every tab closes.
    Close,
    /// The arrow to the chat or branch it belongs to.
    Owner,
    /// The arrows: the camera shows this window whole.
    Fit,
    /// The shell whose tab shows is ended.
    Stop,
}

/// The "Add a step" input of a View's progress tab.
struct StepSlot {
    input: Entity<TextInput>,
    focus: gpui::FocusHandle,
    pending: Option<String>,
    _sub: gpui::Subscription,
}

/// Per-item display state for assistant replies (M25 hidden line, M26 display-only edit toggle).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplyMeta {
    pub hidden: bool,
    pub edited: bool,
    pub showing_original: bool,
}

/// What the composer does when a message is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SendMove {
    /// The chat was empty: it glides from the middle to the foot (M9, 420 ms).
    Glide,
    /// It gives 3 px and comes back (UX `sent`).
    Recoil,
}

pub struct ThreadWindow {
    /// Shared, replaced only when the scene's window actually changed (no clone per frame). Only
    /// the size of its rect counts: its place may be an old one.
    pub win: Rc<Win>,
    pub selected: bool,
    /// Message cursor (j/k), drawn as a light grey marker. Never orange (ADR 0004 D5).
    pub cursor: Option<usize>,
    /// The live text input, only on the window with the full composer.
    pub input: Option<Entity<NoteEditor>>,
    /// The rename field, only on the window being renamed (drawn in place of its title).
    pub rename: Option<Entity<TextInput>>,
    /// The user named it in its own tab: as a tile it shows the name, not its kind's word.
    pub named: bool,
    /// The description field, only on the window whose description is being written.
    about_edit: Option<Entity<crate::chat::note_editor::NoteEditor>>,
    /// The description row's focus (Enter on it edits), made when the window first has a row.
    about_focus: Option<gpui::FocusHandle>,
    /// The message being edited in place, only on its window: (item, editor, mode) (`actions`).
    msg_edit: Option<(
        usize,
        Entity<crate::chat::note_editor::NoteEditor>,
        clerse_theme::components::EditMode,
    )>,
    /// Which message or reply shows its hover action row.
    hover: actions::HoverHold,
    /// The message whose copy button shows its tick, and the tick's ticket.
    copied: Option<usize>,
    copied_seq: u64,
    /// This window's own entity, for the hover and copy timers its buttons start.
    me: Option<gpui::WeakEntity<ThreadWindow>>,
    /// Items a line leaves from without a margin icon (they get a probe).
    pub anchored: Vec<usize>,
    /// Other members of this window's stack, back to front (only their tabs show).
    pub stack_back: Vec<Rc<Win>>,
    /// Attachment targets currently hidden: their margin icons draw closed.
    pub closed: Vec<WinId>,
    /// In full screen (C12): the rect it is drawn at instead of its own (`Win::rect`).
    pub expanded: Option<crate::canvas::scene::Rect>,
    /// The miniature of what is pulled out of a chat, in the hand: the wheel is not its own.
    pub carried: bool,
    /// Tiled in its chat's section (`WinView::tile`).
    pub tile: bool,
    /// The canvas is in the focus stage (`WinView::staged`).
    pub staged: bool,
    /// Its opacity on the way into or out of the focus stage (`draw`).
    stage: clerse_theme::motion::Tween,
    /// How it last came onto the canvas or, a pinned file, unfolded: (folded, entry, when).
    pub(crate) entered: Option<(bool, clerse_theme::motion::Entry, f64)>,
    /// When a View card's body last came in again (`light`).
    swapped: Option<f64>,
    /// How strongly a chat's content shows on the way into its fold and back (`draw`).
    unfold: clerse_theme::motion::Tween,
    /// The window's height (design px) when it last stood open: its content keeps that while it
    /// fades into the fold.
    open_h: f32,
    /// Status line on the full composer's mode row (live mode): text, is-error.
    pub status: Option<(String, bool)>,
    /// UI-only composer state (model label, open popover); full composer only.
    pub composer_ui: Option<ComposerView>,
    /// The model and the effort picked for the next message, while the box is not the one in use.
    pub picked: Option<(String, String)>,
    /// Finished turns this UI clocked, by the item they are drawn under (live mode).
    pub turn_times: Vec<TurnTime>,
    /// Messages held while this window's turn runs (the tray on the full composer).
    pub queue: Vec<String>,
    on_event: EventHandler,
    pub scroll: ScrollHandle,
    /// The floating vertical and horizontal scrollbars beside the window (`bar`, C38).
    pill: bar::PillBar,
    pill_h: bar::PillBar,
    /// Whether the floating top-right plan pill dropdown is expanded (M41).
    pub(crate) plan_open: bool,
    anchors: Anchors,
    /// Streaming windows stick to the bottom until the user scrolls them.
    pub follow_tail: bool,
    /// What stands in the text box of a window without the editor: what was typed in it before
    /// another was selected, or the message of a new branch in the hand.
    pub(crate) draft: Option<SharedString>,
    /// While it follows its tail: a request that waits is shown from its start, even if its end is
    /// out of view then. What is asked has to be seen before it is answered. Until the user scrolls.
    card_first: bool,
    /// The newest line of output (its number) when the window last followed it.
    read_to: Option<u64>,
    /// The scale (screen px per design px) and the app window's height at this draw.
    laid_out_zoom: f32,
    /// Device pixels per px at this draw.
    scale_factor: f32,
    /// No zoom is under way in this frame.
    zoom_rests: bool,
    window_h: f32,
    /// What the thread's scroll list keeps between frames (`list`).
    list: RefCell<list::ThreadList>,
    /// The item the next draw scrolls to: the list's child it becomes is known only then.
    scroll_to: Cell<Option<usize>>,
    /// That scroll ended at the tail: the next draw follows it again.
    at_tail: Cell<bool>,
    /// The picture of an image card, once drawn.
    picture: Option<picture::Shown>,
    /// The editor of a note card, made on first sight (`note`).
    note: Option<note::NoteSlot>,
    /// The "Add a step" input of a progress or list card, made on first sight.
    step_input: Option<StepSlot>,
    /// Node id of each thread item (live; empty in fixtures), set by the workbench.
    pub nodes: Vec<Option<clerse_protocol::NodeId>>,
    /// The rows, each with its identity and content version: animations, hover and measured
    /// heights follow rows, not indices (folding tool lines shifts indices).
    rows: rows::RowList,
    /// Ids present at the first draw. Items not in it arrived while the window was open: they
    /// bump in once. Those it opened with stay still (opening a project must not animate every
    /// message).
    settled: Option<HashSet<RowId>>,
    /// External files currently dragged over this chat window (M60).
    pub(super) dropping: bool,
    /// When the empty chat took a cleared thread's place (`now`'s clock): its box glides to the
    /// middle and its question comes in from then on (`hold`).
    pub(super) cleared: Option<f64>,
    /// The body's bounds this frame, for where the box starts from.
    pub(super) body_at: Rc<Cell<Bounds<Pixels>>>,
    /// How long the lines of branches just cut from this window still take; set by the workbench
    /// each time it hands the window its thread.
    pub lines_left: std::time::Duration,
    /// When this branch was cut from its message (`now`'s clock).
    cut: Option<f64>,
    /// The `/` list as last drawn and when it stopped being wanted: it stays drawn while it
    /// folds away ([`SUGGEST_CLOSE_MS`](clerse_theme::tokens::SUGGEST_CLOSE_MS)).
    pub(super) suggest_ghost: Option<(crate::chat::slash::SuggestView, Option<std::time::Instant>)>,
    /// Nothing stands in the text box this frame, and nothing is attached.
    pub(super) box_empty: bool,
    /// `composer_ui` as drawn this frame (with a closing `/` list kept in).
    pub(super) composer_drawn: Option<ComposerView>,
    /// How the composer answers the last send, and how many there were.
    pub(super) sends: (u64, Option<SendMove>),
    /// A change the page plays out before showing it (`hold`), and how many there were.
    hold: Option<hold::Hold>,
    /// Set while `hold` is on: the window's own clicks that name an item index are dropped then
    /// (`hold::gate`), since the workbench already resolves them against the new thread.
    held: Rc<Cell<bool>>,
    hold_serial: u64,
    /// The tool lines last came back from their chip (serial, when): they grow in.
    unfolded: Option<(u64, std::time::Instant)>,
    /// Incremented when a queued message hands off at turn end (M70: 380 ms slide).
    pub queue_slide: u64,
    /// Of an agents or shells window: its row of tabs, which it shares with the windows of its
    /// other tabs.
    pub(crate) tab_row: ui::TabRowPlace,
    /// Inline deny-reason input open inside a Bash permission card (M36).
    pub perm_reply: Option<Entity<TextInput>>,
    /// The caret is in this window's text box: a card says that its keys wait for Esc.
    pub(crate) in_box: bool,
    /// Per-item reply metadata (hidden / edited / showing original) parallel to `items` (M25, M26).
    pub reply_meta: Vec<ReplyMeta>,
    /// Whether this root chat can show its close button (M7: only when 2+ are open).
    pub can_close_chat: bool,
    /// The tool line whose panel is open.
    pub(crate) lit_line: Option<usize>,
    /// Where the pictures of its sent messages are made and kept.
    pub(crate) pictures: Option<Entity<crate::chat::pictures::SentPictures>>,
    /// What the account of its next turn makes of the modes, for its pill. `None`: a scene without a
    /// daemon, whose window names only the CLI.
    pub modes: Option<crate::chat::mode::Modes>,
    /// A branch's chip tooltip ("Show the message this branch forks"): the chip shows when it is set (M51).
    pub branch_from: Option<String>,
    /// The message being pulled out of the window: drawn faint meanwhile.
    pub pulled: Option<usize>,
    /// Where each message and reply was drawn last (screen px), by item: what a miniature grows
    /// out of. Not `anchors`: those are emptied every frame, and a window drawn from its cache
    /// does not put them back.
    drawn_at: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    /// Where each request card was drawn when the window last was, by item: one scrolled away is not
    /// in it.
    cards_at: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    /// The message lit for a moment after a branch point jumped to it.
    pub flash: Option<usize>,
    /// It is the selected window, but the colour is at a Views window: its tab and send button
    /// are grey (UX `data-sel="view"`).
    pub muted: bool,
    /// Lit as a whole after a jump to it: (when, how long the page keeps its class).
    lit: Option<(f64, u64)>,
    /// Streamed replies shown at the page's pace (`chat::reveal`), and what of each shows this
    /// frame.
    reveals: crate::chat::reveal::Reveals<RowId>,
    revealed: HashMap<RowId, crate::chat::reveal::Shown>,
    /// The reveal's and the mark's clock.
    born: std::time::Instant,
    /// The mark at the thread's end (`chat::work`), and the clock's reading this frame.
    work: crate::chat::work::Work,
    now: f64,
}

impl WinEvent {
    /// The thread item this event names by its index, if any: such an index means the thread
    /// as drawn, so it is wrong while a held change still draws the old one (`hold`).
    pub fn item(&self) -> Option<usize> {
        use WinEvent as E;
        match self {
            E::Message(_, i)
            | E::Attachment(_, i, _)
            | E::Decide(_, i, ..)
            | E::Answer(_, i, _)
            | E::Copy(_, i)
            | E::Edit(_, i)
            | E::Retry(_, i)
            | E::Branch(_, i)
            | E::ReplyCopy(_, i)
            | E::ReplyHide(_, i)
            | E::ReplyUnhide(_, i)
            | E::ReplyEdit(_, i)
            | E::ReplyToggleOriginal(_, i)
            | E::Attempt(_, i, _, _)
            | E::VersionGrab(_, i, _, _)
            | E::MessageGrab(_, i, _)
            | E::Tool(_, i, _) => Some(*i),
            _ => None,
        }
    }
}

/// Where a window's clicks go (the workbench), with the window for focus changes.
pub type EventHandler = Rc<dyn Fn(WinEvent, &mut Window, &mut App)>;

impl ThreadWindow {
    /// Take the workbench's view of this window. Returns whether anything changed (the caller
    /// notifies only then). Clones the window only when it differs from the current one.
    pub fn apply(&mut self, v: WinView, selected: bool, cursor: Option<usize>) -> bool {
        let mut changed = false;
        changed |= self.show_win(v.win);
        let same_stack = self.stack_back.len() == v.stack_back.len()
            && self
                .stack_back
                .iter()
                .zip(&v.stack_back)
                .all(|(a, b)| **a == **b);
        if !same_stack {
            self.stack_back = v
                .stack_back
                .into_iter()
                .map(|w| Rc::new(w.clone()))
                .collect();
            changed = true;
        }
        if self.anchored != v.anchored {
            self.anchored = v.anchored;
            changed = true;
        }
        if self.closed != v.closed {
            self.closed = v.closed;
            changed = true;
        }
        if self.expanded != v.expanded {
            self.expanded = v.expanded;
            changed = true;
        }
        if self.staged != v.staged {
            self.staged = v.staged;
            changed = true;
        }
        if self.tile != v.tile {
            self.tile = v.tile;
            changed = true;
        }
        if (self.selected, self.cursor) != (selected, cursor) {
            (self.selected, self.cursor) = (selected, cursor);
            changed = true;
        }
        changed
    }
    /// What its kind has (`chat::pane`); `None`: a View card.
    pub(super) fn look(&self) -> Option<&'static Look> {
        Some(self.win.pane?.look())
    }

    /// The size the window is drawn at (canvas px): full-screen while expanded, else its own.
    pub fn rect(&self) -> crate::canvas::scene::Rect {
        self.expanded.unwrap_or(self.win.rect)
    }

    /// A click handler that sends `ev` to the workbench.
    fn emit_click(&self, ev: WinEvent) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| on(ev.clone(), w, cx)
    }
    /// A click handler without the event (the theme's pill) that sends `ev`.
    fn emit_ring(&self, ev: WinEvent) -> impl Fn(&mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |w, cx| on(ev.clone(), w, cx)
    }
    /// A mouse-down handler that sends `ev` and stops there (the canvas does not start a drag).
    fn emit_down(
        &self,
        ev: WinEvent,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| {
            cx.stop_propagation();
            on(ev.clone(), w, cx)
        }
    }
    /// The user has scrolled to offset `y`: near the end the window follows its tail from now on.
    pub(crate) fn user_scrolled(&mut self, y: gpui::Pixels) {
        let max = self.scroll.max_offset().height;
        self.follow_tail = near_end(y, max, self.follow_slack());
        self.card_first = false;
    }
    /// The item whose start the window keeps in view instead of its tail, see `card_first`.
    pub(crate) fn first_card(&self) -> Option<usize> {
        let Body::Thread { items, .. } = &self.win.body else {
            return None;
        };
        let shown = self.follow_tail && self.card_first;
        shown.then(|| items.iter().position(is_card)).flatten()
    }
    /// Scroll item `i` into view; the window stops following its tail, unless that is where the
    /// item is.
    pub fn scroll_to_item(&mut self, i: usize) {
        self.follow_tail = false;
        self.scroll_to.set(Some(i));
    }
    /// Create the "Add a step" input on first sight of a progress tab.
    pub(super) fn ensure_step_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.win.body, Body::Progress { .. }) || self.step_input.is_some() {
            return;
        }
        let input = cx.new(|cx| TextInput::new("Add a step", window, cx));
        let focus = input.read(cx).focus.clone();
        let on = self.on_event.clone();
        let win = self.win.id;
        let _sub = cx.subscribe_in(&input, window, move |t, _, ev: &Submitted, w, cx| {
            if ev.0.trim().is_empty() {
                return;
            }
            if let Some(s) = &mut t.step_input {
                s.pending = Some(ev.0.clone());
            }
            let on = on.clone();
            w.defer(cx, move |w, cx| on(WinEvent::ProgressAdd(win), w, cx));
        });
        self.step_input = Some(StepSlot {
            input,
            focus,
            pending: None,
            _sub,
        });
    }

    /// What stands in this window's "Add a step" line.
    pub fn step_typed(&self, cx: &gpui::App) -> Option<String> {
        let text = self.step_input.as_ref()?.input.read(cx).content.to_string();
        (!text.trim().is_empty()).then_some(text)
    }

    /// `text` stands there again. False: this window has no such line.
    pub fn step_again(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.ensure_step_input(window, cx);
        let typed = self.step_typed(cx);
        let Some(s) = &self.step_input else {
            return false;
        };
        let text = typed.map_or(text.to_string(), |typed| format!("{text} {typed}"));
        s.input.update(cx, |i, cx| {
            i.set_text(text);
            cx.notify();
        });
        true
    }

    /// Take the step just submitted in this window's progress tab input.
    pub fn take_progress_step(&mut self) -> Option<String> {
        self.step_input.as_mut()?.pending.take()
    }
}

impl ThreadWindow {
    pub fn new(win: Win, anchors: Anchors, on_event: EventHandler) -> Self {
        let follow_tail = streaming(&win.body) || win.scroll_end;
        let held = Rc::new(Cell::new(false));
        let on_event = hold::gate(on_event, held.clone());
        ThreadWindow {
            nodes: vec![],
            rows: Default::default(),
            settled: None,
            win: Rc::new(win),
            selected: false,
            cursor: None,
            input: None,
            rename: None,
            named: false,
            about_edit: None,
            about_focus: None,
            msg_edit: None,
            hover: Default::default(),
            copied: None,
            copied_seq: 0,
            me: None,
            anchored: vec![],
            stack_back: vec![],
            closed: vec![],
            pictures: None,
            expanded: None,
            carried: false,
            tile: false,
            staged: false,
            stage: clerse_theme::motion::Tween::at_rest(1.),
            entered: None,
            swapped: None,
            unfold: clerse_theme::motion::Tween::at_rest(1.),
            open_h: 0.,
            status: None,
            composer_ui: None,
            picked: None,
            turn_times: vec![],
            queue: vec![],
            on_event,
            scroll: ScrollHandle::new(),
            pill: Default::default(),
            pill_h: Default::default(),
            plan_open: false,
            anchors,
            follow_tail,
            draft: None,
            card_first: true,
            read_to: None,
            laid_out_zoom: 0.,
            scale_factor: 1.,
            zoom_rests: true,
            window_h: 0.,
            list: Default::default(),
            scroll_to: Cell::new(None),
            at_tail: Cell::new(false),
            picture: None,
            note: None,
            step_input: None,
            dropping: false,
            cleared: None,
            body_at: Default::default(),
            lines_left: Default::default(),
            cut: None,
            sends: (0, None),
            suggest_ghost: None,
            composer_drawn: None,
            box_empty: true,
            queue_slide: 0,
            hold: None,
            held,
            hold_serial: 0,
            unfolded: None,
            tab_row: Default::default(),
            perm_reply: None,
            in_box: false,
            reply_meta: vec![],
            can_close_chat: false,
            lit_line: None,
            modes: None,
            branch_from: None,
            pulled: None,
            drawn_at: Default::default(),
            cards_at: Default::default(),
            flash: None,
            muted: false,
            lit: None,
            reveals: Default::default(),
            revealed: HashMap::new(),
            born: clerse_theme::motion::now(),
            work: crate::chat::work::Work::Still,
            now: 0.,
        }
    }

    /// Records where item `i` is drawn; fills its parent.
    fn drawn_probe(&self, i: usize) -> impl IntoElement + use<> {
        Self::probe_into(&self.drawn_at, i)
    }

    fn card_probe(&self, i: usize) -> impl IntoElement + use<> {
        Self::probe_into(&self.cards_at, i)
    }

    /// The part of the request card at item `i` that shows (px, where the window was drawn), when that
    /// is all of it; of one with no room for that ([`shows_enough`]) half of what can.
    pub(crate) fn card_shows(&self, i: usize) -> Option<Bounds<Pixels>> {
        let card = *self.cards_at.borrow().get(&i)?;
        let body = self.scroll.bounds();
        let seen = card.intersect(&body);
        let [len, seen_len, room] =
            [card, seen, body].map(|b: Bounds<Pixels>| f32::from(b.size.height));
        shows_enough(seen_len, len, room, room * 0.1).then_some(seen)
    }

    /// What the keys do on card `p`.
    fn card_keys(&self, p: &crate::canvas::scene::PermissionCard) -> ui::CardKeys {
        match (p.active, self.in_box) {
            (false, _) => ui::CardKeys::Elsewhere,
            (true, true) => ui::CardKeys::InBox,
            (true, false) => ui::CardKeys::Work,
        }
    }

    fn probe_into(
        at: &Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
        i: usize,
    ) -> impl IntoElement + use<> {
        let at = at.clone();
        canvas(
            move |b, _, _| {
                at.borrow_mut().insert(i, b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The part of message or reply `i` that shows (screen px).
    pub(crate) fn message_bounds(&self, i: usize) -> Option<Bounds<Pixels>> {
        let b = *self.drawn_at.borrow().get(&i)?;
        let shown = b.intersect(&self.scroll.bounds());
        Some(if shown.size.height > gpui::px(0.) {
            shown
        } else {
            b
        })
    }

    /// Seconds on this window's clock (the reveal's and the mark's).
    fn clock(&self) -> f64 {
        clerse_theme::motion::since(self.born).as_secs_f64()
    }

    /// Step the reveal of this window's streamed replies to now; true while one is still coming
    /// in or fading (the window then wants the next frame). With motion off nothing is paced.
    pub(super) fn step_reveals(&mut self) -> bool {
        let Body::Thread { items, .. } = &self.win.body else {
            self.revealed.clear();
            return false;
        };
        if clerse_theme::motion::disabled() {
            self.revealed.clear();
            return false;
        }
        let now = self.clock();
        let replies: Vec<_> = (items.iter().zip(self.rows.ids()))
            .filter_map(|(it, k)| match it {
                Item::Assistant {
                    blocks, streaming, ..
                } if *streaming || self.reveals.paces(*k) => Some((*k, &blocks[..], *streaming)),
                _ => None,
            })
            .collect();
        self.revealed = self.reveals.step(&replies, now);
        self.reveals.moving()
    }

    /// Screen px per design px inside this window at its last draw (canvas zoom times the
    /// window's own scale, each rem quantised as drawn).
    /// The first message, out of view, was laid out `h` px tall.
    #[cfg(test)]
    pub(crate) fn first_row_is(&self, h: f32) {
        self.list.borrow_mut().first_row_is(h, self.rows.ids()[0]);
    }

    #[cfg(test)]
    pub(crate) fn drawn_scale(&self) -> f32 {
        crate::canvas::paint::quantize_rem(16. * self.laid_out_zoom) / 16.
    }

    /// Step the thread's mark to now: it works while this window's turn runs (or waits on the
    /// user) and comes back after. With motion off it stays still.
    pub(super) fn step_mark(&mut self) {
        use crate::chat::work::Work;
        self.now = self.clock();
        let marked = self.look().is_some_and(|l| l.rows == Rows::Messages);
        let busy = turn_runs(&self.win);
        self.work = if marked && !clerse_theme::motion::disabled() {
            self.work.step(busy, self.now)
        } else {
            Work::Still
        };
    }

    /// The mark at the thread's end (page: 30 px, brick and cream).
    pub(super) fn tail_mark(&self) -> gpui::AnyElement {
        let mark = clerse_theme::mark::mark(u(TAIL_MARK));
        if !self.work.moving() {
            return mark.into_any_element();
        }
        let (work, now) = (self.work, self.now);
        mark.moving(move |t| (work.pose(now + t), work.moves_at(now + t)))
            .into_any_element()
    }

    /// The empty thread's mark, idling (page: 46 px, `.cwin.empty .markbox`).
    pub(super) fn idle_mark(&self) -> gpui::AnyElement {
        let mark = clerse_theme::mark::mark(u(46.));
        if clerse_theme::motion::disabled() {
            return mark.into_any_element();
        }
        let now = self.now;
        mark.moving(move |t| (Some(clerse_theme::mark::idle_pose((now + t) as f32)), true))
            .into_any_element()
    }

    /// The message box is the roomy one while the chat has nothing in it (the new-chat card).
    pub(super) fn sync_new_chat_box(&self, cx: &mut Context<Self>) {
        let Some(input) = &self.input else {
            return;
        };
        let full = matches!(&self.win.body, Body::Thread { composer, .. }
            if matches!(composer, Composer::Full { .. }));
        let roomy = (full && asks_first(&self.win)).then(|| self.box_glide());
        input.update(cx, |e, cx| e.set_roomy(roomy, cx));
    }

    /// Keep the `/` list drawn for its closing fold: remember it while open, start the close
    /// clock when it goes, and let it go when the clock runs out. Returns the composer view to
    /// draw (the list marked closing while it folds away).
    pub(super) fn composer_view_drawn(&mut self, cx: &mut Context<Self>) -> Option<ComposerView> {
        let mut view = self.composer_ui.clone()?;
        let wait = std::time::Duration::from_millis(clerse_theme::tokens::SUGGEST_CLOSE_MS);
        if let Some(s) = view.suggest.clone() {
            self.suggest_ghost = Some((s, None));
        } else if clerse_theme::motion::disabled() {
            self.suggest_ghost = None;
        } else if let Some((s, since)) = self.suggest_ghost.as_mut() {
            let at = *since.get_or_insert_with(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    this.update(cx, |_, cx| cx.notify()).ok();
                })
                .detach();
                clerse_theme::motion::now()
            });
            if clerse_theme::motion::since(at) >= wait {
                self.suggest_ghost = None;
            } else {
                view.suggest = Some(s.clone());
                view.suggest_closing = true;
            }
        }
        Some(view)
    }

    /// `items` as this frame shows them: a reply being revealed holds only its text so far.
    pub(super) fn revealed_items<'a>(&self, items: &'a [Item]) -> std::borrow::Cow<'a, [Item]> {
        if self.revealed.is_empty() {
            return std::borrow::Cow::Borrowed(items);
        }
        let mut out = items.to_vec();
        for (it, k) in out.iter_mut().zip(self.rows.ids()) {
            if let (Item::Assistant { blocks, .. }, Some(s)) = (it, self.revealed.get(k)) {
                let taken = crate::chat::reveal::take_text(blocks, s.shown);
                *blocks = crate::canvas::scene::Blocks(std::sync::Arc::from(taken));
            }
        }
        std::borrow::Cow::Owned(out)
    }

    /// How reply `i`'s newest text fades in this frame, if it is being revealed.
    pub(super) fn fade_of(&self, i: usize) -> Option<ui::Fade> {
        Some(self.revealed.get(self.rows.ids().get(i)?)?.fade)
    }
}

/// Whether `b` is a thread with no messages yet.
fn is_empty_thread(b: &Body) -> bool {
    matches!(b, Body::Thread { items, .. } if items.is_empty())
}

/// Whether `w` shows the first-prompt screen.
fn asks_first(w: &Win) -> bool {
    is_empty_thread(&w.body) && w.pane.is_some_and(|k| k.look().asks_first)
}

/// Whether a scroll view (`offset` is 0 at the top and goes negative, `max` is the furthest it
/// can scroll) sits within `slack` of its end: only then does a streaming chat keep following.
fn near_end(offset: Pixels, max: Pixels, slack: Pixels) -> bool {
    offset <= -max + slack
}

/// A message was sent: one more of the user's than before. Its reply can come in the same update,
/// so it need not be the last item.
fn sent(old: &Body, new: &Body) -> bool {
    let own = |b: &Body| match b {
        Body::Thread { items, .. } => Some(
            (items.iter())
                .filter(|i| matches!(i, Item::User { .. }))
                .count(),
        ),
        _ => None,
    };
    own(old)
        .zip(own(new))
        .is_some_and(|(old, new)| new == old + 1)
}

/// Its turn runs or waits for the user, so it can be stopped. What waits for the question about the
/// folder's settings is not a turn yet.
pub(crate) fn turn_runs(win: &Win) -> bool {
    let asks = |b: &Body| matches!(b, Body::Thread { items, .. } if items.iter().any(|i| matches!(i, Item::Folder(..))));
    win.status.live() || win.status == TabStatus::Waiting && !asks(&win.body)
}

fn is_card(i: &Item) -> bool {
    matches!(
        i,
        Item::Permission(_) | Item::Question { .. } | Item::Folder(..)
    )
}

/// What the cards ask that wait for the user in the thread (they sit at its end).
fn asked(b: &Body) -> Vec<(&str, &str, &[String])> {
    let Body::Thread { items, .. } = b else {
        return vec![];
    };
    let texts = items.iter().filter_map(|i| match i {
        Item::Permission(p) => Some((&p.title[..], &p.command[..], &p.details[..])),
        Item::Question { question, .. } => Some((&question[..], "", &[][..])),
        Item::Folder(f, _) => Some((&f.question[..], "", &[][..])),
        _ => None,
    });
    texts.collect()
}

/// A reply in the thread is still being written (the mockup's Per-tool window starts mid-scroll
/// because of this: the view follows the tail like a terminal). Any piece of it, not only the
/// last item: while a tool runs after its first words, the tool row is last.
fn streaming(b: &Body) -> bool {
    match b {
        Body::Thread { items, .. } => items.iter().rev().any(|it| {
            matches!(
                it,
                Item::Assistant {
                    streaming: true,
                    ..
                }
            )
        }),
        Body::Summary { streaming, .. } => *streaming,
        _ => false,
    }
}

fn kind_icon(k: WinKind) -> Option<Icon> {
    match k {
        WinKind::Thread => None,
        WinKind::Diff => Some(Icon::Diff),
        WinKind::Terminal => Some(Icon::SquareTerminal),
        WinKind::File => Some(Icon::FolderTree),
        WinKind::Pdf => Some(Icon::File),
        WinKind::Note => Some(Icon::StickyNote),
    }
}

/// Chats have nothing before their title (their state is the pill after it); every other
/// window has its kind icon.
fn lead(w: &Win) -> TabLead {
    match kind_icon(w.kind) {
        Some(i) => TabLead::Icon(i),
        None => TabLead::Dot(DotState::None),
    }
}

/// The small word beside a tab title: a chat's status, any other window's meta.
fn tab_meta(w: &Win) -> Option<String> {
    if (!w.is_chat() && w.section.is_some() || w.meta.is_some())
        && matches!(w.status, TabStatus::Idle(_))
    {
        return w.meta.clone();
    }
    let word = w.status.word();
    if word.is_empty() {
        w.meta.clone()
    } else {
        Some(word.into())
    }
}

/// The pill that word is drawn in. An idle chat has none: its age is plain text.
fn pill(s: &TabStatus) -> Option<Pill> {
    match s {
        TabStatus::None | TabStatus::Idle(_) => None,
        TabStatus::Waiting => Some(Pill::Waiting),
        TabStatus::Failed => Some(Pill::Failed),
        TabStatus::Stopped => Some(Pill::Stopped),
        TabStatus::Thinking
        | TabStatus::Reading
        | TabStatus::Editing
        | TabStatus::Running
        | TabStatus::Writing
        | TabStatus::Compacting => Some(Pill::Live),
    }
}

fn attach_kind(k: WinKind) -> AttachKind {
    match k {
        WinKind::Diff => AttachKind::Diff,
        WinKind::Terminal => AttachKind::Terminal,
        _ => AttachKind::File,
    }
}

fn prose(size: f32, spans: &[Span], streaming: bool) -> ui::Prose {
    ui::prose(size).inlines(spans).caret(streaming)
}

fn diff_lines(v: &[crate::canvas::scene::DiffLine]) -> Vec<ui::DiffLine> {
    v.iter()
        .map(|l| ui::DiffLine {
            new_n: l.new_number,
            ..ui::diff_line(l.number, l.text.clone(), l.kind.into())
        })
        .collect()
}

/// Rough text lines of an item: the height guess of a message not laid out yet.
fn text_rows(it: &Item, chars_per_line: usize) -> usize {
    let rows = |t: &str| -> usize {
        let lines = t.lines();
        lines.map(|l| l.chars().count() / chars_per_line + 1).sum()
    };
    match it {
        Item::User { blocks, files, .. } => {
            let lines = blocks.iter().map(|b| match b {
                crate::markdown::Block::Paragraph(runs) => runs.iter().map(|r| rows(&r.text)).sum(),
                _ => 1,
            });
            lines.sum::<usize>().max(1) + usize::from(!files.is_empty())
        }
        Item::Assistant { blocks, .. } => text_len(blocks) / chars_per_line + 1,
        Item::Tool(_)
        | Item::ToolGroup(_)
        | Item::ToolsFolded(_)
        | Item::Plan(_)
        | Item::PlanNote { .. }
        | Item::Stopped(_)
        | Item::Quiet(_)
        | Item::Woken(_)
        | Item::NowOn(_)
        | Item::Compacted(_)
        | Item::ShellEnded { .. }
        | Item::ShellRights { .. }
        | Item::AgentRights { .. } => 1,
        Item::Failed { why, .. } => rows(why),
        Item::Permission(_) => 4,
        Item::Question { options, .. } => options.len() + 2,
        Item::Folder(f, _) => {
            f.parts
                .iter()
                .map(|p| 1 + p.texts.iter().map(|t| rows(t)).sum::<usize>())
                .sum::<usize>()
                + 6
        }
        Item::Output { line, .. } => line.chars().count() / chars_per_line + 1,
    }
}

/// Space between two thread items (`big`: main-thread type).
fn item_gap(big: bool) -> f32 {
    // UX page `.cwin-msgs { gap: 20px }`.
    if big { 20. } else { 12. }
}

mod about;
mod actions;
mod bar;
mod blocks;
mod body;
mod card;
mod draw;
mod heights;
mod hold;
mod list;
mod message;
mod note;
mod picture;
mod rows;
mod side;
use rows::RowId;

pub use about::{ABOUT_CONTEXT, about_field};
pub use actions::{HoverHold, HoverPart, message_field};
pub use draw::PillClick;

#[cfg(test)]
mod tests;
