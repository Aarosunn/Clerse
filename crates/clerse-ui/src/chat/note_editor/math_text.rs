use super::text::{Shaping, follow_caret, hint_color, shape};
use super::*;

pub(super) struct MathText(pub(super) Entity<NoteEditor>);

pub(super) enum Drawn {
    Hint(Vec<gpui::WrappedLine>),
    Page(Rc<ui::FormulaPage>),
}

impl IntoElement for MathText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

fn drawn(
    editor: &Entity<NoteEditor>,
    look: &ui::TextLook,
    width: Pixels,
    window: &Window,
    cx: &mut App,
) -> Drawn {
    editor.update(cx, |e, cx| {
        let hint = e.placeholder.clone();
        let ink = color(hint_color(e.field));
        match &mut e.math {
            Some(field) if !field.text().is_empty() => {
                Drawn::Page(field.page(look.clone(), width, window, cx))
            }
            _ => Drawn::Hint(shape(&hint, &Shaping::of(look), ink, Some(width), window)),
        }
    })
}

impl Drawn {
    fn height(&self, look: &ui::TextLook) -> Pixels {
        match self {
            Drawn::Page(page) => page.height(),
            Drawn::Hint(lines) => {
                let rows = lines.iter().map(|l| l.wrap_boundaries().len() + 1);
                look.line * rows.sum::<usize>().max(1)
            }
        }
    }
}

impl Element for MathText {
    type RequestLayoutState = ui::TextLook;
    type PrepaintState = Drawn;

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
        _: &mut App,
    ) -> (LayoutId, ui::TextLook) {
        let look = ui::TextLook::now(window);
        let (editor, of) = (self.0.clone(), look.clone());
        let id =
            window.request_measured_layout(Style::default(), move |known, avail, window, cx| {
                let width = known.width.or(match avail.width {
                    gpui::AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let all = drawn(&editor, &of, width.unwrap_or(Pixels::MAX), window, cx);
                size(width.unwrap_or_default(), all.height(&of))
            });
        (id, look)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        look: &mut ui::TextLook,
        window: &mut Window,
        cx: &mut App,
    ) -> Drawn {
        let all = drawn(&self.0, look, bounds.size.width, window, cx);
        self.0.update(cx, |e, _| {
            if let Some(field) = &mut e.math {
                field.origin = bounds.origin;
            }
        });
        all
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        look: &mut ui::TextLook,
        all: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let caret = match all {
            Drawn::Hint(lines) => {
                let mut at = bounds.origin;
                for line in lines {
                    if let Err(e) =
                        line.paint(at, look.line, TextAlign::Left, Some(bounds), window, cx)
                    {
                        eprintln!("clerse-ui: the words of an empty box were not drawn: {e}");
                    }
                    at.y += line.size(look.line).height;
                }
                Some(bounds.origin)
            }
            Drawn::Page(page) => {
                self.under(page, bounds, window, cx);
                page.paint(bounds.origin, color(TEXT), window, cx);
                None
            }
        };
        let caret = match caret {
            Some(at) => Some(Bounds::new(at, size(px(0.), look.line))),
            None => (self.0.read(cx).math.as_ref()).and_then(|m| m.caret_bounds()),
        };
        follow_caret(&self.0, bounds, caret, window, cx);
    }
}

impl MathText {
    fn under(&self, page: &ui::FormulaPage, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let Some(field) = &self.0.read(cx).math else {
            return;
        };
        if let Some((path, range)) = field.editor.selection() {
            let mut areas = page.page.areas(&path, &range);
            if path.is_empty() {
                let last = areas.len().saturating_sub(1);
                for (row, area) in areas.iter_mut().enumerate() {
                    let left = if row == 0 { area.x } else { 0. };
                    let right = match row == last {
                        true => area.x + area.w,
                        false => f32::from(bounds.size.width),
                    };
                    (area.x, area.w) = (left, (right - left).max(0.));
                }
            }
            page.boxes(&areas, bounds.origin, color_a(TITLE_SELECTION_A), window);
        }
        if let Some((path, marked)) = field.editor.marked() {
            let mut areas = page.page.areas(&path, &marked);
            let thin = f32::from(window.rem_size()) / 16.;
            for area in &mut areas {
                (area.y, area.h) = (area.y + area.h - thin, thin);
            }
            page.boxes(&areas, bounds.origin, color(TEXT), window);
        }
        for unsure in field.unsure() {
            page.dots(unsure, bounds.origin, window);
        }
    }
}
