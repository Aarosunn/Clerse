//! Section motion (C26, C17, C18; UX page `glideTo`, `relax`, `.cwin.lifted`): what is drawn
//! while a section's tiles move by themselves. Pure: no gpui; the workbench feeds it each new
//! scene ([`Motion::arrived`]) and asks it every frame what to draw ([`Motion::show`]).
//!
//! The scene always holds the end state (the model and the stored layout are already there), so
//! keys and gestures act on it at once. Only the drawing lags: when a section's layout changes
//! by itself (a tile dropped, the chat moved to the other end, the default layout, an undo, a View
//! that leaves or comes back) every rect of it tweens from where it was drawn last frame to its
//! new place over [`motion::TILE_GLIDE`], ease-out cubic. A window that left is gone at once; one
//! that comes in is clipped by the growing frame. A View card that comes back into its Views
//! window fades in over [`motion::TILE_FADE`]. A Views window minimised to its symbol flies into
//! it with its cards, and out of it when it comes back ([`motion::WINDOW_FLY`]). A section that only moved (pushed out of another's way) glides over
//! [`motion::RELAX`]. A press of the pointer lands every glide at once ([`Motion::finish`]).
//! With motion off every duration is 0 and the end state is drawn at once.
//!
//! A section held by its chat's head lifts the chat a touch ([`motion::LIFT_SCALE`]) and eases it
//! back down when let go.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clerse_protocol::{NodeId, SectionLayout, ViewsWindowId};
use clerse_theme::motion;

use crate::canvas::scene::{Rect, Scene, SectionId, WinId};
use crate::canvas::views_window::{ViewsWin, symbol_rect};

/// How a window is drawn this frame besides its rect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Nothing of it below this y (canvas px) shows: its section's frame is closing over it.
    pub clip: Option<f32>,
    pub opacity: f32,
    /// Its content's scale (a lifted chat); its rect is already scaled.
    pub scale: f32,
    /// It is drawn this large and cut to its rect: a card in a flying Views window, whose text
    /// is not laid out anew for every size on the way.
    pub full: Option<(f32, f32)>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            clip: None,
            opacity: 1.,
            scale: 1.,
            full: None,
        }
    }
}

/// A Views window on its way into or out of its symbol, drawn here instead of in its section.
#[derive(Debug, Clone, PartialEq)]
pub struct Flying {
    pub win: Rc<ViewsWin>,
    /// Its box now, tab included.
    pub rect: Rect,
    pub opacity: f32,
}

/// What to draw this frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    /// Every drawn window and its rect, in drawing order (cards flying into a symbol last).
    pub rects: Vec<(WinId, Rect)>,
    /// The windows drawn other than plainly.
    pub look: HashMap<WinId, Look>,
    /// Sections drawn somewhere other than their rect.
    pub frames: HashMap<SectionId, Rect>,
    /// Views windows drawn somewhere other than their tile, or not whole yet: the tile now (tab
    /// included) and the opacity.
    pub views: HashMap<Key, (Rect, f32)>,
    /// How far the glide of each gliding section is, eased (0..1).
    pub eased: HashMap<SectionId, f32>,
    /// Views windows on their way into or out of their symbols.
    pub flying: Vec<Flying>,
    /// Something still moves: ask for another frame.
    pub moving: bool,
}

/// One section's glide.
#[derive(Debug, Clone, PartialEq)]
struct Glide {
    t0: f64,
    ms: f64,
    /// Its frame where it was drawn.
    frame: Rect,
    /// Its windows where they were drawn.
    from: HashMap<WinId, Rect>,
    /// Its Views windows' tiles where they were drawn.
    tiles: HashMap<Key, Rect>,
    /// Windows that fade in.
    fade: HashSet<WinId>,
}

impl Glide {
    /// Linear progress at `now`, 0..1.
    fn k(&self, now: f64) -> f32 {
        ((now - self.t0) / self.ms).clamp(0., 1.) as f32
    }
}

/// A Views window flying into its symbol, or out of it.
#[derive(Debug, Clone)]
struct Fly {
    t0: f64,
    ms: f64,
    /// Into the symbol.
    away: bool,
    win: Rc<ViewsWin>,
    /// Its cards where they stood (flying away).
    cards: Vec<(WinId, Rect)>,
    symbol: Rect,
}

