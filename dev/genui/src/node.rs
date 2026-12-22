//! What a builder produces: a tree of drawable nodes, each placed relative to its parent.
//! Pure data. `motion` moves between successive trees, `paint` draws the result.

use std::sync::Arc;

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

/// Text widths, the one thing layout needs from the outside.
pub trait Measure {
    fn width(&self, text: &str, font: Font) -> f32;
}

/// How a node comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enter {
    /// Fades where it is.
    Fade,
    /// Fades while rising a few px.
    Rise,
    /// Grows from its left edge.
    GrowX,
    /// Grows from its bottom edge.
    GrowUp,
    /// Grows a little from its centre.
    Pop,
    /// A line drawn from its start.
    Draw,
    /// The same but slower, for a curve one follows with the eye.
    Trace,
    /// Pops in on the drawn tip of the line just before it, and stays there.
    Tip,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Group,
    Rect {
        fill: Option<u32>,
        stroke: Option<(u32, f32)>,
        radius: f32,
    },
    /// One line of text; the node's height is its line height.
    Text {
        text: String,
        font: Font,
        color: u32,
    },
    /// A number that counts to its value. Centred on `x` when `center`.
    Num {
        value: f64,
        decimals: usize,
        unit: (String, String),
        font: Font,
        color: u32,
        center: bool,
    },
    /// A polyline drawn from its start. `radius` rounds its corners.
    Line {
        pts: Vec<P>,
        color: u32,
        width: f32,
        radius: f32,
        arrow: bool,
        arrow_back: bool,
    },
    /// A filled polygon at an opacity.
    Poly {
        pts: Vec<P>,
        color: u32,
        alpha: f32,
    },
    /// Room held for something not written yet.
    Skeleton,
    /// The same as a faint breathing outline; what comes in its place grows out of it.
    Outline,
}

/// When a part of a figure that is drawn by hand comes in, in fractions of the figure's time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cue {
    pub at: f32,
    pub dur: f32,
    /// Goes away then, instead of coming in.
    pub out: bool,
}

/// How a figure that is drawn by hand is played.
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    pub secs: f32,
    /// Where in the cues it is at evenly spaced moments, 0..1.
    pub clock: Arc<[f32]>,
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
    /// Children are cut at this node's (moving) edges.
    pub clip: bool,
    /// Goes to a new place at once: a word that wrapped must not fly across the line.
    pub snap: bool,
    /// Its moment, when a node above it has a `play`.
    pub cue: Option<Cue>,
    /// This figure is drawn stroke by stroke, after the one before it.
    pub play: Option<Play>,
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
            cue: None,
            play: None,
            children: Vec::new(),
        }
    }
    pub fn group(key: impl Into<String>) -> Self {
        Self::new(key, Kind::Group)
    }
    pub fn rect(key: impl Into<String>, fill: u32, radius: f32) -> Self {
        Self::new(
            key,
            Kind::Rect {
                fill: Some(fill),
                stroke: None,
                radius,
            },
        )
    }
    pub fn text(key: impl Into<String>, text: impl Into<String>, font: Font, color: u32) -> Self {
        let mut n = Self::new(
            key,
            Kind::Text {
                text: text.into(),
                font,
                color,
            },
        );
        n.h = (font.size * 1.4).round();
        n
    }
    pub fn line(key: impl Into<String>, pts: Vec<P>, color: u32, width: f32) -> Self {
        Self::new(
            key,
            Kind::Line {
                pts,
                color,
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
    pub fn stroke(mut self, color: u32, width: f32) -> Self {
        if let Kind::Rect { stroke, .. } = &mut self.kind {
            *stroke = Some((color, width));
        }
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

    /// Shrink everything (type too) by `s`.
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

/// One line of text, centred on (`cx`, `cy`).
pub fn centered(
    m: &dyn Measure,
    key: impl Into<String>,
    text: &str,
    font: Font,
    color: u32,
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
