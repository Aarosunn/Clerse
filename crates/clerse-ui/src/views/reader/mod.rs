//! The Reader view (reading-1, reading-2): the main thread as one readable column inside the
//! clay frame, side columns on the canvas surface that scroll on their own, no lines.
//!
//! One entity. Side items line up with their message: each message records its screen top in
//! prepaint (a probe, as on the canvas); the columns place their entries with `reader::place`
//! from those tops. Columns are laid out before the thread is prepainted, so they use the tops
//! of the previous frame and ask for one more frame when a top moved (it converges in one).

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use clerse_theme::{
    Icon,
    components::{self as ui, ButtonKind, ComposerHit, FullComposer, StackTab, TabLead},
    shapes::{self, FadeEdge},
    tokens::*,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, Entity, FocusHandle, Focusable,
    IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, Pixels, Render, ScrollHandle,
    SharedString, Window, actions, canvas, div, point, prelude::*, px,
};

use super::canvas::size_f;
use super::chrome;
use super::fit;
use super::input::{Submitted, TextInput};
use super::items::{dot_state, full_composer};
use super::window::{EventHandler, ThreadWindow, WinEvent};
use super::{OpenAttachMenu, OpenContextPanel, OpenModelPicker, POPOVER, TogglePlanMode};
use crate::reader::{self, *};
use crate::scene::{Composer, Dot, Item, Rect, WinId};
use crate::select::{OptionRole, option_role};
use crate::ui_state::{Controls, Menu, UiAction, popover_key};

actions!(
    reader,
    [NextMessage, PrevMessage, Compose, Back, ToggleSide, Widen]
);

/// Key context of the Reader root.
pub const CONTEXT: &str = "Reader";

/// Reader keys (SPEC §7.3). Letters live in "Reader && !TextInput" so typing in the composer
/// never moves the cursor. The input's own keys (enter, backspace, arrows) come from
/// `views::bind_keys`.
pub fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding;
    let r = Some("Reader && !TextInput");
    cx.bind_keys([
        KeyBinding::new("j", NextMessage, r),
        KeyBinding::new("k", PrevMessage, r),
        KeyBinding::new("enter", Compose, r),
        KeyBinding::new("i", Compose, r),
        KeyBinding::new("o", ToggleSide, r),
        KeyBinding::new("e", Widen, r),
        KeyBinding::new("escape", Back, Some(CONTEXT)),
    ]);
}

/// Title tab: top 74; 57 high plus the fill's cover over the body's top border = 58 (reading-1).
const TAB_TOP: f32 = 74.;
const TAB_H: f32 = 57.;
const BODY_TOP: f32 = reader::THREAD_TOP;
/// Message column: 21 px in from the pane, 80 narrower than it (reading-1 467..1007 in 446..1066).
const COL_INSET: f32 = 21.;
const COL_LESS: f32 = 80.;
/// A folded item that `o` opens has no body in the fixture: this tall.
const OPENED_EMPTY_H: f32 = 160.;

/// Which side column.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    Left,
    Right,
}

/// Identity of a side item across frames: column, title (live: its `SideItem::id`), anchor id:
/// the anchor message's node id, or `-(index + 1)` when it has none (fixtures). Indices shift
/// when tool lines fold; node ids do not.
type ItemKey = (Side, String, Option<i64>);

/// A press on a side item's tab: a drag once it moves 5 px (V010 §8), else a click.
struct Drag {
    key: ItemKey,
    /// Pointer y at the press and the item's column top then (content px).
    y0: f32,
    top0: f32,
    /// Pointer y now.
    y: f32,
    moved: bool,
    /// Pressed on its tab: it can be dragged (a branch is clicked anywhere, dragged by its tab).
    grip: bool,
    /// The item is this branch window: a click reads it.
    branch: Option<WinId>,
}

