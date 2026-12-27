use crate::cursor::Cursor;

#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Glyph {
        glyph: u16,
        letter: Option<char>,
        size: f32,
    },
    Rule {
        w: f32,
        h: f32,
    },
    Empty {
        w: f32,
        h: f32,
    },
    Code {
        text: String,
        size: f32,
        w: f32,
        up: f32,
        down: f32,
    },
    Other {
        letter: char,
        size: f32,
    },
}

impl Ink {
    fn shrink(&mut self, k: f32) {
        let lengths: Vec<&mut f32> = match self {
            Ink::Glyph { size, .. } | Ink::Other { size, .. } => vec![size],
            Ink::Rule { w, h } | Ink::Empty { w, h } => vec![w, h],
            Ink::Code {
                size, w, up, down, ..
            } => vec![size, w, up, down],
        };
        lengths.into_iter().for_each(|l| *l *= k);
    }
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub ink: Ink,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug)]
pub struct Spot {
    pub cursor: Cursor,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub row_up: f32,
    pub row_down: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub w: f32,
    pub up: f32,
    pub down: f32,
    pub after: f32,
    pub inks: Vec<Placed>,
    pub spots: Vec<Spot>,
}

impl Piece {
    pub(crate) fn add(&mut self, other: Piece, x: f32, y: f32) {
        self.up = self.up.max(other.up - y);
        self.down = self.down.max(other.down + y);
        self.w = self.w.max(x + other.w);
        self.inks.extend(other.inks.into_iter().map(|i| Placed {
            x: i.x + x,
            y: i.y + y,
            ..i
        }));
        self.spots.extend(other.spots.into_iter().map(|s| Spot {
            x: s.x + x,
            y: s.y + y,
            ..s
        }));
    }

    pub(crate) fn shrink(&mut self, k: f32) {
        for length in [&mut self.w, &mut self.up, &mut self.down, &mut self.after] {
            *length *= k;
        }
        for placed in &mut self.inks {
            placed.x *= k;
            placed.y *= k;
            placed.ink.shrink(k);
        }
        for spot in &mut self.spots {
            let lengths = [&mut spot.x, &mut spot.y, &mut spot.size];
            let rows = [&mut spot.row_up, &mut spot.row_down];
            lengths.into_iter().chain(rows).for_each(|l| *l *= k);
        }
    }

    pub(crate) fn ink(&mut self, ink: Ink, x: f32, y: f32) {
        self.inks.push(Placed { ink, x, y });
    }
}
