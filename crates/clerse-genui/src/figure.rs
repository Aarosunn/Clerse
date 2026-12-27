use std::f32::consts::TAU;

use crate::build::{Look, Turned, is_kind, reply};
use crate::lang::{Block, Stmt, Value, parse, split};
use crate::motion::{Drawn, Motion};
use crate::node::{Button, Font, Kind, Measure, Node, P};

const BREATH: f32 = 1.4;
pub const SEEN: f32 = 0.004;

const MOST_SOURCE: usize = 20_000;

#[derive(Default)]
pub struct Figure {
    blocks: Vec<Block>,
    ended: bool,
    edited: bool,
    width: f32,
    motion: Motion,
    clock: f32,
    draws: bool,
    turned: Vec<usize>,
    held: bool,
    buttons: Vec<([f32; 4], Button)>,
}

impl Figure {
    pub fn new(width: f32, still: bool) -> Self {
        let mut motion = Motion::default();
        motion.still = still;
        Self {
            width,
            motion,
            ..Self::default()
        }
    }

    pub fn anew(self, width: f32, still: bool) -> Self {
        Self {
            turned: self.turned,
            held: self.held,
            ..Self::new(width, still)
        }
    }

    pub fn write(&mut self, text: &str, ended: bool, edited: bool, m: &dyn Measure) {
        self.blocks = split(text, ended);
        (self.ended, self.edited) = (ended, edited);
        self.aim(m);
    }

    pub fn read(&mut self, source: &str, ended: bool, edited: bool, m: &dyn Measure) {
        self.blocks = match source.len() {
            ..=MOST_SOURCE => vec![Block::Ui(parse(source, ended))],
            _ => Vec::new(),
        };
        (self.ended, self.edited) = (ended, edited);
        self.aim(m);
    }

    pub fn widen(&mut self, width: f32, m: &dyn Measure) {
        self.width = width;
        self.aim(m);
    }

    pub fn settle(&mut self, width: f32, m: &dyn Measure) {
        let still = std::mem::replace(&mut self.motion.still, true);
        self.widen(width, m);
        self.motion.still = still;
        self.motion.finish();
    }

    pub fn turn(&mut self, walk: usize, on: bool, m: &dyn Measure) {
        let pressed = |b: &&([f32; 4], Button)| (b.1.walk, b.1.on) == (walk, on);
        let Some(to) = self.buttons.iter().find(pressed).and_then(|b| b.1.to) else {
            return;
        };
        if self.turned.len() <= walk {
            self.turned.resize(walk + 1, 0);
        }
        self.turned[walk] = to;
        self.edited = true;
        self.aim(m);
    }

    pub fn hold_buttons(&mut self, held: bool, m: &dyn Measure) {
        let changed = std::mem::replace(&mut self.held, held) != held;
        if changed && !self.buttons.is_empty() {
            self.aim(m);
        }
    }

    pub fn buttons(&self) -> &[([f32; 4], Button)] {
        &self.buttons
    }

    pub fn is_turned(&self) -> bool {
        !self.turned.is_empty()
    }

    pub fn draws(&self) -> bool {
        self.draws
    }

    pub fn step(&mut self, seconds: f32) -> bool {
        self.clock += seconds;
        self.motion.step(seconds)
    }

    pub fn frame(&self) -> Vec<Drawn> {
        self.motion.frame()
    }

    pub fn size(&self) -> P {
        self.motion.size
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn pulse(&self) -> f32 {
        0.5 - 0.5 * (self.clock / BREATH * TAU).cos()
    }

    fn aim(&mut self, m: &dyn Measure) {
        let mut tree = reply(
            &self.blocks,
            self.ended,
            m,
            self.width,
            Look::Drawn,
            Turned {
                to: &self.turned,
                held: self.held,
            },
        );
        self.buttons.clear();
        buttons_in(&tree, (0., 0.), &mut self.buttons);
        self.draws = if self.ended {
            shows(&tree)
        } else {
            !tree.children.is_empty() && self.blocks.iter().any(may_draw)
        };
        if self.edited {
            at_once(&mut tree);
        }
        self.motion.aim(&tree);
    }
}

struct Plain;

impl Measure for Plain {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.5
    }
}

pub fn draws(source: &str) -> bool {
    let mut figure = Figure::new(640., true);
    figure.read(source, true, false, &Plain);
    figure.draws()
}

pub fn name_of(source: &str) -> Option<String> {
    let title = |s: &Stmt| match &s.value {
        Value::Call { name, args, .. } if is_kind(name) => {
            let title = args.first().and_then(Value::str)?.trim();
            (!title.is_empty()).then(|| title.to_string())
        }
        _ => None,
    };
    parse(source, true).stmts.iter().find_map(title)
}

fn buttons_in(n: &Node, at: P, out: &mut Vec<([f32; 4], Button)>) {
    let at = (at.0 + n.x, at.1 + n.y);
    if let Some(button) = n.button {
        out.push(([at.0, at.1, n.w, n.h], button));
    }
    n.children.iter().for_each(|c| buttons_in(c, at, out));
}

pub(crate) fn shows(n: &Node) -> bool {
    let frame = n.clip || matches!(n.kind, Kind::Group | Kind::Outline | Kind::Skeleton);
    let body = |c: &Node| c.key != "title" && shows(c);
    !n.key.ends_with('!') && (!frame || n.children.iter().any(body))
}

fn may_draw(b: &Block) -> bool {
    let Block::Ui(doc) = b else { return true };
    let kind = |s: &Stmt| match &s.value {
        Value::Call { name, .. } => Some(is_kind(name)),
        Value::Null => Some(false),
        _ => None,
    };
    let known = doc.stmts.iter().any(|s| kind(s) == Some(true));
    known || !doc.stmts.iter().any(|s| s.done && kind(s) == Some(false))
}

pub fn waits(frame: &[Drawn]) -> bool {
    let empty = |d: &Drawn| matches!(d.kind, Kind::Outline | Kind::Skeleton);
    frame.iter().any(|d| d.alpha > SEEN && empty(d))
}

fn at_once(n: &mut Node) {
    n.children.retain(|c| !c.cue.is_some_and(|c| c.out));
    n.cue = None;
    if let Some(play) = &mut n.play {
        play.secs = 0.;
    }
    n.children.iter_mut().for_each(at_once);
}
