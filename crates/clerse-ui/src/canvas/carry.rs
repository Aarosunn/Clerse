//! The one drag of the canvas (P1; UX page `winDrag`): anything picked up, a branch, a Views
//! window, a tab, a View card, a message, moves the same way.
//!
//! Nothing else moves while something is held. One outlined box shows the place it takes if it is
//! let go now: the box starts at the thing's own place, glides to a new place once that place has
//! held for [`motion::BOX_SETTLE_MS`], and goes back home over nothing. What is held shrinks round
//! the pointer, so it does not hide the box; let go it glides into the box, and then the box
//! fades.
//!
//! Everything is in canvas px and worked out anew from the pointer and the clock, so the camera
//! may move and tiles may come and go meanwhile. Pure: no gpui, no model. The workbench's half,
//! what stands under the pointer and what a drop does, is `canvas::carrying`.

use clerse_protocol::NodeId;
use clerse_theme::motion;
use clerse_theme::tokens::{HELD_GONE_SCALE, HELD_OPACITY, HELD_SCALE, PULL_OPACITY};

use crate::canvas::landing::Target;
use crate::canvas::motion::lerp;
use crate::canvas::scene::Rect;

/// A canvas point.
pub type Pt = (f32, f32);

/// The least part of its size a miniature starts at, however small what it grows out of is.
const LEAST: f32 = 0.1;

/// Where letting go would put the held thing. Equal places are the same place, wherever its box
/// is by now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Back where it came from: nothing changes.
    Home,
    /// In the section of this chat.
    In(NodeId, Target),
    /// On the open canvas, where it is held: the box moves with the pointer.
    Free,
}

/// How the held thing is drawn now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its top left corner.
    pub corner: Pt,
    /// Its size, as a part of its own.
    pub scale: f32,
    pub opacity: f32,
}

/// Let go: on its way into the box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Landing {
    t: f64,
    from: Pose,
    end: End,
}

/// What becomes of the held thing in its box.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    /// It stands there, at full size.
    Stands,
    /// A miniature goes into what it is of (its message, its tab), as wide as that.
    Back,
    /// It is gone, into a symbol.
    Gone,
}

/// A held card over a hidden tab: after a short stop there, that tab opens (`stPeek`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peek<T> {
    /// The tab, since when, and when it was last over it.
    over: Option<(T, f64, f64)>,
}

impl<T: Copy + PartialEq> Peek<T> {
    /// It is over `tab` now. True: the tab opens. Away from it for more than
    /// [`motion::TAB_PEEK_AWAY_MS`], the stop starts anew.
    pub fn over(&mut self, tab: T, now: f64) -> bool {
        let away = motion::TAB_PEEK_AWAY_MS as f64;
        let since = match self.over {
            Some((t, since, last)) if t == tab && now - last <= away => since,
            _ => now,
        };
        self.over = Some((tab, since, now));
        let opens = now - since >= motion::TAB_PEEK_MS as f64;
        if opens {
            self.over = None;
        }
        opens
    }

    /// It is over something else of the section.
    pub fn off(&mut self) {
        self.over = None;
    }
}

/// Something in the hand, or on its way out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Carry {
    /// The pointer.
    at: Pt,
    /// From the corner to the point it is held by, at full size.
    grab: Pt,
    /// Its full width.
    wide: f32,
    /// A miniature, which grows out of its home into the hand.
    mini: bool,
    t0: f64,
    home: Rect,
    /// Where the box is or glides to, its rect there, and where it glides from since when.
    goal: (Place, Rect),
    from: Rect,
    gt: f64,
    /// The place under the pointer, since when.
    want: (Place, Rect),
    since: f64,
    landing: Option<Landing>,
    /// Motion is off: everything is at its end at once.
    still: bool,
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn mix_pt(a: Pt, b: Pt, k: f32) -> Pt {
    (mix(a.0, b.0, k), mix(a.1, b.1, k))
}

