use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use clerse_theme::{
    Icon,
    components::{self as ui, ComposerHit, DotState, FullComposer, Pill, PillClick, TabLead},
    tokens::*,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, Entity, IntoElement, MouseButton,
    Pixels, Render, ScrollHandle, SharedString, Window, canvas, div, point, prelude::*, px,
};

use crate::app::ui_state::ComposerView;
use crate::canvas::paint::{ZoomScope, scale_of};
use crate::canvas::scene::{Body, Composer, Item, TabStatus, Want, Win, WinId, WinKind};
use crate::canvas::select::{OptionRole, WinView, option_role};
use crate::chat::input::{Submitted, TextInput};
use crate::chat::items::*;
use crate::chat::live::TurnTime;
use crate::chat::note_editor::{NoteEditor, chat_box};
use crate::chat::pane::{Arrows, Look, Rows, WindowKind};
use crate::markdown::text_len;

const READ_MAX: f32 = 680.;
const READ_PAD: f32 = 30.;
const FULL_SIDE: f32 = 0.1;

const TAIL_MARK: f32 = 30.;
const TAIL_MARK_BELOW: f32 = 26.;

#[derive(Debug, Clone, Copy, PartialEq)]
struct ReadingColumn {
    side: f32,
    column: f32,
}

fn reading_column(w: f32, full: bool) -> ReadingColumn {
    let side = if full {
        w * FULL_SIDE
    } else {
        (w - READ_MAX) / 2.
    };
    let side = side.max(READ_PAD);
    ReadingColumn {
        side,
        column: (w - 2. * side).max(40.),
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

pub(crate) fn shows_enough(seen: f32, len: f32, room: f32, spare: f32) -> bool {
    let need = match len + spare <= room {
        true => len - 1.,
        false => len.min(room) / 2.,
    };
    seen > 0. && seen >= need
}

#[derive(Clone, Debug, PartialEq)]
pub enum WinEvent {
    Select(WinId),
    Press(MouseButton, gpui::Point<gpui::Pixels>, gpui::Modifiers),
    Type(WinId),
    Row(WinId, RowId, RowHit),
    Park(WinId),
    Focus(WinId),
    AboutEdit(WinId),
    AboutHand(WinId),
    Side(WinId, SideHit),
    Remote(WinId),
    RemoteEnd(WinId),
    Expand(WinId),
    Composer(ComposerHit),
    Repos(WinId, ui::FolderHit),
    Copies(WinId, ui::CopiesHit),
    Decide(WinId, String, &'static str),
    AskMore(WinId, String),
    Folder(
        WinId,
        crate::state::AskedFolder,
        Option<clerse_protocol::FolderChoice>,
    ),
    EditEnd(WinId, clerse_theme::components::EditEnd),
    BranchPoint(WinId),
    Grab(WinId, gpui::Point<gpui::Pixels>, usize),
    Minimise(WinId),
    Rename(WinId),
    Choose(WinId),
    Mode(WinId, PillClick),
    Waits(clerse_protocol::NodeId, ui::WaitsHit),
    Later(WinId, ui::LaterHit),
    Close(WinId),
    ProgressItem(WinId, usize),
    ProgressAdd(WinId),
    Hold(
        WinId,
        clerse_theme::components::HitZone,
        gpui::Point<gpui::Pixels>,
    ),
    TabHold(WinId, gpui::Point<gpui::Pixels>),
    ResetSize(WinId),
    NoteEdited(WinId),
    NoteMade(WinId),
    NoteBlurred(WinId),
    TurnNote(WinId),
    ReplaceImage(WinId),
    FigureBtw(WinId),
    AddCopy(WinId),
    DropFiles(WinId, Vec<std::path::PathBuf>),
    PermReplyBack(WinId),
    PermReplySend(WinId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowHit {
    Press,
    Answer(usize),
    Copy,
    Edit,
    Retry,
    Branch,
    ReplyCopy,
    ReplyHide,
    ReplyUnhide,
    ReplyEdit,
    ReplyToggleOriginal,
    Attempt(usize, clerse_theme::components::AttemptsHit),
    VersionGrab(usize, gpui::Point<gpui::Pixels>),
    Grab(gpui::Point<gpui::Pixels>),
    Figure(crate::figures::FigureGrab),
    Formula(ui::BrokenFormula),
    Tool(ToolClick),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SideHit {
    List(crate::state::side_windows::SideKind),
    Tab(clerse_theme::components::TabRowHit),
    Dash,
    Close,
    Owner,
    Fit,
    Stop(crate::state::side_windows::SideId),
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
    pub sent: Option<crate::app::later::LocalTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SendMove {
    Glide,
    Recoil,
}

pub struct ThreadWindow {
    pub win: Rc<Win>,
    pub selected: bool,
    pub cursor: Option<usize>,
    pub input: Option<Entity<NoteEditor>>,
    pub rename: Option<Entity<TextInput>>,
    pub named: bool,
    about_edit: Option<Entity<crate::chat::note_editor::NoteEditor>>,
    about_focus: Option<gpui::FocusHandle>,
    msg_edit: Option<(
        usize,
        Entity<crate::chat::note_editor::NoteEditor>,
        clerse_theme::components::EditMode,
    )>,
    hover: actions::HoverHold,
    copied: Option<RowId>,
    copied_seq: u64,
    me: Option<gpui::WeakEntity<ThreadWindow>>,
    pub expanded: Option<crate::canvas::scene::Rect>,
    pub carried: bool,
    pub tile: bool,
    pub staged: bool,
    stage: clerse_theme::motion::Tween,
    pub(crate) entered: Option<(bool, clerse_theme::motion::Entry, f64)>,
    swapped: Option<f64>,
    unfold: clerse_theme::motion::Tween,
    open_h: f32,
    pub status: Option<(String, clerse_theme::components::Tone)>,
    pub composer_ui: Option<ComposerView>,
    pub turn_times: Vec<TurnTime>,
    pub queue: Vec<String>,
    pub queue_stays: bool,
    tray: waits::Tray,
    missed: later::Missed,
    pub(crate) talk: talk::Talk,
    pub(crate) senders: HashMap<clerse_protocol::NodeId, crate::canvas::scene::Sender>,
    pub(crate) on_event: EventHandler,
    pub scroll: ScrollHandle,
    stops: ui::Stops,
    file_lit: Option<f64>,
    new_changes: Option<f64>,
    bars: bar::Bars,
    pub(crate) plan_open: bool,
    pub follow_tail: bool,
    pub(crate) draft: Option<SharedString>,
    pub(crate) box_scroll: ScrollHandle,
    card_first: bool,
    read_to: Option<u64>,
    laid_out_zoom: f32,
    scale_factor: f32,
    zoom_rests: bool,
    window_h: f32,
    list: RefCell<list::ThreadList>,
    scroll_to: Cell<Option<usize>>,
    at_tail: Cell<bool>,
    keeps_place: bool,
    picture: Option<picture::Shown>,
    file: Option<live_file::LiveFile>,
    note: Option<note::NoteSlot>,
    step_input: Option<StepSlot>,
    pub nodes: Vec<Option<clerse_protocol::NodeId>>,
    pub lasting: Vec<Option<clerse_protocol::NodeId>>,
    rows: rows::RowList,
    settled: Option<HashSet<RowId>>,
    pub(super) dropping: bool,
    pub(super) cleared: Option<f64>,
    pub(super) body_at: Rc<Cell<Bounds<Pixels>>>,
    pub lines_left: std::time::Duration,
    cut: Option<f64>,
    pub(super) suggest_ghost: Option<(crate::chat::slash::SuggestView, Option<std::time::Instant>)>,
    pub(super) box_empty: bool,
    pub(super) composer_drawn: Option<ComposerView>,
    pub(super) sends: (u64, Option<SendMove>),
    hold: Option<hold::Hold>,
    hold_serial: u64,
    unfolded: Option<(u64, std::time::Instant)>,
    pub queue_slide: u64,
    pub(crate) tab_row: ui::TabRowPlace,
    pub perm_reply: Option<Entity<TextInput>>,
    commands: RefCell<HashMap<(String, usize), ui::PermCommand>>,
    pub(crate) in_box: bool,
    pub reply_meta: Vec<ReplyMeta>,
    pub can_close_chat: bool,
    pub(crate) lit_line: Option<usize>,
    pub(crate) pictures: Option<Entity<crate::chat::pictures::SentPictures>>,
    pub(crate) sent_texts: HashMap<RowId, crate::chat::pictures::SentTexts>,
    pub modes: Option<crate::chat::mode::Modes>,
    pub branch_from: Option<String>,
    pub pulled: Option<usize>,
    drawn_at: Rc<RefCell<HashMap<RowId, Bounds<Pixels>>>>,
    cards_at: Rc<RefCell<HashMap<RowId, Bounds<Pixels>>>>,
    covered: RefCell<Vec<cover::Cover>>,
    pub flash: Option<usize>,
    pub muted: bool,
    lit: Option<(f64, u64)>,
    reveals: crate::chat::reveal::Reveals<RowId>,
    revealed: HashMap<RowId, crate::chat::reveal::Shown>,
    born: std::time::Instant,
    work: crate::chat::work::Work,
    idle: Rc<std::cell::Cell<clerse_theme::mark::Idle>>,
    now: f64,
    pub(crate) figures: crate::figures::Shared,
    pub draws_figures: bool,
    formula_clicks: RefCell<HashMap<RowId, ui::OnFormula>>,
    pub(crate) behind_hub: bool,
    pub(crate) drawn_files: crate::viewer::docked::DrawnFiles,
    pub(crate) far_line: crate::state::far_files::FarLine,
}

pub type EventHandler = Rc<dyn Fn(WinEvent, &mut Window, &mut App)>;

impl ThreadWindow {
    pub fn apply(&mut self, v: WinView, selected: bool, cursor: Option<usize>) -> bool {
        let mut changed = false;
        changed |= self.show_win(v.win);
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
    pub(super) fn look(&self) -> Option<&'static Look> {
        Some(self.win.pane?.look())
    }

    pub fn rect(&self) -> crate::canvas::scene::Rect {
        self.expanded.unwrap_or(self.win.rect)
    }

    pub(super) fn gives_figures(&self) {
        let (id, on) = (self.win.id, &self.on_event);
        let gives = self.look().is_some_and(|l| l.gives_messages);
        let on_grab = gives.then(|| {
            let on = on.clone();
            Rc::new(move |row, grab, w: &mut Window, cx: &mut App| {
                on(WinEvent::Row(id, row, RowHit::Press), w, cx);
                on(WinEvent::Row(id, row, RowHit::Figure(grab)), w, cx);
            }) as crate::figures::OnGrab
        });
        self.figures.borrow_mut().set_on_grab(on_grab);
    }

    fn emit_click(&self, ev: WinEvent) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| on(ev.clone(), w, cx)
    }
    fn emit_ring(&self, ev: WinEvent) -> impl Fn(&mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |w, cx| on(ev.clone(), w, cx)
    }
    fn emit_down(
        &self,
        ev: WinEvent,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| {
            cx.stop_propagation();
            on(ev.clone(), w, cx);
        }
    }
    pub(crate) fn user_scrolled(&mut self, up: bool) {
        let (y, max) = (self.scroll.offset().y, self.scroll.max_offset().y);
        let slack = if up { px(0.) } else { self.follow_slack() };
        self.follow_tail = near_end(y, max, slack);
        self.card_first = false;
        self.reads_up(up);
    }
    pub(crate) fn keep_place(&mut self) {
        self.follow_tail = false;
        self.card_first = false;
        self.keeps_place = true;
    }
    pub(super) fn follow_if_at_end(&mut self) {
        let (y, max) = (self.scroll.offset().y, self.scroll.max_offset().y);
        self.follow_tail = near_end(y, max, px(0.));
    }
    pub(crate) fn first_card(&self) -> Option<usize> {
        let Body::Thread { items, .. } = &self.win.body else {
            return None;
        };
        let shown = self.follow_tail && self.card_first;
        shown.then(|| items.iter().position(is_card)).flatten()
    }
    pub fn scroll_to_item(&mut self, i: usize) {
        self.show_in_talk(i);
        self.follow_tail = false;
        self.scroll_to.set(Some(i));
    }
    pub(crate) fn show_card(&mut self, i: usize) {
        self.leave_place();
        self.follow_tail = false;
        self.scroll_to.set(Some(i));
    }
    pub(crate) fn show_one_of(&mut self, rows: Vec<usize>) {
        if self.in_views() {
            self.show_if_drawn(rows);
        } else if let Some(i) = rows.first() {
            self.scroll_to_item(*i);
        }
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
    pub fn new(win: Win, on_event: EventHandler) -> Self {
        let follow_tail = streaming(&win.body) || win.scroll_end;
        let scroll = ScrollHandle::new();
        ThreadWindow {
            nodes: vec![],
            lasting: vec![],
            figures: Default::default(),
            draws_figures: true,
            formula_clicks: Default::default(),
            behind_hub: false,
            drawn_files: Default::default(),
            far_line: Default::default(),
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
            pictures: None,
            sent_texts: HashMap::new(),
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
            turn_times: vec![],
            queue: vec![],
            queue_stays: false,
            tray: Default::default(),
            missed: Default::default(),
            talk: Default::default(),
            senders: Default::default(),
            on_event,
            stops: ui::Stops::new(&scroll),
            file_lit: None,
            new_changes: None,
            scroll,
            bars: Default::default(),
            plan_open: false,
            follow_tail,
            draft: None,
            box_scroll: ScrollHandle::new(),
            card_first: true,
            read_to: None,
            laid_out_zoom: 0.,
            scale_factor: 1.,
            zoom_rests: true,
            window_h: 0.,
            list: Default::default(),
            scroll_to: Cell::new(None),
            at_tail: Cell::new(false),
            keeps_place: false,
            picture: None,
            file: None,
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
            commands: Default::default(),
            in_box: false,
            reply_meta: vec![],
            can_close_chat: false,
            lit_line: None,
            modes: None,
            branch_from: None,
            pulled: None,
            drawn_at: Default::default(),
            cards_at: Default::default(),
            covered: Default::default(),
            flash: None,
            muted: false,
            lit: None,
            reveals: Default::default(),
            revealed: HashMap::new(),
            born: clerse_theme::motion::now(),
            work: crate::chat::work::Work::Still,
            idle: Default::default(),
            now: 0.,
        }
    }

    fn drawn_probe(&self, i: usize) -> impl IntoElement + use<> {
        Self::probe_into(&self.drawn_at, self.row(i))
    }

    fn card_probe(&self, i: usize) -> impl IntoElement + use<> {
        Self::probe_into(&self.cards_at, self.row(i))
    }

    pub(crate) fn card_shows(&self, row: RowId) -> Option<Bounds<Pixels>> {
        let card = *self.cards_at.borrow().get(&row)?;
        let body = self.in_sight(row);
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

    pub(crate) fn message_bounds(&self, row: RowId) -> Option<Bounds<Pixels>> {
        self.drawn_at.borrow().get(&row).copied()
    }

    fn clock(&self) -> f64 {
        clerse_theme::motion::since(self.born).as_secs_f64()
    }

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
    pub(crate) fn card_in_list(&self, i: usize) -> Option<(f32, f32)> {
        let card = *self.cards_at.borrow().get(&self.row(i))?;
        let top = f32::from(card.top() - self.scroll.bounds().top());
        Some((top, card.size.height.into()))
    }

    #[cfg(test)]
    pub(crate) fn first_row_is(&self, h: f32) {
        self.list.borrow_mut().first_row_is(h, self.rows.ids()[0]);
    }

    #[cfg(test)]
    pub(crate) fn formula_handlers(&self) -> Vec<(RowId, ui::OnFormula)> {
        let clicks = self.formula_clicks.borrow();
        clicks.iter().map(|(k, on)| (*k, on.clone())).collect()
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

    pub(crate) fn shown_agent(&self) -> clerse_theme::components::AgentLook {
        let picked = self.modes.filter(|_| self.win.unsent);
        picked.map_or_else(|| self.win.agent(), |m| crate::derive::agent_look(m.driver))
    }

    pub(super) fn tail_mark(&self) -> gpui::AnyElement {
        let mark = clerse_theme::mark::mark(u(TAIL_MARK)).of(self.shown_agent());
        if !self.work.moving() {
            return mark.into_any_element();
        }
        let (work, now) = (self.work, self.now);
        mark.moving(move |t| (work.pose(now + t), work.moves_at(now + t)))
            .into_any_element()
    }

    pub(super) fn idle_mark(&self) -> gpui::AnyElement {
        let mark = clerse_theme::mark::mark(u(46.)).of(self.shown_agent());
        if clerse_theme::motion::disabled() {
            return mark.into_any_element();
        }
        mark.idling(self.idle.clone()).into_any_element()
    }

    pub(super) fn sync_editors(&self, cx: &mut Context<Self>) {
        let agent = self.shown_agent();
        let msg_edit = self.msg_edit.as_ref().map(|(_, editor, _)| editor);
        let editors = self.input.iter().chain(msg_edit).chain(&self.about_edit);
        for editor in editors {
            editor.update(cx, |e, cx| e.follow_agent(agent, cx));
        }
        if let Some(reply) = &self.perm_reply {
            let caret = agent.grey(PERM_CARET);
            reply.update(cx, |i, cx| i.set_caret_colour(caret, cx));
        }
        let Some(input) = &self.input else {
            return;
        };
        let full = matches!(&self.win.body, Body::Thread { composer, .. }
            if matches!(composer, Composer::Full { .. }));
        let roomy = self.roomy(full);
        input.update(cx, |e, cx| e.stand_in(&self.box_scroll, roomy, cx));
    }

    pub(super) fn roomy(&self, full: bool) -> Option<f32> {
        (full && asks_first(&self.win)).then(|| self.box_glide())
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

fn near_end(offset: Pixels, max: Pixels, slack: Pixels) -> bool {
    offset <= -max + slack
}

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

pub(crate) fn turn_runs(win: &Win) -> bool {
    let asks = |b: &Body| matches!(b, Body::Thread { items, .. } if items.iter().any(|i| matches!(i, Item::Folder { .. })));
    let runs_beside_a_card = || win.turn_time.is_some() || !asks(&win.body);
    win.status.live() || win.status == TabStatus::Waiting && runs_beside_a_card()
}

fn is_card(i: &Item) -> bool {
    matches!(
        i,
        Item::Permission(_) | Item::Question { .. } | Item::Folder { .. }
    )
}

fn asked(b: &Body) -> Vec<(&str, &str, Option<&ui::PermOpening>, &[String])> {
    let Body::Thread { items, .. } = b else {
        return vec![];
    };
    let texts = items.iter().filter_map(|i| match i {
        Item::Permission(p) => Some((
            &p.title[..],
            &p.command[..],
            p.opening.as_ref(),
            &p.details[..],
        )),
        Item::Question { question, .. } => Some((&question[..], "", None, &[][..])),
        Item::Folder { card: f, .. } => Some((&f.question[..], &f.path[..], None, &[][..])),
        _ => None,
    });
    texts.collect()
}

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
        WinKind::Figure => Some(Icon::Image),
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
        Item::Tool(r) => {
            let open = r.command.as_ref().and_then(|c| c.open.as_ref());
            1 + open.map_or(0, |open| open.lines.len())
        }
        Item::ToolGroup(_)
        | Item::Changed(_)
        | Item::SameFile(_)
        | Item::ToolsFolded(_)
        | Item::Plan(_)
        | Item::PlanNote { .. }
        | Item::Stopped(_)
        | Item::Quiet(_)
        | Item::Woken(_)
        | Item::Note(_)
        | Item::Silent { .. }
        | Item::NowOn(_)
        | Item::Repos { .. }
        | Item::Compacted(_)
        | Item::ShellEnded { .. }
        | Item::ShellRights { .. }
        | Item::AgentRights { .. } => 1,
        Item::Failed { why, .. } => rows(why),
        Item::Permission(_) => 4,
        Item::Question { options, .. } => options.len() + 2,
        Item::Folder { card: f, .. } => {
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
mod copy_card;
mod cover;
mod draw;
mod heights;
mod hold;
mod in_sight;
mod later;
mod list;
mod live_file;
mod message;
mod note;
mod page_rows;
mod picture;
mod rows;
mod side;
mod talk;
mod waits;
pub(crate) use rows::row_ids;
pub use rows::{RowId, RowKind};

pub use crate::chat::agents::AgentTalk;
pub use about::{ABOUT_CONTEXT, about_field};
pub use actions::{HoverPart, message_field};
pub use later::Later;
pub(crate) use talk::KeptTalk;
pub use waits::{Waits, WaitsFrom};

#[cfg(test)]
mod formula_tests;
#[cfg(test)]
mod tests;