/// Where a side item was laid out this frame (for the selection line).
#[derive(Clone, Copy)]
struct Placed {
    /// Screen rect, before clipping to its column.
    rect: Rect,
    col: Rect,
    side: Side,
    anchor: Option<usize>,
    kind: SideKind,
    linked: bool,
}

pub struct ReaderView {
    pub scene: ReaderScene,
    focus: FocusHandle,
    pub input: Entity<TextInput>,
    pub thread_scroll: ScrollHandle,
    pub left_scroll: ScrollHandle,
    pub right_scroll: ScrollHandle,
    /// Message cursor (j/k), a light grey marker; never orange (ADR 0004 D5).
    pub cursor: Option<usize>,
    /// Right column wide (reading-2) or narrow (reading-1); `e` switches.
    pub wide: bool,
    /// Side items whose open/folded state `o` flipped from the scene's.
    flipped: HashSet<ItemKey>,
    /// Screen top of each message, written by the probes in prepaint.
    tops: Rc<RefCell<Vec<Option<f32>>>>,
    /// Live: rail and composer clicks go to the workbench. Fixture: None (the view handles its
    /// own composer; the rail does nothing).
    pub on_event: Option<ReaderHandler>,
    /// UI-only composer state. Live: the workbench's copy, pushed on every change.
    pub controls: Controls,
    /// Live: finished turns this UI clocked, by the item they are drawn under.
    pub turn_times: Vec<super::live::TurnTime>,
    /// Messages held while this thread's turn runs (the tray on the full composer).
    pub queue: Vec<String>,
    /// The input had the focus when the open popover opened (fixture mode).
    refocus_input: bool,
    /// Live: the daemon socket is down (rail).
    offline: bool,
    /// Live: the message to show (its node, and whether it is a request card), set by the
    /// workbench before `set_live`; `shown` is the one last scrolled to. `win`: the thread shown.
    pub target: Option<(u64, bool)>,
    shown: Option<(u64, bool)>,
    win: Option<u64>,
    /// View and branch windows in the columns: the canvas's own window element.
    wins: HashMap<WinId, Entity<ThreadWindow>>,
    /// Column tops the user dragged items to (content px), and the one just dropped.
    man_y: RefCell<HashMap<ItemKey, f32>>,
    last_drop: RefCell<Option<ItemKey>>,
    /// The selected side item: a line runs from it to its reply.
    pub sel: Option<ItemKey>,
    drag: Option<Drag>,
    placed: RefCell<HashMap<ItemKey, Placed>>,
    /// Screen bounds of the thread's visible message list (its probe).
    list_box: Rc<RefCell<Option<Bounds<Pixels>>>>,
}

/// A click the live workbench acts on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReaderEvent {
    /// A rail button, or the thread's Canvas control (`Rail(Canvas)`).
    Rail(ui::RailAction),
    Composer(ComposerHit),
    /// A composer chord (ctrl-m / u / g / l): the workbench owns the controls that are sent.
    Ui(UiAction),
    /// The copy button under the user's message `item` of thread `win`.
    Copy(u64, usize),
    /// The edit button under the user's message `item` of thread `win` (resend as a new turn).
    Edit(u64, usize),
    /// A click on a tool line of message `item` of thread `win`.
    Tool(u64, usize, super::items::ToolClick),
    /// A View window in a column (its tabs, minimise, close, link, progress items).
    Win(WinEvent),
    /// A click on a branch window: read its turns in the centre.
    ReadBranch(WinId),
    /// The "from turn N" header: back to the parent (as Esc).
    Back,
    /// A row of the collection panel: open that View.
    OpenView(clerse_protocol::ViewId),
    /// The pinned button or the panel's x: open / close the collection panel (as `a`).
    TogglePins,
    /// The panel's Tile button.
    Tile,
}

pub type ReaderHandler = Rc<dyn Fn(ReaderEvent, &mut Window, &mut App)>;

