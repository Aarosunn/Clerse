use std::rc::Rc;

use crate::{
    AnyElement, App, AppContext as _, AvailableSpace, Bounds, Display, Element, ElementId, Entity,
    FlexDirection, GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Point,
    Style, Window,
    layer::{Fit, Laid, Used},
    point, px, relative, size,
};

/// An element as wide as what it is in and as tall as its content, laid out and painted once and
/// then only placed again, for as long as it `shows` the same. (`AnyView::cached` does that for a
/// view whose size is known without its content.) `draw` gets `shows` and nothing else, so the
/// element cannot go stale by something nobody compared.
///
/// It is drawn anew when `shows` differs, when something in it changes its look (a hover, a
/// scroll), and when the text style, the rem size, the scale, its width or its place between two
/// device pixels does. `within` is a width its own follows from: when that changes, the content is
/// laid out along with what is around it. While glyphs are zoomed nothing is kept.
///
/// It cannot hold a text field, which takes its keys only in frames that paint it: show that with
/// [`Kept::instead`].
///
/// `id` has to differ from that of its neighbours.
pub fn kept<S: PartialEq + 'static>(
    id: impl Into<ElementId>,
    within: Pixels,
    shows: S,
    draw: fn(&S, &mut Window, &mut App) -> AnyElement,
) -> Kept<S> {
    Kept {
        id: id.into(),
        within,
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
        self.on_height = Some(Box::new(f));
        self
    }
}

/// See [`kept`].
pub struct Kept<S> {
    id: ElementId,
    within: Pixels,
    what: Option<What<S>>,
    draw: fn(&S, &mut Window, &mut App) -> AnyElement,
    on_height: Option<Box<dyn Fn(Pixels)>>,
}

enum What<S> {
    Shows(S),
    Element(AnyElement),
}

/// What a [`Kept`] keeps from frame to frame, besides its layer.
struct KeptState<S> {
    /// Stands for the content where a view is told that it changed.
    view: Entity<()>,
    shows: Rc<S>,
    laid: Option<Laid>,
}

/// A [`Kept`] in the frame being drawn.
pub struct KeptLayout<S> {
    id: LayoutId,
    /// The content, if it is laid out in this frame, and what that used.
    element: Option<(AnyElement, Used)>,
    /// What its layer goes by; `None`: it is drawn as a part of what is around it.
    keep: Option<(Entity<()>, Rc<S>)>,
}