impl Carry {
    /// Picked up at `now` out of `home`, `wide` px wide, held by the point `grab` from its corner.
    pub fn new(home: Rect, wide: f32, grab: Pt, mini: bool, still: bool, now: f64) -> Self {
        Carry {
            at: (home.x + grab.0, home.y + grab.1),
            grab,
            wide,
            mini,
            t0: now,
            home,
            goal: (Place::Home, home),
            from: home,
            gt: now,
            want: (Place::Home, home),
            since: now,
            landing: None,
            still,
        }
    }

    /// It moves in time, in a test that looks at the way there.
    #[cfg(test)]
    pub fn play(&mut self) {
        self.still = false;
    }

    /// Progress of `m`, which started at `since`.
    fn k(&self, m: motion::Motion, since: f64, now: f64) -> f32 {
        if self.still {
            1.
        } else {
            m.at((now - since) as f32)
        }
    }

    /// It is still in the hand.
    pub fn held(&self) -> bool {
        self.landing.is_none()
    }

    /// The point the pointer holds it by, from its corner at full size.
    pub fn grab(&self) -> Pt {
        self.grab
    }

    /// The pointer is at `at` over `place`, whose box is `rect` (`home`'s for [`Place::Home`]).
    pub fn over(&mut self, at: Pt, place: Place, rect: Rect, now: f64) {
        self.at = at;
        if place != self.want.0 {
            self.since = now;
        }
        self.want = (place, rect);
    }

    /// The thing's own place is at `home` now (its section moved, a tile beside it went).
    pub fn home_is(&mut self, home: Rect) {
        self.home = home;
        for p in [&mut self.goal, &mut self.want] {
            if p.0 == Place::Home {
                p.1 = home;
            }
        }
    }

    /// The box heads for the place under the pointer once that has held for a moment. Every
    /// frame.
    pub fn step(&mut self, now: f64) {
        let settled = now - self.since >= motion::BOX_SETTLE_MS as f64;
        if self.held() && (self.want.0 == self.goal.0 || settled) {
            self.head_for(self.want, now);
        }
    }

    fn head_for(&mut self, to: (Place, Rect), now: f64) {
        if to.0 != self.goal.0 {
            self.from = self.box_at(now);
            self.gt = now;
        }
        self.goal = to;
    }

    /// The box now. A place that moves with the pointer is followed without lag once the glide is
    /// over.
    pub fn box_at(&self, now: f64) -> Rect {
        lerp(
            self.from,
            self.goal.1,
            self.k(motion::BOX_GLIDE, self.gt, now),
        )
    }

    /// How strongly the box shows: it fades in when the drag starts.
    pub fn box_opacity(&self, now: f64) -> f32 {
        self.k(motion::BOX_FADE, self.t0, now)
    }

    /// Where it goes when it goes home.
    pub fn home(&self) -> Rect {
        self.home
    }

    /// Let go over a place where it will stand: it is on its way there, not home.
    pub fn goes_in(&self) -> bool {
        (self.landing).is_some_and(|l| l.end == End::Stands) && self.goal.0 != Place::Home
    }

    /// Let go, on its way home.
    pub fn goes_home(&self) -> bool {
        self.landing.is_some() && self.goal.0 == Place::Home
    }

    /// Let go into `place`, whose box is `rect`; [`Place::Home`]: it goes back.
    pub fn let_go(&mut self, place: Place, rect: Rect, now: f64) {
        let from = self.pose(now);
        self.head_for((place, rect), now);
        let end = match place {
            Place::In(_, Target::Symbol(_)) => End::Gone,
            Place::In(_, Target::Row(_)) => End::Back,
            Place::Home if self.mini => End::Back,
            _ => End::Stands,
        };
        self.landing = Some(Landing { t: now, from, end });
    }

    /// The box it lands in is at `rect` now.
    pub fn lands_at(&mut self, rect: Rect) {
        self.goal.1 = rect;
    }

