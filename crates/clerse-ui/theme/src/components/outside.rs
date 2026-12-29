use std::{cell::Cell, rc::Rc};

use super::*;
use crate::shapes::Bulge;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reach {
    pub out: f32,
    pub height: f32,
}

pub type Reached = Rc<Cell<Reach>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hang {
    Down(f32),
    Up { top: f32, bottom: f32 },
    Around(f32),
}

#[derive(Clone, Debug)]
pub struct Outside {
    pub edge: f32,
    pub hang: Hang,
    pub reach: Reached,
}

impl Outside {
    pub fn seen_from(mut self, (x, y): (f32, f32)) -> Self {
        self.edge -= x;
        self.hang = match self.hang {
            Hang::Down(at) => Hang::Down(at - y),
            Hang::Up { top, bottom } => Hang::Up {
                top: top - y,
                bottom: bottom - y,
            },
            Hang::Around(at) => Hang::Around(at - y),
        };
        self
    }

    pub fn bulge(&self) -> Bulge {
        let Reach { out, height } = self.reach.get();
        let (top, radius) = match self.hang {
            Hang::Down(top) => (top, LEFT_POPUP_RADIUS + OUTLINE_PAD),
            Hang::Up { top, bottom } => {
                let top = (bottom - height).max(top);
                (top, LEFT_POPUP_RADIUS + OUTLINE_PAD)
            }
            Hang::Around(middle) => (middle - height / 2., OUTLINE_FAN_RADIUS),
        };
        Bulge {
            top: top - OUTLINE_PAD,
            bottom: top + height + OUTLINE_PAD,
            out: out + OUTLINE_PAD - self.edge,
            radius,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outside(hang: Hang) -> Outside {
        Outside {
            edge: 114.,
            hang,
            reach: Rc::new(Cell::new(Reach {
                out: 296.,
                height: 100.,
            })),
        }
    }

    #[test]
    fn the_line_keeps_14_px_clear_on_every_side() {
        let of = |hang| {
            let b = outside(hang).seen_from((100., 50.)).bulge();
            (b.top, b.bottom, b.out, b.radius)
        };
        assert_eq!(of(Hang::Down(150.)), (86., 214., 296., 32.));
        let up = |top, bottom| Hang::Up { top, bottom };
        assert_eq!(of(up(60., 250.)), (86., 214., 296., 32.));
        assert_eq!(of(up(180., 250.)), (116., 244., 296., 32.), "too tall");
        assert_eq!(of(Hang::Around(200.)), (86., 214., 296., 70.));
    }
}
