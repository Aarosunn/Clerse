//! One canvas window: an entity per scene window (keyed by `WinId` in the workbench), so its
//! scroll state survives scene changes. Draws the scene's `Win` with the theme components and
//! records line anchors (probes) during prepaint.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use clerse_theme::{
    Icon,
    components::{
        self as ui, AttachKind, ButtonKind, ComposerHit, DotState, FullComposer, Pill, StackTab,
        TabLead,
    },
    tokens::*,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, IntoElement, MouseButton, Pixels, Render,
    ScrollHandle, SharedString, Window, canvas, div, point, prelude::*, px,
};

use super::canvas::{ZoomScope, scale_of};
use super::input::TextInput;
use super::live::TurnTime;
use crate::markdown::text_len;
use crate::scene::{Body, Composer, DiffKind, Dot, Item, Span, TabStatus, Win, WinId, WinKind};
use crate::select::{OptionRole, WinView, option_role};
use crate::ui_state::{ComposerView, Hit, Menu, Row};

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

/// Below this zoom a window body is one painted element of grey bars (ADR 0002 perf).
pub const LOD_ZOOM: f32 = 0.6;

/// The selected window's message column is its width minus this: 20 px left padding plus the
/// margin-icon gutter (11 gap + 26 icon + ~22 to the edge). canvas-1 511 → 432, canvas-4 599 → 520.
const GUTTER: f32 = 79.;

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

/// What the mouse asks of the workbench. Each one is what a key already does (`views::bind_keys`),
/// on an explicit window instead of the selected one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WinEvent {
    /// Mouse down anywhere on the window: select it.
    Select(WinId),
    /// Mouse down on message `item`: the message cursor goes there (j / k).
    Message(WinId, usize),
    /// The `–` control, or a click on a parked tab: park / unpark (p).
    Park(WinId),
    /// The maximise control, or a double click on the tab: focus stage (z).
    Focus(WinId),
    /// A margin attachment icon of message `item` (o).
    Attachment(WinId, usize),
    /// A full-composer control (Enter for send; the rest is UI-only state).
    Composer(ComposerHit),
    /// An option of the request card at message `item`: its decision key (y / a / n / d).
    Decide(WinId, usize, &'static str),
    /// The copy button under the user's message `item`.
    Copy(WinId, usize),
    /// The edit button under the user's message `item`: its text goes back to the box and the
    /// next send is a `turn.resend` (a new sibling turn).
    Edit(WinId, usize),
    /// A click on a tool line of message `item`.
    Tool(WinId, usize, ToolClick),
    /// Mouse down on a Viewer's tab at this screen point: a drag of the window starts.
    Grab(WinId, gpui::Point<gpui::Pixels>),
    /// A Viewer's `-` (fold it to tab + base), or a click on its folded tab (restore).
    Minimise(WinId),
    /// A tab of a tabbed Viewer (an attachment's window id): show that one.
    ViewerTab(WinId),
    /// Mouse down on a Viewer's tab chip (attachment id) at this screen point: a tab drag may start.
    TabGrab(WinId, gpui::Point<gpui::Pixels>),
    /// A double click on a branch or Viewer window's title text: open its rename field.
    Rename(WinId),
    /// A chat's x (close it: off the canvas) or a branch's bin (delete it). No confirm; `u`.
    Close(WinId),
    /// A View's chain: unlink it, or link it to the closest chat (V010 §4).
    Link(WinId),
    /// The pointer entered (true) or left a View's chain: preview where a click links it.
    LinkHover(WinId, bool),
    /// Own item `i` of a View's progress tab: tick or untick it.
    ProgressItem(WinId, usize),
}

/// What a click on a tool line means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolClick {
    /// A summary line: fold or unfold its rows (the index of its first tool use names it).
    Group(usize),
    /// A single line: open or close that tool's attachment window (index into the reply's tools).
    Open(usize),
    /// The dash on a finished line: fold every finished tool line of every chat (D5).
    Minimise,
    /// The chip that stands for a reply's folded lines: bring them all back.
    Restore,
    /// The plan card's x, or the note that stands for it: hide / show the card.
    Plan,
    /// The Retry button of a failed reply: `turn.resend` of its prompt (a new sibling turn).
    Retry,
}

pub type ToolHandler = Rc<dyn Fn(ToolClick, &mut Window, &mut App)>;

fn tool_mark(s: crate::scene::ToolState) -> ui::ToolMark {
    use crate::scene::ToolState as S;
    match s {
        S::Running => ui::ToolMark::Running,
        S::Waiting => ui::ToolMark::Stopped,
        S::Done => ui::ToolMark::Done,
        S::Failed => ui::ToolMark::Failed,
        S::Stopped => ui::ToolMark::Stopped,
    }
}