impl ReaderView {
    pub fn new(scene: ReaderScene, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = match &scene.thread.composer {
            Composer::Full { placeholder, .. } | Composer::Compact { placeholder } => {
                placeholder.clone()
            }
        };
        let input = cx.new(|cx| TextInput::new(&placeholder, window, cx));
        // Fixture mode drops a submitted reply; live mode shares the workbench's input.
        cx.subscribe(&input, |_, _, _: &Submitted, _| {}).detach();
        let focus = cx.focus_handle();
        window.focus(&focus);
        // The right column offers "narrow" while it is wide (`e`).
        let wide = scene
            .right
            .hint
            .as_ref()
            .is_some_and(|h| h.label == "narrow");
        Self::with_input(scene, input, focus, wide)
    }

    /// Live mode: drawn inside the workbench, which keeps the focus and the keys and owns
    /// `input` (the canvas composer's: drafts and sending stay in one place).
    pub fn live(scene: ReaderScene, input: Entity<TextInput>, cx: &mut Context<Self>) -> Self {
        Self::with_input(scene, input, cx.focus_handle(), false)
    }

    fn with_input(
        scene: ReaderScene,
        input: Entity<TextInput>,
        focus: FocusHandle,
        wide: bool,
    ) -> Self {
        let n = scene.thread.items.len();
        ReaderView {
            wide,
            scene,
            focus,
            input,
            thread_scroll: ScrollHandle::new(),
            left_scroll: ScrollHandle::new(),
            right_scroll: ScrollHandle::new(),
            cursor: None,
            flipped: HashSet::new(),
            tops: Rc::new(RefCell::new(vec![None; n])),
            on_event: None,
            controls: Controls::default(),
            turn_times: vec![],
            queue: vec![],
            refocus_input: false,
            offline: false,
            shown: None,
            target: None,
            win: None,
            wins: HashMap::new(),
            man_y: RefCell::default(),
            last_drop: RefCell::default(),
            sel: None,
            drag: None,
            placed: RefCell::default(),
            list_box: Rc::default(),
        }
    }

    /// Live: a freshly derived scene. `cursor` = the selected message; the view scrolls to the
    /// request card when one appears, else to the cursor when it moves.
    pub fn set_live(
        &mut self,
        scene: ReaderScene,
        win: u64,
        cursor: Option<usize>,
        card: Option<usize>,
        offline: bool,
    ) {
        if self.win != Some(win) {
            // Another thread: its own measurements, folds and scroll.
            self.win = Some(win);
            self.tops.borrow_mut().clear();
            self.flipped.clear();
            self.shown = None;
            self.sel = None;
            self.drag = None;
        }
        self.tops
            .borrow_mut()
            .resize(scene.thread.items.len(), None);
        self.scene = scene;
        self.cursor = cursor;
        self.offline = offline;
        // Scroll when the message to show changes, not when its index does (folding tool
        // lines shifts indices under a cursor that has not moved).
        if self.target != self.shown {
            self.shown = self.target;
            if let Some(i) = card.or(cursor) {
                self.thread_scroll.scroll_to_item(i);
            }
        }
    }

    fn move_cursor(&mut self, d: i32, cx: &mut Context<Self>) {
        let n = self.scene.thread.items.len();
        if n == 0 {
            return;
        }
        let i = match self.cursor {
            None if d > 0 => 0,
            None => n - 1,
            Some(c) => (c as i32 + d).clamp(0, n as i32 - 1) as usize,
        };
        self.cursor = Some(i);
        self.thread_scroll.scroll_to_item(i);
        cx.notify();
    }

    /// `o`: flip the open state of the cursor message's first unstacked side item.
    pub fn toggle_side(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.cursor else { return };
        let key = [
            (Side::Left, &self.scene.left),
            (Side::Right, &self.scene.right),
        ]
        .into_iter()
        .find_map(|(side, col)| {
            col.groups
                .iter()
                .flat_map(|g| &g.items)
                .find(|i| i.stack.is_none() && i.anchor == Some(c))
                .map(|it| self.item_key(side, it))
        });
        if let Some(key) = key {
            self.flip(key, cx);
        }
    }

