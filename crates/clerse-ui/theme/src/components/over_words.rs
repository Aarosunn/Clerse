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
        let top_left = point(self.layout.bounds().left(), clip.top());
        let (Ok(first_shown) | Err(first_shown)) = self.layout.index_for_position(top_left);
        let first = (self.places).partition_point(|place| place.end < first_shown);
        let starts_in_sight = |place: &Range<usize>| {
            let start = self.layout.position_for_index(place.start);
            start.is_some_and(|start| start.y < clip.bottom())
        };
        let shown = (self.places.iter().enumerate().skip(first))
            .take_while(|(_, place)| starts_in_sight(place));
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Context, InteractiveElement, IntoElement, ParentElement, Render, StyledText, TestAppContext,
    };

    const TEXT: &str = "one two\nthree four five six\nseven eight";
    const LINE: f32 = 20.;

    struct Cut {
        from: f32,
        to: f32,
    }

    impl Render for Cut {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let words = StyledText::new(TEXT);
            let starts = TEXT.split_inclusive([' ', '\n']).scan(0, |at, word| {
                let start = *at;
                *at += word.len();
                Some(start..start + word.trim_end().len())
            });
            let over = OverWords::new(words.layout().clone(), starts.collect(), |i, _, place| {
                place
                    .debug_selector(move || format!("word-{i}"))
                    .into_any_element()
            });
            let text = div()
                .absolute()
                .top(px(-self.from))
                .w(px(110.))
                .text_size(px(16.))
                .line_height(px(LINE))
                .child(words)
                .child(over);
            div()
                .absolute()
                .top(px(self.from))
                .w(px(110.))
                .h(px(self.to - self.from))
                .overflow_hidden()
                .child(text)
        }
    }

    #[gpui::test]
    fn each_word_in_sight_has_its_place_wherever_the_text_is_cut(cx: &mut TestAppContext) {
        let (cut, cx) = cx.add_window_view(|_, _| Cut { from: 0., to: 400. });
        let mut words_in = |from: f32, to: f32| {
            cx.update(|window, cx| {
                cut.update(cx, |cut, _| *cut = Cut { from, to });
                window.draw(cx).clear(cx);
            });
            [
                "word-0", "word-1", "word-2", "word-3", "word-4", "word-5", "word-6", "word-7",
            ]
            .map(|word| cx.debug_bounds(word))
        };
        let all = words_in(0., 400.).map(|word| word.expect("the whole text shows"));
        let end = f32::from(all[7].bottom());
        assert!(end > 3. * LINE, "a line is wrapped");
        let cuts: Vec<f32> = (0..)
            .map(|n| n as f32 * LINE / 2.)
            .take_while(|y| *y <= end)
            .collect();
        for &from in &cuts {
            for &to in cuts.iter().filter(|to| **to > from) {
                let shows = |word: Bounds<Pixels>| word.top() < px(to) && word.bottom() > px(from);
                let wanted = all.map(|word| shows(word).then_some(word));
                assert_eq!(words_in(from, to), wanted, "cut from {from} to {to}");
            }
        }
    }
}
