//! Moving a chat or branch by its head (C8; artifact `drag(head, …)`, index.html 2279-2290, a
//! branch's head 3001-3008), and the hold that routes a held pointer to a move or a resize.
//!
//! A left press on a window's head (`HitZone::Head`, the frame's free head row) selects it and
//! starts a [`Move`]; the press on a resize handle starts a `canvas::resize::Resize`. Both live
//! in one [`Hold`], so the workbench has one pointer path: a held move goes to [`Hold`]'s
//! window, the release (caught in the capture phase, wherever the button comes up) ends it.
//!
//! While the button is held the moved windows' top-lefts are session overrides
//! (`UiState::win_pos`): the pointer's move over the zoom, the head kept reachable on screen
//! ([`keep_reachable`]). The release saves them once as placements (`canvas.set`) in ONE undo
//! step, "move chat" (a branch: "move <its name>"), like the artifact's `UNDO.pushL`; a press
//! that did not move saves nothing and leaves no step. The windows start moving only once the
//! pointer travelled [`MOVE_SLOP`], so hand jitter on a double-click (rename, focus) is no move,
//! and the release of a real move does not also count as a click on the head (the workbench's
//! `suppress_head_click`, from [`HoldEnd::Moved`]). A move carries a list of windows
//! ([`carried`]): a chat carries its section (C9, artifact `moveOwned`, index.html 4559), a
//! branch its sub-branches and their Views (artifact `kids`, index.html 3004), every one moved
//! by the same delta; windows with a derived spot get a placement on the release, so
//! the whole section lands where it was dropped. Its frame follows on its own: derive fits it
//! round its windows (`layout::row_fill`).
//!
//! Not ported: the artifact's lift (`.lifted`: scale 1.012 and a deeper shadow while held) and
//! drop (`.dropped`, a 220 ms settle): Rust has no lift shadow token nor a scale transform for
//! a window. No glide either: Rust windows do not glide, so nothing lags the pointer.

use std::collections::{BTreeSet, HashMap};

use clerse_protocol::{Call, CanvasLayout, NodeId, WindowKind};
use clerse_theme::components::HitZone;
use gpui::{Context, CursorStyle, IntoElement, Pixels, Point, Styled, Window, canvas};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::branches::{self, Nudged};
use crate::canvas::layout;
use crate::canvas::paint::size_f;
use crate::canvas::placement;
use crate::canvas::relax::{self, Heading, Mover};
use crate::canvas::resize::Resize;
use crate::canvas::scene::{Rect, SectionId, Win, WinId, WinKind};
use crate::state::Model;

/// How much of a moved window stays on screen across (canvas px): its left part may leave
/// the screen up to this much short of its width, its right part likewise (artifact
/// `keepReachable`, index.html 2274).
pub const REACH_X: f32 = 140.;
/// Its top stays at least this far below the screen's top ...
pub const REACH_TOP: f32 = 4.;
/// ... and this far above its bottom, so its head can be grabbed again.
pub const REACH_BOTTOM: f32 = 48.;
/// Screen px the pointer must travel before a head press starts moving windows, so 1–2 px hand
/// jitter on a double-click is not treated as a move.
pub const MOVE_SLOP: f32 = 4.;

/// What [`Workbench::end_hold`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldEnd {
    /// There was no hold.
    None,
    /// A resize, or a head press that never passed [`MOVE_SLOP`].
    Ended,
    /// A head drag that passed [`MOVE_SLOP`]; its release must not also fire a head click.
    Moved,
}

/// A window held by the pointer: resized by an edge, or moved by its head.
#[derive(Clone, Debug, PartialEq)]
pub enum Hold {
    Resize(Resize),
    Move(Move),
}

impl Hold {
    /// The cursor while held, wherever the pointer goes: the zone's own, a closed hand for a
    /// move (artifact `.cwin-head.dragging { cursor: grabbing }`, index.html 401).
    pub fn cursor(&self) -> CursorStyle {
        match self {
            Hold::Resize(r) => r.zone.cursor(),
            Hold::Move(_) => CursorStyle::ClosedHand,
        }
    }
}

/// A head drag in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    /// The window pressed.
    pub id: WinId,
    /// The pointer where it was pressed (screen px).
    pub from: Point<Pixels>,
    /// The pressed window's size (canvas px), to keep it reachable.
    pub size: (f32, f32),
    /// Every window the move carries ([`carried`]), with its top-left when pressed (canvas px);
    /// the pressed window first.
    pub start: Vec<(WinId, (f32, f32))>,
    /// The dragged window's chat section (when `>= layout::MAIN`), the mover for [`relax::relax`].
    pub section: Option<SectionId>,
    /// The drag's last heading (for near-ties in [`relax::relax`]).
    pub heading: Heading,
    /// True once the pointer travelled at least [`MOVE_SLOP`] screen px from `from`.
    pub moved: bool,
    /// The undo step's name.
    pub label: String,
    /// A chat is moved (with its section), not a branch.
    pub chat: bool,
}

/// The top-left a window at `start` (canvas px) takes when the pointer moved `delta` screen px
/// from the press at camera `zoom`.
pub fn moved(start: (f32, f32), delta: (f32, f32), zoom: f32) -> (f32, f32) {
    (start.0 + delta.0 / zoom, start.1 + delta.1 / zoom)
}

/// The top-left `at` of a window `w` wide (canvas px), pulled back so its head stays reachable
/// in `view`, the canvas rect on screen (canvas px): at least [`REACH_X`] of it across, its top
/// between [`REACH_TOP`] below the screen's top and [`REACH_BOTTOM`] above its bottom. A view
/// too small for that keeps the low bound (artifact `clampN`).
pub fn keep_reachable(at: (f32, f32), w: f32, view: Rect) -> (f32, f32) {
    let clamp = |v: f32, lo: f32, hi: f32| v.max(lo).min(hi.max(lo));
    (
        clamp(at.0, view.x - w + REACH_X, view.x + view.w - REACH_X),
        clamp(at.1, view.y + REACH_TOP, view.y + view.h - REACH_BOTTOM),
    )
}