impl Fly {
    /// Its box when it stands in its place, tab included.
    fn home(&self) -> Rect {
        let tab = self.win.tab();
        Rect {
            h: tab.h + self.win.frame.h,
            ..tab
        }
    }

    /// How far it is in its symbol at `now`: 0 in its place, 1 gone.
    fn k(&self, now: f64) -> f32 {
        let k = motion::ease_land(((now - self.t0) / self.ms).clamp(0., 1.) as f32);
        if self.away { k } else { 1. - k }
    }

    fn done(&self, now: f64) -> bool {
        now - self.t0 >= self.ms
    }

    /// Where `r`, a rect in its place, is drawn `k` of the way: all of it shrinks about its
    /// top-left corner, which moves to the symbol's.
    fn at(&self, r: Rect, k: f32) -> Rect {
        let home = self.home();
        let s = 1. - (1. - self.symbol.w / home.w.max(1.)) * k;
        Rect {
            x: home.x + (self.symbol.x - home.x) * k + (r.x - home.x) * s,
            y: home.y + (self.symbol.y - home.y) * k + (r.y - home.y) * s,
            w: r.w * s,
            h: r.h * s,
        }
    }
}

/// A chat picked up by its head, or being put down.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lift {
    win: WinId,
    t0: f64,
    /// Held (rising, then up); false: let go (easing back down).
    held: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Motion {
    glides: HashMap<SectionId, Glide>,
    flies: Vec<Fly>,
    /// The Views windows of the last scene, and the symbols.
    views: Vec<Rc<ViewsWin>>,
    symbols: Vec<(Key, Rect)>,
    /// Each section's chat and frame as drawn last frame.
    frames: HashMap<SectionId, (NodeId, Rect)>,
    /// Each window as drawn last frame (unscaled), with its section.
    wins: HashMap<WinId, (Rect, Option<SectionId>)>,
    /// Each Views window's tile as drawn last frame, by its place.
    tiles: HashMap<Key, Rect>,
    lift: Option<Lift>,
    /// Each section's chat in the last scene.
    roots: HashMap<SectionId, NodeId>,
    /// The stored sections the last scene was derived from.
    stored: Option<Vec<SectionLayout>>,
}

/// A Views window: its chat and id.
pub type Key = (NodeId, ViewsWindowId);

fn key(w: &ViewsWin) -> Key {
    (w.chat, w.id)
}

/// A Views window's place: the same whichever tab of its stack shows.
pub fn place(w: &ViewsWin) -> Key {
    (w.chat, w.place())
}

/// What a new scene came from ([`Motion::arrived`]).
pub struct Arrival<'a> {
    /// Each section's chat.
    pub roots: HashMap<SectionId, NodeId>,
    /// The stored sections (the canvas layout's).
    pub stored: Option<&'a [SectionLayout]>,
    /// A tile or View came or went in some section.
    pub tiles_changed: bool,
    /// The pointer holds a section or an edge of one: what it moves follows it, no glide.
    pub held: bool,
}

pub(super) fn lerp(a: Rect, b: Rect, e: f32) -> Rect {
    let l = |x: f32, y: f32| x + (y - x) * e;
    Rect {
        x: l(a.x, b.x),
        y: l(a.y, b.y),
        w: l(a.w, b.w),
        h: l(a.h, b.h),
    }
}

/// How a card that stands at `r` is drawn, `k` of the way into a symbol.
fn flown(r: Rect, k: f32) -> Look {
    Look {
        opacity: 1. - k,
        full: Some((r.w, r.h)),
        ..Look::default()
    }
}

/// `r` scaled by `s` about the point [`motion::LIFT_ORIGIN`] of it.
pub fn scaled(r: Rect, s: f32) -> Rect {
    let (ox, oy) = (
        r.x + r.w * motion::LIFT_ORIGIN.0,
        r.y + r.h * motion::LIFT_ORIGIN.1,
    );
    Rect {
        x: ox - (ox - r.x) * s,
        y: oy - (oy - r.y) * s,
        w: r.w * s,
        h: r.h * s,
    }
}

