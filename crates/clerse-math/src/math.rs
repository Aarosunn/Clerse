use std::borrow::Cow;
use std::rc::Rc;

use ttf_parser::math::Constants;

use crate::cursor::Cursor;
use crate::font::{Corner, MathFont, Part, Pick};
use crate::node::{Class, Fence, Kind, Node, Slot};
pub use crate::piece::{Ink, Piece, Placed, Spot};

const LINE_AROUND_FRACTION: f32 = 0.12;
const EMPTY_WIDTH: f32 = 0.5;
const EMPTY_UP: f32 = 0.62;
const EMPTY_DOWN: f32 = 0.06;
const BRACKET_COVERS: f32 = 0.88;
const NOT_DRAWN: char = ' ';
const CODE_SCALE: f32 = 0.8;

pub trait Ruler {
    fn text(&self, text: &str) -> Vec<f32>;
    fn breaks(&self, before: char, next: char) -> bool;
    fn code(&self, text: &str, size: f32) -> f32;
    fn other(&self, c: char, size: f32) -> f32;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub base: f32,
    pub level: u8,
    pub cramped: bool,
}

impl Style {
    pub fn new(base: f32, is_display: bool) -> Self {
        Self {
            base,
            level: u8::from(!is_display),
            cramped: false,
        }
    }
    fn is_display(self) -> bool {
        self.level == 0
    }
    fn cramp(self) -> Self {
        Self {
            cramped: true,
            ..self
        }
    }
    fn script(self) -> Self {
        Self {
            level: (self.level.max(1) + 1).min(3),
            ..self
        }
    }
    fn part_of_fraction(self) -> Self {
        Self {
            level: (self.level + 1).min(3),
            ..self
        }
    }
}

struct Atom {
    piece: Piece,
    class: Class,
    ends_as: Option<Class>,
    first: usize,
    edges: Vec<(usize, f32)>,
    base_x: f32,
    glyph: Option<u16>,
    italic: f32,
    slanted: bool,
    takes_limits: bool,
}

pub struct Setter<'a> {
    pub font: Rc<MathFont>,
    pub ruler: &'a dyn Ruler,
    pub least_size: f32,
}

pub struct Nodes<'a> {
    nodes: Vec<Cow<'a, Node>>,
    places: Vec<Cursor>,
}

impl<'a> Nodes<'a> {
    pub fn new(row: impl IntoIterator<Item = &'a Node>, start: Cursor) -> Self {
        let mut all = Self {
            nodes: vec![],
            places: vec![],
        };
        let end = all.push(row, start);
        all.places.push(end);
        all
    }

    fn push(&mut self, row: impl IntoIterator<Item = &'a Node>, mut here: Cursor) -> Cursor {
        for node in row {
            match node {
                Node::Fence(fence) if fence.open == '{' => self.push_brace(fence, &here),
                node => self.put(Cow::Borrowed(node), here.clone()),
            }
            here.at += 1;
        }
        here
    }

    fn push_brace(&mut self, fence: &'a Fence, here: &Cursor) {
        self.put(Cow::Owned(Node::Char(fence.open)), here.clone());
        let end = self.push(&fence.body, here.enter(here.at, Slot::Fence, 0));
        let close = fence.close.unwrap_or(NOT_DRAWN);
        self.put(Cow::Owned(Node::Char(close)), end);
    }

    fn put(&mut self, node: Cow<'a, Node>, before: Cursor) {
        self.nodes.push(node);
        self.places.push(before);
    }
}