/// Whether window `w` moves by its head: an open chat or branch window that is a real thread
/// (not the empty project's "New chat", which has no node to save a spot for). A folded window
/// is a tab (a click unparks it). A chat in full screen is refused where the press arrives
/// (`Workbench::start_hold`): full screen is the workbench's, not the window's.
pub fn movable(w: &Win) -> bool {
    w.kind == WinKind::Thread && w.id != crate::derive::EMPTY_WIN && !w.folded
}

/// The undo step's name for moving window `w`: "move chat" for a chat, "move <name>" for a
/// branch (artifact index.html 2290, 3007).
pub fn label(w: &Win, is_chat: bool) -> String {
    if is_chat {
        "move chat".into()
    } else {
        format!("move {}", w.title)
    }
}

/// The windows a move of window `id` carries, `id` first, then the others in drawing order. A
/// chat carries its section: every window drawn in its row, i.e. its branch windows and its
/// Views (artifact `moveOwned`: its free Views, its branches, its tool panel). A branch carries
/// what hangs off it in its row, at any depth: its sub-branches and the Views made at its turns
/// or theirs (artifact `kids`, index.html 3004). `owner(w)` is the window `w` hangs off: a
/// branch's parent window, a View's window (where it was made); `None` for a chat. Windows of
/// other rows, the Parked column and pinned files never ride along.
///
/// Rust has no "loose" View (the artifact's Add-menu View that no chat owns): every View is
/// drawn in the row of the chat it was made at and its frame holds it, so it moves with it.
pub fn carried(
    windows: &[Win],
    id: WinId,
    is_chat: bool,
    owner: impl Fn(WinId) -> Option<WinId>,
) -> Vec<WinId> {
    let Some(section) = windows.iter().find(|w| w.id == id).and_then(|w| w.section) else {
        return vec![id];
    };
    // At most one step per window: a chain longer than that would be a cycle.
    let hangs_off = |w: WinId| {
        std::iter::successors(owner(w), |&u| owner(u))
            .take(windows.len())
            .any(|u| u == id)
    };
    let rest = windows
        .iter()
        .filter(|w| w.id != id && w.section == Some(section) && (is_chat || hangs_off(w.id)))
        .map(|w| w.id);
    std::iter::once(id).chain(rest).collect()
}

/// The carried windows of `start` (the pressed one first) when the pressed one is at `at`:
/// every one moved by the same delta as it.
pub fn shifted(start: &[(WinId, (f32, f32))], at: (f32, f32)) -> Vec<(WinId, (f32, f32))> {
    let Some(&(_, from)) = start.first() else {
        return vec![];
    };
    let (dx, dy) = (at.0 - from.0, at.1 - from.1);
    start
        .iter()
        .map(|&(id, (x, y))| (id, (x + dx, y + dy)))
        .collect()
}

/// The windows of `start` that a drag left somewhere else, at their new top-lefts: their
/// overrides in `pos` (the drag's) are taken out either way.
pub fn landed(
    start: &[(WinId, (f32, f32))],
    pos: &mut HashMap<WinId, (f32, f32)>,
) -> Vec<(WinId, (f32, f32))> {
    start
        .iter()
        .filter_map(|&(id, from)| pos.remove(&id).filter(|&to| to != from).map(|to| (id, to)))
        .collect()
}

/// What a drop moves besides the dropped windows `to` (artifact `relax`, index.html 4762, after
/// a chat or branch drop 2290, 3007, or a new branch 3038), all saved together:
/// 1. In every chat, branches covered by their chat, one of its Views or a branch above them are
///    nudged clear (`branches::nudge`); the `pinned` ones (the dragged branch and its
///    sub-branches, or the new branch) stay. In a chat where something was nudged, and in the
///    mover's chat, every branch without its own spot (`has_spot`) is kept where it is drawn,
///    so it is placed once, like the artifact's `b.pos` (`canvas::branches` doc).
/// 2. Then every other chat section that [`relax::relax`] pushes out of the way moves whole (its
///    chat, branches, Views) by its delta.
///
/// `is_branch(id)`: a thread window that is a branch, not a chat. Nothing moves when `to` is
/// empty, and nothing besides `to` without a `mover`: the dropped windows are in no chat section
/// (Parked, Pinned), so they take no part in a nudge or a push, and any overlap left between
/// chats (a relax after a section grew is deferred, the artifact's runs all the time) is not this
/// drop's to sweep into its undo step (R-A4).
pub fn with_pushes(
    windows: &[Win],
    to: Vec<(WinId, (f32, f32))>,
    mover: Option<Mover>,
    pinned: &[WinId],
    is_branch: impl Fn(WinId) -> bool,
    has_spot: impl Fn(WinId) -> bool,
) -> Vec<(WinId, (f32, f32))> {
    let size = |id: WinId| {
        (windows.iter().find(|w| w.id == id)).map_or((0., 0.), |w| (w.rect.w, w.rect.h))
    };
    let to = to
        .into_iter()
        .map(|(id, (x, y))| {
            let (w, h) = size(id);
            (id, Rect { x, y, w, h })
        })
        .collect();
    push_rects(windows, to, mover, pinned, is_branch, has_spot)
        .into_iter()
        .map(|(id, r)| (id, (r.x, r.y)))
        .collect()
}

