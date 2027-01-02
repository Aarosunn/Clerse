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
use crate::canvas::room::Shift;
use crate::canvas::scene::{Rect, SectionId, Win, WinId, WinKind};
use crate::canvas::section::{self, Drawn, GutterId};
use crate::chat::live::Live;
use crate::state::Model;

pub const REACH_X: f32 = 140.;
pub const REACH_TOP: f32 = 4.;
pub const REACH_BOTTOM: f32 = 48.;
pub const MOVE_SLOP: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldEnd {
    None,
    Ended,
    Moved,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Hold {
    Resize(Resize),
    Section(Box<SectionHold>),
}

impl Hold {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Move,
    Edge(HitZone),
    Gutter(GutterId, SplitDir),
}

impl Grip {
    pub fn label(self) -> &'static str {
        match self {
            Grip::Move => "move section",
            Grip::Edge(_) | Grip::Gutter(..) => "resize in the section",
        }
    }
}

const DEFAULT_LAYOUT: &str = "default section layout";

#[derive(Clone, Debug, PartialEq)]
pub struct SectionHold {
    pub grip: Grip,
    pub pressed: Drawn,
    pub from: Point<Pixels>,
    pub heading: Heading,
    pub moved: bool,
    pub slid: Option<Shift>,
}

impl SectionHold {
    fn comes_back(&self) -> bool {
        self.grip == Grip::Move && self.pressed.way.is_some()
    }

    pub fn at(&self, d: (f32, f32), view: Rect) -> SectionLayout {
        let s = &self.pressed.layout;
        let by = (f64::from(d.0), f64::from(d.1));
        match self.grip {
            Grip::Move => {
                let f = self.pressed.frame();
                let aside = self.slid.map_or(0., Shift::by);
                let title = (f.x + aside + d.0, f.y + d.1 - SECTION_TAB);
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

pub fn keep_reachable(at: (f32, f32), w: f32, view: Rect) -> (f32, f32) {
    let clamp = |v: f32, lo: f32, hi: f32| v.max(lo).min(hi.max(lo));
    (
        clamp(at.0, view.x - w + REACH_X, view.x + view.w - REACH_X),
        clamp(at.1, view.y + REACH_TOP, view.y + view.h - REACH_BOTTOM),
    )
}

pub fn movable(w: &Win) -> bool {
    w.kind == WinKind::Thread
}

pub fn hold_cursor(style: CursorStyle) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, w, _| w.set_window_cursor_style(style),
    )
    .absolute()
    .size_0()
}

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
            slid: None,
        })));
    }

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
        if hit != SectionHit::Pin {
            self.motion.finish();
            self.select_pressed(s.layout.root, cx);
        }
        let double = e.click_count == 2;
        let grip = match hit {
            SectionHit::Pin => return self.toggle_pin(s.layout.root, window, cx),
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

    fn select_pressed(&mut self, root: NodeId, cx: &mut Context<Self>) {
        let now = self
            .live_ref()
            .and_then(super::super::chat::live::Live::selected_section);
        if root == crate::derive::NO_CHAT || now == Some(root) {
            return;
        }
        self.click_window(root as WinId, None, cx);
        if let Some(l) = self.live_mut()
            && l.selected_section() != Some(root)
        {
            l.model.select(Some(root));
            l.dirty = true;
        }
    }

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
                    let root = s.pressed.layout.root;
                    self.motion.lift(root as WinId, now);
                    if let Source::Live(l) = &mut self.source {
                        s.slid = l.ui.slid.take(root).or(s.slid);
                    }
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

    pub(crate) fn end_hold(&mut self) -> HoldEnd {
        match self.win_hold.take() {
            Some(Hold::Resize(r)) => {
                self.end_resize(r);
                HoldEnd::Ended
            }
            Some(Hold::Section(s)) if s.moved => {
                if s.comes_back() {
                    self.section_back(&s);
                } else {
                    self.end_section(*s);
                }
                HoldEnd::Moved
            }
            Some(Hold::Section(_)) => HoldEnd::Ended,
            None => HoldEnd::None,
        }
    }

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
            self.keep_camera = true;
        }
    }

    pub(crate) fn cancel_hold(&mut self) {
        let Some(hold) = self.win_hold.take() else {
            return;
        };
        if matches!(&hold, Hold::Section(s) if s.moved) {
            self.suppress_head_click = true;
        }
        match hold {
            Hold::Resize(r) => {
                let now = self.now_ms();
                self.motion.drop_lift(now);
                if let Some(l) = self.live_mut() {
                    l.ui.win_size.remove(&r.id);
                    l.dirty = true;
                }
            }
            Hold::Section(s) => self.section_back(&s),
        }
    }

    fn section_back(&mut self, s: &SectionHold) {
        let now = self.now_ms();
        self.motion.drop_lift(now);
        if s.moved && s.comes_back() {
            (self.chat_glides_home, self.keep_camera) = (true, true);
        }
        if let Some(l) = self.live_mut() {
            l.ui.section_hold = None;
            if let Some(to) = s.slid {
                l.ui.slid.put_back(s.pressed.layout.root, to);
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
        assert_eq!(
            keep_reachable((-2000., 400.), 600., VIEW).0,
            -100. - 600. + 140.
        );
        assert_eq!(keep_reachable((5000., 400.), 600., VIEW).0, 900. - 140.);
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
        assert_eq!(keep_reachable((500., 500.), 100., tiny), (40., 4.));
    }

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
            flows: false,
            way: None,
        }
    }

    fn hold(grip: Grip, pressed: Drawn) -> SectionHold {
        SectionHold {
            grip,
            pressed,
            from: Point::default(),
            heading: Heading::default(),
            moved: true,
            slid: None,
        }
    }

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
        let up = hold(Grip::Move, s).at((0., -5000.), VIEW);
        assert_eq!(up.y as f32, VIEW.y + REACH_TOP + SECTION_TAB);
    }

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

    #[test]
    fn a_grown_section_pushes_its_neighbour() {
        let a = drawn(0, 1, &[], 0., 0.);
        let b = drawn(1, 20, &[], a.layout.w + 80., 0.);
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