impl Motion {
    /// A new scene arrived from `a`. When its sections changed by themselves (a stored layout
    /// changed, or tiles came or went, and the pointer holds none of it), a section drawn last
    /// frame whose rects differ glides from there. `ms` maps a design duration to the one used
    /// (0 with motion off).
    pub fn arrived(&mut self, scene: &Scene, a: Arrival, now: f64, ms: impl Fn(u64) -> f64) {
        let stored = a.stored.map(<[SectionLayout]>::to_vec);
        let stored_changed = std::mem::replace(&mut self.stored, stored) != self.stored;
        let fresh = std::mem::replace(&mut self.roots, a.roots);
        let by_itself = (stored_changed || a.tiles_changed) && !a.held;
        self.fly(scene, by_itself && scene.expanded.is_none(), now, &ms);
        if !by_itself || scene.expanded.is_some() {
            return;
        }
        for s in scene.sections.iter().filter(|s| s.tiled.is_some()) {
            let Some(&(root, frame)) = self.frames.get(&s.id) else {
                continue;
            };
            // Another chat now stands under this id (another workspace): nothing to glide from.
            if self.roots.get(&s.id) != Some(&root) || fresh.get(&s.id) != Some(&root) {
                continue;
            }
            let to: HashMap<WinId, Rect> = (scene.windows.iter())
                .filter(|w| w.section == Some(s.id))
                .map(|w| (w.id, w.rect))
                .collect();
            let from: HashMap<WinId, Rect> = (self.wins.iter())
                .filter(|(_, (_, sec))| *sec == Some(s.id))
                .map(|(id, (r, _))| (*id, *r))
                .collect();
            let views = || s.tiled.iter().flat_map(|t| &t.views);
            let tiles: HashMap<Key, Rect> = views()
                .filter_map(|v| Some((place(v), *self.tiles.get(&place(v))?)))
                .collect();
            let left = from.keys().any(|id| !to.contains_key(id));
            let came: Vec<WinId> = (to.keys())
                .filter(|id| !from.contains_key(id))
                .copied()
                .collect();
            let same = |a: Rect, b: Rect| a == b;
            let moved = !same(frame, s.rect)
                || !came.is_empty()
                || to.iter().any(|(id, r)| !same(from[id], *r))
                || views().any(|v| tiles.get(&place(v)).is_some_and(|t| !same(*t, v.tile())));
            if !moved {
                continue;
            }
            // Only pushed: the frame and every window moved by one delta, none resized.
            let (dx, dy) = (s.rect.x - frame.x, s.rect.y - frame.y);
            let along = |f: Rect, r: Rect| (r.x - f.x, r.y - f.y, r.w, r.h) == (dx, dy, f.w, f.h);
            let pushed = !left
                && came.is_empty()
                && (frame.w, frame.h) == (s.rect.w, s.rect.h)
                && to.iter().all(|(id, r)| along(from[id], *r))
                && views().all(|v| tiles.get(&place(v)).is_none_or(|t| along(*t, v.tile())));
            let ms = ms(if pushed {
                motion::RELAX.ms
            } else {
                motion::TILE_GLIDE.ms
            });
            if ms <= 0. {
                self.glides.remove(&s.id);
                continue;
            }
            // A View card that comes back into a Views window standing there before fades in; not
            // what another tab of a stack shows.
            let fade = (came.iter())
                .filter(|id| crate::viewer::view_of_win(**id).is_some())
                .filter(|_| a.tiles_changed && frame.h == s.rect.h)
                .copied()
                .collect();
            self.glides.insert(
                s.id,
                Glide {
                    t0: now,
                    ms,
                    frame,
                    from,
                    tiles,
                    fade,
                },
            );
        }
    }