/// [`with_pushes`] for windows that also change size (Tidy's tiles): `to` holds their whole new
/// rects, and so does the result.
pub fn push_rects(
    windows: &[Win],
    to: Vec<(WinId, Rect)>,
    mover: Option<Mover>,
    pinned: &[WinId],
    is_branch: impl Fn(WinId) -> bool,
    has_spot: impl Fn(WinId) -> bool,
) -> Vec<(WinId, Rect)> {
    if to.is_empty() || mover.is_none() {
        return to;
    }
    let mut order: Vec<WinId> = to.iter().map(|&(id, _)| id).collect();
    let mut at: HashMap<WinId, Rect> = to.into_iter().collect();
    let rect_of = |w: &Win, at: &HashMap<WinId, Rect>| at.get(&w.id).copied().unwrap_or(w.rect);
    // A new rect for `id`; the first one for it adds it to the output, in order.
    fn set(order: &mut Vec<WinId>, at: &mut HashMap<WinId, Rect>, id: WinId, r: Rect) {
        if at.insert(id, r).is_none() {
            order.push(id);
        }
    }
    let pref = mover.and_then(|m| m.dir);
    let sections: BTreeSet<SectionId> = windows
        .iter()
        .filter_map(|w| w.section.filter(|&s| s >= layout::MAIN))
        .collect();
    for s in sections {
        let in_s: Vec<&Win> = windows.iter().filter(|w| w.section == Some(s)).collect();
        let thread = |w: &&&Win| w.kind == WinKind::Thread;
        let Some(chat) = in_s.iter().find(|w| thread(w) && !is_branch(w.id)) else {
            continue;
        };
        let chat = rect_of(chat, &at);
        let views: Vec<Rect> = (in_s.iter())
            .filter(|w| !thread(w))
            .map(|w| rect_of(w, &at))
            .collect();
        let bs: Vec<&Win> = (in_s.iter())
            .filter(|w| thread(w) && is_branch(w.id))
            .copied()
            .collect();
        let mut nudged: Vec<Nudged> = bs
            .iter()
            .map(|w| Nudged {
                rect: rect_of(w, &at),
                pinned: pinned.contains(&w.id),
            })
            .collect();
        let moved = branches::nudge(chat, &views, &mut nudged, pref);
        let settle = moved || mover.is_some_and(|m| m.section == s);
        for (w, n) in bs.iter().zip(&nudged) {
            let keep = settle && !has_spot(w.id) && !at.contains_key(&w.id);
            if n.rect != rect_of(w, &at) || keep {
                set(&mut order, &mut at, w.id, n.rect);
            }
        }
    }
    let dropped: Vec<(WinId, Rect)> = order.iter().map(|id| (*id, at[id])).collect();
    let deltas = relax::relax(&relax::sections_from_windows(windows, &dropped), mover);
    for w in windows {
        if let Some(&(dx, dy)) = w.section.and_then(|s| deltas.get(&s)) {
            let r = rect_of(w, &at);
            let moved = Rect {
                x: r.x + dx,
                y: r.y + dy,
                ..r
            };
            set(&mut order, &mut at, w.id, moved);
        }
    }
    order.iter().map(|id| (*id, at[id])).collect()
}

/// The window that window `w` belongs to in `model`: a branch's parent window (the chat or a branch),
/// a View's window (where it was made); `None` for a chat or a window `model` does not know.
/// `win_of_node`: the window showing each node (`Derived::win_of_node`).
pub fn owner_in(model: &Model, win_of_node: &HashMap<NodeId, WinId>, w: WinId) -> Option<WinId> {
    let node = match crate::viewer::view_of_win(w) {
        Some(v) => model.views.iter().find(|x| x.id == v)?.node_id,
        None => model.nodes[model.index_of(w as NodeId)?].parent_id,
    };
    win_of_node.get(&node?).copied()
}

/// [`with_pushes`] for `model`'s windows: a branch is a thread whose head node has a parent; a
/// window has its own spot when the saved layout places it.
pub fn with_pushes_in(
    model: &Model,
    windows: &[Win],
    to: Vec<(WinId, (f32, f32))>,
    mover: Option<Mover>,
    pinned: &[WinId],
) -> Vec<(WinId, (f32, f32))> {
    with_pushes(
        windows,
        to,
        mover,
        pinned,
        |id| is_branch_in(model, id),
        |id| has_spot_in(model, id),
    )
}

/// A thread window of `model` that is a branch: its head node has a parent.
pub fn is_branch_in(model: &Model, id: WinId) -> bool {
    (model.index_of(id as NodeId)).is_some_and(|i| model.nodes[i].parent_id.is_some())
}

/// Window `id` has a placement in `model`'s saved layout.
pub fn has_spot_in(model: &Model, id: WinId) -> bool {
    (model.layout.as_ref()).is_some_and(|l| placement::find(l, id).is_some())
}

/// Save windows `to` (their new top-lefts) as placements in one undo step named `label` (none
/// with `None`: a new branch's first spot); each keeps its stored size, or its derived one (0)
/// when it has none. Nothing (no call, no step) when no placement changed. `windows` are as
/// drawn before the move ([`save_rects`]).
pub fn save_move(
    model: &mut Model,
    windows: &[Win],
    to: &[(WinId, (f32, f32))],
    label: Option<&str>,
) -> Vec<Call> {
    save_move_from(model, windows, &[], to, label)
}

/// [`save_move`] for windows drawn mid-drag: `start` holds where the dragged ones were drawn
/// before it (their top-lefts when pressed).
fn save_move_from(
    model: &mut Model,
    windows: &[Win],
    start: &[(WinId, (f32, f32))],
    to: &[(WinId, (f32, f32))],
    label: Option<&str>,
) -> Vec<Call> {
    let saved: CanvasLayout = model.layout.clone().unwrap_or_default();
    let rects: HashMap<WinId, Rect> = to
        .iter()
        .map(|&(id, (x, y))| {
            let (w, h) = placement::find(&saved, id).map_or((0., 0.), |p| (p.w as f32, p.h as f32));
            (id, Rect { x, y, w, h })
        })
        .collect();
    save_rects_from(model, windows, start, &rects, label)
}

/// Save windows as placements at `rects` (a size of 0 keeps the derived one) in one undo step
/// named `label` (none with `None`). Nothing (no call, no step) when no placement changed.
/// `windows` are as drawn before the step: the undo of a window's first placement puts it back
/// at its drawn spot when a resize since gave it a size ([`crate::undo::Placements::applied`]).
pub fn save_rects(
    model: &mut Model,
    windows: &[Win],
    rects: &HashMap<WinId, Rect>,
    label: Option<&str>,
) -> Vec<Call> {
    save_rects_from(model, windows, &[], rects, label)
}

