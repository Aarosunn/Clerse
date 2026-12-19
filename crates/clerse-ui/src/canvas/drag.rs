//! Arranging a section with the pointer (C27-C31; UX page `C.sect` `head` / `rsz` / gutters), and
//! the hold that routes a held pointer to it or to a loose card's resize.
//!
//! A left press on a section's title (or its chat's head while the chat is alone in it) starts a
//! move of the whole section, one on its right or bottom edge or corner a resize, one on a gutter
//! a change of its tiles' shares ([`Grip`]), one on its fold dash folds it. With tiles beside the
//! chat, a press on a branch tile's head reorders that tile, and one on the chat's tab (a tile's
//! tab is its whole head) moves the chat to the other end of the row ([`WithinHold`]): both show
//! a see-through landing box while held and land in one undo step. A press on a loose card's handle starts a `canvas::resize::Resize`. All live in one
//! [`Hold`], so the workbench has one pointer path: a held move goes to the [`Hold`], the release
//! (caught in the capture phase, wherever the button comes up) ends it.
//!
//! While the button is held the section's new layout is a session override
//! (`UiState::section_hold`), worked out from the layout as pressed and the pointer's whole move
//! over the zoom ([`SectionHold::at`]), so it never drifts. The release stores it, with every
//! section it pushes out of the way (`section::pushed`), in one `canvas.set` and one undo step. A
//! press that did not move saves nothing: nothing changes until the pointer travelled
//! [`MOVE_SLOP`], so hand jitter on a double-click (rename, default layout) is no drag, and the
//! release of a real move does not also count as a click on the head (the workbench's
//! `suppress_head_click`, from [`HoldEnd::Moved`]).
//!
//! A branch of a parked chat stands free and moves by its head like a View
//! (`Workbench::drag_window`).

use clerse_protocol::{Call, NodeId, SectionLayout, SectionTile, SplitDir};
use clerse_theme::components::{HitZone, SectionHit, drag_ghost};
use clerse_theme::tokens::SECTION_TAB;
use gpui::{
    AnyElement, Context, CursorStyle, Div, IntoElement, MouseDownEvent, ParentElement, Pixels,
    Point, Styled, Window, canvas, div, px,
};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::paint::size_f;
use crate::canvas::relax::{self, Heading, Mover};
use crate::canvas::resize::Resize;
use crate::canvas::scene::{Rect, SectionId, Win, WinId, WinKind};
use crate::canvas::section::{self, Drawn, GutterId, Held, SectionDrop};
use crate::chat::live::Live;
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

/// What the pointer holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Hold {
    /// A loose card by a handle.
    Resize(Resize),
    /// A section by its title, an edge or a gutter (boxed: it carries the section as pressed).
    Section(Box<SectionHold>),
    /// A branch tile by its head, or the main chat by its tab: it moves within its section.
    Within(Box<WithinHold>),
}

/// What moves within its section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moving {
    /// A branch tile (its window), to any side of the chat or another tile.
    Tile(WinId),
    /// The Views window by its tab: the same moves as a branch tile.
    Views,
    /// The main chat, to the other end of the row.
    Chat,
}

/// A tile (a branch or the Views window) or the main chat held within its section (C34, C35,
/// V12; UX page `.bmark`).
#[derive(Clone, Debug, PartialEq)]
pub struct WithinHold {
    pub what: Moving,
    /// The section as it was pressed.
    pub pressed: Drawn,
    /// The pointer where it was pressed (screen px).
    pub from: Point<Pixels>,
    /// The pointer now (screen px): the Views window's blob follows it.
    pub to: Point<Pixels>,
    /// True once the pointer travelled [`section::TILE_DRAG_SLOP`] screen px.
    pub moved: bool,
    /// The layout a release now gives; `None`: it changes nothing.
    pub drop: Option<SectionLayout>,
}

