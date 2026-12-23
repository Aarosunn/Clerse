//! Arranging a section with the pointer (C27-C31; UX page `C.sect` `head` / `rsz` / gutters), and
//! the hold that routes a held pointer to it or to a loose card's resize.
//!
//! A left press on a section's title (or its chat's head while the chat is alone in it) starts a
//! move of the whole section, one on its right or bottom edge or corner a resize, one on a gutter
//! a change of its tiles' sizes ([`Grip`]). The chat is the section's anchor, top left: its head
//! moves the section. A press on a loose card's handle starts a `canvas::resize::Resize`. Both live
//! in one [`Hold`] (what is picked up and put down elsewhere, a branch by its head too, is carried:
//! `canvas::carrying`), so the workbench has one pointer path: a held move goes to the [`Hold`], the release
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

use clerse_protocol::{Call, NodeId, SectionLayout, SectionTile, SplitDir};
use clerse_theme::components::{HitZone, SectionHit};
use clerse_theme::tokens::SECTION_TAB;
use gpui::{
    Context, CursorStyle, IntoElement, MouseDownEvent, Pixels, Point, Styled, Window, canvas,
};

use crate::app::chrome;
use crate::app::workbench::{FieldAt, Source, Workbench};
use crate::canvas::landing::Held;
use crate::canvas::paint::size_f;
use crate::canvas::relax::{self, Heading, Mover};
use crate::canvas::resize::Resize;
use crate::canvas::scene::{Rect, SectionId, Win, WinId, WinKind};
use crate::canvas::section::{self, Drawn, GutterId};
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
        let s = &self.pressed.layout;
        let by = (f64::from(d.0), f64::from(d.1));
        match self.grip {
            Grip::Move => {
                let f = self.pressed.frame();
                let title = (f.x + d.0, f.y + d.1 - SECTION_TAB);
                let (x, y) = keep_reachable(title, f.w, view);
                SectionLayout {
                    x: s.x + f64::from(x - f.x),
                    y: s.y + f64::from(y + SECTION_TAB - f.y),
                    ..s.clone()
                }
            }
            Grip::Edge(HitZone::Right) => section::drag_edges(s, (by.0, 0.)),
            Grip::Edge(HitZone::Bottom) => section::drag_edges(s, (0., by.1)),
            Grip::Edge(_) => section::drag_edges(s, by),
            Grip::Gutter(g, _) => section::drag_gutter(s, g, by),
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

/// Whether window `w` moves something by its head: a chat its section, a branch itself. A chat in full screen is refused where the press arrives
/// (`Workbench::start_hold`): full screen is the workbench's, not the window's.
pub fn movable(w: &Win) -> bool {
    w.kind == WinKind::Thread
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
    let (drawn, new) = moves(sections, std::slice::from_ref(was), vec![changed], mover);
    model.arrange(&drawn, &new, Some(label))
}

/// Every section as it was before the gesture (`was`: those that change), and the sections that
/// `changed` moves: themselves and what they push ([`arrange`]).
pub fn moves(
    sections: &[Drawn],
    was: &[SectionLayout],
    changed: Vec<SectionLayout>,
    mover: Mover,
) -> (Vec<SectionLayout>, Vec<SectionLayout>) {
    let mut new = section::pushed(sections, &changed, Some(mover));
    for c in changed {
        if new.iter().all(|n| n.root != c.root) {
            new.push(c);
        }
    }
    let before = |s: &SectionLayout| was.iter().find(|w| w.root == s.root).unwrap_or(s).clone();
    let drawn = sections.iter().map(|s| before(&s.layout)).collect();
    (drawn, new)
}

/// [`arrange`] on the live model, sent. False: nothing changed (offline, or it is as it was). The empty workspace's "New chat" has no node to save a
/// place under: its box stays in the UI, without an undo step.
pub(crate) fn arrange_live(
    l: &mut Live,
    was: &SectionLayout,
    changed: SectionLayout,
    mover: Mover,
    label: &str,
) -> bool {
    l.dirty = true;
    if changed.root == crate::derive::NO_CHAT {
        if let Some(project) = l.model.project {
            l.ui.new_chat_boxes.insert(project, changed);
        }
        return true;
    }
    let calls = arrange(&mut l.model, &l.sections, was, changed, mover, label);
    let moved = !calls.is_empty();
    l.send_all(calls);
    moved
}

impl Workbench {
    /// A left press on hit zone `zone` of window `id` at screen point `at`: a move by the head
    /// (a chat's section, a branch tile), or a loose card's resize by an edge.
    pub(crate) fn start_hold(
        &mut self,
        id: WinId,
        zone: HitZone,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.motion.finish();
        if zone != HitZone::Head {
            self.start_resize(id, zone, at);
        } else if let Some(key) = self.side_key(id) {
            self.carry_side(key, at, cx);
        } else if self.expanded_win() != Some(id) {
            let Some(l) = self.live_ref() else {
                return;
            };
            let chat = |s: &&Drawn| s.layout.root == id as NodeId;
            let tiled = |s: &&Drawn| section::has(&s.layout, SectionTile::Branch(id as NodeId));
            if let Some(s) = l.sections.iter().find(chat).cloned() {
                self.hold_section(s, Grip::Move, at);
            } else if let Some(root) = l.sections.iter().find(tiled).map(|s| s.layout.root) {
                let held = Held::Tile(SectionTile::Branch(id as NodeId));
                self.start_carry(held, root, at, None, cx);
            }
        }
        self.held();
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
        self.win_hold = Some(Hold::Section(Box::new(SectionHold {
            grip,
            pressed,
            from,
            heading: Heading::default(),
            moved: false,
        })));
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
        self.select_pressed(s.layout.root, cx);
        let double = e.click_count == 2;
        let grip = match hit {
            SectionHit::Title if double => {
                let root = s.layout.root;
                return self.start_chat_rename(root, FieldAt::Section(root), window, cx);
            }
            _ if double => return self.reset_section(s, cx),
            SectionHit::Title => Grip::Move,
            SectionHit::Edge(z) => Grip::Edge(z),
            SectionHit::Gutter(i) => {
                let Some(g) = section::solve(&s.layout).gutters.get(i).copied() else {
                    return;
                };
                Grip::Gutter(g.which, g.dir)
            }
        };
        self.hold_section(s, grip, e.position);
        self.held();
        cx.notify();
    }

    /// A press on anything of chat `root`'s section selects the chat, unless it or one of its
    /// branches is selected (page: `select`, on `[data-ch]`).
    fn select_pressed(&mut self, root: NodeId, cx: &mut Context<Self>) {
        let now = self.live_ref().and_then(|l| l.selected_section());
        if root == crate::derive::NO_CHAT || now == Some(root) {
            return;
        }
        self.click_window(root as WinId, None, cx);
        // A chat without a message has none for the click to go to.
        if let Some(l) = self.live_mut()
            && l.selected_section() != Some(root)
        {
            l.model.select(Some(root));
            l.dirty = true;
        }
    }

    /// Section `s` back at its first layout where it stands, in one undo step.
    fn reset_section(&mut self, s: Drawn, cx: &mut Context<Self>) {
        self.cancel_hold();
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
        let cam = self.drawn_camera();
        let view = cam.visible(chrome::canvas_rect(w, h));
        let zoom = cam.zoom;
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
            None => HoldEnd::None,
        }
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
            // As while it is held: a fast drag can end before a frame was drawn of it.
            self.keep_camera = true;
        }
    }

    /// Abandon an active hold without saving, dropping what it changed on screen.
    pub(crate) fn cancel_hold(&mut self) {
        let Some(hold) = self.win_hold.take() else {
            return;
        };
        // The button is still down on the head: its release must not click it.
        if matches!(&hold, Hold::Section(s) if s.moved) {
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
        let was = section::solve(&s.layout);
        let to = hold(Grip::Move, s.clone()).at((40., -30.), VIEW);
        let now = section::solve(&to);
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
        // From chat to chat: each stands alone, 14 inside its layout.
        let b = drawn(1, 20, &[], a.layout.w + 80. - 28., 0.);
        let far = drawn(2, 30, &[], 0., 5000.);
        let grown = section::drag_edges(&a.layout, (100., 0.));
        let mover = Mover {
            section: a.id,
            dir: None,
        };
        let all = [a, b.clone(), far];
        assert!(section::pushed(&all, &[], None).is_empty(), "80 is clear");
        let moved = section::pushed(&all, std::slice::from_ref(&grown), Some(mover));
        assert_eq!(
            moved,
            [SectionLayout {
                x: b.layout.x + 100.,
                ..b.layout.clone()
            }]
        );
        // The neighbour changed in the same step: it is pushed as it is now.
        let less = SectionLayout {
            h: b.layout.h - 50.,
            ..b.layout.clone()
        };
        let was = [all[0].layout.clone(), b.layout.clone()];
        let (drawn, new) = moves(&all, &was, vec![grown.clone(), less.clone()], mover);
        let pushed = SectionLayout {
            x: b.layout.x + 100.,
            ..less
        };
        assert_eq!(new, [pushed, grown]);
        assert_eq!(drawn.len(), 3);
    }
}
