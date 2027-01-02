use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clerse_protocol::{NodeId, SectionLayout, ViewsWindowId};
use clerse_theme::motion;

use crate::canvas::scene::{Rect, Scene, Section, SectionId, WinId};
use crate::canvas::views_window::{ViewsWin, symbol_rect};
use crate::derive::NO_CHAT;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub clip: Option<f32>,
    pub opacity: f32,
    pub scale: f32,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Flying {
    pub win: Rc<ViewsWin>,
    pub rect: Rect,
    pub opacity: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub rects: Vec<(WinId, Rect)>,
    pub look: HashMap<WinId, Look>,
    pub frames: HashMap<SectionId, Rect>,
    pub views: HashMap<Key, (Rect, f32)>,
    pub eased: HashMap<SectionId, f32>,
    pub flying: Vec<Flying>,
    pub fades: HashMap<SectionId, f32>,
    pub leaving: Vec<Section>,
    pub front: Option<SectionId>,
    pub moving: bool,
}

#[derive(Debug, Clone, Copy)]
struct Clock {
    t0: f64,
    ms: f64,
}

impl Clock {
    fn k(self, now: f64) -> f32 {
        ((now - self.t0) / self.ms).clamp(0., 1.) as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Stand {
    frame: Rect,
    wins: HashMap<WinId, Rect>,
    tiles: HashMap<Key, Rect>,
}

impl Stand {
    fn of(scene: &Scene, s: &Section) -> Stand {
        let own = scene.windows.iter().filter(|w| w.section == Some(s.id));
        let views = s.tiled.iter().flat_map(|t| &t.views);
        Stand {
            frame: s.rect,
            wins: own.map(|w| (w.id, w.rect)).collect(),
            tiles: views.map(|v| (place(v), v.tile())).collect(),
        }
    }

    fn rects_mut(&mut self) -> impl Iterator<Item = &mut Rect> {
        std::iter::once(&mut self.frame)
            .chain(self.wins.values_mut())
            .chain(self.tiles.values_mut())
    }

    fn start_of(&self, to: &Stand, e: f32) -> Stand {
        let start = |drawn: &Rect, end: &Rect| lerp(*end, *drawn, 1. / (1. - e));
        let wins = self.wins.iter();
        let tiles = self.tiles.iter();
        Stand {
            frame: start(&self.frame, &to.frame),
            wins: (wins.filter_map(|(id, r)| Some((*id, start(r, to.wins.get(id)?))))).collect(),
            tiles: (tiles.filter_map(|(k, r)| Some((*k, start(r, to.tiles.get(k)?))))).collect(),
        }
    }
}

#[derive(Debug, Clone)]
struct Glide {
    clock: Clock,
    ease: motion::Ease,
    to_new_place: bool,
    from: Stand,
    to: Stand,
    fade: HashSet<WinId>,
}

impl Glide {
    fn e(&self, now: f64) -> f32 {
        (self.ease)(self.clock.k(now))
    }
}

#[derive(Debug, Clone)]
struct Leaving {
    clock: Clock,
    section: Section,
    wins: Vec<(WinId, Rect)>,
}

impl Leaving {
    fn chat(&self) -> Option<NodeId> {
        self.section.tiled.as_ref().map(|t| t.chat)
    }
}

#[derive(Debug, Clone)]
struct Fly {
    t0: f64,
    ms: f64,
    away: bool,
    win: Rc<ViewsWin>,
    cards: Vec<(WinId, Rect)>,
    symbol: Rect,
}

impl Fly {
    fn home(&self) -> Rect {
        let tab = self.win.tab();
        Rect {
            h: tab.h + self.win.frame.h,
            ..tab
        }
    }

    fn k(&self, now: f64) -> f32 {
        let k = motion::ease_land(((now - self.t0) / self.ms).clamp(0., 1.) as f32);
        if self.away { k } else { 1. - k }
    }

    fn done(&self, now: f64) -> bool {
        now - self.t0 >= self.ms
    }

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

#[derive(Debug, Clone, Copy, PartialEq)]
struct Lift {
    win: WinId,
    t0: f64,
    held: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Motion {
    glides: HashMap<SectionId, Glide>,
    flies: Vec<Fly>,
    views: Vec<Rc<ViewsWin>>,
    symbols: Vec<(Key, Rect)>,
    frames: HashMap<SectionId, Rect>,
    behind: HashMap<SectionId, (f32, f32)>,
    view_on: Option<SectionId>,
    came: HashMap<NodeId, Clock>,
    leaving: Vec<Leaving>,
    wins: HashMap<WinId, (Rect, Option<SectionId>)>,
    tiles: HashMap<Key, Rect>,
    lift: Option<Lift>,
    roots: HashMap<SectionId, NodeId>,
    stored: Option<Vec<SectionLayout>>,
    loose: HashMap<WinId, SectionId>,
}

pub type Key = (NodeId, ViewsWindowId);

fn key(w: &ViewsWin) -> Key {
    (w.chat, w.id)
}

pub fn place(w: &ViewsWin) -> Key {
    (w.chat, w.place())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Places {
    Stay,
    DraggedBack,
    Change {
        view_on: Option<(SectionId, (f32, f32))>,
    },
}

pub struct Arrival<'a> {
    pub before: Option<&'a Scene>,
    pub roots: HashMap<SectionId, NodeId>,
    pub stored: Option<&'a [SectionLayout]>,
    pub tiles_changed: bool,
    pub places: Places,
    pub loose: HashMap<WinId, SectionId>,
    pub at_once: bool,
}

pub fn lerp(a: Rect, b: Rect, e: f32) -> Rect {
    let l = |x: f32, y: f32| x + (y - x) * e;
    Rect {
        x: l(a.x, b.x),
        y: l(a.y, b.y),
        w: l(a.w, b.w),
        h: l(a.h, b.h),
    }
}

fn flown(r: Rect, k: f32) -> Look {
    Look {
        opacity: 1. - k,
        full: Some((r.w, r.h)),
        ..Look::default()
    }
}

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

const NEARLY_THERE: f32 = 0.999;

impl Motion {
    pub fn arrived(
        &mut self,
        scene: &Scene,
        a: Arrival,
        now: f64,
        ms: impl Fn(u64) -> f64,
    ) -> (f32, f32) {
        let stored = a.stored.map(<[SectionLayout]>::to_vec);
        let stored_changed = std::mem::replace(&mut self.stored, stored) != self.stored;
        let at_once = a.at_once;
        let was = std::mem::replace(&mut self.roots, a.roots);
        self.chats_come_and_go(&was, a.before.filter(|_| !at_once), now, &ms);
        let lag = self.view_lag();
        self.renumber_sections(&was);
        self.loose = a.loose;
        let by_itself = stored_changed || a.tiles_changed || a.places != Places::Stay;
        let aims = match a.places {
            Places::Change { view_on } => {
                self.view_on = view_on.map(|(id, _)| id);
                let (own, by) = (self.view_lag(), view_on.map_or((0., 0.), |(_, by)| by));
                if by != (0., 0.) {
                    self.flies.clear();
                }
                if at_once {
                    self.view_on = None;
                }
                (own.0 - by.0, own.1 - by.1)
            }
            _ => self.view_lag(),
        };
        self.fly(scene, by_itself && !at_once, now, &ms);
        if by_itself && !at_once {
            self.glide_sections(scene, a.tiles_changed, a.places, now, &ms);
        }
        (lag.0 - aims.0, lag.1 - aims.1)
    }

    fn renumber_sections(&mut self, was: &HashMap<SectionId, NodeId>) {
        let now: HashMap<NodeId, SectionId> = self.roots.iter().map(|(s, r)| (*r, *s)).collect();
        let new = |id: SectionId| now.get(was.get(&id)?).copied();
        fn moved<T>(all: &mut HashMap<SectionId, T>, new: impl Fn(SectionId) -> Option<SectionId>) {
            let old = std::mem::take(all).into_iter();
            all.extend(old.filter_map(|(id, t)| Some((new(id)?, t))));
        }
        moved(&mut self.glides, new);
        moved(&mut self.frames, new);
        moved(&mut self.behind, new);
        self.view_on = self.view_on.and_then(new);
        for (_, section) in self.wins.values_mut() {
            *section = section.and_then(new);
        }
    }

    fn chats_come_and_go(
        &mut self,
        was: &HashMap<SectionId, NodeId>,
        before: Option<&Scene>,
        now: f64,
        ms: &impl Fn(u64) -> f64,
    ) {
        let ms = ms(motion::CHAT_SWAP.ms);
        let Some(before) = before.filter(|_| ms > 0.) else {
            self.came.clear();
            self.leaving.clear();
            return;
        };
        let (old, new): (HashSet<NodeId>, HashSet<NodeId>) = (
            was.values().copied().collect(),
            self.roots.values().copied().collect(),
        );
        self.came.retain(|root, _| new.contains(root));
        self.leaving
            .retain(|l| l.chat().is_none_or(|c| !new.contains(&c)));
        if old.contains(&NO_CHAT) || new.contains(&NO_CHAT) {
            return;
        }
        let clock = Clock { t0: now, ms };
        self.came.extend(new.difference(&old).map(|r| (*r, clock)));
        for s in &before.sections {
            let Some((root, frame)) = was.get(&s.id).zip(self.frames.get(&s.id)) else {
                continue;
            };
            if new.contains(root) {
                continue;
            }
            let own = |id: &WinId, section: Option<SectionId>| {
                section.or(self.loose.get(id).copied()) == Some(s.id)
            };
            let wins = (self.wins.iter())
                .filter(|(id, (_, section))| own(id, *section))
                .map(|(id, (r, _))| (*id, *r));
            let mut section = s.clone();
            (section.id, section.rect) = (SectionId::MAX - *root as SectionId, *frame);
            for v in section.tiled.iter_mut().flat_map(|t| &mut t.views) {
                v.frame = v.frame.moved((frame.x - s.rect.x, frame.y - s.rect.y));
            }
            self.leaving.push(Leaving {
                clock,
                section,
                wins: wins.collect(),
            });
        }
    }

    fn glide_sections(
        &mut self,
        scene: &Scene,
        tiles_changed: bool,
        places: Places,
        now: f64,
        ms: &impl Fn(u64) -> f64,
    ) {
        for s in scene.sections.iter().filter(|s| s.tiled.is_some()) {
            let Some(&frame) = self.frames.get(&s.id) else {
                continue;
            };
            let to = Stand::of(scene, s);
            let going = self.glides.get(&s.id);
            if going.is_some_and(|g| g.to == to) {
                continue;
            }
            let known = |k: &Key| Some((*k, *self.tiles.get(k)?));
            let from = Stand {
                frame,
                wins: (self.wins.iter())
                    .filter(|(_, (_, sec))| *sec == Some(s.id))
                    .map(|(id, (r, _))| (*id, *r))
                    .collect(),
                tiles: to.tiles.keys().filter_map(known).collect(),
            };
            let left = from.wins.keys().any(|id| !to.wins.contains_key(id));
            let came: Vec<WinId> = (to.wins.keys())
                .filter(|id| !from.wins.contains_key(id))
                .copied()
                .collect();
            let tile = |k: &Key, r: Rect| from.tiles.get(k).is_none_or(|t| *t == r);
            let moved = frame != s.rect
                || !came.is_empty()
                || to.wins.iter().any(|(id, r)| from.wins[id] != *r)
                || to.tiles.iter().any(|(k, r)| !tile(k, *r));
            let unseen = (self.roots.get(&s.id)).is_some_and(|root| self.is_unseen(*root, now));
            if !moved || unseen {
                self.glides.remove(&s.id);
                self.behind.remove(&s.id);
                continue;
            }
            let (dx, dy) = (s.rect.x - frame.x, s.rect.y - frame.y);
            let along = |f: Rect, r: Rect| (r.x - f.x, r.y - f.y, r.w, r.h) == (dx, dy, f.w, f.h);
            let pushed = !left
                && came.is_empty()
                && (frame.w, frame.h) == (s.rect.w, s.rect.h)
                && to.wins.iter().all(|(id, r)| along(from.wins[id], *r))
                && (to.tiles.iter()).all(|(k, r)| from.tiles.get(k).is_none_or(|t| along(*t, *r)));
            let changes = matches!(places, Places::Change { .. });
            let to_new_place = changes && (dx, dy) != (0., 0.);
            let going = (going.filter(|g| g.to_new_place && !changes))
                .map(|g| (g.clock, g.e(now)))
                .filter(|(_, e)| *e < NEARLY_THERE);
            let motion = match pushed {
                _ if to_new_place || going.is_some() => motion::CHAT_SWAP,
                true => motion::RELAX,
                false => motion::TILE_GLIDE,
            };
            let clock = Clock {
                t0: now,
                ms: ms(motion.ms),
            };
            if clock.ms <= 0. {
                self.glides.remove(&s.id);
                self.behind.remove(&s.id);
                continue;
            }
            let fade = (came.iter())
                .filter(|id| crate::viewer::view_of_win(**id).is_some())
                .filter(|_| tiles_changed && frame.h == s.rect.h)
                .copied()
                .collect();
            self.behind.insert(s.id, (-dx, -dy));
            self.glides.insert(
                s.id,
                Glide {
                    clock: going.map_or(clock, |(clock, _)| clock),
                    ease: motion.ease,
                    to_new_place: to_new_place || going.is_some(),
                    from: going.map_or_else(|| from.clone(), |(_, e)| from.start_of(&to, e)),
                    to,
                    fade,
                },
            );
        }
    }

    pub fn is_unseen(&self, chat: NodeId, now: f64) -> bool {
        (self.came.get(&chat)).is_some_and(|c| motion::chat_comes(c.k(now)) == 0.)
    }

    pub fn loose(&self) -> &HashMap<WinId, SectionId> {
        &self.loose
    }

    pub fn view_lag(&self) -> (f32, f32) {
        let on = self.view_on.and_then(|s| self.behind.get(&s));
        on.copied().unwrap_or_default()
    }

    pub fn let_go_of_view(&mut self) -> (f32, f32) {
        let lag = self.view_lag();
        self.view_on = None;
        lag
    }

    pub fn renumber(&mut self, from: NodeId, to: NodeId) {
        for root in self.roots.values_mut().filter(|r| **r == from) {
            *root = to;
        }
        let (from, to) = (from as WinId, to as WinId);
        let ends = self.glides.values_mut();
        let glides = ends.flat_map(|g| [&mut g.from.wins, &mut g.to.wins]);
        for wins in glides {
            if let Some(r) = wins.remove(&from) {
                wins.insert(to, r);
            }
        }
        if let Some(at) = self.wins.remove(&from) {
            self.wins.insert(to, at);
        }
    }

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

    pub fn go_along(&mut self, by: (f32, f32)) {
        let go = |r: &mut Rect| *r = r.moved(by);
        for g in self.glides.values_mut() {
            g.from.rects_mut().chain(g.to.rects_mut()).for_each(go);
        }
        self.frames.values_mut().for_each(go);
        self.wins.values_mut().for_each(|(r, _)| go(r));
        self.tiles.values_mut().for_each(go);
        self.flies.clear();
    }

    pub fn finish(&mut self) {
        self.frames.retain(|s, _| !self.glides.contains_key(s));
        self.glides.clear();
        self.behind.clear();
        self.view_on = None;
        self.came.clear();
        self.leaving.clear();
        self.flies.clear();
    }

    pub fn keeps(&self, id: WinId) -> bool {
        let flies = self.flies.iter().flat_map(|f| &f.cards);
        let leave = self.leaving.iter().flat_map(|l| &l.wins);
        flies.chain(leave).any(|(w, _)| *w == id)
    }

    pub fn lift(&mut self, win: WinId, now: f64) {
        if self.lift.is_none_or(|l| l.win != win || !l.held) {
            self.lift = Some(Lift {
                win,
                t0: now,
                held: true,
            });
        }
    }

    pub fn drop_lift(&mut self, now: f64) {
        if let Some(l) = &mut self.lift
            && l.held
        {
            l.held = false;
            l.t0 = now;
        }
    }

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
        self.glides.retain(|_, g| g.clock.k(now) < 1.);
        self.came.retain(|_, c| c.k(now) < 1.);
        let expanded = scene.expanded.is_some();
        self.leaving
            .retain(|l| !expanded && motion::chat_leaves(l.clock.k(now)) > 0.);
        let mut out = Shown::default();
        if self.glides.values().any(|g| g.to_new_place) {
            out.front = (scene.selected).and_then(|w| section_of.get(&w).copied());
        }
        for (id, clock) in (self.roots.iter()).filter_map(|(s, r)| Some((*s, self.came.get(r)?))) {
            out.fades.insert(id, motion::chat_comes(clock.k(now)));
        }
        let mut at: HashMap<SectionId, (Rect, f32)> = HashMap::new();
        let mut behind: HashMap<SectionId, (f32, f32)> = HashMap::new();
        let fading = |g: &Glide| {
            let fade = ms(motion::TILE_FADE.ms);
            let k = if fade <= 0. {
                1.
            } else {
                ((now - g.clock.t0) / fade).clamp(0., 1.) as f32
            };
            motion::ease_out(k)
        };
        let mut tiles = HashMap::new();
        for s in &scene.sections {
            if let Some(g) = self.glides.get(&s.id) {
                let e = g.e(now);
                let f = lerp(g.from.frame, s.rect, e);
                at.insert(s.id, (f, e));
                behind.insert(s.id, (f.x - s.rect.x, f.y - s.rect.y));
                out.eased.insert(s.id, e);
                if f != s.rect {
                    out.frames.insert(s.id, f);
                }
            }
            for v in s.tiled.iter().flat_map(|t| &t.views) {
                let (key, end) = (place(v), v.tile());
                let (mut tile, mut opacity) = (end, 1.);
                if let Some(g) = self.glides.get(&s.id) {
                    match g.from.tiles.get(&key) {
                        Some(from) => tile = lerp(*from, end, out.eased[&s.id]),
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
                r = lerp(g.from.wins.get(&id).copied().unwrap_or(r), r, e);
                look.clip = clip(f, r);
                if g.fade.contains(&id) {
                    look.opacity = fading(g);
                }
            }
            let own = self.loose.get(&id).filter(|_| sec.is_none());
            if let Some(fade) = sec.as_ref().or(own).and_then(|s| out.fades.get(s)) {
                look.opacity *= fade;
            }
            if let Some(by) = own.and_then(|s| behind.get(s)) {
                r = r.moved(*by);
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
        for l in &self.leaving {
            let opacity = motion::chat_leaves(l.clock.k(now));
            for &(id, r) in l.wins.iter().filter(|(id, _)| !wins.contains_key(id)) {
                let look = Look {
                    opacity,
                    ..Look::default()
                };
                out.look.insert(id, look);
                out.rects.push((id, r));
            }
            out.fades.insert(l.section.id, opacity);
            out.leaving.push(l.section.clone());
        }
        self.flies.retain(|f| !f.done(now));
        if lift.is_some_and(|(_, s, going)| !going && s == 1.) {
            self.lift = None;
        }
        out.moving = !self.glides.is_empty()
            || !self.flies.is_empty()
            || !self.came.is_empty()
            || !self.leaving.is_empty()
            || lift.is_some_and(|l| l.2);
        self.behind = behind;
        self.wins = wins;
        self.tiles = tiles;
        self.frames = (scene.sections.iter())
            .filter(|s| s.tiled.is_some() && self.roots.contains_key(&s.id))
            .map(|s| (s.id, out.frames.get(&s.id).copied().unwrap_or(s.rect)))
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
            rect: frame,
            tiled: Some(Tiled {
                chat: 1,
                state: SectionState::Idle,
                pinned: None,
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
            before: None,
            roots: [(SEC, 1)].into(),
            stored: Some(stored),
            tiles_changed: false,
            places: Places::Stay,
            loose: HashMap::new(),
            at_once: false,
        }
    }

    fn rects(s: &Scene) -> Vec<(WinId, Rect)> {
        s.windows.iter().map(|w| (w.id, w.rect)).collect()
    }

    fn run(a: &Scene, b: &Scene, ms: fn(u64) -> f64) -> Motion {
        let mut m = Motion::default();
        m.arrived(a, arrival(&[]), 0., ms);
        m.show(a, rects(a), 0., ms);
        let s = vec![crate::canvas::section::Home::new((400., 300.), false).layout(1, (0., 0.))];
        m.arrived(b, arrival(&s), 1000., ms);
        m
    }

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

    #[test]
    fn reduced_motion_is_instant() {
        let a = scene(r(0., 0., 500., 400.), &[(1, r(14., 12., 200., 300.))]);
        let b = scene(r(0., 0., 700., 400.), &[(1, r(14., 12., 400., 300.))]);
        let mut m = run(&a, &b, OFF);
        let now = m.show(&b, rects(&b), 1000., OFF);
        assert_eq!(now.rects, rects(&b));
        assert!(!now.moving && now.frames.is_empty());
    }

    #[test]
    fn a_finish_ends_the_fades_too() {
        let a = scene(r(0., 0., 500., 400.), &[(1, r(14., 12., 200., 300.))]);
        for finish in [false, true] {
            let mut m = Motion::default();
            m.arrived(&a, arrival(&[]), 0., ON);
            m.show(&a, rects(&a), 0., ON);
            let mut other = arrival(&[]);
            (other.before, other.roots) = (Some(&a), [(SEC, 2)].into());
            m.arrived(&a, other, 1000., ON);
            if finish {
                m.finish();
            }
            let now = m.show(&a, rects(&a), 1000., ON);
            assert_eq!(now.fades.is_empty() && now.leaving.is_empty(), finish);
            assert_eq!(!now.moving, finish);
        }
    }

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
        held.at_once = true;
        held.tiles_changed = true;
        m.arrived(&b, held, 10., ON);
        assert_eq!(m.show(&b, rects(&b), 20., ON).rects, rects(&b));
    }

    #[test]
    fn a_chat_whose_place_changed_glides_with_its_loose_card() {
        const LOOSE: WinId = 9;
        let at = |x: f32| {
            let wins = [
                (1, r(x + 14., 12., 200., 300.)),
                (LOOSE, r(x + 600., 40., 90., 80.)),
            ];
            let mut s = scene(r(x, 0., 500., 400.), &wins);
            s.windows[1].section = None;
            s
        };
        let (a, b) = (at(0.), at(800.));
        let arrives = |places, held| Arrival {
            places,
            at_once: held,
            loose: [(LOOSE, SEC)].into(),
            ..arrival(&[])
        };
        let card = |s: &Shown| s.rects.iter().find(|(id, _)| *id == LOOSE).unwrap().1;
        let change = Places::Change { view_on: None };
        for (places, held, lasts) in [
            (change, false, 360.),
            (Places::DraggedBack, false, 300.),
            (change, true, 0.),
            (Places::Stay, false, 0.),
        ] {
            let moves = lasts > 0.;
            let mut m = Motion::default();
            m.arrived(&a, arrives(Places::Stay, false), 0., ON);
            m.show(&a, rects(&a), 0., ON);
            m.arrived(&b, arrives(places, held), 1000., ON);
            let start = m.show(&b, rects(&b), 1000., ON);
            assert_eq!(card(&start).x, if moves { 600. } else { 1400. });
            let mid = m.show(&b, rects(&b), 1100., ON);
            assert_eq!(mid.moving, moves);
            let frame = mid.frames.get(&SEC).map_or(800., |f| f.x);
            assert!(
                (card(&mid).x - frame - 600.).abs() < 0.01,
                "the same distance"
            );
            assert_eq!(m.show(&b, rects(&b), 999. + lasts, ON).moving, moves);
            let end = m.show(&b, rects(&b), 1000. + lasts, ON);
            assert_eq!((end.rects, end.moving), (rects(&b), false));
        }
    }

    #[test]
    fn a_section_that_grows_on_its_way_to_a_new_place_goes_on_and_the_view_with_it() {
        let at = |x: f32, w: f32| scene(r(x, 0., w, 400.), &[(1, r(x + 14., 12., w - 28., 300.))]);
        let (a, b, c) = (at(1000., 500.), at(0., 500.), at(0., 700.));
        let mut m = Motion::default();
        m.arrived(&a, arrival(&[]), 0., ON);
        m.show(&a, rects(&a), 0., ON);
        let swap = Arrival {
            places: Places::Change {
                view_on: Some((SEC, (-1000., 0.))),
            },
            ..arrival(&[])
        };
        assert_eq!(m.arrived(&b, swap, 1000., ON), (-1000., 0.));
        assert_eq!(m.view_lag(), (1000., 0.), "it starts where it was");
        let before = m.show(&b, rects(&b), 1090., ON);
        assert_eq!(before.frames[&SEC].x, 1000. - 1000. * 4. * 0.25f32.powi(3));
        let grows = Arrival {
            tiles_changed: true,
            ..arrival(&[])
        };
        assert_eq!(m.arrived(&c, grows, 1090., ON), (0., 0.));
        let after = m.show(&c, rects(&c), 1090., ON).frames[&SEC];
        assert!((after.x - before.frames[&SEC].x).abs() < 0.01 && (after.w - 500.).abs() < 0.01);
        let late = m.show(&c, rects(&c), 1270., ON).frames[&SEC];
        let left = 4. * 0.25f32.powi(3);
        assert!(
            (late.x - 1000. * left).abs() < 0.1,
            "the same clock: {late:?}"
        );
        assert_eq!(m.view_lag().0, late.x, "the view is as far behind");
        let end = m.show(&c, rects(&c), 1360., ON);
        assert_eq!(
            (end.rects, end.moving, m.view_lag()),
            (rects(&c), false, (0., 0.))
        );
    }

    #[test]
    fn a_wiped_chats_heir_neither_comes_nor_does_the_old_one_leave() {
        let old = scene(r(0., 0., 500., 400.), &[(1, r(14., 12., 200., 300.))]);
        let new = scene(r(0., 0., 500., 400.), &[(2, r(14., 12., 200., 300.))]);
        for (renamed, fades) in [(true, false), (false, true)] {
            let mut m = Motion::default();
            m.arrived(&old, arrival(&[]), 0., ON);
            m.show(&old, rects(&old), 0., ON);
            if renamed {
                m.renumber(1, 2);
            }
            let heir = Arrival {
                before: Some(&old),
                roots: [(SEC, 2)].into(),
                ..arrival(&[])
            };
            m.arrived(&new, heir, 1000., ON);
            let now = m.show(&new, rects(&new), 1000., ON);
            assert_eq!((now.moving, !now.leaving.is_empty()), (fades, fades));
            assert_eq!(now.look.contains_key(&2), fades);
        }
    }

    #[test]
    fn what_the_camera_goes_along_with_is_still_and_the_rest_glides() {
        const LOW: SectionId = 11;
        let at = |high: f32, low: f32| {
            let mut s = scene(
                r(0., 0., 500., high),
                &[
                    (1, r(14., 12., 200., high - 26.)),
                    (2, r(14., low + 12., 200., 300.)),
                ],
            );
            s.windows[1].section = Some(LOW);
            let mut below = s.sections[0].clone();
            (below.id, below.rect) = (LOW, r(0., low, 500., 400.));
            s.sections.push(below);
            s
        };
        let arrives = |tiles_changed| Arrival {
            roots: [(SEC, 1), (LOW, 2)].into(),
            tiles_changed,
            ..arrival(&[])
        };
        let (a, b, c) = (at(400., 500.), at(490., 590.), at(600., 700.));
        let mut m = Motion::default();
        m.arrived(&a, arrives(false), 0., ON);
        m.show(&a, rects(&a), 0., ON);
        m.go_along((0., 90.));
        m.arrived(&b, arrives(true), 1000., ON);
        let first = m.show(&b, rects(&b), 1000., ON);
        assert_eq!(first.frames, [(SEC, r(0., 90., 500., 400.))].into());
        assert_eq!(first.rects[0].1, r(14., 102., 200., 374.));
        assert_eq!(first.rects[1], rects(&b)[1]);

        m.go_along((0., 110.));
        m.arrived(&c, arrives(false), 1130., ON);
        let on = m.show(&c, rects(&c), 1130., ON);
        let e = 1. - 0.5f32.powi(3);
        let want = lerp(r(0., 200., 500., 400.), c.sections[0].rect, e);
        assert_eq!(on.frames[&SEC], want);
        let want = lerp(r(14., 212., 200., 374.), c.windows[0].rect, e);
        assert_eq!(on.rects[0].1, want);
        assert_eq!(on.rects[1], rects(&c)[1]);
    }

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
                kind: clerse_protocol::CardKind::View,
                running: false,
            }];
        } else {
            t.views = vec![ViewsWin {
                chat: 1,
                id: 3,
                kind: clerse_protocol::CardKind::View,
                frame: r(430., 66., 200., 240.),
                name: "Views".into(),
                cards: vec![card],
                tabs: vec![],
                sel: false,
            }];
        }
        (s, card)
    }

    #[test]
    fn views_windows_go_along_with_the_camera_and_none_flies_on() {
        let ((open, _), (shut, _)) = (views_scene(false), views_scene(true));
        let mut lower = open.clone();
        let tiled = lower.sections[0].tiled.as_mut().unwrap();
        tiled.views[0].frame.y += 40.;
        let mut m = run(&open, &open, ON);
        m.show(&open, rects(&open), 1000., ON);
        m.go_along((0., -90.));
        let changed = Arrival {
            tiles_changed: true,
            ..arrival(&[])
        };
        m.arrived(&lower, changed, 2000., ON);
        let tile = tiled_view(&open).tile();
        let from = Rect {
            y: tile.y - 90.,
            ..tile
        };
        let key = place(&tiled_view(&open));
        assert_eq!(m.show(&lower, rects(&lower), 2000., ON).views[&key].0, from);
        m.go_along((0., -10.));
        let on = m.show(&lower, rects(&lower), 2000., ON).views[&key].0;
        assert_eq!(on.y, from.y - 10.);

        let mut m = run(&open, &shut, ON);
        assert!(!m.show(&shut, rects(&shut), 1010., ON).flying.is_empty());
        m.go_along((0., -90.));
        assert!(m.show(&shut, rects(&shut), 1020., ON).flying.is_empty());
    }

    fn tiled_view(s: &Scene) -> ViewsWin {
        s.sections[0].tiled.as_ref().unwrap().views[0].clone()
    }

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
