use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gpui::{Pixels, ScrollHandle, Window, point, px};

use crate::motion::{self, Motion, now_ms};

const GLIDES: Motion = Motion {
    ms: 300,
    ..motion::CARD_SWAP
};
const GLIDES_AT_MOST: Pixels = px(4000.);

pub(super) trait StopRows {
    fn count(&self) -> usize;
    fn top(&self, stop: usize) -> Pixels;
    fn height(&self) -> Pixels;
}

struct Drawn {
    rows: Weak<dyn StopRows>,
    top: Pixels,
    air: Pixels,
}

#[derive(Clone, Copy)]
struct Glide {
    stop: usize,
    from: Pixels,
    at: Pixels,
    since: f64,
}

#[derive(Clone)]
pub struct Stops {
    scroll: ScrollHandle,
    drawn: Rc<RefCell<Option<Drawn>>>,
    last_jump: Rc<Cell<Option<usize>>>,
    named: Rc<Cell<usize>>,
    room: Rc<Cell<Option<Room>>>,
    glide: Rc<Cell<Option<Glide>>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Room {
    in_sight: bool,
    below: Pixels,
}

impl Stops {
    pub fn new(scroll: &ScrollHandle) -> Self {
        Stops {
            scroll: scroll.clone(),
            drawn: Rc::default(),
            last_jump: Rc::default(),
            named: Rc::default(),
            room: Rc::default(),
            glide: Rc::default(),
        }
    }

    pub(super) fn drawn(&self, rows: Weak<dyn StopRows>, top: Pixels, air: Pixels) {
        let top = top - self.scroll.bounds().top() - self.scroll.offset().y;
        *self.drawn.borrow_mut() = Some(Drawn { rows, top, air });
    }

    pub fn now(&self) -> usize {
        let now = self.find();
        self.named.set(now);
        now
    }

    pub(super) fn wrongly_named(&self) -> bool {
        let now = self.find();
        let room = self.room.get().map(|_| self.find_room());
        self.named.replace(now) != now || self.room.replace(room) != room
    }

    fn find_room(&self) -> Room {
        let view = self.scroll.bounds().size.height;
        let room = self.places(|rows, first| {
            let (count, all) = (rows.count(), rows.height());
            let in_sight = first + all <= view + px(1.);
            let last = match count {
                0 => all,
                n => all - rows.top(n - 1),
            };
            Room {
                in_sight,
                below: if in_sight {
                    px(0.)
                } else {
                    (view - last).max(px(0.))
                },
            }
        });
        room.unwrap_or(Room {
            in_sight: true,
            below: px(0.),
        })
    }

    fn room(&self) -> Room {
        let room = self.find_room();
        self.room.set(Some(room));
        room
    }

    pub(in crate::components) fn all_in_sight(&self) -> bool {
        self.room().in_sight
    }

    pub(in crate::components) fn room_below(&self) -> Pixels {
        self.room().below
    }

    pub(in crate::components) fn pushed_up(&self, head: Pixels) -> Pixels {
        let (now, at) = (self.find(), -self.scroll.offset().y);
        let next = self.places(|rows, first| {
            (now + 1 < rows.count()).then(|| first + rows.top(now + 1) - at - head)
        });
        next.flatten().unwrap_or_default().min(px(0.))
    }

    fn find(&self) -> usize {
        let at = -self.scroll.offset().y;
        self.places(|rows, first| {
            if let Some(stop) = self.last_jump.get()
                && stop < rows.count()
                && (self.lands_at(first + rows.top(stop)) - at).abs() <= px(1.)
            {
                return stop;
            }
            let (mut lo, mut hi) = (0, rows.count());
            while lo < hi {
                let mid = usize::midpoint(lo, hi);
                match first + rows.top(mid) <= at + px(1.) {
                    true => lo = mid + 1,
                    false => hi = mid,
                }
            }
            lo.saturating_sub(1)
        })
        .unwrap_or(0)
    }

    pub fn next(&self) {
        self.go(|now, count| (now + 1) % count);
    }

    pub fn prev(&self) {
        self.go(|now, count| (now + count - 1) % count);
    }

    pub fn on(&self) {
        self.glide_to(self.aim().unwrap_or_else(|| self.find()) + 1);
    }

    pub fn back(&self) {
        let stop = self.aim().unwrap_or_else(|| {
            let (now, at) = (self.find(), -self.scroll.offset().y);
            let is_inside = self
                .places(|rows, first| now < rows.count() && at > first + rows.top(now) + px(4.));
            now + usize::from(is_inside == Some(true))
        });
        self.glide_to(stop.saturating_sub(1));
    }

    pub fn to(&self, stop: usize) {
        self.glide_to(stop);
    }

    fn running(&self) -> Option<Glide> {
        let untouched = |g: &Glide| (g.at + self.scroll.offset().y).abs() <= px(1.);
        self.glide.get().filter(untouched)
    }

    fn aim(&self) -> Option<usize> {
        self.running().map(|glide| glide.stop)
    }

    fn glide_to(&self, stop: usize) {
        let from = -self.scroll.offset().y;
        self.go(|_, count| stop.min(count - 1));
        let to = -self.scroll.offset().y;
        let glides = !motion::disabled() && (to - from).abs() <= GLIDES_AT_MOST;
        let stop = self.last_jump.get().filter(|_| glides && to != from);
        self.glide.set(stop.map(|stop| Glide {
            stop,
            from,
            at: from,
            since: now_ms(),
        }));
        if stop.is_some() {
            self.scroll_to(from);
        }
    }

    fn scroll_to(&self, y: Pixels) {
        self.scroll.set_offset(point(self.scroll.offset().x, -y));
    }

    pub(in crate::components) fn glides(&self, window: &Window) {
        let Some(glide) = self.running() else {
            self.glide.set(None);
            return;
        };
        let to = self.places(|rows, first| {
            (glide.stop < rows.count()).then(|| self.lands_at(first + rows.top(glide.stop)))
        });
        let Some(to) = to.flatten() else {
            return;
        };
        let t = now_ms() - glide.since;
        if t >= GLIDES.total_ms() as f64 {
            self.glide.set(None);
            self.scroll_to(to);
            return;
        }
        let at = glide.from + (to - glide.from) * GLIDES.at(t as f32);
        self.glide.set(Some(Glide { at, ..glide }));
        self.scroll_to(at);
        window.request_animation_frame();
    }

    fn go(&self, to: impl Fn(usize, usize) -> usize) {
        let now = self.find();
        let place = self.places(|rows, first| {
            let count = rows.count();
            (count > 0).then(|| {
                let stop = to(now.min(count - 1), count);
                (stop, self.lands_at(first + rows.top(stop)))
            })
        });
        if let Some((stop, y)) = place.flatten() {
            self.scroll_to(y);
            self.last_jump.set(Some(stop));
        }
    }

    fn lands_at(&self, top: Pixels) -> Pixels {
        top.max(px(0.)).min(self.scroll.max_offset().y)
    }

    fn places<T>(&self, of: impl FnOnce(&dyn StopRows, Pixels) -> T) -> Option<T> {
        let drawn = self.drawn.borrow();
        let drawn = drawn.as_ref()?;
        Some(of(&*drawn.rows.upgrade()?, drawn.top - drawn.air))
    }
}
