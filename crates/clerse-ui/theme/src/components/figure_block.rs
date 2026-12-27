use gpui::AnyElement;
use std::rc::Rc;

pub struct FigureBlock<'a> {
    pub path: &'a str,
    pub source: &'a str,
    pub ended: bool,
    pub size: f32,
    pub code: AnyElement,
}

pub type DrawFigure = Rc<dyn Fn(FigureBlock) -> AnyElement>;

pub fn is_figure(lang: Option<&str>) -> bool {
    matches!(lang, Some("ui" | "genui"))
}

pub(super) fn same_figures(a: Option<&DrawFigure>, b: Option<&DrawFigure>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}
