use clerse_protocol::NodeId;
use clerse_theme::motion;
use clerse_theme::tokens::{HELD_GONE_SCALE, HELD_OPACITY, HELD_SCALE, PULL_OPACITY};

use crate::canvas::landing::Target;
use crate::canvas::motion::lerp;
use crate::canvas::scene::Rect;

pub type Pt = (f32, f32);

const LEAST: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Home,
    In(NodeId, Target),
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub corner: Pt,
    pub scale: f32,
    pub opacity: f32,
    pub size: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    scale: f32,
    size: (f32, f32),
    opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Landing {
    t: f64,
    from: Pose,
    end: End,
    free: bool,
    immediate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Stands,
    Back,
    Gone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peek<T> {
    hovered: Option<(T, f64, f64)>,
}

impl<T: Copy + PartialEq> Peek<T> {
    pub fn over(&mut self, tab: T, now: f64) -> bool {
        let away = motion::TAB_PEEK_AWAY_MS as f64;
        let since = match self.hovered {
            Some((t, since, last)) if t == tab && now - last <= away => since,
            _ => now,
        };
        self.hovered = Some((tab, since, now));
        let opens = now - since >= motion::TAB_PEEK_MS as f64;
        if opens {
            self.hovered = None;
        }
        opens
    }

    pub fn off(&mut self) {
        self.hovered = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxFade {
    pub rect: Rect,
    pub from: f32,
    pub since: f64,
}

impl BoxFade {
    pub fn opacity(&self, now: f64) -> f32 {
        self.from * (1. - motion::BOX_FADE.at((now - self.since) as f32))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Carry {
    at: Pt,
    grab: Pt,
    wide: f32,
    mini: bool,
    home_free: bool,
    home: Rect,
    shape_from: Shape,
    shape_to: Shape,
    turn: f64,
    gliding_to: (Place, Rect),
    box_from: Rect,
    box_to: Rect,
    glide_since: f64,
    box_on: bool,
    box_from_opacity: f32,
    under_pointer: (Place, Rect),
    under_pointer_since: f64,
    landing: Option<Landing>,
    motion_off: bool,
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn mix_pt(a: Pt, b: Pt, k: f32) -> Pt {
    (mix(a.0, b.0, k), mix(a.1, b.1, k))
}

impl Carry {
    pub fn new(
        home: Rect,
        wide: f32,
        grab: Pt,
        mini: bool,
        home_free: bool,
        still: bool,
        now: f64,
    ) -> Self {
        let start_free = !mini && home_free;
        let opacity = if start_free { 1. } else { HELD_OPACITY };
        let shape_from = Shape {
            scale: 1.,
            size: (home.w, home.h),
            opacity,
        };
        let shape_to = Shape {
            scale: if start_free { 1. } else { HELD_SCALE },
            size: (home.w, home.h),
            opacity,
        };
        Carry {
            at: (home.x + grab.0, home.y + grab.1),
            grab,
            wide,
            mini,
            home_free,
            home,
            shape_from,
            shape_to,
            turn: now,
            gliding_to: (Place::Home, home),
            box_from: home,
            box_to: home,
            glide_since: now,
            box_on: !start_free,
            box_from_opacity: 0.,
            under_pointer: (Place::Home, home),
            under_pointer_since: now,
            landing: None,
            motion_off: still,
        }
    }

    #[cfg(test)]
    pub fn play(&mut self) {
        self.motion_off = false;
    }

    fn is_free(&self, place: Place) -> bool {
        !self.mini
            && match place {
                Place::Free => true,
                Place::Home => self.home_free,
                Place::In(_, _) => false,
            }
    }

    fn k(&self, m: motion::Motion, since: f64, now: f64) -> f32 {
        if self.motion_off {
            1.
        } else {
            m.at((now - since) as f32)
        }
    }

    fn shape(&self, now: f64) -> Shape {
        let k = self.k(motion::HELD_SHRINK, self.turn, now);
        Shape {
            scale: mix(self.shape_from.scale, self.shape_to.scale, k),
            size: mix_pt(self.shape_from.size, self.shape_to.size, k),
            opacity: mix(self.shape_from.opacity, self.shape_to.opacity, k),
        }
    }

    pub fn held(&self) -> bool {
        self.landing.is_none()
    }

    pub fn grab(&self) -> Pt {
        self.grab
    }

    pub fn over(&mut self, at: Pt, place: Place, rect: Rect, now: f64) {
        self.at = at;
        if place != self.under_pointer.0 {
            self.under_pointer_since = now;
        }
        self.under_pointer = (place, rect);
    }

    pub fn home_is(&mut self, home: Rect) {
        self.home = home;
        for p in [&mut self.gliding_to, &mut self.under_pointer] {
            if p.0 == Place::Home {
                p.1 = home;
            }
        }
        if self.gliding_to.0 == Place::Home && !self.is_free(Place::Home) {
            self.box_to = home;
        }
    }

    pub fn step(&mut self, now: f64) {
        let settled = now - self.under_pointer_since >= motion::BOX_SETTLE_MS as f64;
        if self.held() && (self.under_pointer.0 == self.gliding_to.0 || settled) {
            self.head_for(self.under_pointer, now);
        }
    }

    fn head_for(&mut self, to: (Place, Rect), now: f64) {
        let was_free = self.is_free(self.gliding_to.0);
        let now_free = self.is_free(to.0);
        if to.0 != self.gliding_to.0 {
            if was_free != now_free {
                self.shape_from = self.shape(now);
                self.shape_to = if now_free {
                    Shape {
                        scale: 1.,
                        size: (to.1.w, to.1.h),
                        opacity: 1.,
                    }
                } else {
                    Shape {
                        scale: HELD_SCALE,
                        size: (self.home.w, self.home.h),
                        opacity: HELD_OPACITY,
                    }
                };
                self.box_from_opacity = self.box_opacity(now);
                self.box_on = !now_free;
                self.turn = now;
            }
            if now_free {
                self.box_from = self.box_at(now);
                self.box_to = self.box_from;
            } else if was_free {
                self.box_from = to.1;
                self.box_to = to.1;
                self.glide_since = now;
            } else {
                self.box_from = self.box_at(now);
                self.box_to = to.1;
                self.glide_since = now;
            }
        } else if !now_free {
            self.box_to = to.1;
        }
        self.gliding_to = to;
    }

    pub fn box_at(&self, now: f64) -> Rect {
        lerp(
            self.box_from,
            self.box_to,
            self.k(motion::BOX_GLIDE, self.glide_since, now),
        )
    }

    pub fn box_opacity(&self, now: f64) -> f32 {
        let to = if self.box_on { 1. } else { 0. };
        mix(
            self.box_from_opacity,
            to,
            self.k(motion::BOX_FADE, self.turn, now),
        )
    }

    pub fn fade_box(&self, now: f64) -> Option<BoxFade> {
        let from = self.box_opacity(now);
        (!self.motion_off && from > 0.).then(|| BoxFade {
            rect: self.box_at(now),
            from,
            since: now,
        })
    }

    pub fn home(&self) -> Rect {
        self.home
    }

    pub fn goes_in(&self) -> bool {
        (self.landing).is_some_and(|l| l.end == End::Stands) && self.gliding_to.0 != Place::Home
    }

    pub fn goes_home(&self) -> bool {
        self.landing.is_some() && self.gliding_to.0 == Place::Home
    }

    pub fn let_go(&mut self, place: Place, rect: Rect, now: f64) {
        let from = self.pose(now);
        let free = self.is_free(place);
        if self.box_on {
            if free {
                self.box_from_opacity = self.box_opacity(now);
                self.box_on = false;
                self.turn = now;
                self.box_from = self.box_at(now);
                self.box_to = self.box_from;
            } else if place != self.gliding_to.0 {
                self.box_from = self.box_at(now);
                self.box_to = rect;
                self.glide_since = now;
            } else {
                self.box_to = rect;
            }
        }
        self.gliding_to = (place, rect);
        let end = match place {
            Place::In(_, Target::Symbol(_)) => End::Gone,
            Place::In(_, Target::Row(_)) => End::Back,
            Place::Home if self.mini => End::Back,
            _ => End::Stands,
        };
        let immediate = free
            && end == End::Stands
            && (from.corner.0 - rect.x).abs() < 0.01
            && (from.corner.1 - rect.y).abs() < 0.01
            && (from.scale - 1.).abs() < 1e-4
            && (from.size.0 - rect.w).abs() < 0.01
            && (from.size.1 - rect.h).abs() < 0.01
            && (from.opacity - 1.).abs() < 1e-4;
        self.landing = Some(Landing {
            t: now,
            from,
            end,
            free,
            immediate,
        });
    }

    pub fn lands_at(&mut self, rect: Rect) {
        self.gliding_to.1 = rect;
        if self.box_on {
            self.box_to = rect;
        }
    }

    pub fn becomes(&mut self, size: (f32, f32)) {
        if self.mini {
            if let Some(l) = &mut self.landing {
                l.from.scale *= self.wide / size.0.max(1.);
                l.from.size = size;
                l.end = End::Stands;
            }
            self.mini = false;
        }
        self.wide = size.0;
    }

    pub fn pose(&self, now: f64) -> Pose {
        if let Some(l) = self.landing {
            let e = self.k(motion::HELD_LAND, l.t, now);
            let goal = self.gliding_to.1;
            let to = match l.end {
                End::Stands => 1.,
                End::Back => goal.w / self.wide,
                End::Gone => HELD_GONE_SCALE,
            };
            let to_size = match l.end {
                End::Stands => (goal.w, goal.h),
                End::Back | End::Gone => l.from.size,
            };
            return Pose {
                corner: mix_pt(l.from.corner, (goal.x, goal.y), e),
                scale: mix(l.from.scale, to, e),
                size: mix_pt(l.from.size, to_size, e),
                opacity: match l.end {
                    End::Stands => mix(l.from.opacity, 1., e),
                    End::Gone => mix(l.from.opacity, 0., e),
                    End::Back if self.motion_off => 0.,
                    End::Back => {
                        let k = ((now - l.t) as f32 / motion::HELD_LAND.ms as f32).min(1.);
                        l.from.opacity.min(2. - 2. * k)
                    }
                },
            };
        }
        let hand = |s: f32| (self.at.0 - self.grab.0 * s, self.at.1 - self.grab.1 * s);
        if self.mini {
            let k = self.k(motion::MESSAGE_PULL, self.turn, now);
            let scale = mix((self.home.w / self.wide).clamp(LEAST, 1.), HELD_SCALE, k);
            return Pose {
                corner: mix_pt((self.home.x, self.home.y), hand(scale), k),
                scale,
                opacity: mix(PULL_OPACITY, HELD_OPACITY, k),
                size: (self.home.w, self.home.h),
            };
        }
        let shape = self.shape(now);
        Pose {
            corner: hand(shape.scale),
            scale: shape.scale,
            opacity: shape.opacity,
            size: shape.size,
        }
    }

    pub fn landed(&self, now: f64) -> bool {
        (self.landing).is_some_and(|l| {
            l.immediate || self.motion_off || now - l.t >= motion::HELD_LAND.ms as f64
        })
    }

    pub fn free_landed(&self) -> bool {
        self.landing.is_some_and(|l| l.free)
    }

    pub fn running(&self, now: f64) -> bool {
        let runs = |m: motion::Motion, t: f64| !self.motion_off && now - t < m.ms as f64;
        if self.landing.is_some() {
            return true;
        }
        let box_target = if self.box_on { 1. } else { 0. };
        self.under_pointer.0 != self.gliding_to.0
            || (self.mini && runs(motion::MESSAGE_PULL, self.turn))
            || (!self.mini
                && self.shape_from != self.shape_to
                && runs(motion::HELD_SHRINK, self.turn))
            || (self.box_from_opacity != box_target && runs(motion::BOX_FADE, self.turn))
            || (self.box_from != self.box_to && runs(motion::BOX_GLIDE, self.glide_since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{SectionTile, TileSide};

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    const HOME: Rect = Rect {
        x: 1382.,
        y: 122.,
        w: 777.,
        h: 900.,
    };
    const A: Place = Place::In(1, Target::Beside(SectionTile::Chat, TileSide::Right));
    const B: Place = Place::In(1, Target::Beside(SectionTile::Chat, TileSide::Bottom));

    fn carry(still: bool) -> Carry {
        Carry::new(HOME, HOME.w, (100., 20.), false, false, still, 0.)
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
        let mut c = Carry::new(HOME, HOME.w, (100., 20.), true, false, false, 0.);
        c.over((100., 20.), Place::Free, r(0., 0., 420., 300.), 100.);
        c.step(170.);
        assert!(c.box_opacity(200.) > 0., "the box still fades");
        c.over((150., 20.), Place::Free, r(50., 0., 420., 300.), 200.);
        c.step(200.);
        assert!(c.pose(200.).corner.0 > 50., "still on its way");
        c.over((190., 20.), Place::Free, r(90., 0., 420., 300.), 600.);
        c.step(600.);
        assert_eq!(c.pose(600.).corner, (90., 0.));
        assert_eq!(c.box_opacity(600.), 0., "the card follows, not a box");
    }

    #[test]
    fn a_miniature_over_free_space_is_whole_follows_the_hand_and_has_no_box() {
        let msg = r(900., 400., 300., 44.);
        let mut c = Carry::new(msg, 420., (90., 14.), true, false, false, 0.);
        assert_eq!(c.pose(200.).scale, HELD_SCALE);
        let at = |x: f32| ((x + 90., 14.), Place::Free, r(x, 0., 420., 300.));
        for (x, now) in [(0., 200.), (0., 270.), (50., 400.), (90., 600.)] {
            let (hand, place, rect) = at(x);
            c.over(hand, place, rect, now);
            c.step(now);
        }
        let p = c.pose(600.);
        assert_eq!(
            (p.corner, p.scale, p.size, p.opacity),
            ((90., 0.), 1., (420., 300.), 1.)
        );
        assert_eq!(c.box_opacity(600.), 0.);
        assert!(!c.running(600.), "it rests in the hand: no more frames");
        c.let_go(Place::Free, r(90., 0., 420., 300.), 600.);
        assert_eq!(c.pose(700.), p, "it stands where it was let go");
    }

    #[test]
    fn a_moving_docking_place_is_followed_without_lag_after_the_glide() {
        let mut c = carry(false);
        c.over((0., 0.), A, r(0., 0., 420., 300.), 100.);
        c.step(170.);
        c.over((50., 0.), A, r(50., 0., 420., 300.), 200.);
        c.step(200.);
        assert!(c.box_at(200.).x > 50., "still on its way");
        c.over((90., 0.), A, r(90., 0., 420., 300.), 600.);
        c.step(600.);
        assert_eq!(c.box_at(600.).x, 90.);
    }

    #[test]
    fn over_free_space_a_card_glides_to_full_size_and_the_box_fades_out() {
        let tile = r(1000., 100., 300., 200.);
        let mut c = Carry::new(tile, tile.w, (50., 20.), false, false, false, 0.);
        assert_eq!(c.pose(200.).scale, HELD_SCALE);
        assert_eq!(c.box_opacity(200.), 1.);
        let free = r(400., 500., 420., 300.);
        c.over((450., 520.), Place::Free, free, 300.);
        c.step(370.);
        let mid = c.pose(450.);
        assert!(mid.scale > HELD_SCALE && mid.scale < 1.);
        assert!(mid.size.0 > 300. && mid.size.0 < 420.);
        assert!(mid.opacity > HELD_OPACITY && mid.opacity < 1.);
        let mid_box = c.box_opacity(450.);
        assert!(mid_box > 0. && mid_box < 1.);
        assert!(close(c.box_at(450.), tile));
        let settled = c.pose(530.);
        assert_eq!(
            (settled.corner, settled.scale, settled.size, settled.opacity),
            ((400., 500.), 1., (420., 300.), 1.)
        );
        assert_eq!(c.box_opacity(550.), 0.);
        assert!(!c.running(560.));
        let dock = r(600., 120., 300., 200.);
        c.over((650., 140.), A, dock, 600.);
        c.step(670.);
        assert!(close(c.box_at(670.), dock));
        assert!(c.box_opacity(750.) > 0.);
        assert_eq!(c.pose(830.).scale, HELD_SCALE);
        assert_eq!(c.pose(830.).size, (300., 200.));
        c.over((450., 520.), Place::Free, free, 900.);
        c.step(970.);
        assert_eq!(c.pose(1130.).scale, 1.);
        assert_eq!(c.box_opacity(1150.), 0.);
        c.let_go(Place::Free, free, 1200.);
        assert!(c.landed(1200.) && c.free_landed());
    }

    #[test]
    fn a_loose_card_has_no_box_at_home_or_in_free_space() {
        let home = r(400., 500., 460., 340.);
        let mut c = Carry::new(home, home.w, (50., 20.), false, true, false, 0.);
        assert_eq!(c.pose(0.).scale, 1.);
        assert_eq!(c.pose(0.).opacity, 1.);
        assert_eq!(c.box_opacity(0.), 0.);
        assert_eq!(c.box_opacity(200.), 0.);
        assert!(!c.running(0.));
        let moved = r(520., 540., 460., 340.);
        c.over((570., 560.), Place::Free, moved, 100.);
        c.step(170.);
        assert_eq!(c.box_opacity(200.), 0.);
        assert_eq!(c.pose(200.).scale, 1.);
        assert_eq!(c.pose(200.).opacity, 1.);
        let dock = r(800., 100., 300., 200.);
        c.over((850., 120.), A, dock, 300.);
        c.step(370.);
        assert_eq!(c.pose(530.).scale, HELD_SCALE);
        assert_eq!(c.box_opacity(550.), 1.);
        c.over((570., 560.), Place::Free, moved, 600.);
        c.step(670.);
        assert_eq!(c.pose(830.).scale, 1.);
        assert_eq!(c.box_opacity(850.), 0.);
        c.let_go(Place::Free, moved, 900.);
        assert!(c.landed(900.) && c.free_landed());
    }

    #[test]
    fn let_go_it_grows_back_into_the_box_over_260_ms() {
        let mut c = carry(false);
        let a = r(605., 122., 777., 900.);
        c.over((700., 300.), A, a, 1000.);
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
        let mut c = Carry::new(msg, 600., (90., 14.), true, false, false, 0.);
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
        assert!(!p.over(2, 2000.) && !p.over(3, 2400.) && !p.over(3, 2460.));
        assert!(!p.over(3, 3461.) && !p.over(3, 3910.) && p.over(3, 3911.));
        assert!(!p.over(2, 5000.) && p.over(2, 5900.));
        assert!(!p.over(2, 6000.));
        p.off();
        assert!(!p.over(2, 6460.));
    }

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

    #[test]
    fn let_go_in_its_row_a_tab_goes_back_into_it() {
        let mut c = Carry::new(
            r(900., 100., 120., 23.),
            600.,
            (70., 14.),
            true,
            false,
            false,
            0.,
        );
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
        let mut c = Carry::new(msg, 600., (90., 14.), true, false, false, 0.);
        let a = r(605., 122., 1200., 900.);
        c.let_go(A, a, 300.);
        let was = c.pose(300.).scale * 600.;
        c.becomes((1200., 900.));
        assert!((c.pose(300.).scale * 1200. - was).abs() < 0.01);
        assert_eq!(c.pose(300.).size, (1200., 900.));
        assert_eq!(c.pose(430.).size, (1200., 900.));
        assert_eq!(c.pose(560.).scale, 1.);
    }

    #[test]
    fn a_lifted_card_that_becomes_itself_keeps_its_scale_and_size() {
        let tile = r(1000., 100., 300., 200.);
        let mut c = Carry::new(tile, tile.w, (50., 20.), false, false, false, 0.);
        let free = r(400., 500., 420., 300.);
        c.over((450., 520.), Place::Free, free, 200.);
        c.step(270.);
        c.let_go(Place::Free, free, 350.);
        let before = c.pose(350.);
        assert!(before.scale > HELD_SCALE && before.scale < 1.);
        assert!(before.size.0 > 300. && before.size.0 < 420.);
        c.becomes((420., 300.));
        let after = c.pose(350.);
        assert_eq!((after.scale, after.size), (before.scale, before.size));
        assert_eq!(c.pose(610.).size, (420., 300.));
        assert_eq!(c.pose(610.).scale, 1.);
    }

    #[test]
    fn letting_go_from_free_space_never_relights_the_box() {
        let tile = r(1000., 100., 300., 200.);
        let mut c = Carry::new(tile, tile.w, (50., 20.), false, false, false, 0.);
        let free = r(400., 500., 420., 300.);
        c.over((450., 520.), Place::Free, free, 300.);
        c.step(370.);
        assert_eq!(c.box_opacity(560.), 0.);
        c.let_go(Place::Home, tile, 600.);
        for t in [600., 680., 780., 860.] {
            assert_eq!(c.box_opacity(t), 0., "esc at {t}");
            assert_eq!(c.pose(t).opacity, 1., "esc opacity at {t}");
        }
        assert!(c.fade_box(860.).is_none());

        let mut c = Carry::new(tile, tile.w, (50., 20.), false, false, false, 0.);
        c.over((450., 520.), Place::Free, free, 300.);
        c.step(370.);
        let dock = r(600., 120., 300., 200.);
        c.over((650., 140.), A, dock, 580.);
        c.let_go(A, dock, 600.);
        for t in [600., 680., 780., 860.] {
            assert_eq!(c.box_opacity(t), 0., "quick dock at {t}");
            assert_eq!(c.pose(t).opacity, 1., "quick dock opacity at {t}");
        }
        assert!(c.fade_box(860.).is_none());
    }

    #[test]
    fn box_fade_continues_from_the_current_opacity_without_jumping() {
        let tile = r(1000., 100., 300., 200.);
        let mut c = Carry::new(tile, tile.w, (50., 20.), false, false, false, 0.);
        let free = r(400., 500., 420., 300.);
        c.over((450., 520.), Place::Free, free, 300.);
        c.step(370.);
        let at = 420.;
        let o = c.box_opacity(at);
        assert!(o > 0.1 && o < 0.9, "{o}");
        let fade = c.fade_box(at).expect("half faded");
        assert!((fade.opacity(at) - o).abs() < 1e-5);
        assert!(fade.opacity(at + 90.) < o && fade.opacity(at + 90.) > 0.);
        assert_eq!(fade.opacity(at + 180.), 0.);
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