impl Hold {
    /// The cursor while held, wherever the pointer goes: the zone's own, a closed hand for a
    /// move (artifact `.cwin-head.dragging { cursor: grabbing }`, index.html 401).
    pub fn cursor(&self) -> CursorStyle {
        match self {
            Hold::Resize(r) => r.zone.cursor(),
            Hold::Section(s) => match s.grip {
                Grip::Move => CursorStyle::ClosedHand,
                Grip::Edge(z) => z.cursor(),
                Grip::Gutter(_, SplitDir::Row) => CursorStyle::ResizeColumn,
                Grip::Gutter(_, SplitDir::Column) => CursorStyle::ResizeRow,
            },
            Hold::Within(_) => CursorStyle::ClosedHand,
        }
    }
}

/// What a section is held by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// Its title, or its chat's head.
    Move,
    /// Its right or bottom edge, or their corner.
    Edge(HitZone),
    /// The room between two tiles, and how those stand.
    Gutter(GutterId, SplitDir),
}

impl Grip {
    /// The undo step's name.
    pub fn label(self) -> &'static str {
        match self {
            Grip::Move => "move section",
            Grip::Edge(_) | Grip::Gutter(..) => "resize in the section",
        }
    }
}

/// The undo step of a double-click on an edge or gutter.
const DEFAULT_LAYOUT: &str = "default section layout";

impl WithinHold {
    /// The pointer is at `at` (canvas px): what a release there does, and what shows meanwhile.
    pub fn at(&mut self, at: (f32, f32), by: (f32, f32)) -> SectionDrop {
        let d = &self.pressed;
        let (held, hit) = match self.what {
            Moving::Tile(id) => (
                Held::Tile(id, by),
                section::tile_drop(d, SectionTile::Branch(id as NodeId), at),
            ),
            Moving::Views => (Held::Views, section::tile_drop(d, SectionTile::Views, at)),
            Moving::Chat => (
                Held::Chat,
                section::chat_drop(d, at).map(|(flipped, mark)| {
                    let layout = SectionLayout {
                        flipped,
                        ..d.layout.clone()
                    };
                    (layout, mark)
                }),
            ),
        };
        self.drop = hit.as_ref().map(|(layout, _)| layout.clone());
        SectionDrop {
            root: d.layout.root,
            held,
            mark: hit.map(|(_, mark)| mark),
        }
    }
}

/// A section drag in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionHold {
    pub grip: Grip,
    /// The section as it was pressed.
    pub pressed: Drawn,
    /// The pointer where it was pressed (screen px).
    pub from: Point<Pixels>,
    /// The drag's last heading (for near-ties in [`relax::relax`]).
    pub heading: Heading,
    /// True once the pointer travelled at least [`MOVE_SLOP`] screen px from `from`.
    pub moved: bool,
}

