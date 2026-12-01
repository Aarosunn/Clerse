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
use super::window::{EventHandler, ThreadWindow, WinEvent, dot_state, full_composer};
use super::{OpenAttachMenu, OpenContextPanel, OpenModelPicker, POPOVER, TogglePlanMode};
use crate::reader::{self, *};
use crate::scene::{Composer, DiffKind, Dot, Item, Rect, WinId};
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
    Tool(u64, usize, super::window::ToolClick),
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
        let Some(h) = super::window::hit(h) else {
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

// ------------------------------------------------------------------ thread

fn kind_icon(k: SideKind) -> Icon {
    match k {
        SideKind::View => Icon::Note,
        SideKind::Branch => Icon::GitBranch,
        SideKind::Pdf | SideKind::File => Icon::FileLines,
        SideKind::Files => Icon::FolderTree,
        SideKind::Btw => Icon::MessageSquare,
        SideKind::Note => Icon::Note,
        SideKind::Diff => Icon::Diff,
        SideKind::Terminal => Icon::TerminalWide,
        SideKind::Diagram => Icon::Flow,
    }
}

/// Records the screen top of message `i` into `tops`; asks for another frame when it moved.
fn probe(tops: &Rc<RefCell<Vec<Option<f32>>>>, i: usize) -> impl IntoElement {
    let tops = tops.clone();
    canvas(
        move |b, window, _| {
            let y = f32::from(b.top());
            let mut t = tops.borrow_mut();
            if let Some(slot) = t.get_mut(i)
                && slot.is_none_or(|old| (old - y).abs() > 0.5)
            {
                *slot = Some(y);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Space between two messages of the thread.
const MESSAGE_GAP: f32 = 16.;

impl ReaderView {
    /// The copy button under a message of the user's (live only: `on_event`).
    fn copy(&self, i: usize, it: &ReaderItem) -> Option<AnyElement> {
        let (on, win) = (self.on_event.clone()?, self.win?);
        matches!(it.item, Item::User(_)).then(|| {
            super::window::copy_button(MESSAGE_GAP, format!("reader-copy-{i}"), move |_, w, cx| {
                on(ReaderEvent::Copy(win, i), w, cx)
            })
        })
    }

    /// The edit button, left of the copy button (live only).
    fn edit(&self, i: usize, it: &ReaderItem) -> Option<AnyElement> {
        let (on, win) = (self.on_event.clone()?, self.win?);
        matches!(it.item, Item::User(_)).then(|| {
            super::window::edit_button(MESSAGE_GAP, format!("reader-edit-{i}"), move |_, w, cx| {
                on(ReaderEvent::Edit(win, i), w, cx)
            })
        })
    }

    fn message(&self, i: usize, it: &ReaderItem, col_w: f32) -> AnyElement {
        let content: AnyElement = match &it.item {
            // On the right, as wide as its text (as on the canvas: `ui::bubble_with`).
            Item::User(blocks) => div()
                .w_full()
                .flex()
                .justify_end()
                .child(
                    div()
                        .max_w(gpui::relative(ui::BUBBLE_MAX))
                        .px(u(14.5))
                        .py(u(11.))
                        .rounded(u(18.))
                        .bg(color(WINDOW_RAISED))
                        // Cancels `Prose`'s 3 px right inset: reading-2 fits "them in" on one line.
                        .child(
                            div().mr(u(-3.)).child(
                                ui::markdown(blocks, TYPE_READER_BUBBLE)
                                    .color(TEXT)
                                    .line(1.5)
                                    .id(("md", i)),
                            ),
                        ),
                )
                .into_any_element(),
            Item::Assistant {
                blocks, streaming, ..
            } => {
                // The mockup's text runs 10 px past the bubbles' right edge before it wraps.
                div()
                    .mr(u(-10.))
                    .child(
                        ui::markdown(blocks, TYPE_READER_BODY)
                            .line(1.65)
                            .caret(*streaming)
                            .id(("md", i)),
                    )
                    .into_any_element()
            }
            Item::Tool(_)
            | Item::ToolGroup(_)
            | Item::ToolsFolded(_)
            | Item::Plan(_)
            | Item::PlanNote { .. }
            | Item::Description { .. }
            | Item::Stopped(_)
            | Item::Failed(_) => {
                let handler = (self.on_event.clone().zip(self.win)).map(|(on, win)| {
                    let h: super::window::ToolHandler =
                        Rc::new(move |c, w, cx| on(ReaderEvent::Tool(win, i, c), w, cx));
                    h
                });
                super::window::tool_view(&it.item, TYPE_TOOL_ROW, &format!("r{i}"), handler, false)
            }
            Item::Permission(p) => {
                let options = p
                    .options
                    .iter()
                    .map(|o| ui::PermOption {
                        key: o.key.clone().into(),
                        label: o.label.clone().into(),
                        kind: match option_role(o) {
                            OptionRole::Primary => ButtonKind::Warm,
                            OptionRole::Secondary => ButtonKind::Secondary,
                            OptionRole::Deny => ButtonKind::Ghost,
                        },
                        muted: false,
                    })
                    .collect();
                ui::permission_card(
                    &p.title,
                    &p.command,
                    &format!("{} s left", p.seconds_left),
                    options,
                    super::window::perm_preview(p),
                )
                .into_any_element()
            }
        };
        let icons = div()
            .absolute()
            .top(u(2.))
            .left(u(col_w + 10.5))
            .flex()
            .flex_col()
            .gap(u(4.))
            .children(
                it.icons
                    .iter()
                    .map(|m| ui::attach_icon(kind_icon(m.kind), self.icon_open(i, m)).w(u(27.5))),
            );
        div()
            .group(super::window::TURN_GROUP)
            .relative()
            .w(u(col_w))
            .flex_none()
            .child(content)
            .children(
                (self.turn_times.iter().find(|t| t.item == i))
                    .map(|t| super::window::turn_time(t, true)),
            )
            .children(self.copy(i, it))
            .children(self.edit(i, it))
            .child(probe(&self.tops, i))
            .children((self.cursor == Some(i)).then(|| {
                div()
                    .absolute()
                    .left(u(-11.))
                    .top(u(3.))
                    .bottom(u(3.))
                    .w(u(2.))
                    .rounded_full()
                    .bg(color(TEXT_HINT))
            }))
            .child(icons)
            .into_any_element()
    }

    fn thread(&self, g: ReaderFit, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.scene.thread;
        let (x, w) = (g.thread_x, g.thread_w);
        // Hidden side columns, named with their counts at the meta row's right end.
        let hidden: Vec<String> = [(g.left, &self.scene.left), (g.right, &self.scene.right)]
            .iter()
            .filter(|(r, _)| r.is_none())
            .map(|(_, c)| format!("{} {}", c.label, c.count))
            .collect();
        let col_w = w - COL_LESS;
        let meta = &t.meta;
        let hint = |s: &str| {
            ui::text(TYPE_READER_META, TEXT_HINT).child(SharedString::from(s.to_string()))
        };
        let meta_row = div()
            .h(u(20.))
            .mt(u(16.))
            .pl(u(COL_INSET))
            .pr(u(COL_INSET))
            .flex_none()
            .flex()
            .items_center()
            .gap(u(13.))
            .overflow_hidden()
            .child(ui::mono(12., TEXT_HINT).child(SharedString::from(meta.branch.clone())))
            .child(hint(&meta.started))
            .child(hint(&meta.files_changed))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(9.))
                    .child(ui::dot(dot_state(meta.dot)))
                    .child(
                        ui::text(TYPE_READER_META, ACCENT_TEXT)
                            .child(SharedString::from(meta.status.clone())),
                    ),
            )
            .children((!hidden.is_empty()).then(|| {
                ui::text(TYPE_READER_META, TEXT_FAINT)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(format!("{} hidden", hidden.join(", "))))
            }));
        let list = div()
            .id("reader-thread")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.thread_scroll)
            .flex()
            .flex_col()
            .gap(u(MESSAGE_GAP))
            .pl(u(COL_INSET))
            .pt(u(18.))
            .pb(u(24.))
            .children(
                t.items
                    .iter()
                    .enumerate()
                    .map(|(i, it)| self.message(i, it, col_w)),
            );
        let composer = match &t.composer {
            Composer::Full {
                branch,
                mode,
                context_tokens,
                context_fill,
                context_rows,
                model,
                ..
            } => {
                let view = self.controls.composer(self.win.unwrap_or(0), model);
                let on_hit: ui::HitHandler = match self.on_event.clone() {
                    Some(f) => Rc::new(move |h, w, cx| f(ReaderEvent::Composer(h), w, cx)),
                    None => {
                        let this = cx.entity().downgrade();
                        Rc::new(move |h, w, cx| {
                            this.update(cx, |t, cx| t.composer_hit(h, w, cx)).ok();
                        })
                    }
                };
                full_composer(
                    self.input.clone().into_any_element(),
                    FullComposer {
                        busy: matches!(meta.dot, Dot::Running | Dot::Waiting),
                        branch: branch.clone().into(),
                        mode: mode.clone().into(),
                        context_filled: (context_fill.clamp(0., 1.) * 10.).round() as usize,
                        context_label: context_tokens.clone().into(),
                        model: model.clone().into(),
                        permission: "ask".into(),
                        status: None,
                    },
                    Some(&view),
                    context_rows,
                    move |h, w, cx| on_hit(h, w, cx),
                )
                .queue(
                    self.queue
                        .iter()
                        .map(|l| SharedString::from(l.clone()))
                        .collect(),
                )
            }
            Composer::Compact { .. } => ui::Composer::compact(self.input.clone()),
        };
        let body = div()
            .absolute()
            .left(u(x))
            .top(u(BODY_TOP))
            .w(u(w))
            .h(u(g.thread_h))
            .flex()
            .flex_col()
            .bg(color(WINDOW))
            .border_1()
            .border_color(color(SELECTED_BODY_BORDER))
            .rounded_tr(u(WINDOW_RADIUS))
            .rounded_br(u(WINDOW_RADIUS))
            .rounded_bl(u(WINDOW_RADIUS))
            .shadow(ui::window_shadow())
            .overflow_hidden()
            .children(t.from.as_ref().map(|f| {
                // Reading a branch: where it leaves its parent; a click goes back (Esc).
                let on = self.on_event.clone();
                div()
                    .id("reader-from")
                    .debug_selector(|| "reader-from".into())
                    .flex_none()
                    .mt(u(14.))
                    .ml(u(COL_INSET - 4.))
                    .px(u(4.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .cursor_pointer()
                    .text_color(color(TEXT_HINT))
                    .hover(|s| s.text_color(color(TEXT)))
                    .child(clerse_theme::icon(
                        Icon::ChevronLeft,
                        u(13.),
                        color(TEXT_HINT),
                    ))
                    .child(
                        ui::text(TYPE_READER_META, TEXT_HINT).child(SharedString::from(format!(
                            "from turn {} of {}",
                            f.turn, f.parent
                        ))),
                    )
                    .on_click(move |_, w, cx| {
                        if let Some(on) = &on {
                            on(ReaderEvent::Back, w, cx);
                        }
                    })
            }))
            .child(meta_row)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .child({
                        // The visible list's screen bounds (the selection line ends inside them).
                        let b = self.list_box.clone();
                        canvas(
                            move |bounds, _, _| {
                                b.borrow_mut().replace(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                    })
                    .child(shapes::scroll_fade(FadeEdge::Bottom, u(18.), color(WINDOW))),
            )
            .child(div().flex_none().px(u(15.)).pb(u(14.)).child(composer));
        // The one solid-accent element on screen (accent rule); everything else is grey.
        let tab = div()
            .absolute()
            .left(u(x))
            .top(u(TAB_TOP))
            .debug_selector(|| "reader-accent-tab".into())
            .child(
                ui::folder_tab(TAB_H, true)
                    .reader()
                    .pad_left(16.5)
                    .pad_right(66.)
                    .child(
                        // Long titles end in an ellipsis before the pane's controls.
                        ui::text_w(TYPE_READER_TITLE, TEXT, WEIGHT_SEMIBOLD)
                            .max_w(u((w - 150.).max(80.)))
                            .truncate()
                            .child(SharedString::from(t.title.clone())),
                    ),
            );
        // Controls keep their measured distance from the pane's right edge.
        let right = x + w;
        let controls = t.controls.iter().enumerate().map(|(k, c)| {
            let off = self.scene_pane_right() - c.x;
            let i = match c.kind {
                ControlKind::Canvas => Icon::Flow,
                ControlKind::Expand => Icon::Maximize2,
                ControlKind::Minimise => Icon::Minus,
            };
            let d = div()
                .absolute()
                .left(u(right - off - 7.))
                .top(u(c.y - 7.))
                .debug_selector(move || format!("reader-control-{k}"));
            // Live: each one leaves read mode = the rail's Canvas (`c`): the chat was expanded
            // to read it, so minimising or un-expanding it goes back (owner note, run 7).
            match (c.kind, self.on_event.clone()) {
                (_, Some(f)) => d
                    .id(("reader-control", k))
                    .cursor_pointer()
                    .child(
                        clerse_theme::icon(i, u(14.), color(TEXT_HINT))
                            .hover(|s| s.text_color(color(TEXT))),
                    )
                    .on_click(move |_, w, cx| f(ReaderEvent::Rail(ui::RailAction::Canvas), w, cx))
                    .into_any_element(),
                _ => d
                    .child(clerse_theme::icon(i, u(14.), color(TEXT_HINT)))
                    .into_any_element(),
            }
        });
        div()
            .absolute()
            .size_full()
            .child(body)
            .child(tab)
            .children(controls)
            .into_any_element()
    }

    fn scene_pane_right(&self) -> f32 {
        let r = self.scene.thread.rect;
        r.x + r.w
    }
}

// ------------------------------------------------------------------ side columns

fn wrap(size: f32, c: u32, lh: f32, s: &str) -> gpui::Div {
    ui::text(size, c)
        .whitespace_normal()
        .line_height(gpui::relative(lh))
        .child(SharedString::from(s.to_string()))
}

fn term_rows(lines: &[Vec<TermSpan>]) -> impl Iterator<Item = gpui::Div> + '_ {
    lines.iter().map(|spans| {
        div()
            .h(u(20.))
            .flex()
            .items_center()
            .children(spans.iter().map(|s| {
                ui::mono(11.5, term_color(s.style))
                    .child(SharedString::from(s.text.replace(' ', "\u{a0}")))
            }))
    })
}

fn term_color(s: TermStyle) -> u32 {
    match s {
        TermStyle::Dim => TEXT_FAINT,
        TermStyle::Normal => TEXT_SECONDARY,
        TermStyle::Bright => TEXT,
        TermStyle::Ok => SUCCESS,
    }
}

fn diff_rows(v: &[DiffRow]) -> Vec<ui::DiffRow> {
    v.iter()
        .map(|r| match r {
            DiffRow::Section(t) => ui::DiffRow::Section(t.clone().into()),
            DiffRow::Line(l) => ui::DiffRow::Line(ui::diff_line(
                l.number,
                l.text.clone(),
                match l.kind {
                    DiffKind::Added => ui::DiffKind::Added,
                    DiffKind::Removed => ui::DiffKind::Removed,
                    DiffKind::Context => ui::DiffKind::Context,
                },
            )),
        })
        .collect()
}

/// `w`: the item's width (user bubbles: at most 92 % of the inner width, as measured: 235 of 256, 180 of 196).
fn body(b: &SideBody, w: f32) -> AnyElement {
    let inner = w - 26.;
    match b {
        SideBody::Hidden => div().into_any_element(),
        SideBody::Window(_) => div().into_any_element(),
        SideBody::Chat { bubbles } => div()
            // A definite width: 100 %-wide rows inside a percentage-sized box hug their content.
            .w(u(w - 2.))
            .h_full()
            .flex()
            .flex_col()
            .pt(u(12.))
            .px(u(13.))
            .pb(u(12.))
            .gap(u(11.))
            .children(bubbles.iter().map(|b| {
                if b.from_user {
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(
                            div()
                                .max_w(u(inner * 0.92))
                                .px(u(12.))
                                .py(u(8.))
                                .rounded(u(10.))
                                .bg(color(WINDOW_RAISED))
                                .child(wrap(12.5, TEXT, 1.5, &b.text)),
                        )
                        .into_any_element()
                } else {
                    div()
                        .pl(u(2.))
                        .pr(u(18.))
                        .child(wrap(12.75, TEXT_PROSE, 1.42, &b.text))
                        .into_any_element()
                }
            }))
            .into_any_element(),
        SideBody::Note(t) => div()
            .px(u(14.))
            .pt(u(14.))
            .child(wrap(14., TEXT, 1.5, t))
            .into_any_element(),
        SideBody::Diff { nav, before, after } => {
            let nav = nav.as_ref().map(|n| {
                div()
                    .h(u(50.))
                    .flex_none()
                    .px(u(14.))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .border_b_1()
                    .border_color(color(WINDOW_HAIRLINE))
                    .child(ui::chip(n.current.clone()).short().selected(true))
                    .children(n.chips.iter().map(|c| ui::chip(c.clone()).short()))
                    .child(div().flex_1())
                    .children(n.keys.iter().map(|k| ui::kbd(k.clone())))
            });
            div()
                .flex()
                .flex_col()
                .children(nav)
                .child(ui::diff_block_rows(diff_rows(before), diff_rows(after)))
                .into_any_element()
        }
        SideBody::Output { lines, footer } => div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .px(u(15.))
                    .pt(u(10.))
                    .children(term_rows(lines)),
            )
            .children(footer.as_ref().map(|f| {
                div()
                    .h(u(33.))
                    .flex_none()
                    .px(u(15.))
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(color(WINDOW_HAIRLINE))
                    .child(
                        ui::mono(TYPE_META, if f == "ok" { SUCCESS } else { TEXT_HINT })
                            .child(SharedString::from(f.clone())),
                    )
            }))
            .into_any_element(),
        SideBody::Terminal { lines, footer } => {
            let rows = term_rows(lines);
            let meta =
                |s: &str| ui::text(TYPE_META, TEXT_HINT).child(SharedString::from(s.to_string()));
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().px(u(15.)).pt(u(10.)).children(rows))
                .child(
                    div()
                        .h(u(33.))
                        .flex_none()
                        .px(u(15.))
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .border_t_1()
                        .border_color(color(WINDOW_HAIRLINE))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .child(meta("exit"))
                                .child(
                                    ui::mono(TYPE_META, SUCCESS)
                                        .child(SharedString::from(footer.exit.to_string())),
                                ),
                        )
                        .child(meta(&footer.took))
                        .child(meta(&footer.turn))
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(7.))
                                .child(clerse_theme::icon(Icon::RotateCw, u(13.), color(TEXT_HINT)))
                                .child(meta(&footer.action)),
                        ),
                )
                .into_any_element()
        }
        SideBody::Diagram { labels } => div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .left(u(80.))
                    .right(u(100.))
                    .top(u(18.))
                    .h(u(80.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(color(WINDOW_HAIRLINE)),
            )
            .child(
                div()
                    .absolute()
                    .top(u(9.))
                    .left_0()
                    .right(u(20.))
                    .flex()
                    .justify_center()
                    .children(labels.iter().map(|l| {
                        ui::text(TYPE_META, TEXT_HINT)
                            .px(u(12.))
                            .bg(color(WINDOW))
                            .child(SharedString::from(l.clone()))
                    })),
            )
            .into_any_element(),
    }
}

