use refineable::Refineable as _;
use std::rc::Rc;

use crate::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, Pixels,
    Style, StyleRefinement, Styled, Window,
};

/// An element that only paints, and does so in every frame, also in frames that keep the cached
/// view it is in: an animation then costs what it draws, not a render of the view around it.
///
/// `paint` works out from the time what to draw, and calls [`Window::request_animation_frame`]
/// for as long as it moves. It paints within the element's bounds, where the element stands among
/// its neighbours. The rem size and text style are not those of the element while it runs.
///
/// A frame that only live elements asked for runs them and nothing else: no view is rendered.
/// `paint` must not add listeners or use element states, which belong to a render.
pub fn live(paint: impl 'static + Fn(Bounds<Pixels>, &mut Window, &mut App)) -> Live {
    Live {
        paint: Rc::new(paint),
        style: StyleRefinement::default(),
    }
}

/// See [`live`].
pub struct Live {
    paint: Rc<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>,
    style: StyleRefinement,
}

impl IntoElement for Live {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Live {
    type RequestLayoutState = Style;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (crate::LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        let layout_id = window.request_layout(style.clone(), [], cx);
        (layout_id, style)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Style,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        style: &mut Style,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        style.paint(bounds, window, cx, |window, _| {
            window.paint_live(bounds, self.paint.clone())
        });
    }
}

impl Styled for Live {
    fn style(&mut self) -> &mut crate::StyleRefinement {
        &mut self.style
    }
}
