use std::cell::RefCell;
use std::rc::Rc;

use clerse_math::doc::Doc;
use clerse_math::flow::Sizes;
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, ParentElement, Pixels, SharedString, Style, Styled, Window, size,
};

use super::*;

type PageKept = Rc<RefCell<Option<(Pixels, TextLook, Rc<FormulaPage>)>>>;

#[derive(Clone)]
pub struct Read {
    text: SharedString,
    doc: Rc<Doc>,
    page: PageKept,
}

pub struct FormulaText {
    id: ElementId,
    text: SharedString,
}

impl FormulaText {
    pub fn of(id: impl Into<ElementId>, text: &str) -> Option<Self> {
        text.contains("\\(").then(|| Self {
            id: id.into(),
            text: text.to_owned().into(),
        })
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
    let drawn = FormulaText::of(id, &words.text).filter(|_| is_plain)?;
    let text = text(size, ink).line_height(gpui::relative(BUBBLE_LINE));
    Some(text.whitespace_normal().pr(u(3.)).child(drawn))
}

impl IntoElement for FormulaText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Read {
    fn new(text: SharedString) -> Self {
        Self {
            doc: Rc::new(Doc::load(&text)),
            text,
            page: PageKept::default(),
        }
    }

    fn page(
        &self,
        look: &TextLook,
        width: Pixels,
        window: &Window,
        cx: &mut App,
    ) -> Rc<FormulaPage> {
        if let Some((laid_out, of, page)) = &*self.page.borrow()
            && of == look
            && width <= *laid_out
            && (width == *laid_out || page.width() <= width)
        {
            return page.clone();
        }
        let sizes = Sizes::default();
        let page = FormulaPage::new(&self.doc, &sizes, look.clone(), width, window, cx);
        let page = Rc::new(page);
        *self.page.borrow_mut() = Some((width, look.clone(), page.clone()));
        page
    }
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
            let read = known.unwrap_or_else(|| Read::new(text.clone()));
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
                let page = measured.page(&of, most, window, cx);
                size(page.width().min(most), page.height())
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
        read.page(look, bounds.size.width, window, cx)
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