/// [`save_rects`], where `start` overrides the drawn top-left of windows held mid-drag.
fn save_rects_from(
    model: &mut Model,
    windows: &[Win],
    start: &[(WinId, (f32, f32))],
    rects: &HashMap<WinId, Rect>,
    label: Option<&str>,
) -> Vec<Call> {
    if rects.is_empty() {
        return vec![];
    }
    let saved: CanvasLayout = model.layout.clone().unwrap_or_default();
    let nodes = &model.nodes;
    let is_root = |w: WinId| {
        nodes
            .iter()
            .any(|n| n.id as WinId == w && n.parent_id.is_none())
    };
    let layout = placement::place(&saved, windows, rects, is_root);
    // A window gone before the release (deleted by a daemon event) has no placement to change.
    if layout.windows == saved.windows {
        return vec![];
    }
    let Some(label) = label else {
        return model.set_layout(layout, None);
    };
    let drawn = |kind: WindowKind, id: i64| {
        let win = match kind {
            WindowKind::View => crate::viewer::view_win(id),
            _ => id as WinId,
        };
        let held = start.iter().find(|&&(w, _)| w == win).map(|&(_, at)| at);
        let at = held.or_else(|| {
            let w = windows.iter().find(|w| w.id == win)?;
            Some((w.rect.x, w.rect.y))
        })?;
        Some((at.0 as f64, at.1 as f64))
    };
    model.set_layout_moved(layout, label, drawn)
}

/// An empty element that, while drawn, sets the cursor of the whole window to `style` (over
/// any element's own), so a held drag keeps its cursor wherever the pointer goes.
pub fn hold_cursor(style: CursorStyle) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, w, _| w.set_window_cursor_style(style),
    )
    .absolute()
    .size_0()
}

impl Workbench {
    /// A left press on hit zone `zone` of window `id` at screen point `at`: a move by the head,
    /// or a resize by an edge. A hold that starts stops a camera glide (like a pan), so the
    /// camera does not slide on under the held window and pull it off the pointer.
    pub(crate) fn start_hold(&mut self, id: WinId, zone: HitZone, at: Point<Pixels>) {
        match zone {
            // A chat in full screen does not move by its head (artifact `box.before`, 2288).
            HitZone::Head if self.expanded_win() == Some(id) => {}
            HitZone::Head => self.start_move(id, at),
            _ => self.start_resize(id, zone, at),
        }
        if self.win_hold.is_some() {
            self.glide = None;
            self.camera_auto = false;
        }
    }

    /// The held pointer moved to `to`.
    pub(crate) fn hold_moved(
        &mut self,
        to: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.on_canvas() {
            self.cancel_hold();
            return cx.notify();
        }
        match &self.win_hold {
            Some(Hold::Resize(r)) => {
                let r = *r;
                self.resize_window(r, to, cx)
            }
            Some(Hold::Move(_)) => self.move_window(to, window, cx),
            None => {}
        }
    }

    /// The button came up: the hold ends, saved once if it changed anything.
    pub(crate) fn end_hold(&mut self) -> HoldEnd {
        match self.win_hold.take() {
            Some(Hold::Resize(r)) => {
                self.end_resize(r);
                HoldEnd::Ended
            }
            Some(Hold::Move(m)) => {
                let moved = m.moved;
                self.end_move(m);
                if moved {
                    HoldEnd::Moved
                } else {
                    HoldEnd::Ended
                }
            }
            None => HoldEnd::None,
        }
    }

    /// Abandon an active hold without saving, dropping any in-flight size or position overrides.
    pub(crate) fn cancel_hold(&mut self) {
        let Some(hold) = self.win_hold.take() else {
            return;
        };
        match &hold {
            Hold::Resize(r) => self.cancel_expanded_resize(*r),
            // The button is still down on the head: its release must not click it.
            Hold::Move(m) if m.moved => self.suppress_head_click = true,
            Hold::Move(_) => {}
        }
        if let Some(l) = self.live_mut() {
            match hold {
                Hold::Resize(r) => {
                    l.ui.win_size.remove(&r.id);
                }
                Hold::Move(m) => {
                    for (id, _) in &m.start {
                        l.ui.win_pos.remove(id);
                    }
                }
            }
            l.dirty = true;
        }
    }

    /// A press on the head of window `id` (live mode, [`movable`]): the move starts from where it
    /// is drawn.
    fn start_move(&mut self, id: WinId, at: Point<Pixels>) {
        let Some(w) = self.scene.windows.iter().find(|w| w.id == id) else {
            return;
        };
        let Some(l) = self.live_ref().filter(|_| movable(w)) else {
            return;
        };
        let is_chat = l
            .model
            .nodes
            .iter()
            .any(|n| n.id as WinId == id && n.parent_id.is_none());
        let windows = &self.scene.windows;
        let owner = |w: WinId| owner_in(&l.model, &l.win_of_node, w);
        let start = carried(windows, id, is_chat, owner)
            .into_iter()
            .filter_map(|c| windows.iter().find(|w| w.id == c))
            .map(|c| (c.id, (c.rect.x, c.rect.y)))
            .collect();
        let section = w.section.filter(|&s| s >= layout::MAIN);
        self.win_hold = Some(Hold::Move(Move {
            id,
            from: at,
            size: (w.rect.w, w.rect.h),
            start,
            section,
            heading: Heading::default(),
            moved: false,
            label: label(w, is_chat),
            chat: is_chat,
        }));
    }

    /// The held head moved to `to`: the pressed window follows the pointer, kept reachable on
    /// screen, and every carried window moves by the same amount (session overrides).
    fn move_window(&mut self, to: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let (w, h) = size_f(window.viewport_size());
        let view = self.camera.visible(chrome::canvas_rect(w, h));
        let zoom = self.camera.zoom;
        let Some(Hold::Move(m)) = &mut self.win_hold else {
            return;
        };
        let Some(&(_, start)) = m.start.first() else {
            return;
        };
        let d = to - m.from;
        if !m.moved {
            if f32::from(d.x).hypot(f32::from(d.y)) < MOVE_SLOP {
                return;
            }
            m.moved = true;
        }
        let at = keep_reachable(
            moved(start, (f32::from(d.x), f32::from(d.y)), zoom),
            m.size.0,
            view,
        );
        m.heading.feed(at.0 - start.0, at.1 - start.1);
        let spots = shifted(&m.start, at);
        if let Some(l) = self.live_mut() {
            l.ui.win_pos.extend(spots);
            l.dirty = true;
            cx.notify();
        }
    }