    /// Fold or unfold one side item (`o` on its message, or a click on its tab / `–`).
    fn flip(&mut self, key: ItemKey, cx: &mut Context<Self>) {
        if !self.flipped.remove(&key) {
            self.flipped.insert(key);
        }
        cx.notify();
    }

    /// Fixture mode's own popover state change (live mode goes through the workbench).
    fn ui(&mut self, a: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        // Live: the workbench's controls are the ones a send reads; a local copy would only
        // change the pill (review-4 #2). It pushes the result back into `controls`.
        if let Some(h) = self.on_event.clone() {
            // Deferred: the workbench updates this view, which is being updated now.
            window.defer(cx, move |w, cx| h(ReaderEvent::Ui(a), w, cx));
            return;
        }
        let was_open = self.controls.open.is_some();
        if !was_open {
            self.refocus_input = self.input.read(cx).focus.is_focused(window);
        }
        self.controls.apply(a);
        let open = self.controls.open.is_some();
        if open && !was_open {
            window.focus(&self.focus);
        } else if !open && was_open && self.refocus_input {
            window.focus(&self.input.read(cx).focus.clone());
        }
        cx.notify();
    }

    /// The composer's thread and the scene's model label.
    fn composer_model(&self) -> Option<(u64, String)> {
        match &self.scene.thread.composer {
            Composer::Full { model, .. } => Some((self.win.unwrap_or(0), model.clone())),
            Composer::Compact { .. } => None,
        }
    }

