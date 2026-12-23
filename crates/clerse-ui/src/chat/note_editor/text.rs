//! The text of a [`NoteEditor`] as drawn: shaped lines, the caret and the selection.

use super::*;

/// Shapes the text for the width it is given, paints selection, text and caret, and registers
/// the input handler for the frame.
pub(super) struct NoteText(pub(super) Entity<NoteEditor>);

impl IntoElement for NoteText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// What `NoteText` carries from request_layout to paint.
pub(super) struct Shaping {
    font: gpui::Font,
    font_size: Pixels,
    line_height: Pixels,
}

fn shape(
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
        .map(|lines| lines.into_vec())
        .unwrap_or_default()
}

impl Element for NoteText {
    type RequestLayoutState = Shaping;
    type PrepaintState = Layout;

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
        // The height depends on how the text wraps at the width the layout gives it.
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
    ) -> Layout {
        let (text, placeholder) = shown(self.0.read(cx));
        let hint = if self
            .0
            .read(cx)
            .field
            .is_some_and(|f| f.enter == Enter::Send)
        {
            TEXT_PLACEHOLDER
        } else {
            NOTE_PLACEHOLDER
        };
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
        Layout {
            origin: bounds.origin,
            line_height: sh.line_height,
            lines,
            placeholder,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Shaping,
        layout: &mut Layout,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, sel, marked, cursor, caret, scroll, scroll_to_caret) = {
            let e = self.0.read(cx);
            (
                e.focus.clone(),
                e.buf.selection(),
                e.buf.marked(),
                e.buf.cursor(),
                e.field.map_or(TEXT, |f| f.caret),
                e.scroll.clone(),
                e.scroll_to_caret,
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
        let mut top = px(0.);
        for (_, line) in &layout.lines {
            let origin = bounds.origin + point(px(0.), top);
            line.paint(origin, lh, TextAlign::Left, Some(bounds), window, cx)
                .ok();
            top += line.size(lh).height;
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
        let mut moved_scroll = false;
        if focus.is_focused(window) {
            let k = f32::from(window.rem_size()) / 16.;
            let p = layout.point_of(cursor);
            window.paint_quad(fill(Bounds::new(p, size(px(1.5 * k), lh)), color(caret)));
            if scroll_to_caret && let Some(scroll) = &scroll {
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
        let drawn = std::mem::replace(
            layout,
            Layout {
                origin: bounds.origin,
                line_height: lh,
                lines: Vec::new(),
                placeholder: false,
            },
        );
        let view = window.current_view();
        self.0.update(cx, |e, _| {
            e.view = Some(view);
            // A field that scrolls itself is only where its box shows (a press below the box, on
            // its bar, is not in the field). A page is all of what it scrolls in.
            e.bounds = match (&e.scroll, e.field.map(|f| f.max_h)) {
                (Some(s), None) if s.bounds().size.height > px(0.) => s.bounds(),
                (Some(s), Some(Some(_))) if s.bounds().size.height > px(0.) => {
                    bounds.intersect(&s.bounds())
                }
                _ => bounds,
            };
            e.scroll_to_caret = false;
            e.layout = Some(drawn);
        });
        if moved_scroll {
            // The scroll container read its offset before this paint: the new one shows on the
            // next frame. Asking for one mid-paint is ignored, so ask once this one is done.
            let editor = self.0.clone();
            window.defer(cx, move |_, cx| editor.update(cx, |_, cx| cx.notify()));
        }
    }
}

/// Number of visual rows spanned from `a.y` to `b.y` inclusive, rounded to an integer so
/// repeated `f32` additions (`22.4` px) never drift past or skip the last row.
pub(super) fn selection_rows(a: Point<Pixels>, b: Point<Pixels>, lh: Pixels) -> usize {
    if f32::from(lh) <= 0. {
        return 0;
    }
    ((f32::from(b.y - a.y) / f32::from(lh)).round().max(0.) as usize) + 1
}

/// The text to draw (the hint while empty) and whether it is the hint.
fn shown(e: &NoteEditor) -> (SharedString, bool) {
    if e.buf.text().is_empty() {
        (e.placeholder.clone(), true)
    } else {
        (e.buf.text().to_string().into(), false)
    }
}