    /// Start the flights between the last scene's Views windows and symbols and this one's
    /// (`go`: it changed by itself), and remember this one's.
    fn fly(&mut self, scene: &Scene, go: bool, now: f64, ms: &impl Fn(u64) -> f64) {
        let sections = || (scene.sections.iter()).filter_map(|s| Some((s.rect, s.tiled.as_ref()?)));
        let views: Vec<Rc<ViewsWin>> = sections()
            .flat_map(|(_, t)| &t.views)
            .map(|w| Rc::new(w.clone()))
            .collect();
        let symbols: Vec<(Key, Rect)> = sections()
            .flat_map(|(r, t)| {
                let n = t.symbols.len();
                (t.symbols.iter().enumerate())
                    .map(move |(i, m)| ((m.chat, m.id), symbol_rect(r, i, n)))
            })
            .collect();
        let ms = ms(motion::WINDOW_FLY.ms);
        let was = |k: Key| self.symbols.iter().find(|(o, _)| *o == k).map(|(_, r)| *r);
        let is = |k: Key| symbols.iter().find(|(o, _)| *o == k).map(|(_, r)| *r);
        let mut new: Vec<Fly> = vec![];
        if go && ms > 0. {
            for win in self.views.iter().filter(|w| was(key(w)).is_none()) {
                if let Some(symbol) = is(key(win)) {
                    let at = |id: &WinId| Some((*id, self.wins.get(id)?.0));
                    new.push(Fly {
                        t0: now,
                        ms,
                        away: true,
                        win: win.clone(),
                        cards: win.cards.iter().filter_map(at).collect(),
                        symbol,
                    });
                }
            }
            for win in views.iter().filter(|w| is(key(w)).is_none()) {
                if let Some(symbol) = was(key(win)) {
                    new.push(Fly {
                        t0: now,
                        ms,
                        away: false,
                        win: win.clone(),
                        cards: vec![],
                        symbol,
                    });
                }
            }
        }
        // One that turned round, or whose window went, stops.
        self.flies.retain(|f| {
            let k = key(&f.win);
            let ends = if f.away {
                is(k).is_some()
            } else {
                views.iter().any(|w| key(w) == k)
            };
            ends && new.iter().all(|n| key(&n.win) != k)
        });
        self.flies.extend(new);
        self.views = views;
        self.symbols = symbols;
    }

    /// The pointer went down: every glide lands now (UX page: "a pointer going down finishes
    /// it at once"), so nothing slides on under the pointer.
    pub fn finish(&mut self) {
        self.glides.clear();
        self.flies.clear();
    }

    /// Window `id` still shows (a card flying into a symbol): keep its view.
    pub fn keeps(&self, id: WinId) -> bool {
        (self.flies.iter()).any(|f| f.cards.iter().any(|(w, _)| *w == id))
    }

    /// The chat `win` is picked up at `now` (`lift_ms`: the rise, 0 with motion off).
    pub fn lift(&mut self, win: WinId, now: f64) {
        if self.lift.is_none_or(|l| l.win != win || !l.held) {
            self.lift = Some(Lift {
                win,
                t0: now,
                held: true,
            });
        }
    }

    /// The lifted chat is let go at `now`: it eases back down.
    pub fn drop_lift(&mut self, now: f64) {
        if let Some(l) = &mut self.lift
            && l.held
        {
            l.held = false;
            l.t0 = now;
        }
    }

    /// The lifted chat's scale at `now` (`ms` as in [`Motion::arrived`]), and whether it still
    /// changes.
    fn lift_scale(&self, now: f64, ms: &impl Fn(u64) -> f64) -> Option<(WinId, f32, bool)> {
        let l = self.lift?;
        let span = ms(if l.held {
            motion::CHAT_LIFT.ms
        } else {
            motion::CHAT_DROP.ms
        });
        let k = if span <= 0. {
            1.
        } else {
            ((now - l.t0) / span).clamp(0., 1.) as f32
        };
        let up = motion::LIFT_SCALE - 1.;
        let s = if l.held {
            1. + up * motion::ease_lift(k)
        } else {
            motion::LIFT_SCALE - up * motion::ease_lift(k)
        };
        Some((l.win, s, k < 1.))
    }