    /// ctrl-l: the permission pill, ask <-> plan.
    fn toggle_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((win, _)) = self.composer_model() {
            self.ui(UiAction::ToggleMode(win), window, cx);
        }
    }

    fn open_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let Some((win, model)) = self.composer_model() else {
            return;
        };
        let a = match m {
            Menu::Model => self.controls.toggle_model(win, &model),
            Menu::Attach | Menu::Context => UiAction::Toggle(m, win, 0),
        };
        self.ui(a, window, cx);
    }

    /// Fixture mode: a composer click (send is Enter: the fixture drops the text).
    fn composer_hit(&mut self, h: ComposerHit, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            h,
            ComposerHit::Stop | ComposerHit::QueueEdit | ComposerHit::QueueClear
        ) {
            return; // fixtures run no turn
        }
        let Some(h) = super::items::hit(h) else {
            self.input.update(cx, |i, cx| i.submit_now(cx));
            return;
        };
        if let Some((win, model)) = self.composer_model() {
            let a = self.controls.hit(h, win, &model);
            self.ui(a, window, cx);
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.controls.open.is_none() || self.on_event.is_some() {
            return;
        }
        cx.stop_propagation();
        match super::live::key_name(&e.keystroke).as_deref() {
            Some("ctrl-m") => self.open_menu(Menu::Model, window, cx),
            Some("ctrl-u") => self.open_menu(Menu::Attach, window, cx),
            Some("ctrl-g") => self.open_menu(Menu::Context, window, cx),
            Some(k) => {
                if let Some(a) = popover_key(k) {
                    self.ui(a, window, cx);
                }
            }
            None => {}
        }
    }

    fn anchor_id(&self, anchor: Option<usize>) -> Option<i64> {
        anchor.map(|a| {
            self.scene
                .thread
                .items
                .get(a)
                .and_then(|i| i.node)
                .unwrap_or(-(a as i64) - 1)
        })
    }

    fn item_key(&self, side: Side, it: &SideItem) -> ItemKey {
        let name = it.id.clone().unwrap_or_else(|| it.title.clone());
        (side, name, self.anchor_id(it.anchor))
    }

    /// Create, update or drop the canvas windows the columns show (View and branch windows at
    /// the column's item width). Their clicks go to the workbench as canvas clicks would, minus
    /// what read mode does itself: drags (the column's), maximise and park; branch windows are
    /// only a picture (a click reads the branch).
    fn sync_windows(&mut self, g: ReaderFit, cx: &mut Context<Self>) {
        let mut seen = HashSet::new();
        for (side, col) in [(g.left, &self.scene.left), (g.right, &self.scene.right)] {
            let Some(side) = side else { continue };
            let iw = item_x_w(side).1;
            for it in col.groups.iter().flat_map(|g| &g.items) {
                let SideBody::Window(w) = &it.body else {
                    continue;
                };
                let mut w = (**w).clone();
                w.rect = Rect {
                    x: 0.,
                    y: 0.,
                    w: iw,
                    h: it.rect.h,
                };
                w.scale = 1.;
                seen.insert(w.id);
                let view = crate::viewer::view_of_win(w.id).is_some();
                let on = self.on_event.clone();
                let handler: EventHandler = Rc::new(move |ev, win, cx| {
                    let fwd = match ev {
                        WinEvent::Grab(..)
                        | WinEvent::TabGrab(..)
                        | WinEvent::Focus(_)
                        | WinEvent::Park(_)
                        | WinEvent::Rename(_) => None,
                        e => view.then_some(e),
                    };
                    if let (Some(on), Some(e)) = (&on, fwd) {
                        on(ReaderEvent::Win(e), win, cx);
                    }
                });
                let entity = self
                    .wins
                    .entry(w.id)
                    .or_insert_with(|| {
                        let anchors = Rc::default();
                        cx.new(|_| ThreadWindow::new(w.clone(), anchors, handler))
                    })
                    .clone();
                let v = crate::select::WinView {
                    win: &w,
                    anchored: vec![],
                    stack_back: vec![],
                    closed: vec![],
                };
                entity.update(cx, |t, cx| {
                    if t.apply(v, false, None) {
                        cx.notify();
                    }
                });
            }
        }
        self.wins.retain(|id, _| seen.contains(id));
    }

    fn is_open(&self, side: Side, it: &SideItem) -> bool {
        it.open != self.flipped.contains(&self.item_key(side, it))
    }

    fn height(&self, side: Side, e: &Entry) -> f32 {
        match e {
            Entry::Item(it) => match (it.open, self.is_open(side, it)) {
                (_, false) => FOLDED_H,
                (false, true) => OPENED_EMPTY_H,
                (true, true) => it.rect.h,
            },
            _ => e.height(),
        }
    }

    /// Margin icon lit: the scene's state, flipped when `o` flipped an item of that kind there.
    fn icon_open(&self, msg: usize, m: &MarginIcon) -> bool {
        let id = self.anchor_id(Some(msg));
        let flipped = self.flipped.iter().any(|(s, t, a)| {
            *a == id
                && self
                    .col(*s)
                    .groups
                    .iter()
                    .flat_map(|g| &g.items)
                    .any(|i| i.kind == m.kind && &i.title == t && i.anchor == Some(msg))
        });
        m.open != flipped
    }

    fn col(&self, s: Side) -> &SideColumn {
        match s {
            Side::Left => &self.scene.left,
            Side::Right => &self.scene.right,
        }
    }

    pub fn scroll(&self, s: Side) -> &ScrollHandle {
        match s {
            Side::Left => &self.left_scroll,
            Side::Right => &self.right_scroll,
        }
    }
}

