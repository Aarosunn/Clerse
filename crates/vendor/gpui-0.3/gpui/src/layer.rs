use crate::{Bounds, EntityId, Pixels, Point, Window};

/// Where a view that was drawn once stands now: what was at `p` is at `p * scale + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// How far the point (0, 0) of the window at that time has moved.
    pub offset: Point<Pixels>,
    /// How many times as large it is.
    pub scale: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Point::default().into()
    }
}

impl From<Point<Pixels>> for Placement {
    fn from(offset: Point<Pixels>) -> Self {
        Placement { offset, scale: 1. }
    }
}

impl Placement {
    /// Where `p` is now.
    pub fn point(&self, p: Point<Pixels>) -> Point<Pixels> {
        p.map(|v| v * self.scale) + self.offset
    }

    /// Where `bounds` are now.
    pub fn bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds {
            origin: self.point(bounds.origin),
            size: bounds.size.map(|v| v * self.scale),
        }
    }
}

impl Window {
    /// Where `view` stands from where it was last rendered. Stand-in: a cached view is rendered
    /// again whenever it moves, so it always stands where it was rendered.
    pub fn cached_view_place(&self, _view: EntityId) -> Placement {
        Placement::default()
    }
}