/// The tool lines of a thread item, for the canvas and the Reader alike. `key` tells this item's
/// lines apart from the others'; `on` is the live click handler (none: lines are plain);
/// `can_open`: a single line may open its attachment window (canvas only).
pub fn tool_view(
    it: &Item,
    size: f32,
    key: &str,
    on: Option<ToolHandler>,
    can_open: bool,
) -> AnyElement {
    let note = |stat: &Option<String>, time: &Option<String>| {
        [stat.as_deref(), time.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ")
    };
    // The dash of a finished line. It acts on mouse down and stops there, so the line's own
    // click (open / unfold) does not also fire.
    let dash = |id: String, finished: bool| -> Option<AnyElement> {
        let on = on.clone().filter(|_| finished)?;
        Some(
            ui::tool_dash(size)
                .debug_selector({
                    let sel = id.clone();
                    move || sel.clone()
                })
                .id(SharedString::from(id))
                .cursor_pointer()
                .hover(|s| s.bg(color(WINDOW_RAISED)))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Minimise, w, cx)
                })
                .into_any_element(),
        )
    };
    let line = |row: gpui::Div, id: String, click: Option<ToolClick>| -> AnyElement {
        let (Some(on), Some(click)) = (on.clone(), click) else {
            return row.into_any_element();
        };
        let sel = id.clone();
        row.debug_selector(move || sel.clone())
            .id(SharedString::from(id))
            .cursor_pointer()
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .on_click(move |_, w, cx| on(click, w, cx))
            .into_any_element()
    };
    let one = |r: &crate::scene::ToolRow, wrench: bool, n: usize| {
        let row = ui::tool_row(
            size,
            wrench,
            [&r.verb, &r.target, &note(&r.stat, &r.time)],
            dash(format!("tool-min-{key}-{}", r.index), !r.state.busy()),
            tool_mark(r.state),
            n,
        );
        line(
            row,
            format!("tool-{key}-{}", r.index),
            (r.opens && can_open).then_some(ToolClick::Open(r.index)),
        )
    };
    // A spinner's id: unique per line (`n` tells the lines of one item apart), whatever `key` is.
    let spin = |n: usize| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, n).hash(&mut h);
        h.finish() as usize
    };
    match it {
        Item::Tool(r) => one(r, true, spin(r.index)),
        Item::ToolGroup(g) => {
            let head = ui::tool_row(
                size,
                true,
                [&g.lead, &g.rest, &note(&g.stat, &None)],
                dash(format!("tools-min-{key}"), !g.state.busy()),
                tool_mark(g.state),
                spin(usize::MAX),
            );
            let head = line(
                head,
                format!("tools-{key}"),
                Some(ToolClick::Group(g.rows[0].index)),
            );
            let rows = g.open.then(|| {
                div()
                    .w_full()
                    .pl(u(size * 1.7))
                    .flex()
                    .flex_col()
                    .children(g.rows.iter().map(|r| one(r, false, spin(r.index))))
            });
            div().w_full().child(head).children(rows).into_any_element()
        }
        Item::Plan(steps) => {
            use crate::scene::PlanState as P;
            let rows = steps
                .iter()
                .map(|s| {
                    let mark = match s.state {
                        P::Todo => ui::PlanMark::Todo,
                        P::Doing => ui::PlanMark::Doing,
                        P::Done => ui::PlanMark::Done,
                    };
                    (s.text.clone(), mark)
                })
                .collect();
            let x = on.clone().map(|on| {
                Rc::new(move |w: &mut Window, cx: &mut App| on(ToolClick::Plan, w, cx)) as _
            });
            ui::plan_card(size, rows, spin(0), x).into_any_element()
        }
        Item::PlanNote { done, total } => {
            let note = ui::plan_note(size, *done, *total);
            let Some(on) = on else {
                return div().flex().child(note).into_any_element();
            };
            let note = note
                .id(SharedString::from(format!("plan-note-{key}")))
                .debug_selector(|| "plan-note".to_string())
                .cursor_pointer()
                .hover(|s| s.bg(color(ATTACH_OPEN)))
                .on_click(move |_, w, cx| on(ToolClick::Plan, w, cx));
            div().flex().child(note).into_any_element()
        }
        Item::Stopped(t) => {
            ui::quiet_row(size, None, "stopped", t.as_deref().unwrap_or("")).into_any_element()
        }
        Item::Description { text, by_agent } => {
            let by = if *by_agent { "  · by Claude" } else { "" };
            ui::quiet_row(size, None, "About", &format!("{text}{by}")).into_any_element()
        }
        Item::Failed(why) => {
            let row = ui::quiet_row(size, Some(Icon::X), "Failed", why);
            let Some(on) = on else {
                return row.into_any_element();
            };
            let retry = div()
                .id(SharedString::from(format!("retry-{key}")))
                .debug_selector(|| "retry".to_string())
                .flex_none()
                .flex()
                .items_center()
                .gap(u(size * 0.5))
                .px(u(size * 0.6))
                .py(u(size * 0.2))
                .rounded(u(5.))
                .cursor_pointer()
                .hover(|s| s.bg(color(WINDOW_RAISED)))
                .child(clerse_theme::icons::icon(
                    Icon::RotateCw,
                    u(size),
                    color(TEXT_HINT),
                ))
                .child(ui::mono(size, TEXT_SECONDARY).child("Retry"))
                .on_click(move |_, w, cx| on(ToolClick::Retry, w, cx));
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(u(size))
                .child(row.min_w_0())
                .child(retry)
                .into_any_element()
        }
        Item::ToolsFolded(n) => {
            let chip = ui::tool_folded(size, *n);
            // The chip alone takes the click (and the hover), not the whole row.
            let Some(on) = on else {
                return div().flex().child(chip).into_any_element();
            };
            let chip = chip
                .id(SharedString::from(format!("tools-folded-{key}")))
                .debug_selector({
                    let sel = format!("tools-folded-{key}");
                    move || sel.clone()
                })
                .cursor_pointer()
                .hover(|s| s.bg(color(ATTACH_OPEN)))
                .on_click(move |_, w, cx| on(ToolClick::Restore, w, cx));
            div().flex().child(chip).into_any_element()
        }
        _ => div().into_any_element(),
    }
}

/// The diff under an edit request's file path (canvas and Reader).
pub fn perm_preview(p: &crate::scene::PermissionCard) -> Option<AnyElement> {
    use crate::scene::DiffKind as K;
    (!p.preview.is_empty()).then(|| {
        let rows = p.preview.iter().map(|l| {
            let kind = match l.kind {
                K::Added => ui::DiffKind::Added,
                K::Removed => ui::DiffKind::Removed,
                K::Context => ui::DiffKind::Context,
            };
            ui::diff_line(l.number, l.text.clone(), kind)
        });
        ui::diff_preview(rows.collect(), p.preview_more).into_any_element()
    })
}

/// The key a click on option `o` of card `p` stands for. Only the four decisions of a
/// permission card (the one that offers `y`): a question card's options stay keys-only.
fn decision_key(
    p: &crate::scene::PermissionCard,
    o: &crate::scene::PermOption,
) -> Option<&'static str> {
    let decisions = p.options.iter().any(|o| o.key == "y");
    ["y", "a", "n", "d"]
        .into_iter()
        .find(|k| decisions && *k == o.key)
}

/// The theme's composer click, minus sending, in `ui_state` terms.
pub fn hit(h: ComposerHit) -> Option<Hit> {
    Some(match h {
        ComposerHit::Send
        | ComposerHit::Stop
        | ComposerHit::QueueEdit
        | ComposerHit::QueueClear
        | ComposerHit::Chip(_) => return None,
        ComposerHit::Attach => Hit::Attach,
        ComposerHit::Model => Hit::Model,
        ComposerHit::Mode => Hit::Mode,
        ComposerHit::Context => Hit::Context,
        ComposerHit::Pick(i) => Hit::Pick(i),
        ComposerHit::Dismiss => Hit::Dismiss,
    })
}

/// The full composer with this thread's UI-only state (model label, the open
/// popover) and its clicks going to `on_hit`. Shared by the canvas windows and the Reader.
pub fn full_composer(
    slot: AnyElement,
    mut state: FullComposer,
    view: Option<&ComposerView>,
    context_rows: &[(String, String)],
    on_hit: impl Fn(ComposerHit, &mut Window, &mut App) + 'static,
) -> ui::Composer {
    let Some(v) = view else {
        return ui::Composer::full(slot, state).on_hit(on_hit);
    };
    state.model = v.model.clone().into();
    state.permission = v.permission.clone().into();
    let c = ui::Composer::full(slot, state)
        .chips(v.chips.iter().map(|c| c.clone().into()).collect())
        .on_hit(on_hit);
    match &v.menu {
        Some((m, rows, cursor)) => c.menu(
            match m {
                Menu::Model => ui::ComposerMenu::Model,
                Menu::Attach => ui::ComposerMenu::Attach,
                Menu::Context => ui::ComposerMenu::Context,
            },
            match m {
                // Display-only rows from the scene: the header, then the categories.
                Menu::Context => context_rows
                    .iter()
                    .map(|(k, v)| ui::popover_row(k.clone()).right(v.clone()).disabled(true))
                    .collect(),
                _ => rows.iter().map(popover_row).collect(),
            },
            *cursor,
        ),
        None => c,
    }
}

fn popover_row(r: &Row) -> ui::PopoverRow {
    let mut p = ui::popover_row(r.label)
        .selected(r.selected)
        .disabled(r.disabled);
    if let Some(h) = r.hint {
        p = p.right(h);
    }
    p
}