fn lead(it: &SideItem) -> TabLead {
    match it.dot {
        Dot::None => TabLead::Icon(kind_icon(it.kind)),
        d => TabLead::Dot(dot_state(d)),
    }
}

impl ReaderView {
    /// `w`: the item's drawn width (the column's, not the scene's).
    fn side_item(
        &self,
        side: Side,
        it: &SideItem,
        w: f32,
        this: &gpui::WeakEntity<Self>,
    ) -> AnyElement {
        if let SideBody::Window(w) = &it.body {
            return match self.wins.get(&w.id) {
                Some(e) => div().size_full().child(e.clone()).into_any_element(),
                None => div().into_any_element(),
            };
        }
        let key = self.item_key(side, it);
        let id = ElementId::Name(format!("side-{side:?}-{}-{:?}", key.1, it.anchor).into());
        let flip = || {
            let (key, this) = (key.clone(), this.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |t, cx| t.flip(key.clone(), cx)).ok();
            }
        };
        if !self.is_open(side, it) {
            // Reader tabs reach 7 px further right than the canvas's folded items. A click
            // unfolds it, as `o` does.
            return ui::folded_pad(lead(it), &it.title, it.meta.as_deref().unwrap_or(""), 7.)
                .id(id)
                .group(ui::TAB_GROUP)
                .cursor_pointer()
                .on_click(flip())
                .into_any_element();
        }
        // Open windows' tabs line up with the folded ones: icon at +17, title 8 after it.
        // Its tab and `–` fold it; the maximise control has no behaviour here.
        let mut f = ui::window_frame(false, it.title.clone())
            .id(id)
            .icon(kind_icon(it.kind))
            .tab_pads(17., 8., 7.)
            .big_controls()
            .on_tab_click(flip())
            .on_minimize(flip());
        if let Some(m) = &it.meta {
            f = f.meta(m.clone());
        }
        f.child(body(&it.body, w)).into_any_element()
    }

    /// `current`: the column's first stack, drawn with the strong front outline (reading-2).
    fn stack(&self, members: &[SideItem], current: bool, w: f32) -> AnyElement {
        let x0 = members.first().map_or(0., |m| m.rect.x);
        let tabs = members
            .iter()
            .map(|m| StackTab {
                lead: lead(m),
                title: m.title.clone().into(),
                meta: m.meta.clone().map(Into::into),
                pill: None,
            })
            .collect();
        let xs = members
            .iter()
            .map(|m| m.tab.map_or(0., |t| t.x - x0))
            .collect();
        let front = members.iter().find(|m| m.front);
        ui::tab_stack(tabs)
            .row(xs, current)
            .children(front.map(|f| body(&f.body, w)))
            .into_any_element()
    }

    fn column(&self, side: Side, rect: Rect, cx: &mut Context<Self>) -> AnyElement {
        let col = self.col(side);
        let handle = self.scroll(side);
        let scroll = -f32::from(handle.offset().y);
        let es = entries(col);
        // An item wants the height of its reply in the thread's content (the thread's own
        // scroll added back), so the column scrolls as a plain list of its own.
        let thread_scroll = -f32::from(self.thread_scroll.offset().y);
        let keys: Vec<Option<ItemKey>> = es
            .iter()
            .map(|e| match e {
                Entry::Item(it) => Some(self.item_key(side, it)),
                _ => None,
            })
            .collect();
        let tops = self.tops.borrow();
        let man = self.man_y.borrow();
        let wants: Vec<Want> = es
            .iter()
            .zip(&keys)
            .map(|(e, k)| {
                let at = e.anchor().map(|a| {
                    tops.get(a)
                        .copied()
                        .flatten()
                        .unwrap_or(self.scene.thread.items[a].rect.y)
                        - rect.y
                        + thread_scroll
                });
                let dragged = k.as_ref().and_then(|k| man.get(k).copied());
                Want {
                    at: dragged.or(at),
                    h: self.height(side, e),
                    manual: dragged.is_some(),
                }
            })
            .collect();
        drop((tops, man));
        let last = self
            .last_drop
            .borrow()
            .as_ref()
            .and_then(|l| keys.iter().position(|k| k.as_ref() == Some(l)));
        let mut placed = reader::place(&wants, COLUMN_PAD, SIDE_GAP, rect.h, last);
        if let Some(i) = last {
            // Keep where it landed, not the taken spot it was dropped on.
            if let Some(k) = self.last_drop.borrow_mut().take() {
                self.man_y.borrow_mut().insert(k, placed[i]);
            }
        }
        // The item being dragged follows the pointer; the others stay put until the drop.
        if let Some(d) = self.drag.as_ref().filter(|d| d.moved)
            && let Some(i) = keys.iter().position(|k| k.as_ref() == Some(&d.key))
        {
            placed[i] = (d.top0 + d.y - d.y0).max(COLUMN_PAD);
        }
        let bottom = placed
            .iter()
            .zip(&wants)
            .map(|(t, w)| t + w.h + COLUMN_PAD)
            .fold(0., f32::max)
            // Room to scroll the last item above the pinned button.
            + if side == Side::Left && self.on_event.is_some() { 52. } else { 0. };
        // The mockups' thumbs say there is more below than they show (9 counted, 7 drawn).
        let content_h = bottom.max(col.content_h);
        let (ix, iw) = item_x_w(rect);
        let first_stack = es.iter().position(|e| matches!(e, Entry::Stack(_)));
        let this = cx.entity().downgrade();
        {
            let mut p = self.placed.borrow_mut();
            p.retain(|k, _| k.0 != side);
            for ((e, k), (&top, w)) in es.iter().zip(&keys).zip(placed.iter().zip(&wants)) {
                if let (Entry::Item(it), Some(k)) = (e, k) {
                    let linked = matches!(&it.body, SideBody::Window(w) if w.linked);
                    p.insert(
                        k.clone(),
                        Placed {
                            rect: Rect {
                                x: ix,
                                y: rect.y + top - scroll,
                                w: iw,
                                h: w.h,
                            },
                            col: rect,
                            side,
                            anchor: it.anchor,
                            kind: it.kind,
                            linked,
                        },
                    );
                }
            }
        }
        let children = es
            .iter()
            .zip(&placed)
            .zip(&wants)
            .zip(&keys)
            .enumerate()
            .map(|(k, (((e, &top), w), key))| {
                let h = w.h;
                let at = div().absolute().top(u(top));
                match e {
                    Entry::Label(l) => at
                        .left(u(18.))
                        .h(u(LABEL_H))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(ui::text(12., TEXT_HINT).child(SharedString::from(l.label.clone())))
                        .child(
                            ui::text(12., TEXT_FAINT).child(SharedString::from(l.detail.clone())),
                        )
                        .into_any_element(),
                    Entry::Item(it) => {
                        let key = key.clone().expect("an item has a key");
                        let grip = match &it.body {
                            SideBody::Window(w) if w.tabs.len() == 1 => 72.,
                            _ => 34.,
                        };
                        let branch = match &it.body {
                            SideBody::Window(w) if it.kind == SideKind::Branch => Some(w.id),
                            _ => None,
                        };
                        let item_top = rect.y + top - scroll;
                        let me = this.clone();
                        at.left(u(ix - rect.x))
                            .w(u(iw))
                            .h(u(h))
                            .when(self.sel.as_ref() == Some(&key), |d| {
                                d.debug_selector(|| "reader-selected".into())
                            })
                            // Capture: the window inside stops the press (it selects itself).
                            .capture_any_mouse_down(move |e, _, cx| {
                                if e.button != MouseButton::Left {
                                    return;
                                }
                                let y = f32::from(e.position.y);
                                let key = key.clone();
                                let grip = y - item_top < grip;
                                me.update(cx, |t, cx| {
                                    t.sel = Some(key.clone());
                                    t.drag = (grip || branch.is_some()).then_some(Drag {
                                        key,
                                        y0: y,
                                        top0: top,
                                        y,
                                        moved: false,
                                        grip,
                                        branch,
                                    });
                                    cx.notify();
                                })
                                .ok();
                            })
                            .child(self.side_item(side, it, iw, &this))
                            .into_any_element()
                    }
                    Entry::Stack(m) => at
                        .left(u(ix - rect.x))
                        .w(u(iw))
                        .h(u(h))
                        .child(self.stack(m, first_stack == Some(k), iw))
                        .into_any_element(),
                }
            });
        let id = match side {
            Side::Left => "reader-left",
            Side::Right => "reader-right",
        };
        let list = div()
            .id(id)
            .absolute()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(handle)
            .on_scroll_wheel(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(u(content_h))
                    .children(children)
                    .children((es.is_empty() && self.on_event.is_some()).then(|| {
                        let hint = match side {
                            Side::Left => "No btw items or notes yet. They show up next to the reply they belong to.",
                            Side::Right => "No branches or Views yet. They show up next to the reply they belong to.",
                        };
                        div()
                            .absolute()
                            .top(u(COLUMN_PAD))
                            .left(u(18.))
                            .right(u(24.))
                            .child(wrap(TYPE_LABEL, TEXT_FAINT, 1.5, hint))
                    })),
            );
        let fill =
            div()
                .absolute()
                .left(u(rect.x))
                .top(u(rect.y))
                .w(u(rect.w))
                .h(u(rect.h))
                .rounded(u(16.))
                .bg(color_a(SECTION_FILL_A))
                .overflow_hidden()
                .child(list)
                .children((scroll > 0.5).then(|| {
                    shapes::scroll_fade(FadeEdge::Top, u(24.), color(SECTION_OVER_CANVAS))
                }))
                // The panel and what it holds fade into the canvas: no hard bottom edge (mockups).
                .child(shapes::scroll_fade(FadeEdge::Bottom, u(44.), color(CANVAS)));
        let track = reader::thumb(rect, content_h, 0.).map(|_| {
            div()
                .absolute()
                .left(u(rect.x + rect.w - 12.))
                .top(u(rect.y + 16.5))
                .w(u(4.))
                .h(u(rect.h - 24.))
                .rounded_full()
                .bg(color(SCROLL_TRACK))
        });
        let thumb = reader::thumb(rect, content_h, scroll).map(|t| {
            div()
                .absolute()
                .left(u(t.x))
                .top(u(t.y))
                .w(u(4.))
                .h(u(t.h))
                .rounded_full()
                .bg(color(SCROLL_THUMB))
        });
        let mut head = div()
            .absolute()
            .left(u(rect.x + 6.))
            .top(u(rect.y - 27.))
            .h(u(17.))
            .flex()
            .items_center()
            .gap(u(8.))
            .child(
                ui::text(TYPE_LABEL + 0.5, TEXT_SECONDARY)
                    .child(SharedString::from(col.label.clone())),
            )
            .child(
                ui::text(TYPE_LABEL + 0.5, TEXT_FAINT)
                    .child(SharedString::from(col.count.to_string())),
            );
        if let (Some(h), true) = (&col.hint, self.wide && side == Side::Right) {
            head = head.child(
                div()
                    .ml(u(12.))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(ui::kbd(h.key.clone()))
                    .child(
                        ui::text(TYPE_LABEL, TEXT_FAINT).child(SharedString::from(h.label.clone())),
                    ),
            );
        }
        div()
            .absolute()
            .size_full()
            .child(head)
            .child(fill)
            .children(track)
            .children(thumb)
            .into_any_element()
    }
}

