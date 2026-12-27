use std::cell::RefCell;
use std::rc::Rc;

use clerse_math::doc::{Doc, Hold};
use clerse_math::flow::Sizes;
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, SharedString, Size, Style,
    Styled, Window, size,
};

use super::*;

const PAGES_KEPT: usize = 2;
const LEAST_READABLE: f32 = 8.;

struct Kept {
    laid_out: Pixels,
    look: TextLook,
    page: Rc<FormulaPage>,
}

impl Kept {
    fn fits(&self, look: &TextLook, width: Pixels, slack: Pixels) -> bool {
        let is_narrow = width <= self.laid_out + slack && self.page.width() <= width + slack;
        self.look == *look && (is_narrow || (width - self.laid_out).abs() <= slack)
    }
}

#[derive(Clone)]
pub struct Read {
    text: SharedString,
    is_readable: bool,
    doc: Rc<Doc>,
    kept: Rc<RefCell<Vec<Kept>>>,
}

pub struct FormulaText {
    id: ElementId,
    text: SharedString,
    is_readable: bool,
}

impl FormulaText {
    pub fn of(id: impl Into<ElementId>, text: &str) -> Option<Self> {
        text.contains("\\(").then(|| Self {
            id: id.into(),
            text: text.to_owned().into(),
            is_readable: false,
        })
    }

    /// A formula that would have to be too small for its room is shown as it was typed. Not in a
    /// text box, where the editor draws it small.
    pub fn readable(self) -> Self {
        Self {
            is_readable: true,
            ..self
        }
    }
}

pub fn words_with_formulas(
    id: impl Into<ElementId>,
    blocks: &Blocks,
    size: f32,
    ink: u32,
) -> Option<Div> {
    let Block::Paragraph(runs) = blocks.iter().next().filter(|_| blocks.len() == 1)? else {
        return None;
    };
    let [words] = &runs[..] else { return None };
    let is_plain = words.same_style(&Inline::default());
    let drawn = FormulaText::of(id, &words.text)
        .filter(|_| is_plain)?
        .readable();
    let text = text(size, ink).line_height(gpui::relative(BUBBLE_LINE));
    let words = text.whitespace_normal().pr(u(3.)).child(drawn);
    Some(words.debug_selector(|| "formulas".into()))
}

impl IntoElement for FormulaText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Read {
    fn new(text: SharedString, is_readable: bool) -> Self {
        Self {
            doc: Rc::new(Doc::load(&text)),
            text,
            is_readable,
            kept: Rc::default(),
        }
    }

    fn page(
        &self,
        look: &TextLook,
        width: Pixels,
        slack: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> Rc<FormulaPage> {
        let mut kept = self.kept.borrow_mut();
        if let Some(known) = kept.iter().find(|k| k.fits(look, width, slack)) {
            return known.page.clone();
        }
        let page = Rc::new(self.lay_out(look, width, window, cx));
        if kept.len() == PAGES_KEPT {
            kept.remove(0);
        }
        kept.push(Kept {
            laid_out: width,
            look: look.clone(),
            page: page.clone(),
        });
        page
    }

    fn measured(&self, look: &TextLook, box_size: Size<Pixels>) -> Option<Rc<FormulaPage>> {
        let is_it = |k: &&Kept| {
            let off = k.page.height() - box_size.height;
            off.abs() <= px(1.) && k.fits(look, box_size.width, px(1.))
        };
        let kept = self.kept.borrow();
        kept.iter().rev().find(is_it).map(|k| k.page.clone())
    }

    fn lay_out(
        &self,
        look: &TextLook,
        width: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> FormulaPage {
        let mut set = |doc: &Doc| {
            let sizes = Sizes::default();
            FormulaPage::new(doc, &sizes, look.clone(), width, window, cx)
        };
        let page = set(&self.doc);
        if !self.is_readable {
            return page;
        }
        let tiny = tiny_formulas(&self.doc, &page, look.px(LEAST_READABLE));
        if tiny.is_empty() {
            return page;
        }
        let mut doc = Doc::clone(&self.doc);
        for run in tiny.into_iter().rev() {
            doc.make_text(run, Hold::Free);
        }
        set(&doc)
    }
}

fn tiny_formulas(doc: &Doc, page: &FormulaPage, least: f32) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    for (_, spot) in page.page.spots.iter().filter(|(_, s)| s.size < least) {
        let at = spot.cursor.top_index();
        let is_known = out.last().is_some_and(|run| run.contains(&at));
        let is_math = (doc.cells.get(at)).is_some_and(|cell| cell.text_char().is_none());
        if is_math && !is_known {
            out.push(doc.run_of(at));
        }
    }
    out
}

fn whole(width: Pixels, window: &Window) -> Pixels {
    let pixel = u(1.).to_pixels(window.rem_size());
    pixel * (width / pixel).ceil()
}

impl Element for FormulaText {
    type RequestLayoutState = (TextLook, Read);
    type PrepaintState = Rc<FormulaPage>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, (TextLook, Read)) {
        let look = TextLook::now(window);
        let text = &self.text;
        let read = window.with_optional_element_state(id, |known: Option<Option<Read>>, _| {
            let known = known.flatten().filter(|read| read.text == *text);
            let read = known.unwrap_or_else(|| Read::new(text.clone(), self.is_readable));
            (read.clone(), Some(read))
        });
        let (of, measured) = (look.clone(), read.clone());
        let id =
            window.request_measured_layout(Style::default(), move |known, avail, window, cx| {
                let width = known.width.or(match avail.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let most = width.unwrap_or(Pixels::MAX);
                let page = measured.page(&of, most, px(0.), window, cx);
                size(whole(page.width(), window).min(most), page.height())
            });
        (id, (look, read))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (look, read): &mut (TextLook, Read),
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<FormulaPage> {
        let width = bounds.size.width;
        (read.measured(look, bounds.size))
            .unwrap_or_else(|| read.page(look, width, px(1.), window, cx))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (TextLook, Read),
        page: &mut Rc<FormulaPage>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ink = window.text_style().color;
        page.paint(bounds.origin, ink, window, cx);
    }
}