    /// The head came up: the windows the drag left elsewhere — plus any other chat sections
    /// [`relax::relax`] pushes clear of the dropped section — are saved once in one undo step; a
    /// press without a move saves nothing.
    fn end_move(&mut self, m: Move) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let to = landed(&m.start, &mut l.ui.win_pos);
        let mover = m.section.zip(m.start.first()).zip(to.first()).map(
            |((section, &(_, from)), &(_, at))| {
                let dir = m
                    .heading
                    .dir()
                    .unwrap_or_else(|| relax::dir_of(at.0 - from.0, at.1 - from.1));
                Mover {
                    section,
                    dir: Some(dir),
                }
            },
        );
        // A dragged branch and what it carried stay; the other branches yield (artifact `bPin`).
        let pinned: Vec<WinId> = if m.chat {
            vec![]
        } else {
            m.start.iter().map(|&(id, _)| id).collect()
        };
        let to = with_pushes_in(&l.model, &self.scene.windows, to, mover, &pinned);
        for &(id, _) in &to {
            l.ui.win_pos.remove(&id);
        }
        let calls = save_move_from(
            &mut l.model,
            &self.scene.windows,
            &m.start,
            &to,
            Some(&m.label),
        );
        l.send_all(calls);
        l.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Body, TabStatus};
    use crate::state::tests::node;
    use clerse_protocol::{Project, Role, WindowKind, WindowPlacement};
    use serde_json::json;

    #[test]
    fn a_move_is_the_pointers_move_over_the_zoom() {
        assert_eq!(moved((100., 200.), (60., -40.), 1.), (160., 160.));
        assert_eq!(moved((100., 200.), (60., -40.), 0.5), (220., 120.));
        assert_eq!(moved((-30., 10.), (0., 0.), 0.8), (-30., 10.));
    }

    const VIEW: Rect = Rect {
        x: -100.,
        y: 50.,
        w: 1000.,
        h: 800.,
    };

    #[test]
    fn a_window_in_view_is_not_pulled_back() {
        assert_eq!(keep_reachable((300., 400.), 600., VIEW), (300., 400.));
    }

    #[test]
    fn a_dragged_window_keeps_140_px_on_screen_and_its_head_reachable() {
        // Off the left: its right 140 px stay on screen.
        assert_eq!(
            keep_reachable((-2000., 400.), 600., VIEW).0,
            -100. - 600. + 140.
        );
        // Off the right: its left 140 px stay.
        assert_eq!(keep_reachable((5000., 400.), 600., VIEW).0, 900. - 140.);
        // Above the top: 4 px below it; below the bottom: 48 px above it.
        assert_eq!(keep_reachable((0., -900.), 600., VIEW).1, 54.);
        assert_eq!(keep_reachable((0., 9000.), 600., VIEW).1, 850. - 48.);
    }

    #[test]
    fn a_view_too_small_keeps_the_low_bound() {
        let tiny = Rect {
            x: 0.,
            y: 0.,
            w: 100.,
            h: 30.,
        };
        // A 100 px window in a 100 x 30 view: hi < lo on both axes (x: 40 > -40, y: 4 > -18),
        // so the low bound wins, as `clampN`.
        assert_eq!(keep_reachable((500., 500.), 100., tiny), (40., 4.));
    }

    fn win(id: WinId, kind: WinKind, title: &str) -> Win {
        Win {
            id,
            section: None,
            kind,
            title: title.into(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            mode: None,
            folded: false,
            stack: None,
            dimmed: false,
            scroll_end: false,
            picked: false,
            linked: false,
            tabs: vec![],
            about: None,
            agents: None,
            scale: 1.,
            branch: None,
            chat: false,
            rect: Rect {
                x: 10.,
                y: 20.,
                w: 600.,
                h: 500.,
            },
            body: Body::Empty,
        }
    }

    #[test]
    fn only_a_real_open_thread_moves() {
        assert!(movable(&win(1, WinKind::Thread, "a")));
        assert!(!movable(&win(
            crate::derive::EMPTY_WIN,
            WinKind::Thread,
            "New chat"
        )));
        assert!(!movable(&Win {
            folded: true,
            ..win(1, WinKind::Thread, "a")
        }));
        assert!(!movable(&win(
            crate::viewer::view_win(1),
            WinKind::Diff,
            "v"
        )));
    }

    #[test]
    fn a_chat_move_says_move_chat_and_a_branch_its_name() {
        assert_eq!(label(&win(1, WinKind::Thread, "main"), true), "move chat");
        assert_eq!(
            label(&win(5, WinKind::Thread, "second"), false),
            "move second"
        );
    }

    /// A window `id` of `kind` drawn in section `s`.
    fn in_section(id: WinId, kind: WinKind, s: crate::canvas::scene::SectionId) -> Win {
        Win {
            section: Some(s),
            ..win(id, kind, "w")
        }
    }

    /// C9 and R-A3 #4. The branch case used to assert "a branch moves alone" (C8); a branch now
    /// carries what hangs off it, like the artifact's `kids`.
    #[test]
    fn a_chat_carries_its_section_and_a_branch_what_hangs_off_it() {
        use crate::canvas::layout::{PARKED, PINNED, chat_section};
        let (row, next) = (chat_section(0), chat_section(1));
        let view = crate::viewer::view_win;
        let windows = [
            in_section(5, WinKind::Thread, row), // a branch of chat 1, before it in the list
            in_section(1, WinKind::Thread, row),
            in_section(view(3), WinKind::Diff, row), // the chat's View
            in_section(8, WinKind::Thread, row),     // a branch of the branch
            in_section(view(4), WinKind::Note, row), // the branch's View
            in_section(view(7), WinKind::Diff, row), // the sub-branch's View
            in_section(20, WinKind::Thread, next),   // another chat and its View
            in_section(view(9), WinKind::Diff, next),
            in_section(6, WinKind::Thread, PARKED), // a parked branch of the branch
            in_section(crate::derive::pinned_win(0), WinKind::File, PINNED),
        ];
        let owners = HashMap::from([
            (5, 1),
            (view(3), 1),
            (8, 5),
            (view(4), 5),
            (view(7), 8),
            (view(9), 20),
            (6, 5),
        ]);
        let owner = |w: WinId| owners.get(&w).copied();
        assert_eq!(
            carried(&windows, 1, true, owner),
            [1, 5, view(3), 8, view(4), view(7)],
            "the chat first, then its row in drawing order"
        );
        assert_eq!(carried(&windows, 20, true, owner), [20, view(9)]);
        assert_eq!(
            carried(&windows, 5, false, owner),
            [5, 8, view(4), view(7)],
            "a branch carries its sub-branch and their Views, not the chat's View nor a parked one"
        );
        assert_eq!(carried(&windows, 8, false, owner), [8, view(7)]);
        assert_eq!(
            carried(&[win(1, WinKind::Thread, "main")], 1, true, owner),
            [1],
            "a window in no section carries nothing"
        );
    }

    /// An owner chain that loops (never from a real tree) ends instead of spinning.
    #[test]
    fn a_looping_owner_chain_carries_nothing_extra() {
        let row = crate::canvas::layout::chat_section(0);
        let windows = [
            in_section(5, WinKind::Thread, row),
            in_section(6, WinKind::Thread, row),
            in_section(7, WinKind::Thread, row),
        ];
        let owner = |w: WinId| match w {
            6 => Some(7),
            7 => Some(6),
            _ => None,
        };
        assert_eq!(carried(&windows, 5, false, owner), [5]);
    }

    #[test]
    fn every_carried_window_moves_by_the_pressed_ones_delta() {
        let start = [(1, (382., 124.)), (5, (1186., 1050.)), (7, (-40.5, 300.))];
        assert_eq!(
            shifted(&start, (282., 199.)),
            [(1, (282., 199.)), (5, (1086., 1125.)), (7, (-140.5, 375.))]
        );
        assert_eq!(shifted(&start, (382., 124.)), start, "no move, no change");
        assert_eq!(shifted(&[], (1., 1.)), []);
    }

    #[test]
    fn landed_keeps_only_what_moved_and_takes_the_overrides() {
        let start = vec![(1, (10., 20.)), (2, (0., 0.))];
        let mut pos = HashMap::from([(1, (40., 20.)), (2, (0., 0.)), (9, (1., 1.))]);
        assert_eq!(landed(&start, &mut pos), vec![(1, (40., 20.))]);
        assert_eq!(
            pos,
            HashMap::from([(9, (1., 1.))]),
            "the drag's overrides go"
        );
    }

    /// A connected model with project 1 open: chat 1 (a stored 700 x 400 placement) with
    /// branch 5.
    fn model() -> Model {
        let mut m = Model::new("/w");
        m.on_connected();
        let p = Project {
            id: 1,
            path: "/w".into(),
            name: "w".into(),
            created_at: 0,
            ..Default::default()
        };
        m.on_response(&Call::ProjectList {}, Ok(json!([p])));
        let nodes = vec![node(1, None, Role::User), node(5, Some(1), Role::User)];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        let layout = CanvasLayout {
            sections: vec![],
            camera: None,
            windows: vec![WindowPlacement {
                kind: WindowKind::Chat,
                id: 1,
                x: 10.,
                y: 20.,
                w: 700.,
                h: 400.,
            }],
        };
        m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(layout)));
        m
    }

    fn spot(m: &Model, kind: WindowKind, id: i64) -> Option<(f64, f64, f64, f64)> {
        m.layout
            .as_ref()?
            .windows
            .iter()
            .find(|p| p.kind == kind && p.id == id)
            .map(|p| (p.x, p.y, p.w, p.h))
    }

    #[test]
    fn a_drag_is_one_undo_step_that_undo_puts_back_and_redo_moves_again() {
        let mut m = model();
        let wins = [
            win(1, WinKind::Thread, "main"),
            win(5, WinKind::Thread, "second"),
        ];
        let calls = save_move(&mut m, &wins, &[(1, (70., -20.))], Some("move chat"));
        assert!(
            matches!(&calls[..], [Call::CanvasSet { project_id: 1, .. }]),
            "{calls:?}"
        );
        // The chat keeps its stored size; the branch has no placement yet.
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((70., -20., 700., 400.)));
        let calls = save_move(&mut m, &wins, &[(5, (900., 30.))], Some("move second"));
        assert_eq!(calls.len(), 1);
        assert_eq!(
            spot(&m, WindowKind::Branch, 5),
            Some((900., 30., 0., 0.)),
            "derived size"
        );
        m.undo();
        assert_eq!(
            spot(&m, WindowKind::Branch, 5),
            None,
            "undo takes the branch move back"
        );
        assert_eq!(m.status, "undid move second");
        m.undo();
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((10., 20., 700., 400.)));
        m.redo();
        assert_eq!(
            spot(&m, WindowKind::Chat, 1),
            Some((70., -20., 700., 400.)),
            "redo"
        );
    }

    /// C9: a chat dragged with its section saves every window in one `canvas.set` and one undo
    /// step: the chat keeps its stored size, its branch and View (derived spots until now) get
    /// placements of the derived size; undo takes them all back (the branch and View derived
    /// again), redo places them all again.
    #[test]
    fn a_section_move_is_one_step_that_undo_and_redo_take_whole() {
        let mut m = model();
        let view = crate::viewer::view_win(3);
        let wins = [
            win(1, WinKind::Thread, "main"),
            win(5, WinKind::Thread, "second"),
            win(view, WinKind::Diff, "v"),
        ];
        let start = [(1, (10., 20.)), (5, (600., 546.)), (view, (1300., 20.))];
        let to = shifted(&start, (70., -20.));
        let calls = save_move(&mut m, &wins, &to, Some("move chat"));
        assert!(
            matches!(&calls[..], [Call::CanvasSet { project_id: 1, .. }]),
            "one save for the section: {calls:?}"
        );
        let moved = |m: &Model| {
            [
                spot(m, WindowKind::Chat, 1),
                spot(m, WindowKind::Branch, 5),
                spot(m, WindowKind::View, 3),
            ]
        };
        let all_moved = [
            Some((70., -20., 700., 400.)),
            Some((660., 506., 0., 0.)),
            Some((1360., -20., 0., 0.)),
        ];
        assert_eq!(moved(&m), all_moved);
        m.undo();
        assert_eq!(m.status, "undid move chat");
        assert_eq!(
            moved(&m),
            [Some((10., 20., 700., 400.)), None, None],
            "one undo puts the whole section back"
        );
        m.redo();
        assert_eq!(moved(&m), all_moved, "one redo moves it all again");
    }

    #[test]
    fn a_press_without_a_move_saves_nothing_and_leaves_no_step() {
        let mut m = model();
        let wins = [win(1, WinKind::Thread, "main")];
        assert_eq!(save_move(&mut m, &wins, &[], Some("move chat")), vec![]);
        assert_eq!(m.undo(), vec![], "nothing to undo");
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((10., 20., 700., 400.)));
    }

    /// R-A3 #7: a drag whose window went away before the release (a daemon event deleted the
    /// branch) leaves the layout as saved: no `canvas.set`, no dead undo step.
    #[test]
    fn a_drop_that_changes_no_placement_saves_nothing_and_leaves_no_step() {
        let mut m = model();
        let wins = [win(1, WinKind::Thread, "main")];
        assert_eq!(
            save_move(&mut m, &wins, &[(5, (900., 30.))], Some("move second")),
            vec![]
        );
        assert_eq!(m.undo(), vec![], "nothing to undo");
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((10., 20., 700., 400.)));
        assert_eq!(spot(&m, WindowKind::Branch, 5), None);
    }

    /// C10: dropping chat 1 onto chat 2 pushes chat 2 and its whole section (its View too) clear
    /// of chat 1 in one `canvas.set` and one undo step; undo restores both chats.
    #[test]
    fn dropping_a_chat_onto_another_pushes_its_whole_section_in_one_undo_step() {
        use crate::canvas::layout::chat_section;
        use crate::canvas::relax::Dir;
        let mut m = model();
        let nodes = vec![node(1, None, Role::User), node(20, None, Role::User)];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        let view = crate::viewer::view_win(9);
        let at = |id, kind, s, x, y| Win {
            rect: Rect {
                x,
                y,
                w: 400.,
                h: 300.,
            },
            ..in_section(id, kind, s)
        };
        let wins = [
            at(1, WinKind::Thread, chat_section(0), 0., 0.),
            at(20, WinKind::Thread, chat_section(1), 0., 420.),
            at(view, WinKind::Diff, chat_section(1), 460., 420.),
        ];
        // Drop chat 1 at (0, 260) — overlapping chat 2 at (0, 420) by 140 px + GAP 80 = 220 px down.
        let to = with_pushes_in(
            &m,
            &wins,
            vec![(1, (0., 260.))],
            Some(Mover {
                section: chat_section(0),
                dir: Some(Dir::Down),
            }),
            &[],
        );
        let calls = save_move(&mut m, &wins, &to, Some("move chat"));
        assert!(
            matches!(&calls[..], [Call::CanvasSet { project_id: 1, .. }]),
            "one save for drop + push: {calls:?}"
        );
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((0., 260., 700., 400.)));
        assert_eq!(
            spot(&m, WindowKind::Chat, 20),
            Some((0., 640., 0., 0.)),
            "chat 2 pushed down 220 px, derived size kept"
        );
        assert_eq!(
            spot(&m, WindowKind::View, 9),
            Some((460., 640., 0., 0.)),
            "chat 2's View pushed by the same delta"
        );
        m.undo();
        assert_eq!(m.status, "undid move chat");
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((10., 20., 700., 400.)));
        assert_eq!(spot(&m, WindowKind::Chat, 20), None, "derived again");
        assert_eq!(spot(&m, WindowKind::View, 9), None, "derived again");
    }

    /// R-A4 #3: a drop with no mover (a Parked or Pinned window, in no chat section) moves only
    /// the dropped window. Two chats that already overlap (a deferred relax after a section
    /// grew) are not pushed apart under its "move" undo step: nothing the drop did made them
    /// collide, since a window outside every chat section takes no part in relax or nudge.
    #[test]
    fn a_drop_with_no_mover_leaves_old_chat_overlaps_alone() {
        use crate::canvas::layout::{PARKED, chat_section};
        let at = |id, s, x, y| Win {
            rect: Rect {
                x,
                y,
                w: 400.,
                h: 300.,
            },
            ..in_section(id, WinKind::Thread, s)
        };
        let wins = [
            at(1, chat_section(0), 0., 0.),
            at(20, chat_section(1), 0., 100.),
            at(30, PARKED, -900., 0.),
        ];
        let to = vec![(30, (-900., 400.))];
        assert_eq!(
            with_pushes(&wins, to.clone(), None, &[], |_| false, |_| false),
            to,
            "chat 20 stays where it overlaps chat 1"
        );
    }

    /// C13: a branch dropped onto its sibling stays (pinned); the sibling takes the shortest
    /// allowed way clear (up beside the chat here: down is longer, left would leave its right
    /// side within 60 px of the chat). The chat's other unsaved branch is kept where it is
    /// drawn. One `canvas.set`, one undo step that puts every one back.
    #[test]
    fn a_branch_dropped_on_its_sibling_nudges_it_in_the_same_undo_step() {
        use crate::canvas::layout::MAIN;
        let mut m = model();
        let nodes = vec![
            node(1, None, Role::User),
            node(5, Some(1), Role::User),
            node(6, Some(1), Role::User),
            node(7, Some(1), Role::User),
        ];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        let at = |id, x, y, w, h| Win {
            rect: Rect { x, y, w, h },
            ..in_section(id, WinKind::Thread, MAIN)
        };
        let wins = [
            at(1, 10., 20., 700., 400.),
            at(5, 734., 444., 600., 500.),
            at(6, 734., 968., 600., 500.),
            at(7, 1400., 444., 300., 200.),
        ];
        let mover = Some(Mover {
            section: MAIN,
            dir: Some(relax::Dir::Up),
        });
        let to = with_pushes_in(&m, &wins, vec![(6, (734., 500.))], mover, &[6]);
        let calls = save_move(&mut m, &wins, &to, Some("move six"));
        assert!(
            matches!(&calls[..], [Call::CanvasSet { project_id: 1, .. }]),
            "one save for the drop and the nudge: {calls:?}"
        );
        let spots = |m: &Model| [5, 6, 7].map(|id| spot(m, WindowKind::Branch, id));
        assert_eq!(
            spots(&m),
            [
                Some((734., 500. - 500. - 22., 0., 0.)),
                Some((734., 500., 0., 0.)),
                Some((1400., 444., 0., 0.)),
            ],
            "5 nudged up clear, 6 where dropped, 7 kept where drawn"
        );
        m.undo();
        assert_eq!(m.status, "undid move six");
        assert_eq!(spots(&m), [None, None, None], "one undo puts all back");
    }

    /// F1b (Fable review): placements saved after a move by steps that are not undoable (a
    /// resize, a new View's first spot, the camera) survive its undo and its redo: the step puts
    /// back only what it moved, onto the layout as it is then.
    #[test]
    fn undo_and_redo_of_a_move_keep_what_was_saved_since() {
        let mut m = model();
        let view = crate::viewer::view_win(3);
        let wins = [
            win(1, WinKind::Thread, "main"),
            win(5, WinKind::Thread, "second"),
            win(view, WinKind::Diff, "v"),
        ];
        save_move(&mut m, &wins, &[(1, (70., -20.))], Some("move chat"));
        // A resize of the moved chat and of the branch (not undo steps).
        let r = |x, y, w, h| Rect { x, y, w, h };
        let resized = HashMap::from([
            (1, r(70., -20., 800., 450.)),
            (5, r(600., 546., 500., 300.)),
        ]);
        save_rects(&mut m, &wins, &resized, None);
        // A new View's first spot, then the camera comes to rest.
        let mut l = m.layout.clone().unwrap();
        l.windows.push(WindowPlacement {
            kind: WindowKind::View,
            id: 3,
            x: 1300.,
            y: 20.,
            w: 0.,
            h: 0.,
        });
        m.set_layout(l, None);
        let mut l = m.layout.clone().unwrap();
        let cam = clerse_protocol::Camera {
            x: 5.,
            y: 6.,
            zoom: 0.8,
        };
        l.camera = Some(cam);
        m.set_layout(l, None);
        let kept = |m: &Model| {
            (
                spot(m, WindowKind::Branch, 5),
                spot(m, WindowKind::View, 3),
                m.layout.as_ref().unwrap().camera,
            )
        };
        let later = (
            Some((600., 546., 500., 300.)),
            Some((1300., 20., 0., 0.)),
            Some(cam),
        );
        let calls = m.undo();
        assert_eq!(m.status, "undid move chat");
        assert_eq!(
            spot(&m, WindowKind::Chat, 1),
            Some((10., 20., 800., 450.)),
            "the move is taken back, the resize kept"
        );
        assert_eq!(kept(&m), later, "the later saves survive the undo");
        assert_eq!(
            calls,
            vec![Call::CanvasSet {
                project_id: 1,
                layout: m.layout.clone().unwrap()
            }],
            "the daemon gets what shows"
        );
        m.redo();
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((70., -20., 800., 450.)));
        assert_eq!(kept(&m), later, "and survive the redo");
    }

    /// F1b: Tidy, then a resize of one of the windows it moved, then `u`: only Tidy's moves go
    /// back (a window it placed loses that placement), the resize stays; `ctrl-r` is symmetric.
    #[test]
    fn undoing_tidy_after_a_resize_reverts_only_the_tidy_moves() {
        let mut m = model();
        let wins = [
            win(1, WinKind::Thread, "main"),
            win(5, WinKind::Thread, "second"),
        ];
        let r = |x, y, w, h| Rect { x, y, w, h };
        let tidied = HashMap::from([(1, r(40., 60., 700., 400.)), (5, r(800., 60., 0., 0.))]);
        save_rects(&mut m, &wins, &tidied, Some("tidy"));
        let resized = HashMap::from([(1, r(40., 60., 900., 500.))]);
        save_rects(&mut m, &wins, &resized, None);
        m.undo();
        assert_eq!(m.status, "undid tidy");
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((10., 20., 900., 500.)));
        assert_eq!(
            spot(&m, WindowKind::Branch, 5),
            None,
            "back to its derived spot"
        );
        m.redo();
        assert_eq!(spot(&m, WindowKind::Chat, 1), Some((40., 60., 900., 500.)));
        assert_eq!(spot(&m, WindowKind::Branch, 5), Some((800., 60., 0., 0.)));
    }

    /// R-A9: a window with no placement is moved (its first placement), then resized; `u` takes
    /// the move back to where it was drawn and keeps the resize, `ctrl-r` moves it again.
    #[test]
    fn undoing_the_first_move_of_an_unplaced_window_keeps_a_later_resize() {
        let mut m = model();
        let wins = [
            win(1, WinKind::Thread, "main"),
            win(5, WinKind::Thread, "second"),
        ];
        save_move(&mut m, &wins, &[(5, (900., 30.))], Some("move second"));
        let r = |x, y, w, h| Rect { x, y, w, h };
        save_rects(
            &mut m,
            &wins,
            &HashMap::from([(5, r(900., 30., 500., 300.))]),
            None,
        );
        m.undo();
        assert_eq!(
            spot(&m, WindowKind::Branch, 5),
            Some((10., 20., 500., 300.)),
            "back where it was drawn, at its new size"
        );
        m.redo();
        assert_eq!(
            spot(&m, WindowKind::Branch, 5),
            Some((900., 30., 500., 300.))
        );
        // Without the resize, the undo leaves it unplaced again (it follows its parent).
        let mut m = model();
        save_move(&mut m, &wins, &[(5, (900., 30.))], Some("move second"));
        m.undo();
        assert_eq!(spot(&m, WindowKind::Branch, 5), None);
    }

    /// F1b (Fable review): a drop or resize before the saved layout has loaded saves nothing; a
    /// `canvas.set` then would hold only that window and wipe every stored placement.
    #[test]
    fn nothing_is_saved_before_the_layout_loads() {
        let mut m = model();
        m.layout = None; // the workspace just opened: `canvas.get` not answered yet
        let wins = [win(1, WinKind::Thread, "main")];
        assert_eq!(
            save_move(&mut m, &wins, &[(1, (70., -20.))], Some("move chat")),
            vec![]
        );
        let l = CanvasLayout::default();
        assert_eq!(m.set_layout(l, None), vec![], "a plain save neither");
        assert_eq!(m.layout, None);
        assert_eq!(m.undo(), vec![], "no step");
    }
}
