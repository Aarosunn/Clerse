use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gpui::{Pixels, ScrollHandle, point, px};

pub(super) trait StopRows {
    fn count(&self) -> usize;
    fn top(&self, stop: usize) -> Pixels;
}

struct Drawn {
    rows: Weak<dyn StopRows>,
    top: Pixels,
    air: Pixels,
}

#[derive(Clone)]
pub struct Stops {
    scroll: ScrollHandle,
    drawn: Rc<RefCell<Option<Drawn>>>,
    last_jump: Rc<Cell<Option<usize>>>,
    named: Rc<Cell<usize>>,
}

impl Stops {
    pub fn new(scroll: &ScrollHandle) -> Self {
        Stops {
            scroll: scroll.clone(),
            drawn: Rc::default(),
            last_jump: Rc::default(),
            named: Rc::default(),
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
        self.named.replace(now) != now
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
            self.scroll.set_offset(point(self.scroll.offset().x, -y));
            self.last_jump.set(Some(stop));
        }
    }

    fn lands_at(&self, top: Pixels) -> Pixels {
        top.max(px(0.)).min(self.scroll.max_offset().height)
    }

    fn places<T>(&self, of: impl FnOnce(&dyn StopRows, Pixels) -> T) -> Option<T> {
        let drawn = self.drawn.borrow();
        let drawn = drawn.as_ref()?;
        Some(of(&*drawn.rows.upgrade()?, drawn.top - drawn.air))
    }
}