impl SectionHold {
    /// The section's layout when the pointer moved `d` canvas px from the press. `view`: the
    /// canvas rect on screen (canvas px), where a moved section's title stays reachable.
    pub fn at(&self, d: (f32, f32), view: Rect) -> SectionLayout {
        let (s, open) = (&self.pressed.layout, &self.pressed.open);
        let by = (f64::from(d.0), f64::from(d.1));
        match self.grip {
            Grip::Move => {
                let f = self.pressed.frame();
                let title = (f.x + d.0, f.y + d.1 - SECTION_TAB);
                let (x, y) = keep_reachable(title, f.w, view);
                SectionLayout {
                    x: f64::from(x),
                    y: f64::from(y + SECTION_TAB),
                    ..s.clone()
                }
            }
            Grip::Edge(HitZone::Right) => section::drag_edges(s, open, (by.0, 0.)),
            Grip::Edge(HitZone::Bottom) => section::drag_edges(s, open, (0., by.1)),
            Grip::Edge(_) => section::drag_edges(s, open, by),
            Grip::Gutter(g, _) => section::drag_gutter(s, open, g, by),
        }
    }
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

/// Whether window `w` moves something by its head: a chat its section, a free branch itself. Not
/// the empty project's "New chat", which has no node to save a place for, nor a folded window,
/// which is a tab (a click unparks it). A chat in full screen is refused where the press arrives
/// (`Workbench::start_hold`): full screen is the workbench's, not the window's.
pub fn movable(w: &Win) -> bool {
    w.kind == WinKind::Thread && w.id != crate::derive::EMPTY_WIN && !w.folded
}

/// `ghost`, the blob a drag carries, 12 px right of and below the pointer at `at`.
pub(crate) fn at_pointer(at: Point<Pixels>, ghost: Div) -> AnyElement {
    div()
        .absolute()
        .left(at.x + px(12.))
        .top(at.y + px(12.))
        .child(ghost)
        .into_any_element()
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

/// Store `changed` with the sections it pushes out of its way (`section::pushed`; `mover` never
/// yields) in one undo step `label`: the calls to send. `sections`: every section as drawn, but
/// the changed one as it was before the gesture (`was`: a held section is drawn where the hold
/// has it), so the undo puts it back there.
pub fn arrange(
    model: &mut Model,
    sections: &[Drawn],
    was: &SectionLayout,
    changed: SectionLayout,
    mover: Mover,
    label: &str,
) -> Vec<Call> {
    let mut new = section::pushed(sections, Some(&changed), Some(mover));
    new.push(changed);
    let drawn: Vec<SectionLayout> = (sections.iter())
        .map(|s| match s.layout.root == was.root {
            true => was.clone(),
            false => s.layout.clone(),
        })
        .collect();
    model.arrange(&drawn, &new, Some(label))
}

/// [`arrange`] on the live model, sent.
fn arrange_live(
    l: &mut Live,
    was: &SectionLayout,
    changed: SectionLayout,
    mover: Mover,
    label: &str,
) {
    let calls = arrange(&mut l.model, &l.sections, was, changed, mover, label);
    l.send_all(calls);
    l.dirty = true;
}

impl Workbench {
    /// A left press on hit zone `zone` of window `id` at screen point `at`: a move by the head
    /// (a chat's section, a free branch), or a loose card's resize by an edge.
    pub(crate) fn start_hold(&mut self, id: WinId, zone: HitZone, at: Point<Pixels>) {
        self.motion.finish();
        if zone != HitZone::Head {
            self.start_resize(id, zone, at);
        } else if self.expanded_win() != Some(id) {
            let Some(l) = self.live_ref() else {
                return;
            };
            let chat = |s: &&Drawn| s.layout.root == id as NodeId;
            let tile = SectionTile::Branch(id as NodeId);
            // A branch tile reorders among the tiles of its section (two or more, unfolded).
            let tiled = |s: &&Drawn| {
                (s.layout.tree.as_ref()).is_some_and(|t| {
                    let leaves = t.leaves();
                    leaves.contains(&&tile) && leaves.len() >= 2 && !s.layout.folded
                })
            };
            if let Some(s) = l.sections.iter().find(chat).cloned() {
                self.hold_section(s, Grip::Move, at);
            } else if let Some(s) = l.sections.iter().find(tiled).cloned() {
                self.hold_within(s, Moving::Tile(id), at);
            } else if (self.scene.windows.iter()).any(|w| w.id == id && w.section.is_none()) {
                self.win_drag = Some((id, at));
            }
        }
        self.held();
    }

    /// A left press on chat `id`'s folder tab: in a section with other tiles it moves the chat
    /// to the other end of the row (UX page "move the chat"); otherwise a press on its head.
    pub(crate) fn start_tab_hold(&mut self, id: WinId, at: Point<Pixels>) {
        let chat = (self.live_ref())
            .and_then(|l| l.sections.iter().find(|s| s.layout.root == id as NodeId))
            .filter(|s| s.layout.tree.is_some() && !s.layout.folded)
            .cloned();
        match chat {
            Some(s) if self.expanded_win() != Some(id) => {
                self.motion.finish();
                self.hold_within(s, Moving::Chat, at);
                self.held();
            }
            _ => self.start_hold(id, HitZone::Head, at),
        }
    }

    /// A left press on the tab of chat `chat`'s Views window: with other tiles in its section it
    /// reorders like a branch tile (UX page `.vptab`).
    pub(crate) fn start_views_hold(&mut self, chat: NodeId, at: Point<Pixels>) {
        let tiled = |s: &&Drawn| {
            let l = &s.layout;
            (l.tree.as_ref()).is_some_and(|t| {
                let leaves = t.leaves();
                leaves.contains(&&SectionTile::Views) && leaves.len() >= 2 && !l.folded
            })
        };
        let section = (self.live_ref())
            .and_then(|l| {
                l.sections
                    .iter()
                    .filter(tiled)
                    .find(|s| s.layout.root == chat)
            })
            .cloned();
        if let Some(s) = section {
            self.motion.finish();
            self.hold_within(s, Moving::Views, at);
            self.held();
        }
    }

    /// The blob that follows the pointer while the Views window is dragged by its tab (UX
    /// `.vghost.note` holding the tab's label).
    pub(crate) fn views_ghost(&self) -> Option<AnyElement> {
        let Some(Hold::Within(h)) = &self.win_hold else {
            return None;
        };
        if h.what != Moving::Views || !h.moved {
            return None;
        }
        let chat = h.pressed.layout.root;
        let label = (self.scene.sections.iter())
            .filter_map(|s| s.tiled.as_ref()?.views.as_ref())
            .find(|v| v.chat == chat)?
            .label();
        Some(at_pointer(h.to, drag_ghost(&label, true, false)))
    }

    fn hold_within(&mut self, pressed: Drawn, what: Moving, from: Point<Pixels>) {
        self.win_hold = Some(Hold::Within(Box::new(WithinHold {
            what,
            pressed,
            from,
            to: from,
            moved: false,
            drop: None,
        })));
    }

    /// A hold that starts stops a camera glide (like a pan), so the camera does not slide on
    /// under what is held and pull it off the pointer.
    fn held(&mut self) {
        if self.win_hold.is_some() {
            self.glide = None;
            self.section_fit = None;
            self.camera_auto = false;
        }
    }

    fn hold_section(&mut self, pressed: Drawn, grip: Grip, from: Point<Pixels>) {
        // The empty project's "New chat" has no node to save a place for.
        if pressed.layout.root != crate::derive::NO_CHAT {
            self.win_hold = Some(Hold::Section(Box::new(SectionHold {
                grip,
                pressed,
                from,
                heading: Heading::default(),
                moved: false,
            })));
        }
    }

    /// A left press on section `id`'s title, an edge or a gutter: the drag starts. A double-click
    /// renames the chat (title) or puts the section's first layout back (edge, gutter).
    pub(crate) fn section_event(
        &mut self,
        id: SectionId,
        hit: SectionHit,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_ref() else {
            return;
        };
        let Some(s) = l.sections.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        self.motion.finish();
        if hit == SectionHit::Fold {
            return self.fold_section(s, cx);
        }
        let double = e.click_count == 2;
        let grip = match hit {
            SectionHit::Title if double => {
                return self.start_section_rename(s.layout.root, window, cx);
            }
            _ if double => return self.reset_section(s, cx),
            SectionHit::Title => Grip::Move,
            SectionHit::Edge(z) => Grip::Edge(z),
            SectionHit::Gutter(i) => {
                let Some(g) = (section::solve(&s.layout, &s.open).gutters.get(i)).copied() else {
                    return;
                };
                Grip::Gutter(g.which, g.dir)
            }
            SectionHit::Fold => return,
        };
        self.hold_section(s, grip, e.position);
        self.held();
        cx.notify();
    }

    /// The dash in section `s`'s tab row: the section folds to its tab, or unfolds, in one undo
    /// step (UX page `foldSect`); it is stored with the layout, so it comes back after a restart.
    fn fold_section(&mut self, s: Drawn, cx: &mut Context<Self>) {
        self.cancel_hold();
        if s.layout.root == crate::derive::NO_CHAT {
            return;
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        let on = !s.layout.folded;
        let now = SectionLayout {
            folded: on,
            ..s.layout.clone()
        };
        let mover = Mover {
            section: s.id,
            dir: None,
        };
        let label = if on {
            "fold the section"
        } else {
            "unfold the section"
        };
        arrange_live(l, &s.layout, now, mover, label);
        l.model.status = if on {
            "Section folded to its tab: the dash unfolds it"
        } else {
            "Section unfolded"
        }
        .into();
        cx.notify();
    }

    /// Section `s` back at its first layout where it stands, in one undo step.
    fn reset_section(&mut self, s: Drawn, cx: &mut Context<Self>) {
        self.cancel_hold();
        if s.layout.root == crate::derive::NO_CHAT {
            return;
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        let fresh = section::settle(&s.home.reset(&s.layout), &s.home, &s.open);
        let mover = Mover {
            section: s.id,
            dir: None,
        };
        arrange_live(l, &s.layout, fresh, mover, DEFAULT_LAYOUT);
        cx.notify();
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
        let (w, h) = size_f(window.viewport_size());
        let view = self.camera.visible(chrome::canvas_rect(w, h));
        let zoom = self.camera.zoom;
        let now = self.now_ms();
        let held = match &mut self.win_hold {
            Some(Hold::Resize(r)) => {
                let r = *r;
                return self.resize_window(r, to, cx);
            }
            Some(Hold::Section(s)) => {
                let d = to - s.from;
                let d = (f32::from(d.x), f32::from(d.y));
                if !s.moved && d.0.hypot(d.1) < MOVE_SLOP {
                    return;
                }
                s.moved = true;
                if s.grip == Grip::Move {
                    let chat = s.pressed.layout.root as WinId;
                    self.motion.lift(chat, now);
                }
                let d = (d.0 / zoom, d.1 / zoom);
                s.heading.feed(d.0, d.1);
                s.at(d, view)
            }
            Some(Hold::Within(h)) => {
                let d = to - h.from;
                let d = (f32::from(d.x), f32::from(d.y));
                if !h.moved && d.0.hypot(d.1) < section::TILE_DRAG_SLOP {
                    return;
                }
                h.moved = true;
                h.to = to;
                let pan = self.camera.pan;
                let at = (
                    (f32::from(to.x) - pan.x) / zoom,
                    (f32::from(to.y) - pan.y) / zoom,
                );
                let drop = h.at(at, (d.0 / zoom, d.1 / zoom));
                if let Some(l) = self.live_mut() {
                    l.ui.section_drop = Some(drop);
                    l.dirty = true;
                    cx.notify();
                }
                return;
            }
            None => return,
        };
        if let Some(l) = self.live_mut() {
            l.ui.section_hold = Some(held);
            l.dirty = true;
            cx.notify();
        }
    }

    /// The button came up: the hold ends, saved once if it changed anything.
    pub(crate) fn end_hold(&mut self) -> HoldEnd {
        match self.win_hold.take() {
            Some(Hold::Resize(r)) => {
                self.end_resize(r);
                HoldEnd::Ended
            }
            Some(Hold::Section(s)) if s.moved => {
                self.end_section(*s);
                HoldEnd::Moved
            }
            Some(Hold::Section(_)) => HoldEnd::Ended,
            Some(Hold::Within(h)) if h.moved => {
                self.end_within(*h);
                HoldEnd::Moved
            }
            Some(Hold::Within(_)) => HoldEnd::Ended,
            None => HoldEnd::None,
        }
    }

    /// A tile or the chat let go within its section: it lands where its box showed, in one undo
    /// step, and glides there (`canvas::motion`).
    fn end_within(&mut self, h: WithinHold) {
        let title = match h.what {
            Moving::Tile(id) => (self.scene.windows.iter())
                .find(|w| w.id == id)
                .map(|w| w.title.clone()),
            Moving::Views => Some("Views window".to_string()),
            Moving::Chat => None,
        };
        self.motion.arm();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        l.ui.section_drop = None;
        l.dirty = true;
        let Some(now) = h.drop else {
            return;
        };
        let mover = Mover {
            section: h.pressed.id,
            dir: None,
        };
        let (label, said) = match h.what {
            Moving::Tile(_) | Moving::Views => (
                "move a tile",
                format!("{} moved (u undoes)", title.unwrap_or_default()),
            ),
            Moving::Chat => (
                "move the chat",
                format!(
                    "chat moved to the {} of its section (u undoes)",
                    if now.flipped { "right" } else { "left" }
                ),
            ),
        };
        arrange_live(l, &h.pressed.layout, now, mover, label);
        l.model.status = said;
    }

    /// The section is stored as the drag left it, with the sections it pushes, in one undo step.
    fn end_section(&mut self, s: SectionHold) {
        let now = self.now_ms();
        self.motion.drop_lift(now);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(now) = l.ui.section_hold.take() else {
            return;
        };
        let was = &s.pressed.layout;
        let dir = (s.grip == Grip::Move).then(|| {
            let net = ((now.x - was.x) as f32, (now.y - was.y) as f32);
            (s.heading.dir()).unwrap_or_else(|| relax::dir_of(net.0, net.1))
        });
        let mover = Mover {
            section: s.pressed.id,
            dir,
        };
        l.dirty = true;
        if now != *was {
            arrange_live(l, was, now, mover, s.grip.label());
        }
    }

    /// Abandon an active hold without saving, dropping what it changed on screen.
    pub(crate) fn cancel_hold(&mut self) {
        let Some(hold) = self.win_hold.take() else {
            return;
        };
        // The button is still down on the head: its release must not click it.
        if matches!(&hold, Hold::Section(s) if s.moved)
            || matches!(&hold, Hold::Within(h) if h.moved)
        {
            self.suppress_head_click = true;
        }
        let now = self.now_ms();
        self.motion.drop_lift(now);
        if let Some(l) = self.live_mut() {
            match hold {
                Hold::Resize(r) => {
                    l.ui.win_size.remove(&r.id);
                }
                Hold::Section(_) => l.ui.section_hold = None,
                Hold::Within(_) => l.ui.section_drop = None,
            }
            l.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::layout::chat_section;
    use crate::canvas::section::{Home, Open};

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

    /// Chat `root`'s section with branches `branches`, its corner at (`x`, `y`).
    fn drawn(i: usize, root: NodeId, branches: &[NodeId], x: f64, y: f64) -> Drawn {
        let home = Home::new((600., 500.), false);
        let open = Open {
            branches: branches.to_vec(),
            ..Open::default()
        };
        Drawn {
            id: chat_section(i),
            layout: section::settle(&home.layout(root, (x, y)), &home, &open),
            home,
            open,
            views: vec![],
        }
    }

    fn hold(grip: Grip, pressed: Drawn) -> SectionHold {
        SectionHold {
            grip,
            pressed,
            from: Point::default(),
            heading: Heading::default(),
            moved: true,
        }
    }

    /// C30: every tile moves by what the section moves.
    #[test]
    fn a_title_drag_moves_every_tile_by_the_same_delta() {
        let s = drawn(0, 1, &[2, 3], 100., 200.);
        let was = section::solve(&s.layout, &s.open);
        let to = hold(Grip::Move, s.clone()).at((40., -30.), VIEW);
        let now = section::solve(&to, &s.open);
        let by = |a: Rect, b: Rect| (b.x - a.x, b.y - a.y, b.w - a.w, b.h - a.h);
        assert_eq!(by(was.frame, now.frame), (40., -30., 0., 0.));
        assert_eq!(by(was.chat, now.chat), (40., -30., 0., 0.));
        for ((t, a), (u, b)) in was.tiles.iter().zip(&now.tiles) {
            assert_eq!((t, by(*a, *b)), (u, (40., -30., 0., 0.)));
        }
        // Its title stays reachable: 4 px below the top of the screen.
        let up = hold(Grip::Move, s).at((0., -5000.), VIEW);
        assert_eq!(up.y as f32, VIEW.y + REACH_TOP + SECTION_TAB);
    }

    /// C28: the right edge leaves the height, the bottom edge the width.
    #[test]
    fn an_edge_changes_only_its_own_side() {
        let s = drawn(0, 1, &[2], 100., 200.);
        let (w, h) = (s.layout.w, s.layout.h);
        let at = |z| {
            let l = hold(Grip::Edge(z), s.clone()).at((50., 60.), VIEW);
            (l.x, l.y, l.w - w, l.h - h)
        };
        assert_eq!(at(HitZone::Right), (100., 200., 50., 0.));
        assert_eq!(at(HitZone::Bottom), (100., 200., 0., 60.));
        assert_eq!(at(HitZone::Corner), (100., 200., 50., 60.));
    }

    /// C31: a section that grew pushes its neighbour 80 clear; what the push does not reach stays.
    #[test]
    fn a_grown_section_pushes_its_neighbour() {
        let a = drawn(0, 1, &[], 0., 0.);
        let b = drawn(1, 20, &[], a.layout.w + 80., 0.);
        let far = drawn(2, 30, &[], 0., 5000.);
        let grown = section::drag_edges(&a.layout, &a.open, (100., 0.));
        let mover = Mover {
            section: a.id,
            dir: None,
        };
        let all = [a, b.clone(), far];
        assert!(section::pushed(&all, None, None).is_empty(), "80 is clear");
        let moved = section::pushed(&all, Some(&grown), Some(mover));
        assert_eq!(
            moved,
            [SectionLayout {
                x: b.layout.x + 100.,
                ..b.layout
            }]
        );
    }

    /// V12: the Views window held by its tab lands on the side of the tile or chat the pointer is
    /// nearest, by the same model as a branch tile; on its own place it stays.
    #[test]
    fn the_views_tab_drops_on_the_nearest_side_like_a_tile() {
        let home = Home::new((600., 500.), true);
        let open = Open {
            branches: vec![2],
            views: true,
            ..Open::default()
        };
        let pressed = Drawn {
            id: chat_section(0),
            layout: section::settle(&home.layout(1, (0., 0.)), &home, &open),
            home,
            open,
            views: vec![],
        };
        let now = section::solve(&pressed.layout, &pressed.open);
        let (branch, views) = (
            now.tile(SectionTile::Branch(2)).unwrap(),
            now.tile(SectionTile::Views).unwrap(),
        );
        let leaves = |l: &SectionLayout| -> Vec<SectionTile> {
            l.tree
                .as_ref()
                .unwrap()
                .leaves()
                .into_iter()
                .copied()
                .collect()
        };
        assert_eq!(
            leaves(&pressed.layout),
            [SectionTile::Branch(2), SectionTile::Views]
        );
        let mut hold = WithinHold {
            what: Moving::Views,
            pressed: pressed.clone(),
            from: Point::default(),
            to: Point::default(),
            moved: true,
            drop: None,
        };
        // Near the branch's left edge: the Views window goes in front of it, in its box.
        let held = hold.at((branch.x + 4., branch.y + branch.h / 2.), (0., 0.));
        assert_eq!(held.held, Held::Views);
        let layout = hold.drop.clone().expect("a move");
        assert_eq!(
            leaves(&layout),
            [SectionTile::Views, SectionTile::Branch(2)]
        );
        let landed = section::solve(&layout, &pressed.open).tile(SectionTile::Views);
        assert_eq!(held.mark, landed, "the box is where it lands");
        // On its own place: nothing changes and no box shows.
        let held = hold.at((views.x + 10., views.y + 40.), (0., 0.));
        assert_eq!((hold.drop.as_ref(), held.mark), (None, None));
    }
}
