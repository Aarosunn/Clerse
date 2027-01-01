use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cover {
    pub rows: std::ops::Range<usize>,
    pub to: f32,
}

impl ThreadWindow {
    pub(super) fn covers(&self, cover: Cover) {
        self.covered.borrow_mut().push(cover);
    }

    pub(super) fn covered_before(&self) -> f32 {
        let was = self.covered.take();
        was.iter().map(|c| c.to).fold(0., f32::max)
    }

    pub(crate) fn in_sight(&self, row: RowId) -> Bounds<Pixels> {
        let list = self.scroll.bounds();
        let covered = self.covered.borrow();
        let i = self.rows.ids().iter().position(|k| *k == row);
        let over = covered
            .iter()
            .filter(|c| i.is_some_and(|i| c.rows.contains(&i)));
        let to = over.map(|c| px(c.to)).fold(px(0.), Pixels::max);
        let to = to.min(list.size.height);
        Bounds {
            origin: list.origin + point(px(0.), to),
            size: gpui::size(list.size.width, list.size.height - to),
        }
    }

    pub(super) fn kept_clear(&self, i: usize, top: f32) -> f32 {
        self.room_for_head(i).max(top)
    }
}