    /// What to draw at `now`: `rects` are the scene's (`drawn_rects`), at their end places.
    pub fn show(
        &mut self,
        scene: &Scene,
        rects: Vec<(WinId, Rect)>,
        now: f64,
        ms: impl Fn(u64) -> f64,
    ) -> Shown {
        let section_of: HashMap<WinId, SectionId> = (scene.windows.iter())
            .filter_map(|w| Some((w.id, w.section?)))
            .collect();
        let mut out = Shown::default();
        // Each gliding section's frame now, and the eased progress.
        let mut at: HashMap<SectionId, (Rect, f32)> = HashMap::new();
        let fading = |g: &Glide| {
            let fade = ms(motion::TILE_FADE.ms);
            let k = if fade <= 0. {
                1.
            } else {
                ((now - g.t0) / fade).clamp(0., 1.) as f32
            };
            motion::ease_out(k)
        };
        let mut tiles = HashMap::new();
        for s in &scene.sections {
            if let Some(g) = self.glides.get(&s.id) {
                let e = motion::ease_out_cubic(g.k(now));
                let f = lerp(g.frame, s.rect, e);
                at.insert(s.id, (f, e));
                out.eased.insert(s.id, e);
                if f != s.rect {
                    out.frames.insert(s.id, f);
                }
            }
            for v in s.tiled.iter().flat_map(|t| &t.views) {
                let (key, end) = (place(v), v.tile());
                let (mut tile, mut opacity) = (end, 1.);
                if let Some(g) = self.glides.get(&s.id) {
                    match g.tiles.get(&key) {
                        Some(from) => tile = lerp(*from, end, out.eased[&s.id]),
                        // It comes with its cards.
                        None if v.cards.iter().any(|c| g.fade.contains(c)) => opacity = fading(g),
                        None => {}
                    }
                }
                tiles.insert(key, tile);
                if tile != end || opacity < 1. {
                    out.views.insert(key, (tile, opacity));
                }
            }
        }
        let clip = |f: Rect, r: Rect| {
            let bottom = f.y + f.h - 2.;
            (r.y + r.h - bottom > 0.5).then_some(bottom)
        };
        let lift = self.lift_scale(now, &ms);
        let mut wins = HashMap::new();
        for (id, r) in rects {
            let sec = section_of.get(&id).copied();
            let mut look = Look::default();
            let mut r = r;
            if let Some(g) = sec.and_then(|s| self.glides.get(&s))
                && let Some(&(f, e)) = sec.and_then(|s| at.get(&s))
            {
                r = lerp(g.from.get(&id).copied().unwrap_or(r), r, e);
                look.clip = clip(f, r);
                if g.fade.contains(&id) {
                    look.opacity = fading(g);
                }
            }
            wins.insert(id, (r, sec));
            if let Some(f) = (self.flies.iter()).find(|f| !f.away && f.win.cards.contains(&id)) {
                let k = f.k(now);
                look = flown(r, k);
                r = f.at(r, k);
            }
            if let Some((_, s, _)) = lift.filter(|l| l.0 == id && l.1 != 1.) {
                look.scale = s;
                r = scaled(r, s);
            }
            if look != Look::default() {
                out.look.insert(id, look);
            }
            out.rects.push((id, r));
        }
        for f in &self.flies {
            let k = f.k(now);
            for &(id, r) in f.cards.iter().filter(|(id, _)| !wins.contains_key(id)) {
                out.look.insert(id, flown(r, k));
                out.rects.push((id, f.at(r, k)));
            }
        }
        for f in &self.flies {
            let k = f.k(now);
            out.flying.push(Flying {
                win: f.win.clone(),
                rect: f.at(f.home(), k),
                opacity: 1. - k,
            });
        }
        self.flies.retain(|f| !f.done(now));
        self.glides.retain(|_, g| g.k(now) < 1.);
        if lift.is_some_and(|(_, s, going)| !going && s == 1.) {
            self.lift = None;
        }
        out.moving = !self.glides.is_empty() || !self.flies.is_empty() || lift.is_some_and(|l| l.2);
        self.wins = wins;
        self.tiles = tiles;
        self.frames = (scene.sections.iter())
            .filter(|s| s.tiled.is_some())
            .filter_map(|s| {
                let root = *self.roots.get(&s.id)?;
                Some((
                    s.id,
                    (root, out.frames.get(&s.id).copied().unwrap_or(s.rect)),
                ))
            })
            .collect();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Section, Tiled, Win};
    use clerse_theme::components::SectionState;

