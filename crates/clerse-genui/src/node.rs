use std::sync::Arc;

use clerse_theme::tokens::Grey;

pub type P = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Font {
    pub size: f32,
    pub weight: Weight,
    pub mono: bool,
}

impl Font {
    pub const fn ui(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            mono: false,
        }
    }
    pub const fn medium(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Medium,
            mono: false,
        }
    }
    pub const fn semi(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Semibold,
            mono: false,
        }
    }
    pub const fn mono(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            mono: true,
        }
    }
}

pub trait Measure {
    fn width(&self, text: &str, font: Font) -> f32;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enter {
    Fade,
    Rise,
    GrowX,
    GrowUp,
    Pop,
    Draw,
    Trace,
    Tip,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Group,
    Rect {
        fill: Option<Grey>,
        stroke: Option<(Grey, f32)>,
        radius: f32,
    },
    Text {
        text: String,
        font: Font,
        color: Grey,
    },
    Num {
        value: f64,
        decimals: usize,
        unit: (String, String),
        font: Font,
        color: Grey,
        center: bool,
    },
    Line {
        pts: Vec<P>,
        color: Grey,
        width: f32,
        radius: f32,
        arrow: bool,
        arrow_back: bool,
    },
    Poly {
        pts: Vec<P>,
        color: Grey,
        alpha: f32,
    },
    Skeleton,
    Outline,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cue {
    pub at: f32,
    pub dur: f32,
    pub out: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    pub secs: f32,
    pub clock: Arc<[f32]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub walk: usize,
    pub on: bool,
    pub to: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub key: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: Kind,
    pub enter: Enter,
    pub clip: bool,
    pub snap: bool,
    pub level: bool,
    pub cue: Option<Cue>,
    pub play: Option<Play>,
    pub button: Option<Button>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(key: impl Into<String>, kind: Kind) -> Self {
        Self {
            key: key.into(),
            x: 0.,
            y: 0.,
            w: 0.,
            h: 0.,
            kind,
            enter: Enter::Fade,
            clip: false,
            snap: false,
            level: false,
            cue: None,
            play: None,
            button: None,
            children: Vec::new(),
        }
    }
    pub fn group(key: impl Into<String>) -> Self {
        Self::new(key, Kind::Group)
    }
    pub fn rect(key: impl Into<String>, fill: impl Into<Grey>, radius: f32) -> Self {
        Self::new(
            key,
            Kind::Rect {
                fill: Some(fill.into()),
                stroke: None,
                radius,
            },
        )
    }
    pub fn text(
        key: impl Into<String>,
        text: impl Into<String>,
        font: Font,
        color: impl Into<Grey>,
    ) -> Self {
        let mut n = Self::new(
            key,
            Kind::Text {
                text: text.into(),
                font,
                color: color.into(),
            },
        );
        n.h = (font.size * 1.4).round();
        n
    }
    pub fn line(key: impl Into<String>, pts: Vec<P>, color: impl Into<Grey>, width: f32) -> Self {
        Self::new(
            key,
            Kind::Line {
                pts,
                color: color.into(),
                width,
                radius: 0.,
                arrow: false,
                arrow_back: false,
            },
        )
        .enter(Enter::Draw)
    }
    pub fn at(mut self, x: f32, y: f32) -> Self {
        (self.x, self.y) = (x, y);
        self
    }
    pub fn size(mut self, w: f32, h: f32) -> Self {
        (self.w, self.h) = (w, h);
        self
    }
    pub fn enter(mut self, e: Enter) -> Self {
        self.enter = e;
        self
    }
    pub fn stroke(mut self, color: impl Into<Grey>, width: f32) -> Self {
        if let Kind::Rect { stroke, .. } = &mut self.kind {
            *stroke = Some((color.into(), width));
        }
        self
    }
    pub fn level(mut self) -> Self {
        self.level = true;
        self
    }
    pub fn cue(mut self, at: f32, dur: f32) -> Self {
        self.cue = Some(Cue {
            at,
            dur,
            out: false,
        });
        self
    }
    pub fn push(&mut self, n: Node) {
        self.children.push(n);
    }

    pub fn scale(&mut self, s: f32) {
        for v in [&mut self.x, &mut self.y, &mut self.w, &mut self.h] {
            *v *= s;
        }
        match &mut self.kind {
            Kind::Text { font, .. } | Kind::Num { font, .. } => font.size *= s,
            Kind::Line { pts, radius, .. } => {
                *radius *= s;
                pts.iter_mut().for_each(|p| *p = (p.0 * s, p.1 * s));
            }
            Kind::Poly { pts, .. } => pts.iter_mut().for_each(|p| *p = (p.0 * s, p.1 * s)),
            Kind::Rect { radius, .. } => *radius *= s,
            Kind::Group | Kind::Skeleton | Kind::Outline => {}
        }
        self.children.iter_mut().for_each(|c| c.scale(s));
    }
}

pub fn centered(
    m: &dyn Measure,
    key: impl Into<String>,
    text: &str,
    font: Font,
    color: impl Into<Grey>,
    cx: f32,
    cy: f32,
) -> Node {
    let w = m.width(text, font);
    let mut n = Node::text(key, text, font, color);
    n.w = w;
    n.x = cx - w / 2.;
    n.y = cy - n.h / 2.;
    n
}