impl Setter<'_> {
    fn size(&self, style: Style) -> f32 {
        let size = style.base * self.font.script_scale(style.level);
        size.max(self.least_size.min(style.base))
    }

    pub fn axis(&self, size: f32) -> f32 {
        self.font.constant(Constants::axis_height) * size
    }

    fn row(&self, row: &[Node], outer: &Cursor, slot: Slot, style: Style) -> Piece {
        let inside = outer.enter(outer.at, slot, 0);
        if row.is_empty() {
            return self.empty(inside, style);
        }
        self.pieces(&Nodes::new(row, inside), style, false)
            .remove(0)
    }

    fn empty(&self, cursor: Cursor, style: Style) -> Piece {
        let size = self.size(style);
        let (w, up, down) = (EMPTY_WIDTH * size, EMPTY_UP * size, EMPTY_DOWN * size);
        let mut piece = Piece {
            w,
            up,
            down,
            ..Piece::default()
        };
        piece.ink(Ink::Empty { w, h: up + down }, 0., -up);
        piece.spots.push(Spot {
            cursor,
            x: w / 2.,
            y: 0.,
            size,
            row_up: up,
            row_down: down,
        });
        piece
    }

    pub fn pieces(&self, row: &Nodes, style: Style, split: bool) -> Vec<Piece> {
        let mut atoms = self.atoms(row, style);
        settle_classes(&mut atoms);
        let size = self.size(style);
        let count = row.nodes.len();
        let mut starts = vec![0.; count + 1];
        let mut ends = vec![0.; count + 1];
        let mut out = vec![];
        let mut piece = Piece::default();
        let mut from = 0;
        let mut x = 0.;
        for i in 0..atoms.len() {
            let next = atoms.get(i + 1).map(|n| (n.first, n.slanted, n.class));
            let next_first = next.map_or(count, |(first, ..)| first);
            let to_letter = next.is_some_and(|(_, slanted, _)| slanted);
            let atom = &mut atoms[i];
            let lean = if atom.slanted && !to_letter {
                atom.italic
            } else {
                0.
            };
            let first = atom.first;
            let class = atom.class;
            let ends_as = atom.ends_as.unwrap_or(class);
            let w = atom.piece.w;
            starts[first] = x;
            ends[first] = x + w;
            for later in first + 1..next_first {
                starts[later] = x + w;
                ends[later] = x + w;
            }
            for &(node, edge) in &atom.edges {
                ends[node..next_first].fill(x + edge);
            }
            piece.add(std::mem::take(&mut atom.piece), x, 0.);
            x += w + lean;
            piece.w = piece.w.max(x);
            let next_class = next.map_or(Class::Ord, |(.., class)| class);
            let gap = space_between(ends_as, next_class, style.level) * size;
            let is_operator = matches!(class, Class::Bin | Class::Rel);
            if is_operator {
                let after = atom.edges.last().map_or(first, |(node, _)| *node);
                ends[after..next_first].fill(x + gap);
            }
            if split && is_operator && next.is_some() {
                self.finish(&mut piece, row, from..next_first, &starts, &ends, size);
                piece.after = gap;
                piece.w = x;
                let last = piece.spots.last().cloned();
                piece.spots.extend(last.map(|spot| Spot {
                    cursor: row.places[next_first].clone(),
                    x,
                    ..spot
                }));
                out.push(std::mem::take(&mut piece));
                from = next_first;
                x = 0.;
                ends[next_first - 1] = 0.;
            } else if next.is_some() {
                x += gap;
            }
        }
        self.finish(&mut piece, row, from..count + 1, &starts, &ends, size);
        piece.w = x;
        out.push(piece);
        out
    }

    fn finish(
        &self,
        piece: &mut Piece,
        row: &Nodes,
        places: std::ops::Range<usize>,
        starts: &[f32],
        ends: &[f32],
        size: f32,
    ) {
        let (row_up, row_down) = (piece.up.max(0.7 * size), piece.down.max(0.2 * size));
        for at in places {
            let x = match at.checked_sub(1) {
                None => starts[at],
                Some(before) => ends[before],
            };
            piece.spots.push(Spot {
                cursor: row.places[at].clone(),
                x,
                y: 0.,
                size,
                row_up,
                row_down,
            });
        }
    }

    fn atoms(&self, row: &Nodes, style: Style) -> Vec<Atom> {
        let mut out: Vec<Atom> = vec![];
        for (at, node) in row.nodes.iter().enumerate() {
            let here = &row.places[at];
            match &**node {
                Node::Char(NOT_DRAWN) => {}
                Node::Script { sub, sup } => {
                    let is_free = out.last().is_none_or(|a| a.class == Class::Punct);
                    if is_free {
                        out.push(self.nothing(at));
                    }
                    if let Some(mut base) = out.pop() {
                        let slots = (sub.as_deref(), sup.as_deref());
                        let mut edges = std::mem::take(&mut base.edges);
                        if edges.is_empty() {
                            edges.push((base.first, base.piece.w));
                        }
                        let atom = self.scripts(base, slots, here, style);
                        edges.iter_mut().for_each(|(_, x)| *x += atom.base_x);
                        edges.push((at, atom.piece.w));
                        out.push(Atom { edges, ..atom });
                    }
                }
                Node::Char(',')
                    if is_digit(row.nodes.get(at + 1))
                        && at > 0
                        && is_digit(row.nodes.get(at - 1)) =>
                {
                    out.push(Atom {
                        class: Class::Ord,
                        ..self.letter(',', at, style)
                    });
                }
                Node::Char(c) => out.push(self.letter(*c, at, style)),
                Node::Sym(sym) => out.push(self.sym(sym, at, style)),
                Node::Frac(num, den) => out.push(Atom {
                    piece: self.fraction(num, den, here, style),
                    class: Class::Inner,
                    ..self.nothing(at)
                }),
                Node::Root(body) => out.push(Atom {
                    piece: self.root(body, here, style),
                    ..self.nothing(at)
                }),
                Node::Fence(fence) => out.push(self.fence(fence, here, at, style)),
                Node::Group(body) => out.push(Atom {
                    piece: self.row(body, here, Slot::Group, style),
                    ..self.nothing(at)
                }),
                Node::Raw(code) => out.push(Atom {
                    piece: self.code(code, style),
                    ..self.nothing(at)
                }),
            }
        }
        out
    }

    fn nothing(&self, first: usize) -> Atom {
        Atom {
            piece: Piece::default(),
            class: Class::Ord,
            ends_as: None,
            first,
            edges: vec![],
            base_x: 0.,
            glyph: None,
            italic: 0.,
            slanted: false,
            takes_limits: false,
        }
    }

    fn glyph_piece(&self, glyph: u16, letter: Option<char>, size: f32) -> Piece {
        let m = self.font.metrics(glyph);
        let mut piece = Piece {
            w: m.advance * size,
            up: m.up * size,
            down: m.down * size,
            ..Piece::default()
        };
        let ink = Ink::Glyph {
            glyph,
            letter,
            size,
        };
        piece.ink(ink, 0., 0.);
        piece
    }

    fn letter(&self, c: char, first: usize, style: Style) -> Atom {
        let size = self.size(style);
        if c == '\'' {
            return self.prime(first, style);
        }
        let drawn = drawn_letter(c);
        let class = match c {
            '+' | '-' | '*' | '×' | '÷' | '−' => Class::Bin,
            '=' | '<' | '>' | '~' | ':' | '≤' | '≥' | '≠' => Class::Rel,
            ',' | ';' => Class::Punct,
            '{' => Class::Open,
            ')' | ']' | '!' | '?' | '%' => Class::Close,
            _ => Class::Ord,
        };
        let Some(glyph) = self.font.glyph(drawn) else {
            let mut piece = Piece {
                w: self.ruler.other(c, size),
                up: 0.75 * size,
                down: 0.2 * size,
                ..Piece::default()
            };
            piece.ink(Ink::Other { letter: c, size }, 0., 0.);
            return Atom {
                piece,
                ..self.nothing(first)
            };
        };
        Atom {
            piece: self.glyph_piece(glyph, Some(drawn), size),
            class,
            glyph: Some(glyph),
            italic: self.font.metrics(glyph).italic * size,
            slanted: drawn != c && c.is_alphabetic(),
            ..self.nothing(first)
        }
    }

    fn prime(&self, first: usize, style: Style) -> Atom {
        let small = self.size(style.script());
        let up = self.font.constant(Constants::superscript_shift_up) * self.size(style);
        let mut piece = Piece::default();
        if let Some(glyph) = self.font.glyph('′') {
            let lift = if self.font.metrics(glyph).down < -0.2 {
                0.
            } else {
                -up
            };
            piece.add(self.glyph_piece(glyph, Some('′'), small), 0., lift);
        }
        Atom {
            piece,
            ..self.nothing(first)
        }
    }

    fn sym(&self, sym: &'static crate::node::Sym, first: usize, style: Style) -> Atom {
        let size = self.size(style);
        let mut chars = sym.drawn.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return self.word(sym.drawn, sym.kind, first, style);
        };
        let Some(glyph) = self.font.glyph(c) else {
            return self.nothing(first);
        };
        if sym.kind != Kind::Big {
            return Atom {
                piece: self.glyph_piece(glyph, Some(c), size),
                class: sym.class,
                glyph: Some(glyph),
                italic: self.font.metrics(glyph).italic * size,
                slanted: sym.is_slanted(),
                ..self.nothing(first)
            };
        }
        let (glyph, letter) = if style.is_display() {
            let parts = self.font.tall(glyph, self.font.big_sign_height());
            let large = parts.first().map_or(glyph, |p| p.glyph);
            (large, (large == glyph).then_some(c))
        } else {
            (glyph, Some(c))
        };
        let sign = self.glyph_piece(glyph, letter, size);
        let mut piece = Piece::default();
        let drop = (sign.up - sign.down) / 2. - self.axis(size);
        piece.add(sign, 0., drop);
        Atom {
            piece,
            class: Class::Op,
            glyph: Some(glyph),
            italic: self.font.metrics(glyph).italic * size,
            takes_limits: style.is_display() && sym.typed != "int",
            ..self.nothing(first)
        }
    }

    fn word(&self, word: &str, kind: Kind, first: usize, style: Style) -> Atom {
        let size = self.size(style);
        let mut piece = Piece::default();
        for c in word.chars() {
            if let Some(glyph) = self.font.glyph(c) {
                let x = piece.w;
                piece.add(self.glyph_piece(glyph, Some(c), size), x, 0.);
            }
        }
        Atom {
            piece,
            class: Class::Op,
            takes_limits: style.is_display() && kind == Kind::Big,
            ..self.nothing(first)
        }
    }

    fn scripts(
        &self,
        base: Atom,
        (sub, sup): (Option<&[Node]>, Option<&[Node]>),
        here: &Cursor,
        style: Style,
    ) -> Atom {
        let size = self.size(style);
        let lower = sub.map(|row| self.row(row, here, Slot::Sub, style.script().cramp()));
        let upper = sup.map(|row| self.row(row, here, Slot::Sup, style.script()));
        if base.takes_limits {
            return self.limits(base, lower, upper, size);
        }
        let k = |pick: Pick| self.font.constant(pick) * size;
        let is_letter = base.glyph.is_some() && base.class != Class::Op;
        let (mut raise, mut drop) = (0_f32, 0_f32);
        if !is_letter {
            raise = base.piece.up - k(Constants::superscript_baseline_drop_max);
            drop = base.piece.down + k(Constants::subscript_baseline_drop_min);
        }
        if let Some(upper) = &upper {
            let shift = if style.cramped {
                k(Constants::superscript_shift_up_cramped)
            } else {
                k(Constants::superscript_shift_up)
            };
            let bottom = upper.down + k(Constants::superscript_bottom_min);
            raise = raise.max(shift).max(bottom);
        }
        if let Some(lower) = &lower {
            drop = drop.max(k(Constants::subscript_shift_down));
            if upper.is_none() {
                drop = drop.max(lower.up - k(Constants::subscript_top_max));
            }
        }
        if let (Some(lower), Some(upper)) = (&lower, &upper) {
            let gap = (raise - upper.down) - (lower.up - drop);
            let missing = k(Constants::sub_superscript_gap_min) - gap;
            if missing > 0. {
                let room =
                    k(Constants::superscript_bottom_max_with_subscript) - (raise - upper.down);
                let lift = room.clamp(0., missing);
                raise += lift;
                drop += missing - lift;
            }
        }
        let glyph = base.glyph;
        let (w, italic) = (base.piece.w, base.italic);
        let kern = |corner, height: f32| {
            glyph.map_or(0., |g| self.font.kern(g, corner, height / size) * size)
        };
        let mut piece = Piece::default();
        piece.add(base.piece, 0., 0.);
        let mut end = w;
        let is_sign = base.class == Class::Op;
        if let Some(upper) = upper {
            let x = w + if is_sign { 0. } else { italic };
            let x = x + kern(Corner::TopRight, raise - upper.down);
            end = end.max(x + upper.w);
            piece.add(upper, x, -raise);
        }
        if let Some(lower) = lower {
            let x = w - if is_sign { italic } else { 0. };
            let x = x + kern(Corner::BottomRight, lower.up - drop);
            end = end.max(x + lower.w);
            piece.add(lower, x, drop);
        }
        piece.w = end + k(Constants::space_after_script);
        Atom {
            piece,
            class: base.class,
            ends_as: base.ends_as,
            ..self.nothing(base.first)
        }
    }

    fn limits(&self, base: Atom, lower: Option<Piece>, upper: Option<Piece>, size: f32) -> Atom {
        let k = |pick: Pick| self.font.constant(pick) * size;
        let width = |p: &Option<Piece>| p.as_ref().map_or(0., |p| p.w);
        let w = base.piece.w.max(width(&lower)).max(width(&upper));
        let (top, bottom) = (base.piece.up, base.piece.down);
        let mut piece = Piece::default();
        let x = (w - base.piece.w) / 2.;
        piece.add(base.piece, x, 0.);
        if let Some(upper) = upper {
            let rise = k(Constants::upper_limit_baseline_rise_min);
            let rise = rise.max(upper.down + k(Constants::upper_limit_gap_min));
            let x = (w - upper.w) / 2.;
            piece.add(upper, x, -(top + rise));
        }
        if let Some(lower) = lower {
            let drop = k(Constants::lower_limit_baseline_drop_min);
            let drop = drop.max(lower.up + k(Constants::lower_limit_gap_min));
            let x = (w - lower.w) / 2.;
            piece.add(lower, x, bottom + drop);
        }
        piece.w = w;
        Atom {
            piece,
            class: Class::Op,
            base_x: x,
            ..self.nothing(base.first)
        }
    }

    fn fraction(&self, num: &[Node], den: &[Node], here: &Cursor, style: Style) -> Piece {
        let size = self.size(style);
        let k = |pick: Pick| self.font.constant(pick) * size;
        let inner = style.part_of_fraction();
        let num = self.row(num, here, Slot::Num, inner);
        let den = self.row(den, here, Slot::Den, inner.cramp());
        let line = k(Constants::fraction_rule_thickness);
        let axis = self.axis(size);
        let [raise, num_gap, drop, den_gap] = if style.is_display() {
            [
                k(Constants::fraction_numerator_display_style_shift_up),
                k(Constants::fraction_num_display_style_gap_min),
                k(Constants::fraction_denominator_display_style_shift_down),
                k(Constants::fraction_denom_display_style_gap_min),
            ]
        } else {
            [
                k(Constants::fraction_numerator_shift_up),
                k(Constants::fraction_numerator_gap_min),
                k(Constants::fraction_denominator_shift_down),
                k(Constants::fraction_denominator_gap_min),
            ]
        };
        let raise = raise.max(axis + line / 2. + num_gap + num.down);
        let drop = drop.max(den.up + den_gap + line / 2. - axis);
        let (side, w) = (LINE_AROUND_FRACTION * size, num.w.max(den.w));
        let mut piece = Piece::default();
        let (num_x, den_x) = ((w - num.w) / 2., (w - den.w) / 2.);
        piece.add(num, side + num_x, -raise);
        piece.add(den, side + den_x, drop);
        piece.ink(Ink::Rule { w, h: line }, side, -axis - line / 2.);
        piece.w = w + 2. * side;
        piece
    }

    fn root(&self, body: &[Node], here: &Cursor, style: Style) -> Piece {
        let size = self.size(style);
        let k = |pick: Pick| self.font.constant(pick) * size;
        let body = self.row(body, here, Slot::Root, style.cramp());
        let line = k(Constants::radical_rule_thickness);
        let gap = if style.is_display() {
            k(Constants::radical_display_style_vertical_gap)
        } else {
            k(Constants::radical_vertical_gap)
        };
        let needed = body.up + body.down + gap + line;
        let Some(sign) = self.font.glyph('√') else {
            return body;
        };
        let parts = self.font.tall(sign, needed / size);
        let sign = self.stack(&parts, '√', sign, size);
        let extra = (sign.up + sign.down - needed).max(0.) / 2.;
        let top = body.up + gap + line + extra;
        let sign_x = sign.w;
        let sign_y = sign.up - top;
        let mut piece = Piece::default();
        let w = body.w;
        piece.add(sign, 0., sign_y);
        piece.ink(Ink::Rule { w, h: line }, sign_x, -top);
        piece.add(body, sign_x, 0.);
        piece.up = top + k(Constants::radical_extra_ascender);
        piece
    }

    fn stack(&self, parts: &[Part], letter: char, plain: u16, size: f32) -> Piece {
        let mut piece = Piece::default();
        if let [part] = parts {
            let letter = (part.glyph == plain).then_some(letter);
            return self.glyph_piece(part.glyph, letter, size);
        }
        for part in parts {
            let glyph = self.glyph_piece(part.glyph, None, size);
            let y = -part.from_bottom * size - glyph.down;
            piece.add(glyph, 0., y);
        }
        piece
    }

    fn bracket(&self, letter: char, body: &Piece, size: f32) -> Piece {
        let Some(plain) = self.font.glyph(letter) else {
            return Piece::default();
        };
        let axis = self.axis(size);
        let reach = (body.up - axis).max(body.down + axis);
        let parts = self.font.tall(plain, 2. * reach * BRACKET_COVERS / size);
        let sign = self.stack(&parts, letter, plain, size);
        if matches!(parts[..], [part] if part.glyph == plain) {
            return sign;
        }
        let mut piece = Piece::default();
        let y = (sign.up - sign.down) / 2. - axis;
        piece.add(sign, 0., y);
        piece
    }

    fn fence(&self, fence: &Fence, here: &Cursor, first: usize, style: Style) -> Atom {
        let size = self.size(style);
        let body = if fence.body.is_empty() && fence.close.is_none() {
            let mut open = Piece::default();
            let cursor = here.enter(here.at, Slot::Fence, 0);
            open.spots.push(Spot {
                cursor,
                x: 0.,
                y: 0.,
                size,
                row_up: 0.7 * size,
                row_down: 0.2 * size,
            });
            open
        } else {
            self.row(&fence.body, here, Slot::Fence, style)
        };
        let mut piece = Piece::default();
        if fence.hidden {
            piece = body;
        } else {
            let open = self.bracket(fence.open, &body, size);
            let close = fence.close.map(|c| self.bracket(c, &body, size));
            let x = open.w;
            piece.add(open, 0., 0.);
            let end = x + body.w;
            piece.add(body, x, 0.);
            if let Some(close) = close {
                piece.add(close, end, 0.);
            }
        }
        let (class, ends_as) = match fence.body[..] {
            _ if !fence.hidden => (Class::Open, Some(Class::Close)),
            [Node::Frac(..)] => (Class::Inner, None),
            _ => (Class::Ord, None),
        };
        Atom {
            piece,
            class,
            ends_as,
            ..self.nothing(first)
        }
    }

    fn code(&self, code: &str, style: Style) -> Piece {
        let size = self.size(style) * CODE_SCALE;
        let side = 0.4 * size;
        let w = self.ruler.code(code, size) + 2. * side;
        let (up, down) = (size, 0.4 * size);
        let mut piece = Piece {
            w: w + 0.3 * size,
            up,
            down,
            ..Piece::default()
        };
        let ink = Ink::Code {
            text: code.into(),
            size,
            w,
            up,
            down,
        };
        piece.ink(ink, 0.15 * size, 0.);
        piece
    }
}