    const SEC: SectionId = 10;
    const ON: fn(u64) -> f64 = |ms| ms as f64;
    const OFF: fn(u64) -> f64 = |_| 0.;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn scene(frame: Rect, wins: &[(WinId, Rect)]) -> Scene {
        let mut s = crate::fixtures::load("canvas-1").unwrap();
        let mut proto: Win = s.windows[0].clone();
        proto.section = Some(SEC);
        s.windows = (wins.iter())
            .map(|&(id, rect)| Win {
                id,
                rect,
                ..proto.clone()
            })
            .collect();
        s.sections = vec![Section {
            id: SEC,
            label: "c".into(),
            count: None,
            detail: None,
            dot: crate::canvas::scene::Dot::None,
            label_inset: 0.,
            rect: frame,
            tiled: Some(Tiled {
                chat: 1,
                alone: None,
                state: SectionState::Idle,
                gutters: vec![],
                views: vec![],
                symbols: vec![],
            }),
        }];
        s.expanded = None;
        s
    }

    fn arrival(stored: &[SectionLayout]) -> Arrival<'_> {
        Arrival {
            roots: [(SEC, 1)].into(),
            stored: Some(stored),
            tiles_changed: false,
            held: false,
        }
    }

    fn rects(s: &Scene) -> Vec<(WinId, Rect)> {
        s.windows.iter().map(|w| (w.id, w.rect)).collect()
    }

    /// Draws `a`, then `b` arrives with its stored layout changed: the motion as it runs.
    fn run(a: &Scene, b: &Scene, ms: fn(u64) -> f64) -> Motion {
        let mut m = Motion::default();
        m.arrived(a, arrival(&[]), 0., ms);
        m.show(a, rects(a), 0., ms);
        let s = vec![crate::canvas::section::Home::new((400., 300.), false).layout(1, (0., 0.))];
        m.arrived(b, arrival(&s), 1000., ms);
        m
    }

    /// C26: a changed section tweens every rect over 260 ms, ease-out cubic, and lands exactly.
    #[test]
    fn a_tile_change_glides_260_ms_ease_out_cubic() {
        let a = scene(r(0., 0., 500., 400.), &[(1, r(14., 12., 200., 300.))]);
        let b = scene(r(0., 0., 700., 400.), &[(1, r(14., 12., 400., 300.))]);
        let mut m = run(&a, &b, ON);
        let half = m.show(&b, rects(&b), 1130., ON);
        let e = 1. - 0.5f32.powi(3);
        assert!(
            (half.rects[0].1.w - (200. + 200. * e)).abs() < 0.01,
            "{half:?}"
        );
        assert!((half.frames[&SEC].w - (500. + 200. * e)).abs() < 0.01);
        assert!(half.moving);
        let end = m.show(&b, rects(&b), 1260., ON);
        assert_eq!(end.rects, rects(&b));
        assert!(end.frames.is_empty() && !end.moving);
    }

    /// C26: with motion off it is the end state at once.
    #[test]
    fn reduced_motion_is_instant() {
        let a = scene(r(0., 0., 500., 400.), &[(1, r(14., 12., 200., 300.))]);
        let b = scene(r(0., 0., 700., 400.), &[(1, r(14., 12., 400., 300.))]);
        let mut m = run(&a, &b, OFF);
        let now = m.show(&b, rects(&b), 1000., OFF);
        assert_eq!(now.rects, rects(&b));
        assert!(!now.moving && now.frames.is_empty());
    }

    /// C17: a section that was only pushed glides 300 ms; nothing glides while it is held.
    #[test]
    fn a_pushed_section_glides_300_ms_and_a_held_one_follows_at_once() {
        let a = scene(r(0., 0., 500., 400.), &[(1, r(14., 12., 200., 300.))]);
        let b = scene(r(0., 90., 500., 400.), &[(1, r(14., 102., 200., 300.))]);
        let mut m = run(&a, &b, ON);
        assert!(
            m.show(&b, rects(&b), 1270., ON).moving,
            "still going at 270 ms"
        );
        assert!(!m.show(&b, rects(&b), 1300., ON).moving);
        let mut m = Motion::default();
        m.arrived(&a, arrival(&[]), 0., ON);
        m.show(&a, rects(&a), 0., ON);
        let mut held = arrival(&[]);
        held.held = true;
        held.tiles_changed = true;
        m.arrived(&b, held, 10., ON);
        assert_eq!(m.show(&b, rects(&b), 20., ON).rects, rects(&b));
    }

    /// The Views window `id` of chat 1 with card 7, 200 px wide at (430, 40).
    fn views_scene(minimised: bool) -> (Scene, WinId) {
        use crate::canvas::views_window::Symbol;
        let card = crate::viewer::view_win(7);
        let mut wins = vec![(1, r(14., 12., 400., 300.))];
        if !minimised {
            wins.push((card, r(434., 70., 192., 200.)));
        }
        let mut s = scene(r(0., 0., 900., 400.), &wins);
        let t = s.sections[0].tiled.as_mut().unwrap();
        if minimised {
            t.symbols = vec![Symbol {
                chat: 1,
                id: 3,
                name: "Views".into(),
                cards: 1,
                own: false,
            }];
        } else {
            t.views = vec![ViewsWin {
                chat: 1,
                id: 3,
                frame: r(430., 66., 200., 240.),
                name: "Views".into(),
                cards: vec![card],
                tabs: vec![],
                sel: false,
            }];
        }
        (s, card)
    }

    /// A minimised Views window flies into its symbol with its cards over 260 ms, fading, and out
    /// of it again; a press lands it at once.
    #[test]
    fn a_minimised_views_window_flies_into_its_symbol_and_back() {
        let ((a, card), (b, _)) = (views_scene(false), views_scene(true));
        let symbol = symbol_rect(b.sections[0].rect, 0, 1);
        let mut m = run(&a, &b, ON);
        assert!(m.keeps(card), "its view is needed on the way");
        let start = m.show(&b, rects(&b), 1000., ON);
        assert_eq!(start.flying[0].rect, r(430., 40., 200., 266.));
        assert_eq!(start.rects.last(), Some(&(card, r(434., 70., 192., 200.))));
        let mid = m.show(&b, rects(&b), 1100., ON);
        let f = &mid.flying[0];
        assert!(f.opacity > 0. && f.opacity < 1. && f.rect.w < 200.);
        assert_eq!(mid.look[&card].opacity, f.opacity);
        assert_eq!(
            mid.look[&card].full,
            Some((192., 200.)),
            "cut, not laid out anew"
        );
        let end = m.show(&b, rects(&b), 1260., ON);
        let to = end.flying[0].rect;
        assert!((to.x - symbol.x).abs() < 0.01 && (to.w - symbol.w).abs() < 0.01);
        assert!(!end.moving && !m.keeps(card));
        assert_eq!(m.show(&b, rects(&b), 1270., ON).rects, rects(&b));

        let mut m = run(&b, &a, ON);
        let out = m.show(&a, rects(&a), 1000., ON);
        assert!((out.flying[0].rect.x - symbol.x).abs() < 0.01 && out.flying[0].opacity == 0.);
        m.finish();
        let landed = m.show(&a, rects(&a), 1010., ON);
        assert_eq!((landed.flying.len(), landed.rects), (0, rects(&a)));
    }

    /// A Views window's own box glides with its cards, at their pace, instead of standing at its
    /// end place before them; one that is new comes in with them.
    #[test]
    fn a_views_windows_box_glides_with_its_cards() {
        let ((a, card), (mut b, _)) = (views_scene(false), views_scene(false));
        let end = r(530., 40., 100., 266.);
        b.sections[0].tiled.as_mut().unwrap().views[0].frame = r(530., 66., 100., 240.);
        b.windows[1].rect = r(534., 70., 92., 200.);
        let mut m = run(&a, &b, ON);
        let key = (1, 3);
        let start = m.show(&b, rects(&b), 1000., ON);
        assert_eq!(start.views[&key], (r(430., 40., 200., 266.), 1.));
        let mid = m.show(&b, rects(&b), 1100., ON);
        let (tile, card_now) = (mid.views[&key].0, mid.rects[1].1);
        assert!(tile.x > 430. && tile.x < 530.);
        assert!((card_now.x - tile.x - 4.).abs() < 0.01 && (tile.w - card_now.w - 8.).abs() < 0.01);
        let landed = m.show(&b, rects(&b), 1260., ON);
        assert!(landed.views.is_empty(), "{:?} at {end:?}", landed.views);

        // Beside the same chat in a section as high as before: new, so it fades in.
        let mut none = a.clone();
        none.windows.truncate(1);
        none.sections[0].tiled.as_mut().unwrap().views.clear();
        let mut m = Motion::default();
        m.arrived(&none, arrival(&[]), 0., ON);
        m.show(&none, rects(&none), 0., ON);
        let came = Arrival {
            tiles_changed: true,
            ..arrival(&[])
        };
        m.arrived(&a, came, 1000., ON);
        let mid = m.show(&a, rects(&a), 1100., ON);
        let (tile, opacity) = mid.views[&key];
        assert_eq!(tile, r(430., 40., 200., 266.));
        assert!(opacity > 0. && opacity < 1.);
        assert_eq!(opacity, mid.look[&card].opacity);
    }

    /// A window that left its section is gone at once; the rest glides.
    #[test]
    fn a_window_that_left_is_not_drawn_any_more() {
        let a = scene(
            r(0., 0., 500., 400.),
            &[(1, r(14., 12., 200., 300.)), (2, r(230., 12., 200., 300.))],
        );
        let b = scene(r(0., 0., 300., 400.), &[(1, r(14., 12., 270., 300.))]);
        let mut m = run(&a, &b, ON);
        let mid = m.show(&b, rects(&b), 1130., ON);
        assert_eq!(mid.rects.iter().map(|w| w.0).collect::<Vec<_>>(), [1]);
        assert!(mid.moving);
    }

    /// C26: a View card that comes back into its Views window fades in over 200 ms.
    #[test]
    fn a_returning_card_fades_in() {
        let card = crate::viewer::view_win(7);
        let a = scene(r(0., 0., 900., 400.), &[(1, r(14., 12., 400., 300.))]);
        let b = scene(
            r(0., 0., 900., 400.),
            &[
                (1, r(14., 12., 400., 300.)),
                (card, r(430., 40., 300., 200.)),
            ],
        );
        let mut m = Motion::default();
        m.arrived(&a, arrival(&[]), 0., ON);
        m.show(&a, rects(&a), 0., ON);
        let mut came = arrival(&[]);
        came.tiles_changed = true;
        m.arrived(&b, came, 1000., ON);
        let o = |m: &mut Motion, t| {
            m.show(&b, rects(&b), t, ON)
                .look
                .get(&card)
                .map(|l| l.opacity)
        };
        assert_eq!(o(&mut m, 1000.), Some(0.));
        let mid = o(&mut m, 1100.).unwrap();
        assert!(mid > 0. && mid < 1.);
        assert_eq!(o(&mut m, 1200.), None, "opaque from 200 ms");
    }

    /// C18: a chat picked up scales to 1.012 about 30% / 10% of it over 160 ms; let go it eases
    /// back down over 220 ms.
    #[test]
    fn a_lifted_chat_scales_up_and_drops_back() {
        let a = scene(r(0., 0., 500., 400.), &[(1, r(100., 100., 200., 300.))]);
        let mut m = Motion::default();
        m.arrived(&a, arrival(&[]), 0., ON);
        m.lift(1, 0.);
        let up = m.show(&a, rects(&a), 160., ON);
        assert_eq!(up.look[&1].scale, motion::LIFT_SCALE);
        assert_eq!(
            up.rects[0].1,
            scaled(r(100., 100., 200., 300.), motion::LIFT_SCALE)
        );
        assert!((up.rects[0].1.x - (160. - 60. * 1.012)).abs() < 1e-3);
        m.drop_lift(200.);
        let down = m.show(&a, rects(&a), 310., ON);
        assert!(down.look[&1].scale > 1. && down.look[&1].scale < motion::LIFT_SCALE);
        assert!(down.moving);
        let rest = m.show(&a, rects(&a), 420., ON);
        assert!(rest.look.is_empty() && !rest.moving);
    }
}
