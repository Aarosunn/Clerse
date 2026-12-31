use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Style, Styled, TextAlign, TextLayout, Window, div, point,
    px, size,
};
use std::ops::Range;

type DrawPlace = Box<dyn Fn(usize, usize, Div) -> AnyElement>;

pub(super) struct OverWords {
    layout: TextLayout,
    places: Vec<Range<usize>>,
    draw: DrawPlace,
    drawn: Vec<AnyElement>,
}

impl OverWords {
    pub(super) fn new(
        layout: TextLayout,
        places: Vec<Range<usize>>,
        draw: impl Fn(usize, usize, Div) -> AnyElement + 'static,
    ) -> Self {
        OverWords {
            layout,
            places,
            draw: Box::new(draw),
            drawn: vec![],
        }
    }
}

pub(super) fn end_and_shift(
    layout: &TextLayout,
    align: TextAlign,
    y: Pixels,
) -> Option<(Pixels, Pixels)> {
    let (Ok(end) | Err(end)) = layout.index_for_position(point(Pixels::MAX, y));
    let end = layout.position_for_index(end)?.x;
    let free = layout.bounds().right() - end;
    let shift = match align {
        TextAlign::Left => px(0.),
        TextAlign::Center => free / 2.,
        TextAlign::Right => free,
    };
    Some((end, shift))
}

fn boxes(
    layout: &TextLayout,
    align: TextAlign,
    range: &Range<usize>,
    clip: Bounds<Pixels>,
) -> Vec<(usize, Bounds<Pixels>)> {
    let ends = (
        layout.position_for_index(range.start),
        layout.position_for_index(range.end),
    );
    let (Some(from), Some(to)) = ends else {
        return vec![];
    };
    let (line, whole) = (layout.line_height(), layout.bounds());
    let last = ((to.y - from.y) / line).round() as usize;
    let row = |i: usize| {
        let top = from.y + line * i as f32;
        let left = if i == 0 { from.x } else { whole.left() };
        let (end, shift) = end_and_shift(layout, align, top + line / 2.)?;
        let right = if i == last { to.x } else { end };
        let at = point(left + shift, top);
        (right > left).then(|| (i, Bounds::new(at, size(right - left, line))))
    };
    let rows_to = |y: Pixels| ((y - from.y) / line).max(0.);
    let shown =
        rows_to(clip.top()) as usize..(rows_to(clip.bottom()).ceil() as usize).min(last + 1);
    shown.filter_map(row).collect()
}

impl Element for OverWords {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let align = window.text_style().text_align;
        let clip = window.content_mask().bounds;
        let index_at = |x, y| {
            let (Ok(index) | Err(index)) = self.layout.index_for_position(point(x, y));
            index
        };
        let first_shown = index_at(self.layout.bounds().left(), clip.top());
        let last_shown = index_at(Pixels::MAX, clip.bottom());
        let first = (self.places).partition_point(|place| place.end < first_shown);
        let shown = (self.places.iter().enumerate().skip(first))
            .take_while(|(_, place)| place.start <= last_shown);
        for (i, place) in shown {
            for (row, at) in boxes(&self.layout, align, place, clip) {
                let sized = div().w(at.size.width).h(at.size.height);
                let mut el = (self.draw)(i, row, sized);
                let room = at.size.map(AvailableSpace::Definite);
                el.prepaint_as_root(at.origin, room, window, cx);
                self.drawn.push(el);
            }
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for el in &mut self.drawn {
            el.paint(window, cx);
        }
    }
}
