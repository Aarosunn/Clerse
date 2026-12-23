//! One canvas window: an entity per scene window (keyed by `WinId` in the workbench), so its scroll
//! state survives scene changes.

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
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, Entity, IntoElement, MouseButton,
    Pixels, Render, ScrollHandle, SharedString, Window, canvas, div, point, prelude::*, px,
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
    /// A message that a branch leaves from.
    Msg(WinId, usize),
    /// (window, item, attachment index)
    Icon(WinId, usize, usize),
    /// The visible scroll area of a window: the clamp rect.
    Body(WinId),
}

/// Cleared by the workbench each render.
pub type Anchors = Rc<RefCell<HashMap<Anchor, Bounds<Pixels>>>>;

const READ_MAX: f32 = 680.;
const READ_PAD: f32 = 30.;
const FULL_SIDE: f32 = 0.1;
const ICON_LANE: f32 = 59.;

const TAIL_MARK: f32 = 30.;
const TAIL_MARK_BELOW: f32 = 26.;

/// The list's left and right padding and the text column between them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReadingColumn {
    left: f32,
    column: f32,
    right: f32,
}

/// `w`: the body's width inside its border; `full`: full screen.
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

fn full_composer_width(w: f32) -> f32 {
    (w - 32.).min(w * (1. - 2. * FULL_SIDE) + 32.)
}

fn composer_width(w: f32) -> f32 {
    (w - 32.).min(COMPOSER_MAX)
}

fn empty_composer_width(w: f32) -> f32 {
    (w - 56.).min(EMPTY_COMPOSER_MAX)
}

const COMPOSER_MAX: f32 = 712.;
const EMPTY_COMPOSER_MAX: f32 = 540.;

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

/// Enough for a key to answer it: `seen` px of its `len`, in `room` px. All of it; where that and
/// the `spare` round it have no room, half of what can show.
pub(crate) fn shows_enough(seen: f32, len: f32, room: f32, spare: f32) -> bool {
    let need = match len + spare <= room {
        true => len - 1.,
        false => len.min(room) / 2.,
    };
    seen > 0. && seen >= need
}