    /// The miniature is the real thing from here, `wide` px wide: it goes on from the same spot
    /// and size.
    pub fn becomes(&mut self, wide: f32) {
        if let Some(l) = &mut self.landing {
            l.from.scale *= self.wide / wide.max(1.);
            l.end = End::Stands;
        }
        (self.mini, self.wide) = (false, wide);
    }

    pub fn pose(&self, now: f64) -> Pose {
        if let Some(l) = self.landing {
            let e = self.k(motion::HELD_LAND, l.t, now);
            let goal = self.goal.1;
            let to = match l.end {
                End::Stands => 1.,
                End::Back => goal.w / self.wide,
                End::Gone => HELD_GONE_SCALE,
            };
            return Pose {
                corner: mix_pt(l.from.corner, (goal.x, goal.y), e),
                scale: mix(l.from.scale, to, e),
                opacity: match l.end {
                    End::Stands => HELD_OPACITY,
                    End::Gone => mix(l.from.opacity, 0., e),
                    End::Back if self.still => 0.,
                    End::Back => {
                        let k = ((now - l.t) as f32 / motion::HELD_LAND.ms as f32).min(1.);
                        l.from.opacity.min(2. - 2. * k)
                    }
                },
            };
        }
        let hand = |s: f32| (self.at.0 - self.grab.0 * s, self.at.1 - self.grab.1 * s);
        if self.mini {
            let k = self.k(motion::MESSAGE_PULL, self.t0, now);
            let scale = mix((self.home.w / self.wide).clamp(LEAST, 1.), HELD_SCALE, k);
            return Pose {
                corner: mix_pt((self.home.x, self.home.y), hand(scale), k),
                scale,
                opacity: mix(PULL_OPACITY, HELD_OPACITY, k),
            };
        }
        let scale = mix(1., HELD_SCALE, self.k(motion::HELD_SHRINK, self.t0, now));
        Pose {
            corner: hand(scale),
            scale,
            opacity: HELD_OPACITY,
        }
    }

    /// It is in the box: the drag is over, but for the box's fade.
    pub fn landed(&self, now: f64) -> bool {
        (self.landing).is_some_and(|l| self.still || now - l.t >= motion::HELD_LAND.ms as f64)
    }

