//! taffy, our copy (`crates/vendor/taffy/CLERSE.md`): what an item holds is laid out only for a size that is used.

use gpui::prelude::*;
use gpui::{
    App, AvailableSpace, Bounds, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Size, Style, TestAppContext, Window, div, px, size,
};
use std::{cell::RefCell, rc::Rc};

type Widths = Rc<RefCell<Vec<Option<Pixels>>>>;

/// Notes the width it is given each time the layout measures it; `None`: it is asked for its own.
struct Measured(Widths);

impl IntoElement for Measured {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Measured {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let widths = self.0.clone();
        let measure = move |_, room: Size<AvailableSpace>, _: &mut Window, _: &mut App| {
            let width = match room.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            };
            widths.borrow_mut().push(width);
            size(width.unwrap_or(px(400.)), px(20.))
        };
        let layout = window.request_measured_layout(Style::default(), measure);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// A row with an item 120 wide, over an item that is as wide as the 300 of the window.
struct Column(Widths);

impl Render for Column {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let measured = || Measured(self.0.clone());
        let item = div().w(px(120.)).min_w_0().child(measured());
        let row = div().flex().items_start().child(item);
        let stretched = div().flex_1().min_h_0().child(measured());
        (div().w(px(300.)).h(px(200.)).flex().flex_col()).children([row, stretched])
    }
}

#[gpui::test]
fn an_item_with_a_minimum_and_a_stretched_one_are_not_asked_for_their_own_width(
    cx: &mut TestAppContext,
) {
    let widths = Widths::default();
    cx.add_window_view(|_, _| Column(widths.clone()));
    let widths = widths.take();
    assert!(widths.contains(&Some(px(120.))) && widths.contains(&Some(px(300.))));
    assert!(!widths.contains(&None), "{widths:?}");
}
