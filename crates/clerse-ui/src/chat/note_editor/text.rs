use super::*;

pub(super) struct NoteText(pub(super) Entity<NoteEditor>);

pub(super) struct Shaping {
    font: gpui::Font,
    font_size: Pixels,
    line_height: Pixels,
}

impl Shaping {
    pub(super) fn of(look: &ui::TextLook) -> Self {
        Self {
            font: look.font.clone(),
            font_size: look.size,
            line_height: look.line,
        }
    }
}

pub(super) fn hint_color(field: Option<Field>) -> u32 {
    match field.is_some_and(|f| f.enter == Enter::Send) {
        true => TEXT_PLACEHOLDER,
        false => NOTE_PLACEHOLDER,
    }
}

pub(super) fn shape(
    text: &SharedString,
    sh: &Shaping,
    c: gpui::Hsla,
    wrap: Option<Pixels>,
    window: &Window,
) -> Vec<gpui::WrappedLine> {
    let run = TextRun {
        len: text.len(),
        font: sh.font.clone(),
        color: c,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_text(text.clone(), sh.font_size, &[run], wrap, None)
        .unwrap_or_default()
        .into_vec()
}

impl Element for NoteText {
    type RequestLayoutState = Shaping;
    type PrepaintState = Rc<Layout>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Shaping) {
        let style = window.text_style();
        let sh = Shaping {
            font: style.font(),
            font_size: style.font_size.to_pixels(window.rem_size()),
            line_height: window.line_height(),
        };
        let (text, _) = shown(self.0.read(cx));
        let measure = Shaping {
            font: sh.font.clone(),
            ..sh
        };
        let id =
            window.request_measured_layout(Style::default(), move |known, avail, window, _| {
                let width = known.width.or(match avail.width {
                    gpui::AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let rows: usize = shape(&text, &measure, color(TEXT), width, window)
                    .iter()
                    .map(|l| l.wrap_boundaries().len() + 1)
                    .sum();
                size(width.unwrap_or_default(), measure.line_height * rows.max(1))
            });
        (id, sh)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        sh: &mut Shaping,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<Layout> {
        let (text, placeholder) = shown(self.0.read(cx));
        let hint = hint_color(self.0.read(cx).field);
        let c = color(if placeholder { hint } else { TEXT });
        let shaped = shape(&text, sh, c, Some(bounds.size.width), window);
        let mut start = 0;
        let lines = shaped
            .into_iter()
            .map(|l| {
                let s = start;
                start += l.len() + 1;
                (s, l)
            })
            .collect();
        let layout = Rc::new(Layout {
            origin: bounds.origin,
            line_height: sh.line_height,
            lines,
            placeholder,
        });
        (self.0).update(cx, |e, _| e.layout = Some(layout.clone()));
        layout
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Shaping,
        layout: &mut Rc<Layout>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, sel, marked, cursor) = {
            let e = self.0.read(cx);
            (
                e.focus.clone(),
                e.buf.selection(),
                e.buf.marked(),
                e.buf.cursor(),
            )
        };
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let lh = layout.line_height;
        if !sel.is_empty() && !layout.placeholder {
            let (a, b) = (layout.point_of(sel.start), layout.point_of(sel.end));
            let rows = selection_rows(a, b, lh);
            for row in 0..rows {
                let y = a.y + lh * row as f32;
                let x0 = if row == 0 { a.x } else { bounds.left() };
                let x1 = if row + 1 == rows { b.x } else { bounds.right() };
                window.paint_quad(fill(
                    Bounds::new(point(x0, y), size((x1 - x0).max(px(0.)), lh)),
                    color_a(TITLE_SELECTION_A),
                ));
            }
        }
        let in_sight = window.content_mask().bounds;
        let mut top = px(0.);
        for (_, line) in &layout.lines {
            let origin = bounds.origin + point(px(0.), top);
            let height = line.size(lh).height;
            if origin.y < in_sight.bottom() && origin.y + height > in_sight.top() {
                line.paint(origin, lh, TextAlign::Left, Some(bounds), window, cx)
                    .ok();
            }
            top += height;
        }
        if let Some(m) = marked
            && !m.is_empty()
            && !layout.placeholder
        {
            let (a, b) = (layout.point_of(m.start), layout.point_of(m.end));
            let rows = selection_rows(a, b, lh);
            let k = f32::from(window.rem_size()) / 16.;
            let under_h = px(1. * k);
            for row in 0..rows {
                let y = a.y + lh * row as f32 + lh - under_h;
                let x0 = if row == 0 { a.x } else { bounds.left() };
                let x1 = if row + 1 == rows { b.x } else { bounds.right() };
                window.paint_quad(fill(
                    Bounds::new(point(x0, y), size((x1 - x0).max(px(0.)), under_h)),
                    color(TEXT),
                ));
            }
        }
        let caret = Bounds::new(layout.point_of(cursor), size(px(0.), lh));
        follow_caret(&self.0, bounds, Some(caret), window, cx);
    }
}

pub(super) fn follow_caret(
    editor: &Entity<NoteEditor>,
    bounds: Bounds<Pixels>,
    caret: Option<Bounds<Pixels>>,
    window: &mut Window,
    cx: &mut App,
) {
    let (focus, ink, scroll, scroll_to_caret) = {
        let e = editor.read(cx);
        (
            e.focus.clone(),
            e.field.map_or(TEXT, |f| f.caret),
            e.scroll.clone(),
            e.scroll_to_caret,
        )
    };
    let in_sight = !window.content_mask().bounds.is_empty();
    let mut moved_scroll = false;
    if let Some(caret) = caret.filter(|_| focus.is_focused(window)) {
        let k = f32::from(window.rem_size()) / 16.;
        let (p, lh) = (caret.origin, caret.size.height);
        window.paint_quad(fill(Bounds::new(p, size(px(1.5 * k), lh)), color(ink)));
        if scroll_to_caret
            && in_sight
            && let Some(scroll) = &scroll
        {
            let vp = scroll.bounds();
            if vp.size.height > px(0.) {
                let mut off = scroll.offset();
                if p.y < vp.top() {
                    off.y = (off.y + (vp.top() - p.y)).min(px(0.));
                    scroll.set_offset(off);
                    moved_scroll = true;
                } else if p.y + lh > vp.bottom() {
                    off.y -= (p.y + lh) - vp.bottom();
                    scroll.set_offset(off);
                    moved_scroll = true;
                }
            }
        }
    }
    let view = window.current_view();
    editor.update(cx, |e, _| {
        e.view = Some(view);
        e.bounds = match (&e.scroll, e.field.map(|f| f.max_h)) {
            (Some(s), None) if s.bounds().size.height > px(0.) => s.bounds(),
            (Some(s), Some(Some(_))) if s.bounds().size.height > px(0.) => {
                bounds.intersect(&s.bounds())
            }
            _ => bounds,
        };
        e.scroll_to_caret &= !in_sight;
    });
    if moved_scroll {
        // The scroll container read its offset before this paint. A notify inside a draw
        // reaches no observer (gpui `invalidate_view`), so ask for the next frame once this one
        // is done.
        let editor = editor.clone();
        window.defer(cx, move |_, cx| editor.update(cx, |_, cx| cx.notify()));
    }
}

pub(super) fn selection_rows(a: Point<Pixels>, b: Point<Pixels>, lh: Pixels) -> usize {
    if f32::from(lh) <= 0. {
        return 0;
    }
    ((f32::from(b.y - a.y) / f32::from(lh)).round().max(0.) as usize) + 1
}

fn shown(e: &NoteEditor) -> (SharedString, bool) {
    if e.buf.text().is_empty() {
        (e.placeholder.clone(), true)
    } else {
        (e.buf.text().to_string().into(), false)
    }
}