    /// Something still changes by itself: another frame is wanted. While the pointer rests and
    /// the box is in place, nothing does.
    pub fn running(&self, now: f64) -> bool {
        let runs = |m: motion::Motion, t: f64| !self.still && now - t < m.ms as f64;
        if self.landing.is_some() {
            return true;
        }
        let grow = if self.mini {
            motion::MESSAGE_PULL
        } else {
            motion::HELD_SHRINK
        };
        self.want.0 != self.goal.0
            || runs(grow, self.t0)
            || runs(motion::BOX_FADE, self.t0)
            || runs(motion::BOX_GLIDE, self.gt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{SectionTile, TileSide};

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    /// The branch of the page's recording `P1-drop-nothing-branch`.
    const HOME: Rect = Rect {
        x: 1382.,
        y: 122.,
        w: 777.,
        h: 900.,
    };
    const A: Place = Place::In(1, Target::Beside(SectionTile::Chat, TileSide::Right));
    const B: Place = Place::In(1, Target::Beside(SectionTile::Chat, TileSide::Bottom));

    fn carry(still: bool) -> Carry {
        Carry::new(HOME, HOME.w, (100., 20.), false, still, 0.)
    }

    fn close(a: Rect, b: Rect) -> bool {
        [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)]
            .iter()
            .all(|(a, b)| (a - b).abs() < 0.01)
    }

    #[test]
    fn it_shrinks_to_55_percent_round_the_point_it_is_held_by() {
        let c = carry(false);
        assert_eq!(c.pose(0.).scale, 1.);
        assert_eq!(c.pose(0.).corner, (HOME.x, HOME.y));
        let mid = c.pose(80.);
        assert!(mid.scale < 1. && mid.scale > 0.55);
        for t in [0., 40., 80., 160., 900.] {
            let p = c.pose(t);
            let hand = (p.corner.0 + 100. * p.scale, p.corner.1 + 20. * p.scale);
            assert!((hand.0 - 1482.).abs() < 0.01 && (hand.1 - 142.).abs() < 0.01);
        }
        assert_eq!(c.pose(160.).scale, 0.55);
        assert!(
            (c.pose(160.).scale * HOME.w - 427.4).abs() < 0.1,
            "the recording's width"
        );
    }

    #[test]
    fn the_box_waits_70_ms_on_a_new_place_then_glides_there_in_220() {
        let mut c = carry(false);
        let a = r(605., 122., 777., 900.);
        c.over((700., 300.), A, a, 1000.);
        c.step(1000.);
        assert!(close(c.box_at(1000.), HOME));
        assert!(c.running(1000.), "it waits for the place to hold");
        c.step(1069.);
        assert!(close(c.box_at(1069.), HOME));
        c.step(1070.);
        assert!(close(c.box_at(1070.), HOME), "it starts where it was");
        let mid = c.box_at(1180.);
        assert!(mid.x < HOME.x && mid.x > a.x);
        assert!(close(c.box_at(1290.), a));
        assert!(!c.running(1300.), "the pointer rests: no more frames");
    }

    #[test]
    fn passing_over_a_place_does_not_move_the_box_and_nothing_sends_it_home() {
        let mut c = carry(false);
        let (a, b) = (r(605., 122., 777., 900.), r(591., 590., 777., 432.));
        c.over((700., 300.), A, a, 1000.);
        c.step(1000.);
        c.over((700., 900.), B, b, 1040.);
        c.step(1080.);
        assert!(
            close(c.box_at(1080.), HOME),
            "A held for only 40 ms, B for 40"
        );
        c.step(1110.);
        assert!(close(c.box_at(1330.), b));
        c.over((3000., 60.), Place::Home, HOME, 2000.);
        c.step(2070.);
        assert!(close(c.box_at(2290.), HOME));
    }

    #[test]
    fn a_place_on_the_open_canvas_is_followed_without_lag_after_the_glide() {
        let mut c = carry(false);
        c.over((0., 0.), Place::Free, r(0., 0., 420., 300.), 100.);
        c.step(170.);
        c.over((50., 0.), Place::Free, r(50., 0., 420., 300.), 200.);
        c.step(200.);
        assert!(c.box_at(200.).x > 50., "still on its way");
        c.over((90., 0.), Place::Free, r(90., 0., 420., 300.), 600.);
        c.step(600.);
        assert_eq!(c.box_at(600.).x, 90.);
    }

    #[test]
    fn let_go_it_grows_back_into_the_box_over_260_ms() {
        let mut c = carry(false);
        let a = r(605., 122., 777., 900.);
        c.over((700., 300.), A, a, 1000.);
        // Let go before the place held for 70 ms: it counts all the same.
        c.let_go(A, a, 1010.);
        assert!(!c.held() && !c.landed(1010.));
        assert_eq!(c.pose(1010.).scale, 0.55);
        assert!(!c.landed(1269.) && c.landed(1270.));
        let p = c.pose(1270.);
        assert_eq!((p.corner, p.scale), ((a.x, a.y), 1.));
        assert!(close(c.box_at(1270.), a));
    }

    #[test]
    fn a_miniature_grows_out_of_the_message_and_goes_back_into_it() {
        let msg = r(900., 400., 300., 44.);
        let mut c = Carry::new(msg, 600., (90., 14.), true, false, 0.);
        c.over((1500., 300.), Place::Home, msg, 0.);
        let p = c.pose(0.);
        assert_eq!(
            (p.corner, p.scale),
            ((900., 400.), 0.5),
            "as wide as the message"
        );
        assert_eq!(p.opacity, PULL_OPACITY);
        let p = c.pose(200.);
        assert_eq!((p.scale, p.opacity), (0.55, HELD_OPACITY));
        assert!((p.corner.0 - (1500. - 90. * 0.55)).abs() < 0.01);
        c.let_go(Place::Home, msg, 300.);
        assert_eq!(
            c.pose(430.).opacity,
            HELD_OPACITY,
            "it fades in the second half"
        );
        let end = c.pose(560.);
        assert_eq!(
            (end.corner, end.scale, end.opacity),
            ((900., 400.), 0.5, 0.)
        );
    }

    #[test]
    fn a_hidden_tab_opens_after_450_ms_over_it() {
        let mut p = Peek::default();
        assert!(!p.over(2, 1000.) && !p.over(2, 1449.) && p.over(2, 1450.));
        // Another tab, and one it left for a while, start anew.
        assert!(!p.over(2, 2000.) && !p.over(3, 2400.) && !p.over(3, 2460.));
        assert!(!p.over(3, 3461.) && !p.over(3, 3910.) && p.over(3, 3911.));
        // Out of the section for a moment does not; onto something else in it does.
        assert!(!p.over(2, 5000.) && p.over(2, 5900.));
        assert!(!p.over(2, 6000.));
        p.off();
        assert!(!p.over(2, 6460.));
    }

    /// The recording `P3-card-onto-symbol`: it shrinks to a fifth into the symbol and is gone.
    #[test]
    fn let_go_over_a_symbol_it_goes_into_it() {
        let mut c = carry(false);
        let symbol = r(2000., 93., 24., 24.);
        let into = Place::In(1, Target::Symbol(2));
        c.over((2010., 100.), into, symbol, 1000.);
        c.let_go(into, symbol, 1000.);
        let start = c.pose(1000.);
        assert_eq!((start.scale, start.opacity), (HELD_SCALE, HELD_OPACITY));
        assert!(!c.goes_in(), "it does not stand there");
        let half = c.pose(1130.);
        assert!(half.scale < HELD_SCALE && half.scale > HELD_GONE_SCALE);
        assert!(half.opacity < HELD_OPACITY && half.opacity > 0.);
        let end = c.pose(1260.);
        assert_eq!((end.corner, end.opacity), ((2000., 93.), 0.));
        assert!((end.scale - HELD_GONE_SCALE).abs() < 1e-5);
        assert!(c.landed(1260.));
    }

    /// A tab put down in its own row: its miniature goes into the tab, as wide as that.
    #[test]
    fn let_go_in_its_row_a_tab_goes_back_into_it() {
        let mut c = Carry::new(r(900., 100., 120., 23.), 600., (70., 14.), true, false, 0.);
        let to = r(1100., 100., 120., 23.);
        let row = Place::In(1, Target::Row(2));
        c.let_go(row, to, 300.);
        assert!(!c.goes_in());
        let end = c.pose(560.);
        assert_eq!((end.corner, end.opacity), ((1100., 100.), 0.));
        assert!((end.scale - 0.2).abs() < 1e-5);
    }

    #[test]
    fn a_miniature_that_becomes_the_window_goes_on_from_the_same_size() {
        let msg = r(900., 400., 300., 44.);
        let mut c = Carry::new(msg, 600., (90., 14.), true, false, 0.);
        let a = r(605., 122., 1200., 900.);
        c.let_go(A, a, 300.);
        let was = c.pose(300.).scale * 600.;
        c.becomes(1200.);
        assert!((c.pose(300.).scale * 1200. - was).abs() < 0.01);
        assert_eq!(c.pose(560.).scale, 1.);
    }

    #[test]
    fn with_motion_off_everything_is_there_at_once() {
        let mut c = carry(true);
        assert_eq!(c.pose(0.).scale, 0.55);
        let a = r(605., 122., 777., 900.);
        c.over((700., 300.), A, a, 100.);
        c.step(170.);
        assert_eq!(c.box_at(170.), a);
        assert!(!c.running(170.));
        c.let_go(A, a, 200.);
        assert!(c.landed(200.));
    }
}