impl ReaderView {
    /// The line from the selected side item to its reply (V010 §8): the canvas connector's
    /// look (orthogonal, rounded corners, same stroke, no end dots). It follows both scrolls and
    /// ends at the column's or the thread's edge when an end is out of view.
    fn selection_line(&self, g: ReaderFit) -> Option<AnyElement> {
        let p = *self.placed.borrow().get(self.sel.as_ref()?)?;
        let col_shown = match p.side {
            Side::Left => g.left.is_some(),
            Side::Right => g.right.is_some(),
        };
        let reply = self.tops.borrow().get(p.anchor?).copied().flatten()?;
        let list = (*self.list_box.borrow())?;
        if !col_shown {
            return None;
        }
        let pts = sel_points(
            p,
            (g.thread_x, g.thread_w),
            reply,
            (f32::from(list.top()), f32::from(list.bottom())),
        );
        let (kind, linked) = (p.kind, p.linked);
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let pts: Vec<_> = pts.iter().map(|&(x, y)| point(px(x), px(y))).collect();
                    match (kind, linked) {
                        (SideKind::Branch, _) => shapes::paint_boxy_line(
                            window,
                            &pts,
                            px(10.),
                            px(LINE_BRANCH_WIDTH),
                            color(LINE_BRANCH),
                        ),
                        (SideKind::View, true) => shapes::paint_boxy_line(
                            window,
                            &pts,
                            px(VIEWER_LINK_RADIUS),
                            px(VIEWER_LINK_WIDTH),
                            color(VIEW_LINK_ON),
                        ),
                        // An unlinked View or a btw sends nothing: dotted, as on the canvas.
                        _ => shapes::paint_dashed_line(
                            window,
                            &pts,
                            VIEW_DOT,
                            px(VIEWER_LINK_WIDTH),
                            color(VIEW_LINK_OFF),
                        ),
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// The pinned collection button, bottom left of the left column (the left radial's icon and
    /// a count), and the collection panel it opens over the column. Live only; not while a
    /// branch is read.
    fn pins(&self, rect: Rect) -> Option<AnyElement> {
        let on = self.on_event.clone()?;
        if self.scene.thread.from.is_some() {
            return None;
        }
        let n = self.scene.pins.len();
        let toggle = on.clone();
        let button =
            div()
                .id("reader-pins")
                .debug_selector(|| "reader-pins".into())
                .absolute()
                .left(u(rect.x + 14.))
                .top(u(rect.y + rect.h - 52.))
                .h(u(36.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(7.))
                .rounded(u(10.))
                .bg(color(if self.scene.pins_open {
                    VIEW_TAB_PICKED
                } else {
                    WINDOW_RAISED
                }))
                .hover(|s| s.bg(color(VIEW_TAB_PICKED)))
                .cursor_pointer()
                .tooltip(ui::text_tip(
                    "Collection: every View of this chat with its state (a)".to_string(),
                ))
                .child(clerse_theme::icon(
                    Icon::ViewsPanel,
                    u(16.),
                    color(TEXT_SECONDARY),
                ))
                .children((n > 0).then(|| {
                    ui::text(TYPE_LABEL, TEXT_HINT).child(SharedString::from(n.to_string()))
                }))
                .on_click(move |_, w, cx| toggle(ReaderEvent::TogglePins, w, cx));
        let panel = self.scene.pins_open.then(|| {
            let ids: Vec<_> = self.scene.pins.iter().map(|r| r.view).collect();
            let rows = self
                .scene
                .pins
                .iter()
                .map(|r| ui::ViewsRow {
                    name: r.name.clone().into(),
                    state: r.state,
                    open: r.open,
                })
                .collect();
            let (a, b, c) = (on.clone(), on.clone(), on.clone());
            div()
                .absolute()
                .left(u(rect.x))
                .top(u(rect.y))
                .debug_selector(|| "reader-pins-panel".into())
                .child(ui::views_panel(
                    rows,
                    Rc::new(move |i, w, cx| {
                        if let Some(&v) = ids.get(i) {
                            a(ReaderEvent::OpenView(v), w, cx);
                        }
                    }),
                    Rc::new(move |w, cx| b(ReaderEvent::Tile, w, cx)),
                    Rc::new(move |w, cx| c(ReaderEvent::TogglePins, w, cx)),
                ))
        });
        Some(
            div()
                .absolute()
                .size_full()
                .children(panel)
                .child(button)
                .into_any_element(),
        )
    }
}

/// The selection line's corners: out of the item's edge that faces the thread (clamped into its
/// column), across the gap to the thread's edge at its reply (clamped into the visible list).
fn sel_points(p: Placed, thread: (f32, f32), reply_top: f32, list: (f32, f32)) -> [(f32, f32); 4] {
    let left = p.side == Side::Left;
    let x1 = if left {
        (p.rect.x + p.rect.w).min(p.col.x + p.col.w)
    } else {
        p.rect.x.max(p.col.x)
    };
    let clamp = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
    let y1 = clamp(p.rect.y + 17., p.col.y + 6., p.col.y + p.col.h - 6.);
    let x2 = if left { thread.0 } else { thread.0 + thread.1 };
    let y2 = clamp(reply_top + 11., list.0 + 6., list.1 - 6.);
    let mx = (x1 + x2) / 2.;
    [(x1, y1), (mx, y1), (mx, y2), (x2, y2)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_fixtures;
    use gpui::{Modifiers, ScrollDelta, TestAppContext, TouchPhase, VisualTestContext, size};

    fn open<'a>(
        name: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ReaderView>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            crate::views::bind_keys(cx);
            bind_keys(cx);
        });
        let scene = reader_fixtures::load(name).unwrap();
        let (v, cx) = cx.add_window_view(|w, cx| ReaderView::new(scene, w, cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        (v, cx)
    }

    #[gpui::test]
    fn wheel_over_the_right_column_scrolls_only_it(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        // Over the column between two items: an item's own window body scrolls itself.
        let (_, r) = first_item(&v, cx, Side::Right);
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: point(px(r.x + 60.), px(r.y + r.h + 4.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();
        let (right, left, thread) = v.read_with(cx, |t, _| {
            (
                t.right_scroll.offset().y,
                t.left_scroll.offset().y,
                t.thread_scroll.offset().y,
            )
        });
        assert!(right < px(0.), "right column scrolled: {right:?}");
        assert_eq!(left, px(0.));
        assert_eq!(thread, px(0.));
    }

    #[gpui::test]
    fn typing_in_the_composer_does_not_move_the_cursor(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-2", cx);
        cx.simulate_keystrokes("j");
        assert_eq!(v.read_with(cx, |t, _| t.cursor), Some(0));
        cx.simulate_keystrokes("i");
        cx.simulate_input("jk");
        let (cursor, text) = v.read_with(cx, |t, cx| (t.cursor, t.input.read(cx).content.clone()));
        assert_eq!(cursor, Some(0), "j/k went to the input");
        assert_eq!(text.as_ref(), "jk");
        cx.simulate_keystrokes("escape k");
        assert_eq!(
            v.read_with(cx, |t, _| t.cursor),
            Some(0),
            "k at the top stays"
        );
        cx.simulate_keystrokes("j j");
        assert_eq!(v.read_with(cx, |t, _| t.cursor), Some(2));
    }

    #[gpui::test]
    fn one_accent_tab_and_e_switches_widths(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        let b = cx.debug_bounds("reader-accent-tab").expect("the title tab");
        assert_eq!((b.origin.x, b.origin.y), (px(446.), px(74.)));
        assert!(!v.read_with(cx, |t, _| t.wide));
        cx.simulate_keystrokes("e");
        cx.run_until_parked();
        let b = cx.debug_bounds("reader-accent-tab").unwrap();
        assert_eq!(
            b.origin.x,
            px(386.),
            "wide right column moves the thread left"
        );
    }

    #[gpui::test]
    fn columns_flex_and_hide_with_the_window(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        for (w, h) in [
            (2240., 1300.),
            (1600., 1000.),
            (1280., 800.),
            (1000., 640.),
            (760., 520.),
        ] {
            cx.simulate_resize(size(px(w), px(h)));
            cx.run_until_parked();
            let f = reader::fit(false, chrome::canvas_rect(w, h));
            let b = cx.debug_bounds("reader-accent-tab").expect("the title tab");
            let x = f32::from(b.origin.x);
            assert!(
                (x - f.thread_x).abs() < 0.5,
                "{w}: the tab sits on the fitted thread"
            );
            // Every message still records a top (nothing panicked, the probes ran).
            assert!(v.read_with(cx, |t, _| t.tops.borrow().iter().all(Option::is_some)));
        }
        assert!(
            reader::fit(false, chrome::canvas_rect(1000., 640.))
                .left
                .is_none()
        );
    }

    /// The top-most item of a column that sits beside a message: its key and screen rect.
    fn first_item(
        v: &Entity<ReaderView>,
        cx: &mut VisualTestContext,
        side: Side,
    ) -> (ItemKey, Rect) {
        v.read_with(cx, |t, _| {
            t.placed
                .borrow()
                .iter()
                .filter(|(k, p)| k.0 == side && p.anchor.is_some())
                .map(|(k, p)| (k.clone(), p.rect))
                .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
                .expect("an item")
        })
    }

    #[gpui::test]
    fn pressing_an_item_selects_it_and_draws_its_line(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        assert!(v.read_with(cx, |t, _| t.sel.is_none()));
        let (key, r) = first_item(&v, cx, Side::Left);
        cx.simulate_click(point(px(r.x + 60.), px(r.y + 10.)), Modifiers::default());
        let g = reader::fit(false, chrome::canvas_rect(1600., 1000.));
        let (sel, line) = v.read_with(cx, |t, _| (t.sel.clone(), t.selection_line(g).is_some()));
        assert_eq!(sel, Some(key));
        assert!(line, "a line from the item to its reply");
    }

    #[gpui::test]
    fn an_item_dragged_by_its_tab_stays_where_it_was_dropped(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        let (key, r) = first_item(&v, cx, Side::Left);
        let at = |y: f32| point(px(r.x + 60.), px(y));
        cx.simulate_mouse_down(at(r.y + 10.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(at(r.y + 70.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(at(r.y + 130.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at(r.y + 130.), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let (dropped, y) = v.read_with(cx, |t, _| {
            (
                t.man_y.borrow().contains_key(&key),
                t.placed.borrow().get(&key).map(|p| p.rect.y),
            )
        });
        assert!(dropped, "the drop is remembered");
        // At the drop point, or the next free space below it when that was taken.
        assert!(y.is_some_and(|y| y >= r.y + 119.5), "{y:?} vs {}", r.y);
        // A press that does not move is a click: nothing else is dragged.
        assert!(v.read_with(cx, |t, _| t.drag.is_none()));
    }

    #[test]
    fn the_selection_line_ends_at_the_column_and_thread_edges() {
        let col = Rect {
            x: 96.,
            y: 132.,
            w: 320.,
            h: 800.,
        };
        let p = Placed {
            // Scrolled up out of its column.
            rect: Rect {
                x: 110.,
                y: 20.,
                w: 282.,
                h: 100.,
            },
            col,
            side: Side::Left,
            anchor: Some(0),
            kind: SideKind::Btw,
            linked: false,
        };
        // The reply is below the visible list.
        let pts = sel_points(p, (446., 620.), 2000., (200., 900.));
        assert_eq!(pts[0], (392., 138.), "item edge, clamped into the column");
        assert_eq!(pts[3], (446., 894.), "thread edge, clamped into the list");
        // Orthogonal: across, down, across.
        assert_eq!((pts[1].1, pts[2].0), (pts[0].1, pts[1].0));
        assert_eq!(pts[2].1, pts[3].1);
        // A right-column item leaves from its left edge to the thread's right edge.
        let q = Placed {
            side: Side::Right,
            rect: Rect { x: 1110., ..p.rect },
            col: Rect { x: 1096., ..col },
            ..p
        };
        let pts = sel_points(q, (446., 620.), 400., (200., 900.));
        assert_eq!((pts[0].0, pts[3]), (1110., (1066., 411.)));
    }

    #[gpui::test]
    fn o_folds_the_cursor_message_side_item(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        // Message 1 (the first reply) has a btw on the left.
        cx.simulate_keystrokes("j j o");
        let open = v.read_with(cx, |t, _| {
            let it = t.scene.left.groups[0]
                .items
                .iter()
                .find(|i| i.anchor == Some(1));
            t.is_open(Side::Left, it.expect("the btw at message 1"))
        });
        assert!(!open);
    }
    #[gpui::test]
    fn a_fold_follows_its_message_when_indices_shift(cx: &mut TestAppContext) {
        let (v, cx) = open("reading-1", cx);
        let mut scene = reader_fixtures::load("reading-1").unwrap();
        for (i, it) in scene.thread.items.iter_mut().enumerate() {
            it.node = Some(100 + i as i64);
        }
        let item = scene.left.groups[0].items[2].clone();
        let anchor = item.anchor.unwrap();
        v.update(cx, |t, cx| {
            t.set_live(scene.clone(), 1, Some(anchor), None, false);
            t.toggle_side(cx);
        });
        assert!(!v.read_with(cx, |t, _| {
            t.is_open(Side::Left, &t.scene.left.groups[0].items[2])
        }));
        // A message appears above (as Restore adds tool lines): every anchor moves down one.
        let mut moved = scene.clone();
        let mut extra = moved.thread.items[0].clone();
        extra.node = Some(99);
        moved.thread.items.insert(0, extra);
        for col in [&mut moved.left, &mut moved.right] {
            for g in &mut col.groups {
                for it in &mut g.items {
                    it.anchor = it.anchor.map(|a| a + 1);
                }
            }
        }
        v.update(cx, |t, _| t.set_live(moved, 1, None, None, false));
        assert!(
            !v.read_with(cx, |t, _| t
                .is_open(Side::Left, &t.scene.left.groups[0].items[2])),
            "the fold stayed with its message"
        );
    }
}
