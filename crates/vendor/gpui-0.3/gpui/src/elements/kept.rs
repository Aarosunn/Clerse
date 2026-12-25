use std::rc::Rc;

use crate::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Window,
};

/// An element as wide as what it is in and as tall as its content. `draw` gets `shows` and nothing
/// else, so the element cannot go stale by something nobody compared.
///
/// Stand-in: it is laid out and painted in every frame that draws the view around it.
///
/// `id` has to differ from that of its neighbours.
pub fn kept<S: PartialEq + 'static>(
    id: impl Into<ElementId>,
    _within: Pixels,
    shows: S,
    draw: fn(&S, &mut Window, &mut App) -> AnyElement,
) -> Kept<S> {
    Kept {
        id: id.into(),
        what: Some(What::Shows(shows)),
        draw,
        on_height: None,
    }
}

impl<S> Kept<S> {
    /// Keep nothing for now and show `element`, which has its states where the kept content has
    /// them: nothing in it starts over when the content settles.
    pub fn instead(mut self, element: AnyElement) -> Self {
        self.what = Some(What::Element(element));
        self
    }

    /// Is told in each frame how tall the element is, before rounding to device pixels.
    pub fn on_height(mut self, f: impl Fn(Pixels) + 'static) -> Self {
        self.on_height = Some(Rc::new(f));
        self
    }
}

/// See [`kept`].
pub struct Kept<S> {
    id: ElementId,
    what: Option<What<S>>,
    draw: fn(&S, &mut Window, &mut App) -> AnyElement,
    on_height: Option<Rc<dyn Fn(Pixels)>>,
}

enum What<S> {
    Shows(S),
    Element(AnyElement),
}

impl<S: PartialEq + 'static> Element for Kept<S> {
    type RequestLayoutState = (LayoutId, AnyElement);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut element = match self.what.take().expect("an element is laid out once") {
            What::Shows(shows) => (self.draw)(&shows, window, cx),
            What::Element(element) => element,
        };
        let id = element.request_layout(window, cx);
        (id, (id, element))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (id, element): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(told) = &self.on_height {
            told(window.exact_layout_size(*id).height);
        }
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (_, element): &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
    }
}