impl<S: PartialEq + 'static> IntoElement for Kept<S> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl<S: PartialEq + 'static> Element for Kept<S> {
    type RequestLayoutState = KeptLayout<S>;
    type PrepaintState = Option<AnyElement>;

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
        cx: &mut App,
    ) -> (LayoutId, KeptLayout<S>) {
        let shows = match self.what.take().expect("an element is laid out once") {
            What::Shows(shows) => shows,
            What::Element(mut element) => {
                let id = element.request_layout(window, cx);
                let layout = KeptLayout {
                    id,
                    element: Some((element, Used::default())),
                    keep: None,
                };
                return (id, layout);
            }
        };
        let keep = window.glyph_zoom() == 1. && !window.is_inspector_picking(cx);
        let within = self.within;
        let (view, shows, size) =
            window.with_element_state::<KeptState<S>, _>(id.unwrap(), |state, window| {
                let mut state = match state {
                    Some(mut state) => {
                        if *state.shows != shows {
                            state.shows = Rc::new(shows);
                            window.give_back_lines(&mut state.laid);
                        }
                        state
                    }
                    None => KeptState {
                        view: cx.new(|_| ()),
                        shows: Rc::new(shows),
                        laid: None,
                    },
                };
                // So that this window hears of its changes.
                state.view.read(cx);
                let view = state.view.entity_id();
                let size = (state.laid.as_ref())
                    .filter(|_| keep)
                    .and_then(|laid| window.size_of_laid(laid, view, within));
                if size.is_none() {
                    window.give_back_lines(&mut state.laid);
                }
                ((state.view.clone(), state.shows.clone(), size), state)
            });
        let (id, element) = match size {
            Some(size) => {
                let mut style = Style::default();
                style.size.width = relative(1.).into();
                style.size.height = size.height.into();
                style.flex_shrink = 0.;
                (window.request_layout(style, None, cx), None)
            }
            None => window.with_rendered_view(view.entity_id(), |window| {
                let lay_out = |window: &mut Window, cx: &mut App| {
                    let mut element = (self.draw)(&shows, window, cx);
                    (element.request_layout(window, cx), element)
                };
                // Only a layer has to know what its content used.
                let ((id, element), used) = if keep {
                    window.noting_use(cx, lay_out)
                } else {
                    (lay_out(window, cx), Used::default())
                };
                (id, Some((element, used)))
            }),
        };
        let layout = KeptLayout {
            id,
            element,
            keep: keep.then_some((view, shows)),
        };
        (id, layout)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut KeptLayout<S>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(told) = &self.on_height {
            told(window.exact_layout_size(layout.id).height);
        }
        let fresh = layout.element.take();
        let Some((view, shows)) = &layout.keep else {
            let (mut element, _) = fresh?;
            element.prepaint(window, cx);
            return Some(element);
        };
        let view = view.entity_id();
        window.set_view_id(view);
        window.with_rendered_view(view, |window| {
            let id = id.unwrap();
            let fit = Fit {
                fraction: window.layout_fraction(layout.id),
                size: window.exact_layout_size(layout.id),
                within: self.within,
            };
            let (fresh, used) = fresh.unzip();
            let mut fits = true;
            let element = window.prepaint_fitting(id, view, bounds, fit, used, cx, |at, window, cx| {
                match fresh {
                    Some(mut element) => {
                        window.with_element_offset(at - bounds.origin, |window| {
                            element.prepaint(window, cx)
                        });
                        element
                    }
                    None => {
                        let element = (self.draw)(shows, window, cx);
                        let (element, height) = prepaint_alone(element, at, fit, window, cx);
                        fits = (height - fit.size.height).abs() < px(0.01);
                        element
                    }
                }
            });
            if !fits {
                // A notify inside a draw is lost.
                cx.defer(move |cx| cx.notify(view));
            }
            let laid = fits.then(|| window.laid(id));
            window.with_element_state::<KeptState<S>, _>(id, |state, _| {
                let mut state = state.expect("it was laid out in this frame");
                state.laid = laid;
                ((), state)
            });
            element
        })
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        layout: &mut KeptLayout<S>,
        element: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        match &layout.keep {
            None => element.as_mut().unwrap().paint(window, cx),
            Some((view, _)) => window.with_rendered_view(view.entity_id(), |window| {
                window.paint_fitting(id.unwrap(), element.as_mut(), cx)
            }),
        }
    }
}

/// Lays `element` out as a tree of its own, as wide as `fit` says and rounded as at its place in
/// the whole tree, and prepaints it at `at`. Gives its height too.
fn prepaint_alone(
    mut element: AnyElement,
    at: Point<Pixels>,
    fit: Fit,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, Pixels) {
    let column = || Style {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        ..Style::default()
    };
    let id = element.request_layout(window, cx);
    let mut style = column();
    style.size.width = fit.size.width.into();
    let inner = window.request_layout(style, [id], cx);
    let mut style = column();
    style.padding.left = fit.fraction.x.into();
    style.padding.top = fit.fraction.y.into();
    let tree = window.request_layout(style, [inner], cx);
    let free = AvailableSpace::MaxContent;
    window.compute_layout(tree, size(free, free), cx);
    let height = window.exact_layout_size(id).height;
    window.with_absolute_element_offset(point(px(0.), px(0.)), |window| {
        let corner = window.layout_bounds(id).origin;
        window.with_absolute_element_offset(at - corner, |window| element.prepaint(window, cx));
    });
    (element, height)
}