/// What the mouse asks of the workbench: what a key does (`app::bind_keys`), on an explicit window.
#[derive(Clone, Debug, PartialEq)]
pub enum WinEvent {
    /// Mouse down anywhere on the window.
    Select(WinId),
    /// Mouse down in this window's box, on none of its controls: select it and type there.
    Type(WinId),
    /// Mouse down on message `item`: the message cursor goes there.
    /// What was done on a row of this window's thread, as it was drawn. The thread can be another by the
    /// time the workbench hears of it, so the row goes by its id.
    Row(WinId, RowId, RowHit),
    /// Fold / unfold.
    Park(WinId),
    /// Focus stage.
    Focus(WinId),
    AboutEdit(WinId),
    /// "Let Claude write it".
    AboutHand(WinId),
    Side(WinId, SideHit),
    /// Full screen, or back from it.
    Expand(WinId),
    /// Margin attachment icon `k` of message `item`.
    Composer(ComposerHit),
    /// An option of a request's card: the request, whatever stands there by now, and the decision
    /// key.
    /// An option of this request's card, and the decision key (y / a / n / d).
    Decide(WinId, String, &'static str),
    /// Show all of the change on this request's card.
    AskMore(WinId, String),
    /// What the folder brings along for that CLI; `None`: "Not now".
    Folder(
        WinId,
        clerse_protocol::Driver,
        Option<clerse_protocol::FolderChoice>,
    ),
    /// Answer `k` of the question message `item` shows.
    EditEnd(WinId, clerse_theme::components::EditEnd),
    /// An arrow of counter `k` (outer first) beside the user's message `item`.
    /// Mouse down on counter `k`: a drag of a branch out of it may start.
    /// Ctrl + mouse down: a drag of the message or reply out of the window may start.
    /// Go to the message it forks.
    BranchPoint(WinId),
    /// Mouse down on a Viewer's tab at this screen point, with the press's click count.
    Grab(WinId, gpui::Point<gpui::Pixels>, usize),
    Minimise(WinId),
    Rename(WinId),
    Choose(WinId),
    Mode(WinId, PillClick),
    /// A chat goes off the canvas, a branch is deleted. No confirm; `u`.
    Close(WinId),
    ProgressItem(WinId, usize),
    /// `ThreadWindow::take_progress_step` has the step.
    ProgressAdd(WinId),
    /// A left press on a hit zone at this screen point: on a resize handle a resize starts, on a
    /// chat or branch's head a move (`canvas::drag::Hold`).
    Hold(
        WinId,
        clerse_theme::components::HitZone,
        gpui::Point<gpui::Pixels>,
    ),
    /// In its section the chat moves to the other end of the row (`canvas::drag`); elsewhere it is
    /// a press on its head.
    TabHold(WinId, gpui::Point<gpui::Pixels>),
    ResetSize(WinId),
    /// `ThreadWindow::note_text` has the text.
    NoteEdited(WinId),
    /// The window made the editor of a note it had not shown before.
    NoteMade(WinId),
    NoteBlurred(WinId),
    ReplaceImage(WinId),
    DropFiles(WinId, Vec<std::path::PathBuf>),
    PermReplyBack(WinId),
    PermReplySend(WinId),
}

/// What was done on a row of a thread.
#[derive(Clone, Debug, PartialEq)]
pub enum RowHit {
    /// Mouse down on it: the message cursor goes there (j / k).
    Press,
    /// Its margin attachment icon `k`: that one tool's View.
    Attachment(usize),
    /// Answer `k` of the question it shows: the chat's next message.
    Answer(usize),
    /// The copy button under the user's message.
    Copy,
    /// The edit button under the user's message: the bubble becomes an editor whose Save sends a
    /// `turn.resend` with the new text (it takes the message's place, ADR 0024).
    Edit,
    /// The retry button under the user's message: `turn.resend` of it, unchanged.
    Retry,
    /// The branch button under the user's message: a new branch window beside it.
    Branch,
    /// The copy button under a reply.
    ReplyCopy,
    /// The hide button under a reply (M24, M25).
    ReplyHide,
    /// Click on a hidden reply's 2 px line to open it (M25).
    ReplyUnhide,
    /// The edit button under a reply (M24, M26).
    ReplyEdit,
    /// The edit mark toggle under an edited reply: flip between edit and original (M26).
    ReplyToggleOriginal,
    /// An arrow of counter `k` (outer first) beside the user's message: show the version next to the
    /// shown one.
    Attempt(usize, clerse_theme::components::AttemptsHit),
    /// Mouse down on the `n/N` of counter `k` beside the user's message, at this screen point: a drag of
    /// a branch out of it may start (M21).
    VersionGrab(usize, gpui::Point<gpui::Pixels>),
    /// Ctrl + mouse down on a message or reply, at this screen point: a drag of it out of the window may
    /// start (M22, M23).
    Grab(gpui::Point<gpui::Pixels>),
    /// A click on a tool line.
    Tool(ToolClick),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SideHit {
    /// Its list opens or closes.
    List(crate::state::side_windows::SideKind),
    Tab(clerse_theme::components::TabRowHit),
    /// The shown tab goes back to the list, the last one folds the window.
    Dash,
    Close,
    /// Go to the chat or branch it belongs to.
    Owner,
    /// The camera shows this window whole.
    Fit,
    Stop,
}

struct StepSlot {
    input: Entity<TextInput>,
    focus: gpui::FocusHandle,
    pending: Option<String>,
    _sub: gpui::Subscription,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplyMeta {
    pub hidden: bool,
    pub edited: bool,
    pub showing_original: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SendMove {
    Glide,
    Recoil,
}

pub struct ThreadWindow {
    /// Replaced only when the scene's window changed. Only the size of its rect counts: its place
    /// may be an old one.
    pub win: Rc<Win>,
    pub selected: bool,
    /// Message cursor (j / k). Never orange (ADR 0004 D5).
    pub cursor: Option<usize>,
    /// Only on the window with the full composer.
    pub input: Option<Entity<NoteEditor>>,
    pub rename: Option<Entity<TextInput>>,
    /// The user named it in its own tab: as a tile it shows the name, not its kind's word.
    pub named: bool,
    about_edit: Option<Entity<crate::chat::note_editor::NoteEditor>>,
    about_focus: Option<gpui::FocusHandle>,
    /// (item, editor, mode)
    msg_edit: Option<(
        usize,
        Entity<crate::chat::note_editor::NoteEditor>,
        clerse_theme::components::EditMode,
    )>,
    hover: actions::HoverHold,
    copied: Option<RowId>,
    copied_seq: u64,
    me: Option<gpui::WeakEntity<ThreadWindow>>,
    pub anchored: Vec<usize>,
    /// Other members of this window's stack, back to front (only their tabs show).
    pub stack_back: Vec<Rc<Win>>,
    /// Attachment targets currently hidden: their margin icons draw closed.
    pub closed: Vec<WinId>,
    /// In full screen: the rect it is drawn at instead of its own (`Win::rect`).
    pub expanded: Option<crate::canvas::scene::Rect>,
    /// The miniature of what is pulled out of a chat, in the hand: the wheel is not its own.
    pub carried: bool,
    pub tile: bool,
    pub staged: bool,
    stage: clerse_theme::motion::Tween,
    /// How it last came onto the canvas or, a pinned file, unfolded: (folded, entry, when).
    pub(crate) entered: Option<(bool, clerse_theme::motion::Entry, f64)>,
    swapped: Option<f64>,
    unfold: clerse_theme::motion::Tween,
    /// The window's height (design px) when it last stood open: its content keeps that while it
    /// fades into the fold.
    open_h: f32,
    /// Text, is-error.
    pub status: Option<(String, bool)>,
    pub composer_ui: Option<ComposerView>,
    /// The model and the effort picked for the next message, while the box is not the one in use.
    pub picked: Option<(String, String)>,
    /// Finished turns, by the item they are drawn under.
    pub turn_times: Vec<TurnTime>,
    pub queue: Vec<String>,
    on_event: EventHandler,
    pub scroll: ScrollHandle,
    pill: bar::PillBar,
    pill_h: bar::PillBar,
    pub(crate) plan_open: bool,
    anchors: Anchors,
    pub follow_tail: bool,
    /// What stands in the text box of a window without the editor.
    pub(crate) draft: Option<SharedString>,
    /// A request that waits is shown from its start, even if its end is out of view then: what is
    /// asked has to be seen before it is answered. Until the user scrolls.
    card_first: bool,
    /// The newest line of output (its number) when the window last followed it.
    read_to: Option<u64>,
    /// Screen px per design px at this draw.
    laid_out_zoom: f32,
    /// Device pixels per px at this draw.
    scale_factor: f32,
    /// No zoom is under way in this frame.
    zoom_rests: bool,
    window_h: f32,
    list: RefCell<list::ThreadList>,
    /// The item the next draw scrolls to: the list's child it becomes is known only then.
    scroll_to: Cell<Option<usize>>,
    /// That scroll ended at the tail: the next draw follows it again.
    at_tail: Cell<bool>,
    picture: Option<picture::Shown>,
    note: Option<note::NoteSlot>,
    step_input: Option<StepSlot>,
    /// Set by the workbench; empty in fixtures.
    pub nodes: Vec<Option<clerse_protocol::NodeId>>,
    rows: rows::RowList,
    /// Ids present at the first draw. Items not in it arrived while the window was open: they bump
    /// in once.
    settled: Option<HashSet<RowId>>,
    pub(super) dropping: bool,
    /// When the empty chat took a cleared thread's place (`now`'s clock).
    pub(super) cleared: Option<f64>,
    /// The body's bounds this frame.
    pub(super) body_at: Rc<Cell<Bounds<Pixels>>>,
    /// How long the lines of branches just cut from this window still take.
    pub lines_left: std::time::Duration,
    /// When this branch was cut from its message (`now`'s clock).
    cut: Option<f64>,
    /// The `/` list as last drawn and when it stopped being wanted: it stays drawn while it folds
    /// away.
    pub(super) suggest_ghost: Option<(crate::chat::slash::SuggestView, Option<std::time::Instant>)>,
    pub(super) box_empty: bool,
    pub(super) composer_drawn: Option<ComposerView>,
    /// How the composer answers the last send, and how many there were.
    pub(super) sends: (u64, Option<SendMove>),
    /// A change that plays out before it shows, and how many there were.
    hold: Option<hold::Hold>,
    /// Set while `hold` is on (`hold::gate`).
    hold_serial: u64,
    /// When the tool lines last came back (serial, when): they grow in.
    unfolded: Option<(u64, std::time::Instant)>,
    pub queue_slide: u64,
    /// Of an agents or shells window: its row of tabs, which it shares with the windows of its
    /// other tabs.
    pub(crate) tab_row: ui::TabRowPlace,
    pub perm_reply: Option<Entity<TextInput>>,
    /// The caret is in this window's text box: a card says that its keys wait for Esc.
    pub(crate) in_box: bool,
    /// Parallel to `items`.
    pub reply_meta: Vec<ReplyMeta>,
    pub can_close_chat: bool,
    pub(crate) lit_line: Option<usize>,
    pub(crate) pictures: Option<Entity<crate::chat::pictures::SentPictures>>,
    /// `None`: a scene without a daemon, whose window names only the CLI.
    pub modes: Option<crate::chat::mode::Modes>,
    /// A branch's chip tooltip: the chip shows when it is set.
    pub branch_from: Option<String>,
    pub pulled: Option<usize>,
    /// Where each message and reply was drawn last (screen px), by item. Not `anchors`: those are
    /// emptied every frame, and a window drawn from its cache does not put them back.
    drawn_at: Rc<RefCell<HashMap<RowId, Bounds<Pixels>>>>,
    /// As `drawn_at`, for request cards: one scrolled away is not in it.
    cards_at: Rc<RefCell<HashMap<RowId, Bounds<Pixels>>>>,
    pub flash: Option<usize>,
    /// It is the selected window, but the colour is at a Views window.
    pub muted: bool,
    /// Lit after a jump to it: (when, for how many ms).
    lit: Option<(f64, u64)>,
    reveals: crate::chat::reveal::Reveals<RowId>,
    revealed: HashMap<RowId, crate::chat::reveal::Shown>,
    /// The clock of `reveals` and `work`.
    born: std::time::Instant,
    work: crate::chat::work::Work,
    now: f64,
    /// The item this event names by its index: wrong while a held change still draws the old thread
    /// (`hold`).
}

pub type EventHandler = Rc<dyn Fn(WinEvent, &mut Window, &mut App)>;

impl ThreadWindow {
    /// Returns whether anything changed: the caller notifies only then.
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
    /// `None`: a View card.
    pub(super) fn look(&self) -> Option<&'static Look> {
        Some(self.win.pane?.look())
    }

    pub fn rect(&self) -> crate::canvas::scene::Rect {
        self.expanded.unwrap_or(self.win.rect)
    }

    fn emit_click(&self, ev: WinEvent) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| on(ev.clone(), w, cx)
    }
    fn emit_ring(&self, ev: WinEvent) -> impl Fn(&mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |w, cx| on(ev.clone(), w, cx)
    }
    /// Stops there: the canvas does not start a drag.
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
    /// Near the end the window follows its tail from now on.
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
    /// The window stops following its tail, unless that is where the item is.
    pub fn scroll_to_item(&mut self, i: usize) {
        self.follow_tail = false;
        self.scroll_to.set(Some(i));
    }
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

