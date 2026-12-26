use std::f32::consts::TAU;

use crate::build::{Look, reply};
use crate::lang::split;
use crate::motion::{Drawn, Motion};
use crate::node::{Kind, Measure, Node, P};

const BREATH: f32 = 1.4;
pub const SEEN: f32 = 0.004;

#[derive(Default)]
pub struct Figure {
    text: String,
    ended: bool,
    edited: bool,
    width: f32,
    motion: Motion,
    clock: f32,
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

    pub fn write(&mut self, text: String, ended: bool, edited: bool, m: &dyn Measure) {
        (self.text, self.ended, self.edited) = (text, ended, edited);
        self.aim(m);
    }

    pub fn widen(&mut self, width: f32, m: &dyn Measure) {
        self.width = width;
        self.aim(m);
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

    pub fn pulse(&self) -> f32 {
        0.5 - 0.5 * (self.clock / BREATH * TAU).cos()
    }

    fn aim(&mut self, m: &dyn Measure) {
        let blocks = split(&self.text, self.ended);
        let mut tree = reply(&blocks, self.ended, m, self.width, Look::Drawn);
        if self.edited {
            at_once(&mut tree);
        }
        self.motion.aim(&tree);
    }
}

pub fn waits(frame: &[Drawn]) -> bool {
    let empty = |d: &Drawn| matches!(d.kind, Kind::Outline | Kind::Skeleton);
    frame.iter().any(|d| d.alpha > SEEN && empty(d))
}

fn at_once(n: &mut Node) {
    n.children.retain(|c| !c.cue.is_some_and(|c| c.out));
    n.cue = None;
    n.children.iter_mut().for_each(at_once);
}