fn is_digit(node: Option<&Cow<Node>>) -> bool {
    matches!(node.map(|n| &**n), Some(Node::Char(c)) if c.is_ascii_digit())
}

fn drawn_letter(c: char) -> char {
    let shift = |from: char, to: u32| char::from_u32(to + (c as u32 - from as u32)).unwrap_or(c);
    match c {
        'h' => 'ℎ',
        'a'..='z' => shift('a', 0x1D44E),
        'A'..='Z' => shift('A', 0x1D434),
        '-' => '−',
        '*' => '∗',
        '~' => '∼',
        c => c,
    }
}

fn settle_classes(atoms: &mut [Atom]) {
    for i in 0..atoms.len() {
        if atoms[i].class != Class::Bin {
            continue;
        }
        let before = i
            .checked_sub(1)
            .map(|b| atoms[b].ends_as.unwrap_or(atoms[b].class));
        let after = atoms.get(i + 1).map(|a| a.class);
        let is_sign = matches!(
            before,
            None | Some(Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct)
        );
        if is_sign || matches!(after, Some(Class::Rel | Class::Close | Class::Punct)) {
            atoms[i].class = Class::Ord;
        }
    }
}

fn space_between(left: Class, right: Class, level: u8) -> f32 {
    use Class::{Bin, Close, Inner, Op, Open, Ord, Punct, Rel};
    let (thin, medium, thick) = (3. / 18., 4. / 18., 5. / 18.);
    let is_script = level > 1;
    let space = match (left, right) {
        (Ord | Close, Op) | (Op, Ord | Op) => return thin,
        (Inner, Op) => return thin,
        (Rel, Rel) | (Open | Punct, Bin) | (Open, _) | (_, Close) => 0.,
        (Bin, _) | (_, Bin) => medium,
        (Rel, _) | (_, Rel) => thick,
        (Punct, _) | (Inner, Ord | Open | Punct | Inner) => thin,
        (Ord | Op | Close, Inner) => thin,
        _ => 0.,
    };
    if is_script { 0. } else { space }
}