    pub fn step_typed(&self, cx: &gpui::App) -> Option<String> {
        let text = self.step_input.as_ref()?.input.read(cx).content.to_string();
        (!text.trim().is_empty()).then_some(text)
    }

    /// False: this window has no such line.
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

    pub fn take_progress_step(&mut self) -> Option<String> {
        self.step_input.as_mut()?.pending.take()
    }
}

impl ThreadWindow {
    pub fn new(win: Win, anchors: Anchors, on_event: EventHandler) -> Self {
        let follow_tail = streaming(&win.body) || win.scroll_end;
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

    fn drawn_probe(&self, i: usize) -> impl IntoElement + use<> {
        Self::probe_into(&self.drawn_at, self.row(i))
    }

    fn card_probe(&self, i: usize) -> impl IntoElement + use<> {
        Self::probe_into(&self.cards_at, self.row(i))
    }

    /// The part of the request card at item `i` that shows, when that is enough of it
    /// ([`shows_enough`]).
    /// The part of the request card in row `row` that shows (px, where the window was drawn), when that
    pub(crate) fn card_shows(&self, row: RowId) -> Option<Bounds<Pixels>> {
        let card = *self.cards_at.borrow().get(&row)?;
        let body = self.scroll.bounds();
        let seen = card.intersect(&body);
        let [len, seen_len, room] =
            [card, seen, body].map(|b: Bounds<Pixels>| f32::from(b.size.height));
        shows_enough(seen_len, len, room, room * 0.1).then_some(seen)
    }

    fn card_keys(&self, p: &crate::canvas::scene::PermissionCard) -> ui::CardKeys {
        match (p.active, self.in_box) {
            (false, _) => ui::CardKeys::Elsewhere,
            (true, true) => ui::CardKeys::InBox,
            (true, false) => ui::CardKeys::Work,
        }
    }

    /// Row `i` as it is drawn, for the events of what is on it.
    fn row(&self, i: usize) -> RowId {
        self.rows.ids()[i]
    }

    fn probe_into(
        at: &Rc<RefCell<HashMap<RowId, Bounds<Pixels>>>>,
        row: RowId,
    ) -> impl IntoElement + use<> {
        let at = at.clone();
        canvas(
            move |b, _, _| {
                at.borrow_mut().insert(row, b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The part of message or reply `row` that shows (screen px).
    pub(crate) fn message_bounds(&self, row: RowId) -> Option<Bounds<Pixels>> {
        let b = *self.drawn_at.borrow().get(&row)?;
        let shown = b.intersect(&self.scroll.bounds());
        Some(if shown.size.height > gpui::px(0.) {
            shown
        } else {
            b
        })
    }

    fn clock(&self) -> f64 {
        clerse_theme::motion::since(self.born).as_secs_f64()
    }

    /// True while one is still coming in or fading: the window then wants the next frame.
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
                } if *streaming || self.reveals.paces(*k) => Some((*k, blocks, *streaming)),
                _ => None,
            })
            .collect();
        self.revealed = self.reveals.step(&replies, now);
        self.reveals.moving()
    }

    #[cfg(test)]
    pub(crate) fn first_row_is(&self, h: f32) {
        self.list.borrow_mut().first_row_is(h, self.rows.ids()[0]);
    }

    #[cfg(test)]
    pub(crate) fn drawn_scale(&self) -> f32 {
        crate::canvas::paint::quantize_rem(16. * self.laid_out_zoom) / 16.
    }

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

    pub(super) fn tail_mark(&self) -> gpui::AnyElement {
        let mark = clerse_theme::mark::mark(u(TAIL_MARK));
        if !self.work.moving() {
            return mark.into_any_element();
        }
        let (work, now) = (self.work, self.now);
        mark.moving(move |t| (work.pose(now + t), work.moves_at(now + t)))
            .into_any_element()
    }

    pub(super) fn idle_mark(&self) -> gpui::AnyElement {
        let mark = clerse_theme::mark::mark(u(46.));
        if clerse_theme::motion::disabled() {
            return mark.into_any_element();
        }
        let now = self.now;
        mark.moving(move |t| (Some(clerse_theme::mark::idle_pose((now + t) as f32)), true))
            .into_any_element()
    }

    pub(super) fn sync_new_chat_box(&self, cx: &mut Context<Self>) {
        let Some(input) = &self.input else {
            return;
        };
        let full = matches!(&self.win.body, Body::Thread { composer, .. }
            if matches!(composer, Composer::Full { .. }));
        let roomy = (full && asks_first(&self.win)).then(|| self.box_glide());
        input.update(cx, |e, cx| e.set_roomy(roomy, cx));
    }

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

    pub(super) fn revealed_items<'a>(&self, items: &'a [Item]) -> std::borrow::Cow<'a, [Item]> {
        if self.revealed.is_empty() {
            return std::borrow::Cow::Borrowed(items);
        }
        let mut out = items.to_vec();
        for (it, k) in out.iter_mut().zip(self.rows.ids()) {
            if let (Item::Assistant { blocks, .. }, Some(s)) = (it, self.revealed.get(k)) {
                *blocks = crate::chat::reveal::take_text(blocks, s.shown);
            }
        }
        std::borrow::Cow::Owned(out)
    }

