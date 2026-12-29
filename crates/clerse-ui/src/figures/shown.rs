use std::time::Instant;

use clerse_genui::figure::{Figure, waits};
use clerse_genui::node::Measure;

const GROW: f32 = 11.;
const LONGEST_STEP: f32 = 0.1;
const AWAY: f32 = 1.;
const SAME_WIDTH: f32 = 0.5;

pub(super) struct Shown {
    figure: Figure,
    source: String,
    ended: bool,
    still: bool,
    height: f32,
    age: f32,
    moving: bool,
    pub(super) at: Instant,
}

fn without_open_fence(source: &str) -> &str {
    let end = source.trim_end_matches('`');
    match end.is_empty() || end.ends_with('\n') {
        true => end,
        false => source,
    }
}

impl Shown {
    pub(super) fn new(source: &str, ended: bool, still: bool, width: f32, m: &dyn Measure) -> Self {
        Self::of(Figure::new(width, still), source, ended, still, m)
    }

    fn of(mut figure: Figure, source: &str, ended: bool, still: bool, m: &dyn Measure) -> Self {
        let source = without_open_fence(source);
        figure.read(source, ended, false, m);
        if ended {
            figure.settle(figure.width(), m);
        }
        Shown {
            height: figure.size().1,
            figure,
            source: source.to_string(),
            ended,
            still,
            age: 0.,
            moving: !ended && !still,
            at: clerse_theme::motion::now(),
        }
    }

    fn anew(&mut self, source: &str, ended: bool, still: bool, width: f32, m: &dyn Measure) {
        let figure = std::mem::take(&mut self.figure).anew(width, still);
        *self = Self::of(figure, source, ended, still, m);
    }

    pub(super) fn read(&mut self, source: &str, ended: bool, still: bool, m: &dyn Measure) {
        let source = without_open_fence(source);
        let grew = source.starts_with(&self.source) && (ended || !self.ended);
        if ended && self.ended && !still && !self.still && source != self.source {
            self.source.replace_range(.., source);
            self.figure.read(source, true, true, m);
            (self.moving, self.at) = (true, clerse_theme::motion::now());
        } else if !grew || still != self.still {
            self.anew(source, ended, still, self.figure.width(), m);
        } else if source.len() > self.source.len() || ended != self.ended {
            self.source.replace_range(.., source);
            self.ended = ended;
            self.figure.read(source, ended, false, m);
            self.moving = !still;
            self.height = if still {
                self.figure.size().1
            } else {
                self.height
            };
        }
    }

    pub(super) fn fit(&mut self, width: f32, m: &dyn Measure) {
        if (width - self.figure.width()).abs() <= SAME_WIDTH {
            return;
        }
        if self.age == 0. {
            let source = std::mem::take(&mut self.source);
            self.anew(&source, self.ended, self.still, width, m);
        } else if self.moving {
            self.figure.widen(width, m);
        } else {
            self.figure.settle(width, m);
            self.height = self.figure.size().1;
        }
    }

    pub(super) fn hold_buttons(&mut self, held: bool, m: &dyn Measure) {
        self.figure.hold_buttons(held, m);
    }

    pub(super) fn turn(&mut self, walk: usize, on: bool, m: &dyn Measure) {
        self.figure.turn(walk, on, m);
        (self.moving, self.at) = (!self.still, clerse_theme::motion::now());
        if self.still {
            self.height = self.figure.size().1;
        }
    }

    pub(super) fn advance(&mut self, now: Instant) {
        let gap = now.saturating_duration_since(self.at).as_secs_f32();
        self.at = now;
        if !self.moving {
            return;
        }
        let away = self.ended && gap > AWAY;
        let dt = if away { gap } else { gap.min(LONGEST_STEP) };
        self.age += dt;
        self.moving = self.figure.step(dt);
        let to = self.figure.size().1;
        let left = (to - self.height) * (-dt * GROW).exp();
        self.height = to - left;
        if left.abs() < 0.5 {
            self.height = to;
        } else {
            self.moving = true;
        }
        self.moving |= !self.ended && waits(&self.figure.frame());
    }

    pub(super) fn figure(&self) -> &Figure {
        &self.figure
    }

    pub(super) fn height(&self) -> f32 {
        self.height
    }

    pub(super) fn moving(&self) -> bool {
        self.moving
    }

    pub(super) fn rests(&self) -> bool {
        self.ended && !self.moving
    }
}