pub struct ThreadWindow {
    /// Shared, replaced only when the scene's window actually changed (no clone per frame).
    pub win: Rc<Win>,
    pub selected: bool,
    /// Message cursor (j/k), drawn as a light grey marker. Never orange (ADR 0004 D5).
    pub cursor: Option<usize>,
    /// The live text input, only on the window with the full composer.
    pub input: Option<Entity<TextInput>>,
    /// The rename field, only on the window being renamed (drawn in place of its title).
    pub rename: Option<Entity<TextInput>>,
    /// Items a line leaves from without a margin icon (they get a probe).
    pub anchored: Vec<usize>,
    /// Other members of this window's stack, back to front (only their tabs show).
    pub stack_back: Vec<Rc<Win>>,
    /// Attachment targets currently hidden: their margin icons draw closed.
    pub closed: Vec<WinId>,
    /// Status line on the full composer's mode row (live mode): text, is-error.
    pub status: Option<(String, bool)>,
    /// UI-only composer state (model label, open popover); full composer only.
    pub composer_ui: Option<ComposerView>,
    /// Finished turns this UI clocked, by the item they are drawn under (live mode).
    pub turn_times: Vec<TurnTime>,
    /// Messages held while this window's turn runs (the tray on the full composer).
    pub queue: Vec<String>,
    on_event: EventHandler,
    pub scroll: ScrollHandle,
    anchors: Anchors,
    /// Streaming windows stick to the bottom until the user scrolls them.
    pub follow_tail: bool,
    /// Zoom of the last layout; after a zoom every item is laid out once (spacer heights are
    /// px from the previous layout).
    laid_out_zoom: f32,
    measure_all: bool,
    /// Node id of each thread item (live; empty in fixtures), set by the workbench.
    pub nodes: Vec<Option<clerse_protocol::NodeId>>,
    /// Identity of each item as of the last draw ([`item_keys`]): bump animations and spacer
    /// heights follow items, not indices (folding tool lines shifts indices).
    keys: Vec<ItemKey>,
    /// Keys present at the first draw. Items not in it arrived while the window was open: they
    /// bump in once. Those it opened with stay still (opening a project must not animate every
    /// message).
    settled: Option<HashSet<ItemKey>>,
}

/// (node id, or `-(index + 1)` without one; kind tag; nth item of that kind in the node).
type ItemKey = (i64, u8, usize);

/// Stable identity per item: the same reply keeps its key when tool lines fold or unfold.
fn item_keys(items: &[Item], nodes: &[Option<clerse_protocol::NodeId>]) -> Vec<ItemKey> {
    let mut seen: HashMap<(i64, u8), usize> = HashMap::new();
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let node = nodes.get(i).copied().flatten().unwrap_or(-(i as i64) - 1);
            let tag = match it {
                Item::User(_) => 0,
                Item::Assistant { .. } => 1,
                _ => 2,
            };
            let n = seen.entry((node, tag)).or_default();
            *n += 1;
            (node, tag, *n - 1)
        })
        .collect()
}

/// Where a window's clicks go (the workbench), with the window for focus changes.
pub type EventHandler = Rc<dyn Fn(WinEvent, &mut Window, &mut App)>;

impl ThreadWindow {
    /// Take the workbench's view of this window. Returns whether anything changed (the caller
    /// notifies only then). Clones the window only when it differs from the current one.
    pub fn apply(&mut self, v: WinView, selected: bool, cursor: Option<usize>) -> bool {
        let mut changed = false;
        if *self.win != *v.win {
            // A turn that starts in an existing window follows its tail like a new one.
            // Sending re-follows too: a new user message at the end, even before the reply starts.
            // So does a new permission card, so its Allow / Deny are not left under the composer.
            if (streaming(&v.win.body) && !streaming(&self.win.body))
                || sent(&self.win.body, &v.win.body)
                || cards(&v.win.body) > cards(&self.win.body)
            {
                self.follow_tail = true;
            }
            self.win = Rc::new(v.win.clone());
            changed = true;
        }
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
        if (self.selected, self.cursor) != (selected, cursor) {
            (self.selected, self.cursor) = (selected, cursor);
            changed = true;
        }
        changed
    }
    /// A click handler that sends `ev` to the workbench.
    fn emit_click(&self, ev: WinEvent) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| on(ev, w, cx)
    }
    /// A mouse-down handler that sends `ev` and stops there (the canvas does not start a drag).
    fn emit_down(
        &self,
        ev: WinEvent,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        let on = self.on_event.clone();
        move |_, w, cx| {
            cx.stop_propagation();
            on(ev, w, cx)
        }
    }
    /// Drawn below the LOD threshold (one painted element instead of items).
    pub fn lod(&self, canvas_zoom: f32) -> bool {
        canvas_zoom * self.win.scale < LOD_ZOOM
    }
}

impl ThreadWindow {
    pub fn new(win: Win, anchors: Anchors, on_event: EventHandler) -> Self {
        let follow_tail = streaming(&win.body) || win.scroll_end;
        ThreadWindow {
            nodes: vec![],
            keys: vec![],
            settled: None,
            win: Rc::new(win),
            selected: false,
            cursor: None,
            input: None,
            rename: None,
            anchored: vec![],
            stack_back: vec![],
            closed: vec![],
            status: None,
            composer_ui: None,
            turn_times: vec![],
            queue: vec![],
            on_event,
            scroll: ScrollHandle::new(),
            anchors,
            follow_tail,
            laid_out_zoom: 0.,
            measure_all: true,
        }
    }
}

/// Whether a scroll view (`offset` is 0 at the top and goes negative, `max` is the furthest it
/// can scroll) sits within `slack` of its end: only then does a streaming chat keep following.
fn near_end(offset: Pixels, max: Pixels, slack: Pixels) -> bool {
    offset <= -max + slack
}

/// `new` ends in a user message that `old` did not have: the user just sent something.
fn sent(old: &Body, new: &Body) -> bool {
    match (old, new) {
        (Body::Thread { items: a, .. }, Body::Thread { items: b, .. }) => {
            b.len() > a.len() && matches!(b.last(), Some(Item::User(_)))
        }
        _ => false,
    }
}

/// How many permission cards the thread shows (they sit at its end).
fn cards(b: &Body) -> usize {
    match b {
        Body::Thread { items, .. } => items
            .iter()
            .filter(|i| matches!(i, Item::Permission(_)))
            .count(),
        _ => 0,
    }
}

/// The last item is still being written (the mockup's Per-tool window starts mid-scroll because
/// of this: the view follows the tail like a terminal).
fn streaming(b: &Body) -> bool {
    match b {
        Body::Thread { items, .. } => matches!(
            items.last(),
            Some(Item::Assistant {
                streaming: true,
                ..
            })
        ),
        Body::Summary { streaming, .. } => *streaming,
        _ => false,
    }
}