    pub(super) fn fade_of(&self, i: usize) -> Option<ui::Fade> {
        Some(self.revealed.get(self.rows.ids().get(i)?)?.fade)
    }
}

fn is_empty_thread(b: &Body) -> bool {
    matches!(b, Body::Thread { items, .. } if items.is_empty())
}

fn asks_first(w: &Win) -> bool {
    is_empty_thread(&w.body) && w.pane.is_some_and(|k| k.look().asks_first)
}

/// `offset` is 0 at the top and goes negative, `max` is the furthest it can scroll.
fn near_end(offset: Pixels, max: Pixels, slack: Pixels) -> bool {
    offset <= -max + slack
}

/// One more of the user's messages than before: its reply can come in the same update, so it need
/// not be the last item.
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

/// Its turn can be stopped. What waits for the question about the folder's settings is not a turn
/// yet.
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

/// Any piece of a reply, not only the last item: while a tool runs after its first words, the tool
/// row is last.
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

fn lead(w: &Win) -> TabLead {
    match kind_icon(w.kind) {
        Some(i) => TabLead::Icon(i),
        None => TabLead::Dot(DotState::None),
    }
}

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

fn item_gap(big: bool) -> f32 {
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
pub use rows::RowId;
pub(crate) use rows::row_ids;

pub use about::{ABOUT_CONTEXT, about_field};
pub use actions::{HoverHold, HoverPart, message_field};
pub use draw::PillClick;

#[cfg(test)]
mod tests;