impl Focusable for ReaderView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let g = reader::fit(self.wide, c);
        self.sync_windows(g, cx);
        let crumb_len = fit::popouts(c, false, false).crumb_len;
        let start = fit::popout_start(c, crumb_len);
        let crumb = |i: usize| {
            self.scene
                .crumb
                .get(i)
                .map(|c| c.text.clone())
                .unwrap_or_default()
        };
        let mut frame = ui::frame(
            (c.x, c.y, c.w, c.h),
            vec![ui::top_popout(start, crumb_len, fit::CRUMB_DEPTH)],
        )
        .on_canvas(
            div().absolute().size_full().children(
                [
                    g.left.map(|r| self.column(Side::Left, r, cx)),
                    g.right.map(|r| self.column(Side::Right, r, cx)),
                ]
                .into_iter()
                .flatten(),
            ),
        )
        .on_canvas(self.thread(g, cx))
        .on_canvas(
            div()
                .absolute()
                .size_full()
                .children(self.selection_line(g))
                .children(g.left.and_then(|r| self.pins(r))),
        )
        .overlay({
            let rail = ui::rail(
                self.scene.view == RailView::Reader,
                (self.scene.inbox > 0).then_some(self.scene.inbox),
            )
            .disconnected(self.offline);
            match self.on_event.clone() {
                Some(h) => rail.on_action(move |a, w, cx| h(ReaderEvent::Rail(a), w, cx)),
                None => rail,
            }
        })
        .overlay(
            ui::popout((c.x + start, c.y, crumb_len, fit::CRUMB_DEPTH))
                .child(ui::crumb(&crumb(0), &crumb(1), &crumb(2)).max_w(crumb_len)),
        );
        if self.scene.sample_data {
            frame = frame.overlay(chrome::sample_tag());
        }
        div()
            .id("reader")
            .key_context(if self.controls.open.is_some() && self.on_event.is_none() {
                POPOVER
            } else {
                CONTEXT
            })
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(|t, _: &OpenModelPicker, w, cx| t.open_menu(Menu::Model, w, cx)))
            .on_action(cx.listener(|t, _: &OpenAttachMenu, w, cx| t.open_menu(Menu::Attach, w, cx)))
            .on_action(
                cx.listener(|t, _: &OpenContextPanel, w, cx| t.open_menu(Menu::Context, w, cx)),
            )
            .on_action(cx.listener(|t, _: &TogglePlanMode, w, cx| t.toggle_plan(w, cx)))
            .size_full()
            .on_action(cx.listener(|t, _: &NextMessage, _, cx| t.move_cursor(1, cx)))
            .on_action(cx.listener(|t, _: &PrevMessage, _, cx| t.move_cursor(-1, cx)))
            .on_action(cx.listener(|t, _: &Compose, w, cx| {
                let f = t.input.read(cx).focus.clone();
                w.focus(&f);
            }))
            .on_action(cx.listener(|t, _: &Back, w, _| w.focus(&t.focus)))
            .on_action(cx.listener(|t, _: &ToggleSide, _, cx| t.toggle_side(cx)))
            .on_action(cx.listener(|t, _: &Widen, _, cx| {
                t.wide = !t.wide;
                cx.notify();
            }))
            // A side item pressed on its tab follows the pointer once it moved 5 px.
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, cx| {
                let Some(d) = t.drag.as_mut().filter(|d| d.grip) else {
                    return;
                };
                let y = f32::from(e.position.y);
                if e.pressed_button != Some(MouseButton::Left)
                    || (!d.moved && (y - d.y0).abs() < 5.)
                {
                    return;
                }
                d.moved = true;
                d.y = y;
                cx.notify();
            }))
            .capture_any_mouse_up(cx.listener(|t, _, w, cx| {
                let Some(d) = t.drag.take() else {
                    return;
                };
                if d.moved {
                    // Dropped: it keeps that spot (a taken one sends it to the next free space).
                    let top = (d.top0 + d.y - d.y0).max(COLUMN_PAD);
                    t.man_y.borrow_mut().insert(d.key.clone(), top);
                    t.last_drop.borrow_mut().replace(d.key);
                } else if let (Some(b), Some(on)) = (d.branch, t.on_event.clone()) {
                    // A click on a branch window reads it (deferred: the workbench updates us).
                    w.defer(cx, move |w, cx| on(ReaderEvent::ReadBranch(b), w, cx));
                }
                cx.notify();
            }))
            .child(frame)
    }
}

mod lines;
mod side;
mod thread;
use super::items;
use thread::*;

#[cfg(test)]
mod tests;
