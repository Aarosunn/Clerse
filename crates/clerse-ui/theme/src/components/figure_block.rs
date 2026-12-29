use super::{AgentLook, Block, SourceSlot};
use gpui::AnyElement;
use std::rc::Rc;

pub struct FigureBlock<'a> {
    pub path: &'a str,
    pub source: &'a str,
    pub ended: bool,
    pub size: f32,
    pub agent: AgentLook,
    pub code: AnyElement,
    pub slot: Option<SourceSlot>,
}

pub type DrawFigure = Rc<dyn Fn(FigureBlock) -> AnyElement>;

pub fn is_figure(lang: Option<&str>) -> bool {
    matches!(lang, Some("ui" | "genui"))
}

pub fn figures_in<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<(String, &'a str)> {
    let mut found = vec![];
    find(&mut blocks.into_iter(), &mut vec![], &mut found);
    found
}

fn find<'a>(
    blocks: &mut dyn Iterator<Item = &'a Block>,
    at: &mut Vec<usize>,
    found: &mut Vec<(String, &'a str)>,
) {
    for (i, b) in blocks.enumerate() {
        at.push(i);
        match b {
            Block::CodeBlock { lang, text } if is_figure(lang.as_deref()) => {
                let path: Vec<String> = at.iter().map(usize::to_string).collect();
                found.push((path.join("."), text));
            }
            Block::Quote(inner) => find(&mut inner.iter(), at, found),
            Block::List { items, .. } => {
                for (k, item) in items.iter().enumerate() {
                    at.push(k);
                    find(&mut item.blocks.iter(), at, found);
                    at.pop();
                }
            }
            _ => {}
        }
        at.pop();
    }
}

pub(super) fn same_figures(a: Option<&DrawFigure>, b: Option<&DrawFigure>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}
