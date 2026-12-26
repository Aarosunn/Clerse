use std::cell::RefCell;
use std::rc::Rc;

use clerse_math::doc::Doc;
use clerse_math::flow::Sizes;
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Style, Window, size,
};

use super::{FormulaPage, TextLook};

type Kept = Rc<RefCell<Option<(Pixels, Rc<FormulaPage>)>>>;

pub struct FormulaText {
    doc: Rc<Doc>,
}

impl FormulaText {
    pub fn new(doc: Rc<Doc>) -> Self {
        Self { doc }
    }

    pub fn of(text: &str) -> Option<Self> {
        if !text.contains("\\(") {
            return None;
        }
        let doc = Doc::load(text);
        doc.has_math().then(|| Self::new(Rc::new(doc)))
    }
}

impl IntoElement for FormulaText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

fn page(
    doc: &Doc,
    look: &TextLook,
    width: Pixels,
    kept: &Kept,
    window: &Window,
    cx: &mut App,
) -> Rc<FormulaPage> {
    if let Some((of, page)) = &*kept.borrow()
        && *of == width
    {
        return page.clone();
    }
    let page = FormulaPage::new(doc, &Sizes::default(), look.clone(), width, window, cx);
    let page = Rc::new(page);
    *kept.borrow_mut() = Some((width, page.clone()));
    page
}

impl Element for FormulaText {
    type RequestLayoutState = (TextLook, Kept);
    type PrepaintState = Rc<FormulaPage>;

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
        _: &mut App,
    ) -> (LayoutId, (TextLook, Kept)) {
        let (look, kept) = (TextLook::now(window), Kept::default());
        let (doc, of, pages) = (self.doc.clone(), look.clone(), kept.clone());
        let id =
            window.request_measured_layout(Style::default(), move |known, avail, window, cx| {
                let width = known.width.or(match avail.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let page = page(&doc, &of, width.unwrap_or(Pixels::MAX), &pages, window, cx);
                size(width.unwrap_or(page.width()), page.height())
            });
        (id, (look, kept))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (look, kept): &mut (TextLook, Kept),
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<FormulaPage> {
        page(&self.doc, look, bounds.size.width, kept, window, cx)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (TextLook, Kept),
        page: &mut Rc<FormulaPage>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ink = window.text_style().color;
        page.paint(bounds.origin, ink, window, cx);
    }
}