pub fn dot_state(d: Dot) -> DotState {
    match d {
        Dot::None => DotState::None,
        Dot::Waiting => DotState::Waiting,
        Dot::Running => DotState::Running,
        Dot::Idle => DotState::Idle,
        Dot::Done => DotState::Done,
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
        TabStatus::Thinking | TabStatus::Reading | TabStatus::Running | TabStatus::Writing => {
            Some(Pill::Live)
        }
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

fn diff_lines(v: &[crate::scene::DiffLine]) -> Vec<ui::DiffLine> {
    v.iter()
        .map(|l| {
            let k = match l.kind {
                DiffKind::Added => ui::DiffKind::Added,
                DiffKind::Removed => ui::DiffKind::Removed,
                DiffKind::Context => ui::DiffKind::Context,
            };
            ui::diff_line(l.number, l.text.clone(), k)
        })
        .collect()
}

/// Rough text lines per item, for the LOD bars.
fn bar_rows(items: &[Item], chars_per_line: usize) -> Vec<(usize, bool)> {
    items
        .iter()
        .map(|it| match it {
            Item::User(b) => (text_len(b) / chars_per_line + 1, true),
            Item::Assistant { blocks, .. } => (text_len(blocks) / chars_per_line + 1, false),
            Item::Tool(_)
            | Item::ToolGroup(_)
            | Item::ToolsFolded(_)
            | Item::PlanNote { .. }
            | Item::Description { .. }
            | Item::Stopped(_)
            | Item::Failed(_) => (1, false),
            Item::Plan(p) => (p.len() + 2, false),
            Item::Permission(_) => (4, true),
        })
        .collect()
}

/// Low-zoom body: ONE element painting grey bars as quads instead of laying out text.
fn lod_body(rows: Vec<(usize, bool)>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            let z = scale_of(w);
            let (x, mut y) = (b.left() + px(18. * z), b.top() + px(16. * z));
            let full = b.size.width - px(40. * z);
            for (lines, user) in &rows {
                for l in 0..*lines {
                    if y > b.bottom() - px(12. * z) {
                        return;
                    }
                    let wdt = if l + 1 == *lines { full * 0.55 } else { full };
                    let bar = Bounds::new(point(x, y), gpui::size(wdt, px(10. * z)));
                    let c = if *user { TAG_FILL } else { WINDOW_RAISED };
                    w.paint_quad(gpui::fill(bar, color(c)).corner_radii(px(4. * z)));
                    y += px(21. * z);
                }
                y += px(14. * z);
            }
        },
    )
    .size_full()
}

/// Hover group of a message row: a finished turn's time shows again while the pointer is over
/// its reply. (gpui resolves a group name to the nearest enclosing row, so one name serves all.)
pub const TURN_GROUP: &str = "clerse-turn";

/// How long a finished turn took, right-aligned in the gap under its reply. It hangs below the
/// row (no layout height: nothing moves when it appears). It shows for a few seconds after the
/// turn ends, then only while the pointer is over the row (`TURN_GROUP`); with motion off it
/// is always shown. Shared by the canvas windows and the Reader.
pub fn turn_time(t: &TurnTime, big: bool) -> AnyElement {
    use clerse_theme::motion;
    let (size, drop) = if big {
        (TYPE_TURN_TIME, 16.)
    } else {
        (TYPE_TOOL_LINE, 12.)
    };
    let label = ui::mono(size, TEXT_HINT)
        .absolute()
        .right_0()
        .bottom(u(-drop))
        .child(SharedString::from(t.text.clone()));
    if motion::disabled() {
        return label.into_any_element();
    }
    let label = label.opacity(0.).group_hover(TURN_GROUP, |s| s.opacity(1.));
    // Only a turn that has just ended plays the linger; an older one (a window opened later, a
    // re-render) stays hidden until hovered.
    if super::live::unix_ms() - t.ended_ms < motion::LINGER_MS as i64 {
        motion::linger(label, ("turn-time", t.node as usize), |l, o| l.opacity(o))
    } else {
        label.into_any_element()
    }
}

/// Space between two thread items (`big`: main-thread type).
fn item_gap(big: bool) -> f32 {
    if big { 17. } else { 12. }
}

/// Copy button of a message of the user's: at the right end of the gap under its bubble. It
/// has no layout height and is as tall as that gap (`h`), so it never reaches the next row
/// (whose mouse-down would take the click). Hidden until the pointer is over the message row
/// (`TURN_GROUP`) or over the button. Shared by the canvas windows and the Reader.
pub fn copy_button(
    h: f32,
    selector: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    message_button(Icon::Copy, "copy", 0., h, selector, on_click)
}

/// Edit button, left of the copy button (same hover rules): the sent message goes back into the
/// box to be sent again as a new sibling turn.
pub fn edit_button(
    h: f32,
    selector: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    message_button(Icon::Pencil, "edit", h + 6., h, selector, on_click)
}

fn message_button(
    glyph: Icon,
    id: &'static str,
    right: f32,
    h: f32,
    selector: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || selector)
        .absolute()
        .right(u(right))
        .top(gpui::relative(1.))
        .h(u(h))
        .w(u(h + 6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(5.))
        .cursor_pointer()
        .opacity(0.)
        .group_hover(TURN_GROUP, |s| s.opacity(1.))
        .hover(|s| s.opacity(1.).bg(color(WINDOW_RAISED)))
        .child(clerse_theme::icons::icon(
            glyph,
            u(h - 4.),
            color(TEXT_HINT),
        ))
        .on_click(on_click)
        .into_any_element()
}

/// Size of the first-prompt question (the Reader's title size, one step down).
const FIRST_PROMPT_TYPE: f32 = 24.;

/// An empty thread's middle: the grey mark (board rule: brick only on the splash) and the
/// question, centred in the space the messages will fill.
fn first_prompt() -> gpui::Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(u(16.))
        .child(clerse_theme::mark::mark(u(46.)).mono(color(TEXT_HINT)))
        .child(
            ui::text(FIRST_PROMPT_TYPE, TEXT)
                .font_weight(gpui::FontWeight::MEDIUM)
                .child("What are we working on?"),
        )
}

impl ThreadWindow {
    /// An item that arrived while the window was open bumps in once (keyed by index, so a
    /// re-render never restarts it): a message you sent rises into place, a reply fades in.
    fn arriving(&self, i: usize, it: &Item, el: AnyElement) -> AnyElement {
        use clerse_theme::motion;
        let Some(k) = self.keys.get(i) else { return el };
        if self.settled.as_ref().is_none_or(|s| s.contains(k)) {
            return el;
        }
        let key =
            gpui::ElementId::Name(format!("bump-{}-{}-{}-{}", self.win.id, k.0, k.1, k.2).into());
        let rises = matches!(it, Item::User(_));
        motion::animate(
            div().relative().child(el),
            key,
            motion::dur(motion::BUMP_MS),
            move |d, t| {
                let (y, o) = motion::bump(t);
                if rises {
                    d.top(u(y)).opacity(o)
                } else {
                    d.opacity(o)
                }
            },
        )
    }

    /// One thread item, with its probe, cursor marker and margin buttons. `big`: main-thread
    /// type; `column`: the message column width when attachments hang in a margin beside it.
    fn item(&self, i: usize, it: &Item, big: bool, column: Option<f32>, last: bool) -> AnyElement {
        let id = self.win.id;
        let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let mut attachments: &[crate::scene::Attachment] = &[];
        let content: AnyElement = match it {
            Item::User(blocks) => {
                ui::bubble_with(ui::markdown(blocks, size).color(TEXT).id(("md", i)), size)
                    .into_any_element()
            }
            Item::Assistant {
                blocks,
                attachments: a,
                streaming,
            } => {
                attachments = a;
                ui::markdown(blocks, size)
                    .caret(*streaming)
                    .id(("md", i))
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
                let on = self.on_event.clone();
                let handler: ToolHandler =
                    Rc::new(move |c, w, cx| on(WinEvent::Tool(id, i, c), w, cx));
                tool_view(
                    it,
                    if big { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE },
                    &format!("{id}-{i}"),
                    Some(handler),
                    true,
                )
            }
            Item::Permission(p) => {
                // A click on a decision is its key (`WinEvent::Decide`): the workbench sends it
                // through the same grace period and "card on screen" rule as the keyboard.
                let buttons = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| {
                        let kind = match option_role(o) {
                            OptionRole::Primary => ButtonKind::Warm,
                            OptionRole::Secondary => ButtonKind::Secondary,
                            OptionRole::Deny => ButtonKind::Ghost,
                        };
                        let b = ui::button(o.label.clone(), kind).key(o.key.clone());
                        let Some(key) = decision_key(p, o) else {
                            return b.into_any_element();
                        };
                        div()
                            .debug_selector(move || format!("decide-{id}-{i}-{key}"))
                            .child(b.on_click(
                                ("decide", k),
                                self.emit_click(WinEvent::Decide(id, i, key)),
                            ))
                            .into_any_element()
                    })
                    .collect();
                ui::permission_card_with(
                    &p.title,
                    &p.command,
                    &format!("{} s left", p.seconds_left),
                    buttons,
                    perm_preview(p),
                )
                .into_any_element()
            }
        };
        let mut main = div().relative().child(content);
        // A request card spans the window's content width, not the text column (canvas-3).
        main = match column.filter(|_| !matches!(it, Item::Permission(_))) {
            Some(c) => main.w(u(c)).flex_none(),
            None => main.flex_1().min_w_0(),
        };
        if self.anchored.contains(&i) {
            // Covers the first text line: branch lines leave level with its middle (canvas-1).
            main = main.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(u(size * PROSE_LINE))
                    .child(probe(&self.anchors, Anchor::Msg(id, i))),
            );
        }
        if let Some(t) = self.turn_times.iter().find(|t| t.item == i) {
            main = main.child(turn_time(t, big));
        }
        if matches!(it, Item::User(_)) {
            main = main.child(copy_button(
                item_gap(big),
                format!("copy-{id}-{i}"),
                self.emit_click(WinEvent::Copy(id, i)),
            ));
            main = main.child(edit_button(
                item_gap(big),
                format!("edit-{id}-{i}"),
                self.emit_click(WinEvent::Edit(id, i)),
            ));
        }
        if self.cursor == Some(i) {
            main = main.child(
                div()
                    .absolute()
                    // Clear of the scrollbar thumb, which runs at 2..6 px from the body's edge
                    // (the list pads 20 / 15 px): 9..11 px in a big window, 8..10 in a small one.
                    .left(u(if big { -11. } else { -7. }))
                    .top(u(3.))
                    .bottom(u(3.))
                    .w(u(2.))
                    .rounded_full()
                    .bg(color(TEXT_HINT)),
            );
        }
        // Mouse down on a message puts the cursor there (it selects the window too).
        let row = div()
            .id(("msg", i))
            .group(TURN_GROUP)
            .relative()
            .w_full()
            .flex_none()
            .flex()
            .items_start()
            .on_mouse_down(MouseButton::Left, self.emit_down(WinEvent::Message(id, i)))
            .child(main);
        if attachments.is_empty() {
            return row.into_any_element();
        }
        // In the selected window the margin buttons hang beside the message without changing its
        // height (canvas-1); small windows have no margin column, so there they take space.
        let icons = div().flex().flex_col().gap(u(ATTACH_GAP));
        let n = attachments.len() as f32;
        let (icons, row) = match column {
            // The margin icons overhang the following rows (canvas-5); only the last message's
            // icons count for the scroll height (canvas-4: they reach below its text).
            Some(c) => (
                icons.absolute().top_0().left(u(c + 11.)),
                if last {
                    row.min_h(u(n * ATTACH_SIZE + (n - 1.) * ATTACH_GAP))
                } else {
                    row
                },
            ),
            None => (icons.flex_none().ml(u(11.)), row),
        };
        let buttons = attachments.iter().enumerate().map(|(k, a)| {
            let open = match a.opens {
                Some(t) => !self.closed.contains(&t),
                None => a.active,
            };
            let base = if open { ATTACH_OPEN } else { WINDOW_RAISED };
            div()
                .id(("attach", k))
                .relative()
                .cursor_pointer()
                .child(
                    ui::attach_button(attach_kind(a.kind), open)
                        .hover(move |s| s.bg(color(ui::hover_fill(base)))),
                )
                .child(probe(&self.anchors, Anchor::Icon(id, i, k)))
                .on_click(self.emit_click(WinEvent::Attachment(id, i)))
        });
        row.child(icons.children(buttons)).into_any_element()
    }

    /// The scroll container holding `children`, with the Body clamp probe outside it.
    fn scroll_area(&self, children: Vec<AnyElement>, big: bool) -> gpui::Div {
        let id = self.win.id;
        let list = div()
            .id(("scroll", id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col();
        let list = list.gap(u(item_gap(big)));
        let list = if big {
            list.pl(u(20.)).pr(u(18.)).pt(u(17.)).pb(u(4.))
        } else {
            // Small windows keep a lane free on the right (canvas-1 text stops 44 px short).
            list.pl(u(15.)).pr(u(44.)).pt(u(12.)).pb(u(12.))
        };
        div()
            .relative()
            .child(probe(&self.anchors, Anchor::Body(id)))
            .child(list.children(children))
    }

    fn thread_body(&self, items: &[Item], composer: &Composer, lod: bool) -> AnyElement {
        let full = matches!(composer, Composer::Full { .. });
        // The front window of a stack reads at main-thread size too (canvas-2).
        let big = full || !self.stack_back.is_empty();
        let column = full.then(|| (self.win.rect.w / self.win.scale - GUTTER).max(40.));
        let content: Vec<AnyElement> = if lod {
            vec![lod_body(bar_rows(items, if big { 60 } else { 90 })).into_any_element()]
        } else {
            // Far-off items (more than a viewport away) are spacers of their last laid-out
            // height, so a 500-message thread only builds what is near the view (A6).
            let view = self.scroll.bounds();
            let near = |i: usize| -> Option<Pixels> {
                let b = self.scroll.bounds_for_item(i)?;
                let margin = view.size.height;
                let far = b.bottom() < view.top() - margin || b.top() > view.bottom() + margin;
                (far && !self.measure_all && view.size.height > px(0.)).then_some(b.size.height)
            };
            items
                .iter()
                .enumerate()
                .map(|(i, it)| match near(i) {
                    Some(h) => div().flex_none().h(h).into_any_element(),
                    None => {
                        self.arriving(i, it, self.item(i, it, big, column, i + 1 == items.len()))
                    }
                })
                .collect()
        };
        match composer {
            Composer::Full {
                branch,
                placeholder,
                mode,
                context_tokens,
                context_fill,
                context_rows,
                model,
            } => {
                let slot: AnyElement = match &self.input {
                    Some(i) => i.clone().into_any_element(),
                    None => ui::text(TYPE_BODY, TEXT_PLACEHOLDER)
                        .child(SharedString::from(placeholder.clone()))
                        .into_any_element(),
                };
                let state = FullComposer {
                    busy: self.win.status.live() || self.win.status == TabStatus::Waiting,
                    branch: branch.clone().into(),
                    mode: mode.clone().into(),
                    context_filled: (context_fill.clamp(0., 1.) * 10.).round() as usize,
                    context_label: context_tokens.clone().into(),
                    model: model.clone().into(),
                    permission: "ask".into(),
                    status: self.status.clone().map(|(s, e)| (s.into(), e)),
                };
                let on = self.on_event.clone();
                let composer = full_composer(
                    slot,
                    state,
                    self.composer_ui.as_ref(),
                    context_rows,
                    move |h, w, cx| on(WinEvent::Composer(h), w, cx),
                )
                .queue(
                    self.queue
                        .iter()
                        .map(|l| SharedString::from(l.clone()))
                        .collect(),
                );
                // A thread with nothing in it yet asks what we are working on (owner's preview,
                // after Claude's first-prompt screen); the composer stays where it will be.
                let content = if items.is_empty() && !lod {
                    vec![first_prompt().into_any_element()]
                } else {
                    content
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .pb(u(15.))
                    .child(self.scroll_area(content, true).flex_1().min_h_0())
                    .child(div().px(u(15.)).child(composer))
                    .into_any_element()
            }
            Composer::Compact { placeholder } => {
                let (reserve, inset) = if big { (66., 15.) } else { (47., 10.) };
                let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
                let mut c = ui::Composer::compact(
                    ui::text(size, TEXT_HINT).child(SharedString::from(placeholder.clone())),
                );
                if big {
                    c = c.large();
                }
                div()
                    .size_full()
                    .relative()
                    .child(
                        self.scroll_area(content, big)
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom(u(reserve)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(u(inset))
                            .right(u(inset))
                            .bottom(u(if big { 12. } else { 9. }))
                            .child(c),
                    )
                    .into_any_element()
            }
        }
    }

    fn body(&self, lod: bool) -> AnyElement {
        match &self.win.body {
            Body::Thread { items, composer } => self.thread_body(items, composer, lod),
            Body::Diff { before, after } => {
                ui::diff_block(diff_lines(before), diff_lines(after)).into_any_element()
            }
            Body::Unified { path, rows, banner } => {
                let mut v = vec![ui::diff_path(path).into_any_element()];
                v.extend(banner.iter().map(|b| ui::diff_banner(b).into_any_element()));
                // Side by side, stacked when the window is narrow (V010 §4).
                let rows = diff_lines(rows);
                let rows = if self.win.rect.w < VIEW_DIFF_STACK_W {
                    ui::diff_stacked(rows)
                } else {
                    ui::diff_split(rows)
                };
                v.extend(rows.into_iter().map(IntoElement::into_any_element));
                div()
                    .id(("scroll", self.win.id as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .pb(u(8.))
                    .children(v)
                    .into_any_element()
            }
            Body::Terminal { lines, footer } => {
                let rows = lines.iter().map(|l| {
                    ui::mono(TYPE_MONO_DIFF, TEXT_SECONDARY)
                        .child(SharedString::from(l.replace(' ', "\u{a0}")))
                        .into_any_element()
                });
                let mut v: Vec<AnyElement> = rows.collect();
                if let Some(f) = footer {
                    v.push(
                        ui::mono(TYPE_MONO_TINY, TEXT_HINT)
                            .mt(u(6.))
                            .child(SharedString::from(f.clone()))
                            .into_any_element(),
                    );
                }
                self.scroll_area(v, false).size_full().into_any_element()
            }
            Body::Summary {
                spans,
                streaming,
                meta,
                note,
                added,
                removed,
            } => {
                let mut footer =
                    div().flex().items_center().gap(u(13.)).child(
                        ui::text(TYPE_META, TEXT_HINT).child(SharedString::from(meta.clone())),
                    );
                if let Some(n) = note {
                    footer = footer
                        .child(ui::text(TYPE_META, TEXT_HINT).child(SharedString::from(n.clone())));
                }
                if let Some(a) = added {
                    footer = footer
                        .child(ui::mono(TYPE_META, SUCCESS).child(SharedString::from(a.clone())));
                }
                if let Some(r) = removed {
                    footer = footer
                        .child(ui::mono(TYPE_META, DANGER).child(SharedString::from(r.clone())));
                }
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .px(u(15.))
                    .pt(u(12.))
                    .pb(u(12.))
                    .gap(u(10.))
                    // Board cards: plain mono for code, secondary text (canvas-3).
                    .child(
                        div().flex_1().min_h_0().overflow_hidden().child(
                            prose(TYPE_LABEL, spans, *streaming)
                                .plain_code()
                                .color(TEXT_SECONDARY),
                        ),
                    )
                    .child(footer)
                    .into_any_element()
            }
            Body::Progress { plan, mine } => {
                use crate::scene::PlanState as P;
                let size = TYPE_BODY;
                let id = self.win.id;
                let mut v = vec![];
                if !plan.is_empty() {
                    let rows = plan
                        .iter()
                        .map(|s| {
                            let m = match s.state {
                                P::Todo => ui::PlanMark::Todo,
                                P::Doing => ui::PlanMark::Doing,
                                P::Done => ui::PlanMark::Done,
                            };
                            (s.text.clone(), m)
                        })
                        .collect();
                    v.push(ui::plan_card(size, rows, id as usize, None).into_any_element());
                }
                let (on, add) = (self.on_event.clone(), self.on_event.clone());
                v.push(
                    ui::progress_items(
                        size,
                        mine.clone(),
                        Rc::new(move |i, w, cx| on(WinEvent::ProgressItem(id, i), w, cx)),
                        Rc::new(move |w, cx| add(WinEvent::Rename(id), w, cx)),
                    )
                    .mt(u(10.))
                    .into_any_element(),
                );
                self.scroll_area(v, false)
                    .size_full()
                    .p(u(10.))
                    .into_any_element()
            }
            Body::Empty => div().into_any_element(),
        }
    }
}

impl Render for ThreadWindow {
    /// A window fades in when it appears (a new branch, an attachment opened with `o`) and when a
    /// parked tab unfolds (the key includes `folded`, so the flip restarts it). Closing is
    /// instant. Opacity only: a rise would move the line anchors under the lines.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key = format!("appear-{}-{}", self.win.id, self.win.folded);
        let rest = if self.win.dimmed { DIM_OPACITY } else { 1. };
        let el = self.draw(window, cx);
        clerse_theme::motion::animate(
            el,
            gpui::ElementId::Name(key.into()),
            clerse_theme::motion::base(),
            move |d, t| d.opacity(rest * t),
        )
    }
}

impl ThreadWindow {
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        // Rendered inside the canvas zoom scope; the window's own scale applies below.
        let zoom = scale_of(window);
        let lod = self.lod(zoom);
        let id = self.win.id;
        let k = zoom * self.win.scale;
        let keys = match &self.win.body {
            Body::Thread { items, .. } => item_keys(items, &self.nodes),
            _ => vec![],
        };
        // A changed item list (tool lines folded) invalidates the index-keyed spacer heights too.
        self.measure_all = self.laid_out_zoom != k || self.keys != keys;
        self.laid_out_zoom = k;
        if self.settled.is_none() {
            self.settled = Some(keys.iter().copied().collect());
        }
        self.keys = keys;

        // Follow the tail: applied during this frame's layout, so no frame lags behind.
        if self.follow_tail {
            self.scroll.scroll_to_bottom();
        }
        let max = self.scroll.max_offset().height;

        let outer = div()
            .id(("win", id as usize))
            .debug_selector(move || format!("win-{id}"))
            .size_full()
            .relative()
            .when(self.win.dimmed, |d| d.opacity(DIM_OPACITY))
            // Wheel over a window scrolls only its body: the scroll div does not stop
            // propagation (gpui div.rs:2417), so stop it here, above the body. The body has
            // already scrolled (bubble phase), so back at the bottom re-arms follow-tail.
            .on_scroll_wheel(cx.listener(|t, _, _, cx| {
                let max = t.scroll.max_offset().height;
                t.follow_tail = near_end(t.scroll.offset().y, max, px(FOLLOW_SLACK));
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, self.emit_down(WinEvent::Select(id)));

        // The window's content scale nests inside the canvas zoom (rem override).
        let scaled = |e: AnyElement| -> AnyElement {
            if self.win.scale == 1. {
                e
            } else {
                ZoomScope {
                    scale: self.win.scale,
                    child: Some(e),
                }
                .into_any_element()
            }
        };
        let w = &self.win;
        if w.folded && w.kind != WinKind::Thread {
            // A minimised View: its tab, restore and close; the tab restores too.
            let word = tab_meta(w).unwrap_or_default();
            let close = crate::viewer::view_of_win(id).map(|_| {
                let f = self.emit_click(WinEvent::Close(id));
                let h: ui::ClickHandler = std::rc::Rc::new(f);
                h
            });
            let row = ui::minimised_view(
                lead(w),
                &w.title,
                &word,
                std::rc::Rc::new(self.emit_click(WinEvent::Minimise(id))),
                close,
            );
            return outer.child(scaled(row.into_any_element()));
        }
        if w.folded {
            // A parked tab: a click unparks it (p).
            let word = tab_meta(w).unwrap_or_default();
            let tab = match pill(&w.status) {
                Some(p) => ui::folded_pill(&w.title, &word, p),
                None => ui::folded(lead(w), &w.title, &word),
            }
            .id("folded")
            .group(ui::TAB_GROUP)
            .cursor_pointer()
            .on_click(self.emit_click(WinEvent::Park(id)));
            return outer.child(scaled(tab.into_any_element()));
        }
        let body = self.body(lod);

        if !self.stack_back.is_empty() {
            let tab = |w: &Win| StackTab {
                lead: lead(w),
                title: w.title.clone().into(),
                meta: tab_meta(w).map(Into::into),
                pill: pill(&w.status),
            };
            let mut tabs: Vec<StackTab> = self.stack_back.iter().map(|b| tab(b)).collect();
            tabs.push(tab(w));
            // Tab i selects that member; the front's controls park it / focus it.
            let ids: Vec<WinId> = self.stack_back.iter().map(|b| b.id).chain([id]).collect();
            let on = self.on_event.clone();
            // The stack's front body is absolutely placed without a bottom, so give its content
            // the height left under the tabs.
            let top = self.stack_back.first().map_or(w.rect.y, |b| b.rect.y);
            let left = (w.rect.y + w.rect.h - top) / w.scale
                - TAB_STACK
                - STACK_STEP * self.stack_back.len() as f32;
            let stack = ui::tab_stack(tabs)
                .on_tab(move |i, _, w, cx| {
                    if let Some(&s) = ids.get(i) {
                        on(WinEvent::Select(s), w, cx);
                    }
                })
                .on_controls(
                    self.emit_click(WinEvent::Park(id)),
                    self.emit_click(WinEvent::Focus(id)),
                )
                .child(div().h(u(left.max(0.))).child(body));
            return outer.child(scaled(stack.into_any_element()));
        }

        let tab_h = if self.selected {
            TAB_SELECTED
        } else {
            TAB_WINDOW
        };
        let mut frame = ui::window_frame(self.selected, w.title.clone())
            .id(("frame", id as usize))
            .on_minimize(self.emit_click(WinEvent::Park(id)))
            .on_maximize(self.emit_click(WinEvent::Focus(id)))
            // A double click on the tab = z (the first click already selected the window).
            .on_tab_click({
                let on = self.on_event.clone();
                move |e: &ClickEvent, w, cx| {
                    if e.click_count() == 2 {
                        on(WinEvent::Focus(id), w, cx);
                    }
                }
            });
        // A real chat or branch (not the empty project's "New chat") can go: x closes a chat,
        // the bin deletes a branch.
        if w.kind == WinKind::Thread && id != crate::derive::EMPTY_WIN {
            let glyph = if w.branch.as_deref() == Some("main") {
                Icon::X
            } else {
                Icon::Trash2
            };
            frame = frame.on_close(glyph, self.emit_click(WinEvent::Close(id)));
        }
        if crate::rename::can_rename(w) {
            let on = self.on_event.clone();
            frame = frame.on_title_double_click(move |_, w, cx| on(WinEvent::Rename(id), w, cx));
        }
        if let Some(input) = &self.rename {
            let field = div()
                .w_full()
                .debug_selector(move || format!("rename-{id}"))
                .child(input.clone());
            frame = frame.title_field(field, crate::rename::field_width(&w.title));
        }
        if let Some(i) = kind_icon(w.kind) {
            frame = frame.icon(i);
        }
        if crate::viewer::view_of_win(id).is_some() {
            let on = self.on_event.clone();
            frame = frame
                .on_link(
                    w.linked,
                    self.emit_click(WinEvent::Link(id)),
                    move |h, w, cx| on(WinEvent::LinkHover(id, h), w, cx),
                )
                .on_close(Icon::X, self.emit_click(WinEvent::Close(id)));
        }
        if w.kind != WinKind::Thread {
            let on = self.on_event.clone();
            frame = frame
                .viewer()
                .picked(w.picked)
                .on_minimize(self.emit_click(WinEvent::Minimise(id)))
                .on_tab_down(move |e, w, cx| {
                    cx.stop_propagation();
                    on(WinEvent::Grab(id, e.position), w, cx)
                });
        }
        if let Some(m) = tab_meta(w) {
            frame = frame.meta(m);
        }
        if let Some(p) = pill(&w.status) {
            frame = frame.pill(p);
        }
        if let Some(t) = &w.turn_time {
            frame = frame.time(t.clone());
        }
        // Scrollbar thumb from the scroll handle (one frame late; fine for a thumb), as fractions
        // of the body under the tab: the scroll viewport's share of it, inset 6 px at each end.
        let b = f32::from(self.scroll.bounds().size.height);
        let body_px = w.rect.h * zoom - tab_h * k;
        if max > px(0.) && b > 0. && body_px > 0. {
            let content = b + f32::from(max);
            let inset = 6. * k / body_px;
            let r = (b / body_px - 2. * inset).max(0.);
            let off = -f32::from(self.scroll.offset().y);
            frame = frame.scrolled(inset + r * off / content, r * b / content);
        }
        let body = if w.kind == WinKind::Thread {
            body
        } else {
            div()
                .size_full()
                .bg(color(VIEWER_SURFACE))
                .child(body)
                .into_any_element()
        };
        let body = if w.tabs.is_empty() {
            body
        } else {
            self.with_tab_strip(body)
        };
        outer.child(scaled(frame.child(body).into_any_element()))
    }

    /// A tabbed Viewer's body under its strip of tabs; the strip scrolls sideways when long.
    fn with_tab_strip(&self, body: AnyElement) -> AnyElement {
        // A View's only tab is its handle: dragging it moves the View.
        let lone = self.win.tabs.len() == 1;
        let n = self.win.tabs.len();
        let win = self.win.id;
        let chips = self.win.tabs.iter().map(|t| {
            let (on, tab) = (self.on_event.clone(), t.id);
            let (fill, ink) = if t.active {
                (VIEWER_SURFACE, TEXT)
            } else {
                (VIEWER_TAB_IDLE, VIEW_CHIP_TEXT)
            };
            div()
                .id(("viewer-tab", t.id as usize))
                .debug_selector({
                    let id = t.id;
                    move || format!("viewer-tab-{id}")
                })
                // Chips shrink to share the strip; a long title ends in an ellipsis and shows
                // in full on hover (owner note, run 7).
                .flex_shrink()
                .min_w(u(36.))
                .max_w(u(VIEW_CHIP_MAX_W))
                .h(u(24.))
                .px(u(10.))
                .flex()
                .items_center()
                .rounded(u(6.))
                .bg(color(fill))
                .when(!t.active, |d| d.hover(|s| s.bg(color(VIEW_CHIP_HOVER))))
                .cursor_pointer()
                .tooltip(ui::text_tip(t.title.clone()))
                .child(
                    // Cut in code: gpui keeps a no-wrap text's first (unbounded) measurement,
                    // so `text_ellipsis` never cut it and the chip just clipped the title (run 7).
                    ui::text(TYPE_LABEL, ink)
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(SharedString::from(crate::viewer::chip_title(
                            &t.title,
                            n,
                            self.win.rect.w,
                        ))),
                )
                .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                    cx.stop_propagation();
                    if lone {
                        on(WinEvent::Select(win), w, cx);
                        on(WinEvent::Grab(win, e.position), w, cx)
                    } else {
                        on(WinEvent::TabGrab(tab, e.position), w, cx)
                    }
                })
                .on_click(self.emit_click(WinEvent::ViewerTab(t.id)))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(("viewer-tabs", self.win.id as usize))
                    .flex_none()
                    .w_full()
                    .flex()
                    .gap(u(4.))
                    .px(u(8.))
                    .py(u(6.))
                    .overflow_hidden()
                    // 1 px hairline between the strip and the code body (V010 §4 look).
                    .border_b_1()
                    .border_color(color(WINDOW_HAIRLINE))
                    .children(chips),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_keys_survive_folding_tool_lines() {
        let reply = || Item::Assistant {
            blocks: vec![],
            attachments: vec![],
            streaming: false,
        };
        let tool = || Item::ToolsFolded(2);
        let open = vec![Item::User(vec![]), tool(), reply(), tool()];
        let folded = vec![Item::User(vec![]), reply(), tool()];
        let a = item_keys(&open, &[Some(1), Some(1), Some(1), Some(1)]);
        let b = item_keys(&folded, &[Some(1), Some(1), Some(1)]);
        assert_eq!(a[2], b[1], "the reply keeps its key");
        assert_eq!(a[0], b[0]);
        // Without node ids (fixtures) each index is its own key.
        let c = item_keys(&open, &[]);
        assert_eq!(c.iter().collect::<HashSet<_>>().len(), 4);
    }

    #[test]
    fn a_chat_follows_only_within_forty_px_of_the_end() {
        let (max, slack) = (px(1000.), px(FOLLOW_SLACK));
        assert!(near_end(px(-1000.), max, slack), "at the end");
        assert!(near_end(px(-961.), max, slack), "39 px up still follows");
        assert!(near_end(px(-960.), max, slack), "40 px up is the edge");
        assert!(!near_end(px(-959.), max, slack), "41 px up stops following");
        assert!(!near_end(px(0.), max, slack), "at the top");
        assert!(
            near_end(px(0.), px(0.), slack),
            "nothing to scroll: still following"
        );
    }

    /// One tool row in a 520 px column: room for a short target beside the long note.
    struct Row(&'static str);

    impl gpui::Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().w(px(520.)).flex().flex_col().child(ui::tool_row(
                13.,
                true,
                [
                    "Write",
                    self.0,
                    "did not apply · User denied in Clerse 0.0s",
                ],
                None,
                ui::ToolMark::Failed,
                0,
            ))
        }
    }

    /// Verify B v1: a long path is cut at its start, so its file name shows; a short one sits
    /// left as before.
    #[gpui::test]
    fn a_long_tool_target_keeps_its_end(cx: &mut gpui::TestAppContext) {
        let bounds = |target: &'static str, cx: &mut gpui::TestAppContext| {
            let (_, cx) = cx.add_window_view(|_, _| Row(target));
            cx.run_until_parked();
            (
                cx.debug_bounds("tool-target").unwrap(),
                cx.debug_bounds("tool-target-box").unwrap(),
            )
        };
        let (text, clip) = bounds("/tmp/clerse-fixture-proj/note.txt", cx);
        assert!(text.origin.x < clip.origin.x, "the start is cut");
        assert!(
            (f32::from(text.right()) - f32::from(clip.right())).abs() < 1.,
            "the end shows: {text:?} in {clip:?}"
        );
        let (text, clip) = bounds("a.txt", cx);
        assert_eq!(
            text.origin.x, clip.origin.x,
            "a short one sits left: {text:?} {clip:?}"
        );
    }

    #[test]
    fn sending_a_message_refollows() {
        let thread = |items| Body::Thread {
            items,
            composer: Composer::Compact {
                placeholder: String::new(),
            },
        };
        let (old, new) = (thread(vec![]), thread(vec![Item::User(vec![])]));
        assert!(sent(&old, &new));
        assert!(!sent(&new, &new), "nothing new");
        assert!(!sent(&new, &old));
    }

    #[test]
    fn a_new_permission_card_refollows() {
        let thread = |items| Body::Thread {
            items,
            composer: Composer::Compact {
                placeholder: String::new(),
            },
        };
        let card = Item::Permission(crate::scene::PermissionCard {
            title: String::new(),
            command: String::new(),
            seconds_left: 0,
            options: vec![],
            preview: vec![],
            preview_more: 0,
        });
        let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
        let win = |items| Win {
            body: thread(items),
            ..base.clone()
        };
        let mut t = ThreadWindow::new(win(vec![]), Default::default(), Rc::new(|_, _, _| {}));
        t.follow_tail = false;
        let apply = |t: &mut ThreadWindow, items| {
            let w = win(items);
            let v = WinView {
                win: &w,
                anchored: vec![],
                stack_back: vec![],
                closed: vec![],
            };
            t.apply(v, false, None);
        };
        apply(&mut t, vec![card.clone()]);
        assert!(t.follow_tail, "a card arrived");
        t.follow_tail = false;
        apply(&mut t, vec![card.clone(), Item::Stopped(None)]);
        assert!(!t.follow_tail, "no new card");
    }
}
