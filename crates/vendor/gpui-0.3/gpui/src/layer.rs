//! Layers: a cached view is laid out, shaped and painted once, and from then on only moved.
//!
//! **Why.** A pan or a window drag changes nothing inside the windows of a canvas, yet a cached
//! view used to be keyed on its position, so every visible one was rendered again in each frame:
//! about 35% of a pan was layout of windows that had not changed.
//!
//! **Compared.**
//! - The old cache (index ranges of the last frame, copied into the next). It misses on any move;
//!   with an offset it would hit, but still copies each listener, hitbox, element state key and
//!   scene operation of each window per frame, and orders each primitive again.
//! - Keeping only the layout (taffy nodes and text measures). Saves the layout third of the cost;
//!   the elements, their listeners and their paint are still made again in every frame.
//! - A texture per window. A pan costs one quad, but 200 windows at 2x are over a gigabyte of
//!   GPU memory, each streamed word redraws a texture, and a zoom shows blurred text.
//! - **Layers (this file).** The view owns what it painted, as a finished [`Frame`] that the frame
//!   around it only refers to: "this layer, moved by so much, cut to this clip, this opaque".
//!
//! **How.** [`Window::prepaint_cached_view`] swaps an empty frame in for `next_frame`, so the view's
//! elements fill their own hitboxes, listeners, cursors and scene, without the clip and opacity of
//! what is around them. The frame around it gets one [`PlacedLayer`]. While the view is not
//! notified and its size, text style and scale stay the same, later frames only place the layer
//! again. Hit tests, listeners and cursors walk through the placed layers; the scene copies a
//! layer's sorted primitives to where they now are (`scene/layers.rs`).
//!
//! **Sharp text.** Except in a zoom, a layer is rendered with its origin on a device pixel and stands
//! on one, so it only ever moves by whole device pixels and every glyph stays the one rasterized for it.
//!
//! **Zoom.** While a zoom moves ([`Window::with_glyph_zoom`]) everything in a view keeps its
//! proportions, so its layer is placed at another scale instead of rendered ([`CachedView::scale_at`]):
//! boxes, lines and the glyph pictures it has are drawn larger or smaller. It is rendered when it
//! needs glyph pictures of another size, when the zoom has gone some way ([`SCALES`]), when it is
//! notified, when the zoom begins, and when it rests, which puts everything on whole pixels again.
//! Until then nothing is rounded in the layout (`Window::between_pixels`): rounded, each text would
//! be off by its own part of a pixel, and by another one after each render, which shows as shaking.
//! Only the edges of boxes go to whole pixels, where they are drawn ([`ScenePlace::snaps`]); a line
//! of 1 px keeps its width.
//!
//! **Positions.** Closures in a view keep the bounds they saw when it was rendered. A listener in a
//! layer that has moved since is therefore called with the event (and `Window::mouse_position`)
//! put back to where that was. A press, a release or a drop first renders the view under the pointer
//! where it now is, so what it does with a position is right on the canvas too. A wheel does so if
//! the view is at another scale: how far it can scroll is in px of what was rendered. Motion stands
//! still in that draw ([`crate::motion_held`]): the event hits what was under the pointer. The same
//! happens once nothing has moved for [`REST`]; then hover is worked out again, as in a browser
//! after scrolling.
//!
//! **Animations.** What only paints and never changes the layout ([`crate::live`]) is not part of
//! the finished scene: the layer keeps its painter and its place in the drawing order, and calls it
//! in each frame. The working mark of a chat then costs two paths, not a render of the chat.
//! A painter that asks for the next frame marks no view as changed. If nothing else has changed by
//! then, that frame is the last one with only the painters run again ([`Window::draw_live`]):
//! nothing is rendered or laid out, and hitboxes, listeners and focus stay as they are.
//!
//! **Layers in layers.** A layer holds others the way a frame does. When a view changes, those around
//! it are rendered again too, and place the unchanged ones in them again. [`crate::kept`] makes
//! such an inner layer of any element: of the finished paragraphs of a reply that still grows.
//!
//! **Not kept.** A view with an open popup (`deferred`) is rendered in every frame: the popup is
//! placed against the window's edges. One with a tooltip is rendered again when it moves.

use crate::{
    AnyElement, App, Bounds, ContentMask, CursorStyle, DispatchPhase, DispatchTree, DrawOrder, DrawPhase,
    ElementStateKey, EntityId, Frame, GlobalElementId, HitTest, HitboxBehavior, LayoutId, LineLayouts, MouseMoveEvent, Pixels,
    PlatformInput, Point, Scene, ScenePlace, Size, TextStyle, Window, point, px, size,
};
use gpui_util::collections::FxHashSet;
use std::{
    cell::{OnceCell, RefCell},
    mem,
    ops::{Range, RangeInclusive},
    rc::Rc,
    time::Duration,
};

/// How long the layers have to stand still before the one under the pointer is rendered in place.
const REST: Duration = Duration::from_millis(100);

/// How old the last frame may be for a press to be drawn at its time. While anything moves there are
/// far more frames than this. In a window that stood still for longer nothing slips away from the
/// pointer, and what starts to move in that draw would start in the past: over before it shows.
const RECENT: Duration = Duration::from_millis(250);

/// How far the scale a layer is drawn at may be from the one it was rendered at in the same zoom.
const SCALES: RangeInclusive<f32> = 1. / 1.151..=1.151;

/// Where a view that was drawn once stands now: what was at `p` is at `p * scale + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// How far the point (0, 0) of the window at that time has moved.
    pub offset: Point<Pixels>,
    /// How many times as large it is.
    pub scale: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Point::default().into()
    }
}

impl From<Point<Pixels>> for Placement {
    fn from(offset: Point<Pixels>) -> Self {
        Placement { offset, scale: 1. }
    }
}

impl Placement {
    /// Where `p` is now.
    pub fn point(&self, p: Point<Pixels>) -> Point<Pixels> {
        p.map(|v| v * self.scale) + self.offset
    }

    /// Where `bounds` are now.
    pub fn bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds {
            origin: self.point(bounds.origin),
            size: bounds.size.map(|v| v * self.scale),
        }
    }

    /// What is at `p` now was there.
    pub(crate) fn undo(&self, p: Point<Pixels>) -> Point<Pixels> {
        (p - self.offset).map(|v| v / self.scale)
    }

    /// Of something at `inner` in a view that stands here itself.
    fn around(&self, inner: Placement) -> Placement {
        Placement {
            offset: self.point(inner.offset),
            scale: self.scale * inner.scale,
        }
    }

    /// `rounded`: what stands here was laid out on whole pixels. `snaps`: see [`ScenePlace::snaps`].
    fn on_screen(&self, scale_factor: f32, rounded: bool, snaps: bool) -> ScenePlace {
        let offset = self.offset.scale(scale_factor);
        ScenePlace {
            // Then both ends of a move are whole device pixels; rounding only drops the error of
            // the way there.
            offset: if rounded {
                offset.map(|v| v.round())
            } else {
                offset
            },
            scale: self.scale,
            hairline: px(1.).scale(scale_factor),
            snaps,
        }
    }
}

/// The clip inside a layer: none. What is around the layer cuts it when it is placed.
const UNCLIPPED: ContentMask<Pixels> = ContentMask {
    bounds: Bounds {
        origin: point(px(-1e6), px(-1e6)),
        size: size(px(2e6), px(2e6)),
    },
};

/// Everything one render of a cached view put into the window, except its dispatch nodes, which
/// live in the tree of the whole window. Positions are those of the time it was rendered.
pub(crate) struct Layer {
    frame: RefCell<Frame>,
    /// Set once the view is painted.
    scene: OnceCell<Rc<Scene>>,
    /// The text of this render, for the next one to find.
    text: RefCell<LineLayouts>,
    /// The number of its list of element states ([`Window::states_list`]).
    states_list: u64,
    /// Something in the view is drawn above the whole window.
    has_popups: bool,
}

/// A layer in a frame.
#[derive(Clone)]
pub(crate) struct PlacedLayer {
    view: EntityId,
    layer: Rc<Layer>,
    /// Where it stands from where it was rendered.
    place: Placement,
    clip: Bounds<Pixels>,
    /// It lies above this many hitboxes of the frame.
    hitboxes: usize,
}

/// Something that is painted anew in every frame ([`crate::live`]).
#[derive(Clone)]
pub(crate) struct LivePaint {
    paint: Rc<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>,
    /// Its bounds in the view it is in, and where that view stands.
    bounds: Bounds<Pixels>,
    place: Placement,
    clip: ContentMask<Pixels>,
    opacity: f32,
    order: DrawOrder,
    /// Its bounds are those of a layout that was not rounded.
    between_pixels: bool,
    /// It asked for another frame when it was last run.
    asks: bool,
}

/// Where a painted layer comes among the listeners and cursor styles of its frame.
#[derive(Clone, Copy)]
pub(crate) struct PaintedLayer {
    /// Index in [`Frame::layers`].
    placed: usize,
    listeners: usize,
    cursor_styles: usize,
}

/// What a cached view keeps from frame to frame.
pub(crate) struct CachedView {
    layer: Rc<Layer>,
    key: LayerKey,
    /// Where the layer was rendered, and where from there it stood in the last frame.
    origin: Point<Pixels>,
    place: Placement,
    /// Its size before that was rounded.
    exact_size: Option<Size<Pixels>>,
    accessed_entities: FxHashSet<EntityId>,
    /// Index in [`Frame::layers`] of the frame being drawn.
    placed: usize,
}

/// What the content of a view depends on, besides the view itself.
#[derive(Clone, PartialEq)]
struct LayerKey {
    size: Size<Pixels>,
    scale_factor: f32,
    rem_size: Pixels,
    glyph_zoom: f32,
    text_style: TextStyle,
    fit: Option<Fit>,
}

/// What an element used while it was laid out in the frame around its layer. The layer has to know
/// it too: later frames place the layer and use none of it themselves.
#[derive(Default)]
pub(crate) struct Used {
    states: Vec<ElementStateKey>,
    entities: FxHashSet<EntityId>,
}

/// How a layer as large as its content lies in the layout around it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fit {
    /// How far past a device pixel it stood before that layout was rounded: its content is rounded
    /// by it.
    pub fraction: Point<Pixels>,
    /// Its size before it was rounded.
    pub size: Size<Pixels>,
    pub within: Pixels,
}

impl LayerKey {
    fn between_pixels(&self) -> bool {
        self.glyph_zoom != 1.
    }

    /// The rem size its glyph pictures are made for.
    fn picture_rem(&self) -> Pixels {
        self.rem_size * self.glyph_zoom
    }
}

impl PartialEq for Fit {
    /// The same up to what adding up the same lengths from another start can change.
    fn eq(&self, other: &Self) -> bool {
        let same = |a: Pixels, b: Pixels| (a - b).abs() < px(0.002);
        same(self.fraction.x, other.fraction.x)
            && same(self.fraction.y, other.fraction.y)
            && same(self.size.width, other.size.width)
            && same(self.size.height, other.size.height)
            && self.within == other.within
    }
}

/// A layer as large as its content, as it was last laid out.
pub(crate) struct Laid {
    layer: Rc<Layer>,
    key: LayerKey,
}

impl CachedView {
    /// The element states the layer's elements used. They go when the layer goes.
    pub(crate) fn take_accessed_states(&self) -> Vec<(GlobalElementId, std::any::TypeId)> {
        mem::take(&mut self.layer.frame.borrow_mut().accessed_element_states)
    }

    fn can_stand_at(&self, origin: Point<Pixels>) -> bool {
        // One that was laid out but did not show has nothing to place.
        !self.layer.has_popups
            && self.layer.scene.get().is_some()
            && (origin == self.origin || self.layer.frame.borrow().tooltip_requests.is_empty())
    }

    /// How many times as large the layer is to be drawn, for a frame of a zoom in which the view has
    /// `key` and `exact_size`; `None` if more than its scale differs, or the size of the
    /// pictures its glyphs are drawn from.
    fn scale_at(&self, key: &LayerKey, exact_size: Option<Size<Pixels>>) -> Option<f32> {
        if !key.between_pixels() || !self.key.between_pixels() {
            return None;
        }
        let scale = key.rem_size / self.key.rem_size;
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.02);
        let (was, is) = (self.exact_size?, exact_size?);
        let stands = SCALES.contains(&scale)
            && near(was.width * scale, is.width)
            && near(was.height * scale, is.height)
            && near(self.key.picture_rem(), key.picture_rem())
            && self.key.scale_factor == key.scale_factor
            && self.key.text_style == key.text_style
            && !self.layer.has_popups
            && self.layer.scene.get().is_some()
            && self.layer.frame.borrow().tooltip_requests.is_empty();
        stands.then_some(scale)
    }
}

impl Window {
    /// Prepaints a cached view. The element it returns, if any, has to be passed to
    /// [`Self::paint_cached_view`]; without one the layer of an earlier frame is used again.
    pub(crate) fn prepaint_cached_view(
        &mut self,
        id: &GlobalElementId,
        view: EntityId,
        bounds: Bounds<Pixels>,
        layout_id: LayoutId,
        cx: &mut App,
        render: impl FnOnce(&mut Window, &mut App) -> AnyElement,
    ) -> Option<AnyElement> {
        let exact = Some(self.exact_layout_bounds(layout_id, bounds.origin));
        self.prepaint_layer(id, view, bounds, exact, None, None, cx, |origin, window, cx| {
            window.counters.views += 1;
            let mut element = render(window, cx);
            element.layout_as_root(bounds.size.into(), window, cx);
            element.prepaint_at(origin, window, cx);
            element
        })
    }

    /// Runs `layout` and says what it used, for [`Self::prepaint_fitting`].
    pub(crate) fn noting_use<R>(
        &mut self,
        cx: &mut App,
        layout: impl FnOnce(&mut Self, &mut App) -> R,
    ) -> (R, Used) {
        // Under a number of its own, so that states used before in this frame are noted too.
        let list = self.new_states_list();
        let around = mem::replace(&mut self.states_list, list);
        let before = self.next_frame.accessed_element_states.len();
        let (result, entities) = cx.detect_accessed_entities(|cx| layout(self, cx));
        self.states_list = around;
        let states = self.next_frame.accessed_element_states[before..].to_vec();
        (result, Used { states, entities })
    }

    /// As [`Self::prepaint_cached_view`], for a layer as large as its content, which lies as `fit` says. `prepaint` makes the
    /// content and prepaints it at the place it is given.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepaint_fitting(
        &mut self,
        id: &GlobalElementId,
        view: EntityId,
        bounds: Bounds<Pixels>,
        fit: Fit,
        fresh: Option<Used>,
        cx: &mut App,
        prepaint: impl FnOnce(Point<Pixels>, &mut Window, &mut App) -> AnyElement,
    ) -> Option<AnyElement> {
        self.prepaint_layer(id, view, bounds, None, Some(fit), fresh, cx, prepaint)
    }

    fn layer_key(&self, size: Size<Pixels>, fit: Option<Fit>) -> LayerKey {
        LayerKey {
            size,
            scale_factor: self.scale_factor(),
            rem_size: self.rem_size(),
            glyph_zoom: self.glyph_zoom(),
            text_style: self.text_style(),
            fit,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepaint_layer(
        &mut self,
        id: &GlobalElementId,
        view: EntityId,
        bounds: Bounds<Pixels>,
        exact: Option<Bounds<Pixels>>,
        fit: Option<Fit>,
        fresh: Option<Used>,
        cx: &mut App,
        prepaint: impl FnOnce(Point<Pixels>, &mut Window, &mut App) -> AnyElement,
    ) -> Option<AnyElement> {
        let key = self.layer_key(bounds.size, fit);
        let origin = if key.between_pixels() {
            bounds.origin
        } else {
            (bounds.origin).map(|v| px((v.0 * key.scale_factor).round() / key.scale_factor))
        };
        // A view around it can change it in this very draw.
        let notified = self.invalidator.take_view(view);
        let changed = fresh.is_some()
            || notified
            || self.refreshing
            || self.dirty_views.contains(&view)
            // Their nodes and pick areas are built while painting, and no layer keeps them.
            || self.a11y.is_active()
            || self.is_inspector_picking(cx);

        self.with_element_state::<CachedView, _>(id, |cached, window| {
            let mut text = LineLayouts::default();
            if let Some(mut cached) = cached {
                let exact_size = exact.map(|exact| exact.size);
                let place = if changed {
                    None
                } else if cached.key == key {
                    (cached.can_stand_at(origin)).then(|| (origin - cached.origin).into())
                } else if let Some(scale) = cached.scale_at(&key, exact_size) {
                    exact.map(|exact| Placement {
                        offset: exact.origin - cached.origin.map(|v| v * scale),
                        scale,
                    })
                } else {
                    None
                };
                if let Some(place) = place {
                    window.counters.reused_views += 1;
                    cx.entities
                        .extend_accessed(cached.accessed_entities.iter().copied());
                    let nodes = window.rendered_frame.dispatch_tree.nodes_in_view(view);
                    let has_focus = window.next_frame.dispatch_tree.reuse_subtree(
                        nodes,
                        &mut window.rendered_frame.dispatch_tree,
                        window.focus,
                    );
                    if has_focus {
                        window.next_frame.focus = window.focus;
                    }
                    window.layers_moved |= place != cached.place;
                    cached.place = place;
                    cached.placed = window.place_layer(view, &cached.layer, place);
                    return (None, cached);
                }
                text = cached.layer.text.take().for_next_render();
                window
                    .released_element_states
                    .append(&mut cached.take_accessed_states());
            }

            let states_list = window.new_states_list();
            let mut layer = Layer {
                states_list,
                frame: RefCell::new(Frame::new(DispatchTree::new(
                    cx.keymap.clone(),
                    cx.actions.clone(),
                ))),
                scene: OnceCell::new(),
                text: RefCell::new(text),
                has_popups: false,
            };
            let (element, mut accessed_entities) = window.within_layer(&layer, |window| {
                cx.detect_accessed_entities(|cx| prepaint(origin, window, cx))
            });
            let frame = layer.frame.get_mut();
            if let Some(mut used) = fresh {
                for key in &used.states {
                    if let Some(state) = window.element_states.get_mut(key) {
                        state.held += 1;
                    }
                }
                frame.accessed_element_states.append(&mut used.states);
                accessed_entities.extend(used.entities);
            }
            if frame.focus.is_some() {
                window.next_frame.focus = frame.focus;
            }
            layer.has_popups = !frame.deferred_draws.is_empty();
            window
                .next_frame
                .deferred_draws
                .append(&mut frame.deferred_draws);
            let layer = Rc::new(layer);
            let placed = window.place_layer(view, &layer, Placement::default());
            let cached = CachedView {
                layer,
                key,
                origin,
                place: Placement::default(),
                exact_size: exact.map(|exact| exact.size),
                accessed_entities,
                placed,
            };
            (Some(element), cached)
        })
    }

    /// Paints what [`Self::prepaint_cached_view`] returned into the view's layer, and the layer
    /// into the frame.
    pub(crate) fn paint_cached_view(
        &mut self,
        id: &GlobalElementId,
        element: Option<&mut AnyElement>,
        cx: &mut App,
    ) {
        self.with_element_state::<CachedView, _>(id, |cached, window| {
            let mut cached = cached.expect("a cached view is prepainted before it is painted");
            let layer = &cached.layer;
            if let Some(element) = element {
                let ((), accessed) = window.within_layer(layer, |window| {
                    cx.detect_accessed_entities(|cx| element.paint(window, cx))
                });
                cached.accessed_entities.extend(accessed);
                let mut scene = mem::take(&mut layer.frame.borrow_mut().scene);
                scene.finish_layer();
                layer.scene.set(Rc::new(scene)).ok();
                layer.text.borrow_mut().finish_render();
            }

            let scale_factor = window.scale_factor();
            let clip = window.content_mask().bounds.scale(scale_factor);
            let opacity = window.element_opacity();
            let frame = &mut window.next_frame;
            frame.painted_layers.push(PaintedLayer {
                placed: cached.placed,
                listeners: frame.mouse_listeners.len(),
                cursor_styles: frame.cursor_styles.len(),
            });
            let mut lifted = None;
            if let Some(scene) = layer.scene.get() {
                let between = cached.key.between_pixels();
                // In a layer around it nothing is rounded yet: that layer will be scaled too.
                let snaps = between && !window.in_layer;
                let place = cached.place.on_screen(scale_factor, !between, snaps);
                lifted = (frame.scene).insert_layer(scene.clone(), place, clip, opacity);
            }
            let mut painted = layer.frame.borrow_mut();
            frame.tab_stops.replay(&painted.tab_stops.insertion_history);
            frame
                .painted_images
                .extend_from_slice(&painted.painted_images);
            frame
                .window_control_hitboxes
                .extend(painted.window_control_hitboxes.iter().cloned());
            if let Some(mut handler) = painted.input_handlers.pop() {
                handler.set_place(cached.place);
                handler.layer = Some(layer.clone());
                frame.input_handlers.push(handler);
            }
            let live = painted.live.clone();
            drop(painted);
            window.place_marks(&cached, opacity);
            if let Some(lifted) = lifted {
                for painter in live {
                    window.place_live(painter, cached.place, lifted, opacity);
                }
            }
            ((), cached)
        })
    }

    /// [`Self::paint_cached_view`] for a layer as large as its content.
    pub(crate) fn paint_fitting(
        &mut self,
        id: &GlobalElementId,
        element: Option<&mut AnyElement>,
        cx: &mut App,
    ) {
        if element.is_none() {
            return self.paint_cached_view(id, None, cx);
        }
        self.text_system().note_lines();
        let fields = self.next_frame.input_handlers.len();
        self.paint_cached_view(id, element, cx);
        debug_assert_eq!(
            fields,
            self.next_frame.input_handlers.len(),
            "a text field in a kept element would get no keys in later frames"
        );
        self.with_element_state::<CachedView, _>(id, |cached, window| {
            let cached = cached.expect("it was just painted");
            (window.text_system()).copy_noted_lines(&mut cached.layer.text.borrow_mut());
            ((), cached)
        });
    }

    /// The layer with this id as it was just prepainted.
    pub(crate) fn laid(&mut self, id: &GlobalElementId) -> Laid {
        self.with_element_state::<CachedView, _>(id, |cached, _| {
            let cached = cached.expect("it was just prepainted");
            let laid = Laid {
                layer: cached.layer.clone(),
                key: cached.key.clone(),
            };
            (laid, cached)
        })
    }

    /// How large `laid` is, if it can be placed again without a look at its content.
    pub(crate) fn size_of_laid(
        &self,
        laid: &Laid,
        view: EntityId,
        within: Pixels,
    ) -> Option<Size<Pixels>> {
        let changed = self.refreshing
            || self.invalidator.has_view(view)
            || self.dirty_views.contains(&view);
        let fit = laid.key.fit.filter(|fit| fit.within == within)?;
        let stands = !changed
            && !laid.layer.has_popups
            && laid.layer.scene.get().is_some()
            && laid.key == self.layer_key(laid.key.size, Some(fit));
        stands.then_some(fit.size)
    }

    /// `laid` is to be laid out along with what is around it: its lines are looked for there.
    pub(crate) fn give_back_lines(&self, laid: &mut Option<Laid>) {
        if let Some(laid) = laid.take() {
            (self.text_system()).take_lines_from(&mut laid.layer.text.borrow_mut());
        }
    }

    /// Passes on the named elements of a layer that shows, from where it stands now.
    fn place_marks(&mut self, cached: &CachedView, opacity: f32) {
        let painted = cached.layer.frame.borrow();
        if painted.marks.is_empty() || opacity <= 0. {
            return;
        }
        let clip = self.content_mask().bounds;
        let around = self.mark_depth;
        let placed = painted.marks.iter().map(|mark| crate::Mark {
            name: mark.name.clone(),
            depth: mark.depth + around,
            bounds: cached.place.bounds(mark.bounds),
            visible: cached.place.bounds(mark.visible).intersect(&clip),
            opacity: mark.opacity * opacity,
        });
        self.next_frame.marks.extend(placed);
    }

    /// Paints with `paint` within `bounds` in this frame and in all that keep the layer it is in.
    pub(crate) fn paint_live(
        &mut self,
        bounds: Bounds<Pixels>,
        paint: Rc<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>,
    ) {
        let clip = self.content_mask();
        let visible = bounds.intersect(&clip.bounds);
        if visible.is_empty() {
            return;
        }
        let visible = visible.scale(self.scale_factor());
        let painter = LivePaint {
            paint,
            bounds,
            place: Placement::default(),
            clip,
            opacity: self.element_opacity(),
            order: self.next_frame.scene.reserve(visible),
            between_pixels: self.between_pixels(),
            asks: false,
        };
        self.place_live(painter, Placement::default(), 0, 1.);
    }

    /// Hands `painter` to the frame or layer around, in which its own stands at `place`: drawn
    /// `lifted` orders later and faded by `opacity`.
    fn place_live(
        &mut self,
        mut painter: LivePaint,
        place: Placement,
        lifted: DrawOrder,
        opacity: f32,
    ) {
        painter.place = place.around(painter.place);
        painter.clip.bounds = place.bounds(painter.clip.bounds);
        painter.clip = painter.clip.intersect(&self.content_mask());
        // Out of sight it rests: it would ask for frames in which nothing changes.
        let bounds = painter.place.bounds(painter.bounds);
        if painter.clip.bounds.intersect(&bounds).is_empty() {
            return;
        }
        painter.order += lifted;
        painter.opacity *= opacity;
        self.next_frame.live.push(painter);
    }

    /// Runs the painters of the frame being drawn; what they paint goes to a scene of its own.
    pub(crate) fn run_live_painters(&mut self, cx: &mut App) {
        self.live_asks.set(false);
        self.live_waits.set(false);
        if self.next_frame.live.is_empty() {
            return;
        }
        let mut painters = mem::take(&mut self.next_frame.live);
        let frame = &mut self.next_frame;
        mem::swap(&mut frame.scene, &mut frame.live_scene);
        self.painting_live = true;
        let mut asks = false;
        for painter in &mut painters {
            let LivePaint { place, clip, .. } = painter;
            // In a zoom it paints as it did in its view, and that is placed as the view is.
            let zooms = painter.between_pixels;
            let (bounds, mask) = if zooms {
                (painter.bounds, UNCLIPPED)
            } else {
                (place.bounds(painter.bounds), clip.clone())
            };
            let before = self.next_frame.scene.painted_so_far();
            self.next_frame.scene.push_reserved(painter.order);
            self.content_mask_stack.push(mask);
            let around = mem::replace(&mut self.element_opacity, painter.opacity);
            self.live_asks.set(false);
            self.scaled_after = zooms;
            (painter.paint)(bounds, self, cx);
            self.scaled_after = false;
            painter.asks = self.live_asks.get();
            asks |= painter.asks;
            self.element_opacity = around;
            self.content_mask_stack.pop();
            self.next_frame.scene.pop_reserved();
            if zooms {
                let scale_factor = self.scale_factor();
                let clip = clip.bounds.scale(scale_factor);
                let place = place.on_screen(scale_factor, false, true);
                self.next_frame.scene.place_painted(before, place, clip);
            }
        }
        self.painting_live = false;
        self.live_asks.set(asks);
        let frame = &mut self.next_frame;
        mem::swap(&mut frame.scene, &mut frame.live_scene);
        frame.live = painters;
    }

    /// Forgets the live painters of the finished frame that something opaque lies over: as those out
    /// of sight they rest, until a frame is rendered in which they show.
    pub(crate) fn rest_covered_painters(&mut self) {
        if !self.live_asks.get() {
            return;
        }
        let scale_factor = self.scale_factor();
        let frame = &mut self.next_frame;
        let (painters, scene) = (&mut frame.live, &frame.scene);
        painters.retain(|painter| {
            let bounds = painter.place.bounds(painter.bounds);
            let visible = painter.clip.bounds.intersect(&bounds).scale(scale_factor);
            !scene.covers(visible, painter.order)
        });
        self.live_asks.set(painters.iter().any(|painter| painter.asks));
    }

    /// Draws the last frame again with only its live painters run anew, if one of them asked for
    /// that and nothing has changed since. Says whether it did.
    pub(crate) fn draw_live(&mut self, cx: &mut App) -> bool {
        if !self.live_asks.get() || self.invalidator.is_dirty() {
            return false;
        }
        self.drawn_at = Some(crate::motion_now());
        mem::swap(&mut self.rendered_frame, &mut self.next_frame);
        self.invalidator.set_phase(DrawPhase::Paint);
        self.run_live_painters(cx);
        self.invalidator.set_phase(DrawPhase::None);
        self.next_frame.join_scenes();
        mem::swap(&mut self.rendered_frame, &mut self.next_frame);
        self.counters.count_frame(&self.rendered_frame.scene);
        self.needs_present.set(true);
        true
    }

    /// Where `view` stands from where it was last rendered, if it is a cached view or inside one:
    /// it says where a position in the window that its elements wrote down then (their `bounds`)
    /// is now.
    pub fn cached_view_place(&self, view: EntityId) -> Placement {
        let path = self.rendered_frame.dispatch_tree.view_path(view);
        self.rendered_frame.place_along(&path)
    }

    /// As [`Self::cached_view_place`], but in the draw that is going on, for what is prepainted
    /// after the views, such as a popup. `None` if the view is not in this draw.
    pub fn view_place_in_this_draw(&self, view: EntityId) -> Option<Placement> {
        self.invalidator.debug_assert_prepaint();
        let path = self.next_frame.dispatch_tree.view_path(view);
        (!path.is_empty()).then(|| self.next_frame.place_along(&path))
    }

    /// Runs `f` with everything it adds to the frame going to `layer`.
    fn within_layer<R>(&mut self, layer: &Layer, f: impl FnOnce(&mut Self) -> R) -> R {
        self.swap_frame(layer);
        self.content_mask_stack.push(UNCLIPPED);
        let opacity = mem::replace(&mut self.element_opacity, 1.);
        let in_layer = mem::replace(&mut self.in_layer, true);
        let states_list = mem::replace(&mut self.states_list, layer.states_list);
        let mark_depth = mem::take(&mut self.mark_depth);
        let result = f(self);
        self.mark_depth = mark_depth;
        self.in_layer = in_layer;
        self.states_list = states_list;
        self.element_opacity = opacity;
        self.content_mask_stack.pop();
        self.swap_frame(layer);
        result
    }

    /// Exchanges the frame being drawn, except for its dispatch tree, with the one in `layer`.
    fn swap_frame(&mut self, layer: &Layer) {
        let mut frame = layer.frame.borrow_mut();
        mem::swap(&mut self.next_frame, &mut frame);
        mem::swap(&mut self.next_frame.dispatch_tree, &mut frame.dispatch_tree);
        self.text_system()
            .swap_layouts(&mut layer.text.borrow_mut());
    }

    fn place_layer(&mut self, view: EntityId, layer: &Rc<Layer>, place: Placement) -> usize {
        let clip = self.content_mask().bounds;
        let frame = &mut self.next_frame;
        frame
            .tooltip_requests
            .extend(layer.frame.borrow().tooltip_requests.iter().cloned());
        frame.layers.push(PlacedLayer {
            view,
            layer: layer.clone(),
            place,
            clip,
            hitboxes: frame.hitboxes.len(),
        });
        frame.layers.len() - 1
    }

    /// Gives the input handler the platform had back to the layer it came from.
    pub(crate) fn take_back_input_handler(&mut self) {
        // The platform holds none while it is calling it; then the layer gets it at the next draw.
        // A handler in a layer does not hold on to it: neither would ever go.
        if let Some(mut handler) = self.platform_window.take_input_handler()
            && let Some(layer) = handler.layer.take()
        {
            layer.frame.borrow_mut().input_handlers.push(handler);
        }
    }

    /// Hands the last input handler of the drawn frame to the platform. Returns whether it takes text.
    pub(crate) fn hand_over_input_handler(&mut self, cx: &mut App) -> bool {
        let mut handlers = mem::take(&mut self.next_frame.input_handlers);
        let mut accepts = false;
        if let Some(mut handler) = handlers.pop() {
            accepts = handler.accepts_text_input(self, cx);
            self.platform_window.set_input_handler(handler);
        }
        for mut handler in handlers {
            if let Some(layer) = handler.layer.take() {
                layer.frame.borrow_mut().input_handlers.push(handler);
            }
        }
        accepts
    }

    /// Notes at the end of a draw whether layers moved in it, and if so sees to it that the one
    /// under the pointer is rendered in place once they rest.
    pub(crate) fn watch_moving_layers(&mut self, cx: &mut App) {
        if !mem::take(&mut self.layers_moved) {
            return;
        }
        let watching = self.layers_moved_at.replace(cx.background_executor.now());
        if watching.is_some() {
            return;
        }
        self.spawn(cx, async move |cx| {
            loop {
                cx.background_executor.timer(REST).await;
                let at_rest = cx.update(|window, cx| {
                    let at_rest = window.layers_at_rest(cx);
                    if at_rest {
                        window.layers_moved_at = None;
                        window.refresh_hover(cx);
                    }
                    at_rest
                });
                if at_rest.unwrap_or(true) {
                    return;
                }
            }
        })
        .detach();
    }

    fn layers_at_rest(&self, cx: &App) -> bool {
        self.layers_moved_at
            .is_none_or(|at| cx.background_executor.now() - at >= REST)
    }

    /// Tells the elements where the pointer is, now that others than before may be under it.
    fn refresh_hover(&mut self, cx: &mut App) {
        if self.pressed_button.is_none() && self.is_window_hovered() {
            let event = PlatformInput::MouseMove(MouseMoveEvent {
                position: self.mouse_position(),
                pressed_button: None,
                modifiers: self.modifiers(),
            });
            self.dispatch_event(event, cx);
        }
    }

    /// Before `event` reaches the view under the pointer: renders it where it stands, if it has
    /// moved and the event is one that acts on a position, or on a length if it is scaled.
    pub(crate) fn settle_layer_under_pointer(&mut self, event: &PlatformInput, cx: &mut App) {
        let moved: fn(&Placement) -> bool = |place| *place != Placement::default();
        let scaled: fn(&Placement) -> bool = |place| place.scale != 1.;
        let settles = match event {
            PlatformInput::MouseDown(_) | PlatformInput::MouseUp(_) => moved,
            PlatformInput::MouseMove(event)
                if event.pressed_button.is_none() && self.layers_at_rest(cx) =>
            {
                moved
            }
            // With one of these keys a wheel does not scroll: it is a step of the zoom itself.
            PlatformInput::Scroll(event)
                if !event.modifiers.control && !event.modifiers.platform =>
            {
                scaled
            }
            _ => return,
        };
        if let Some(view) = (self.rendered_frame).view_at(self.mouse_position(), settles) {
            // What waits for the next frame is drawn in it again: here, for some of it, it is too early.
            let waiting = self.invalidator.take_views();
            self.invalidator.replace_views(waiting.clone());
            self.on_next_frame(move |_, cx| waiting.into_iter().for_each(|view| cx.notify(view)));
            self.mark_view_dirty(view);
            // At the time of the frame that shows: were a glide to go on, something else than what
            // was pressed could come under the pointer.
            let now = crate::motion_now();
            let shown = self.drawn_at.filter(|at| now - *at < RECENT).unwrap_or(now);
            crate::hold_motion(shown, || self.draw(cx).clear(cx));
        }
    }

    /// Calls the mouse listeners of the rendered frame with `event` until one stops it.
    pub(crate) fn call_mouse_listeners(
        &mut self,
        event: &PlatformInput,
        phase: DispatchPhase,
        cx: &mut App,
    ) {
        let mut listeners = mem::take(&mut self.rendered_frame.mouse_listeners);
        let layers = self.rendered_frame.painted_layers();
        self.call_listeners(&mut listeners, &layers, event, phase, cx);
        self.rendered_frame.mouse_listeners = listeners;
    }

    fn call_listeners(
        &mut self,
        listeners: &mut [crate::AnyMouseListener],
        layers: &[(PlacedLayer, usize)],
        event: &PlatformInput,
        phase: DispatchPhase,
        cx: &mut App,
    ) {
        let Some(any_event) = event.mouse_event() else {
            return;
        };
        match phase {
            // Back to front.
            DispatchPhase::Capture => {
                let mut start = 0;
                for (placed, at) in layers {
                    for listener in &mut listeners[start..*at] {
                        listener(any_event, phase, self, cx);
                        if !cx.propagate_event {
                            return;
                        }
                    }
                    self.call_layer_listeners(placed, event, phase, cx);
                    if !cx.propagate_event {
                        return;
                    }
                    start = *at;
                }
                for listener in &mut listeners[start..] {
                    listener(any_event, phase, self, cx);
                    if !cx.propagate_event {
                        return;
                    }
                }
            }
            // Front to back.
            DispatchPhase::Bubble => {
                let mut end = listeners.len();
                for (placed, at) in layers.iter().rev() {
                    for listener in listeners[*at..end].iter_mut().rev() {
                        listener(any_event, phase, self, cx);
                        if !cx.propagate_event {
                            return;
                        }
                    }
                    self.call_layer_listeners(placed, event, phase, cx);
                    if !cx.propagate_event {
                        return;
                    }
                    end = *at;
                }
                for listener in listeners[..end].iter_mut().rev() {
                    listener(any_event, phase, self, cx);
                    if !cx.propagate_event {
                        return;
                    }
                }
            }
        }
    }

    /// The listeners of a layer see the pointer where it was in the layer's own positions.
    fn call_layer_listeners(
        &mut self,
        placed: &PlacedLayer,
        event: &PlatformInput,
        phase: DispatchPhase,
        cx: &mut App,
    ) {
        let (mut listeners, layers) = {
            let mut frame = placed.layer.frame.borrow_mut();
            (
                mem::take(&mut frame.mouse_listeners),
                frame.painted_layers(),
            )
        };
        let mouse_position = self.mouse_position;
        self.mouse_position = placed.place.undo(mouse_position);
        if placed.place == Placement::default() {
            self.call_listeners(&mut listeners, &layers, event, phase, cx);
        } else {
            let event = event.placed(|position| placed.place.undo(position));
            self.call_listeners(&mut listeners, &layers, &event, phase, cx);
        }
        self.mouse_position = mouse_position;
        placed.layer.frame.borrow_mut().mouse_listeners = listeners;
    }
}

impl Frame {
    /// Finishes the scene. If the live painters asked for another frame (`again`), what stands
    /// still is kept apart, for the frames in which only they run ([`Window::draw_live`]).
    pub(crate) fn finish_scene(&mut self, again: bool) {
        if !again {
            self.scene.take_painted(&mut self.live_scene);
            self.scene.finish();
            return;
        }
        self.scene.finish_layer();
        // Nothing else holds it: the scene it was joined into has been cleared.
        match self.still.as_mut().and_then(Rc::get_mut) {
            Some(still) => mem::swap(&mut self.scene, still),
            None => self.still = Some(Rc::new(mem::take(&mut self.scene))),
        }
        self.join_scenes();
    }

    /// Makes the scene from what stands still and what the live painters painted.
    fn join_scenes(&mut self) {
        self.scene.clear();
        if let Some(still) = self.still.clone() {
            let everywhere = UNCLIPPED.scale(1.).bounds;
            let lifted = (self.scene).insert_layer(still, Point::default(), everywhere, 1.);
            debug_assert_eq!(lifted.unwrap_or(0), 0, "the painters' places are those in it");
        }
        self.scene.take_painted(&mut self.live_scene);
        self.scene.finish();
    }

    /// The painted layers from back to front, each with the number of listeners behind it.
    fn painted_layers(&self) -> Vec<(PlacedLayer, usize)> {
        self.painted_layers
            .iter()
            .map(|painted| (self.layers[painted.placed].clone(), painted.listeners))
            .collect()
    }

    pub(crate) fn hit_test(&self, position: Point<Pixels>) -> HitTest {
        let mut hits = HitTest::default();
        let mut hover_count = None;
        self.collect_hits(position, &mut hits, &mut hover_count);
        hits.hover_hitbox_count = hover_count.unwrap_or(hits.ids.len());
        hits
    }

    /// Adds the hitboxes at `position` from front to back. False once one of them blocks the rest.
    fn collect_hits(
        &self,
        position: Point<Pixels>,
        hits: &mut HitTest,
        hover_count: &mut Option<usize>,
    ) -> bool {
        let own = |range: Range<usize>, hits: &mut HitTest, hover_count: &mut Option<usize>| {
            for hitbox in self.hitboxes[range].iter().rev() {
                let bounds = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
                if bounds.contains(&position) {
                    hits.ids.push(hitbox.id);
                    if hitbox.behavior == HitboxBehavior::BlockMouseExceptScroll {
                        hover_count.get_or_insert(hits.ids.len());
                    }
                    if hitbox.behavior == HitboxBehavior::BlockMouse {
                        return false;
                    }
                }
            }
            true
        };
        let mut end = self.hitboxes.len();
        for placed in self.layers.iter().rev() {
            if !own(placed.hitboxes..end, hits, hover_count) {
                return false;
            }
            end = placed.hitboxes;
            if placed.clip.contains(&position) {
                let frame = placed.layer.frame.borrow();
                if !frame.collect_hits(placed.place.undo(position), hits, hover_count) {
                    return false;
                }
            }
        }
        own(0..end, hits, hover_count)
    }

    /// The innermost view at `position` whose place since it was rendered is as `is` asks, or that
    /// of a view around it.
    fn view_at(&self, position: Point<Pixels>, is: fn(&Placement) -> bool) -> Option<EntityId> {
        let (placed, inside, position) = self.layers.iter().rev().find_map(|placed| {
            let frame = placed.layer.frame.borrow();
            let inside = placed.place.undo(position);
            (placed.clip.contains(&position) && !frame.hit_test(inside).ids.is_empty())
                .then_some((placed, frame, inside))
        })?;
        (inside.view_at(position, is)).or_else(|| is(&placed.place).then_some(placed.view))
    }

    /// Where the views in `path` stand from where they were rendered, together.
    fn place_along(&self, path: &[EntityId]) -> Placement {
        let Some(placed) = self.layers.iter().find(|placed| path.contains(&placed.view)) else {
            return Placement::default();
        };
        (placed.place).around(placed.layer.frame.borrow().place_along(path))
    }

    /// The style of the cursor: one set for the whole window, else that of the frontmost hitbox
    /// under the pointer.
    pub(crate) fn cursor_style(&self, window: &Window) -> Option<CursorStyle> {
        let mut hovered = None;
        self.window_cursor_style(window, &mut hovered).or(hovered)
    }

    fn window_cursor_style(
        &self,
        window: &Window,
        hovered: &mut Option<CursorStyle>,
    ) -> Option<CursorStyle> {
        let own = |range: Range<usize>, hovered: &mut Option<CursorStyle>| {
            for request in self.cursor_styles[range].iter().rev() {
                match request.hitbox_id {
                    None => return Some(request.style),
                    Some(id) if hovered.is_none() && id.is_hovered_ignoring_last_input(window) => {
                        *hovered = Some(request.style);
                    }
                    Some(_) => {}
                }
            }
            None
        };
        let mut end = self.cursor_styles.len();
        for painted in self.painted_layers.iter().rev() {
            let layer = &self.layers[painted.placed].layer;
            let style = own(painted.cursor_styles..end, hovered)
                .or_else(|| layer.frame.borrow().window_cursor_style(window, hovered));
            if style.is_some() {
                return style;
            }
            end = painted.cursor_styles;
        }
        own(0..end, hovered)
    }

    /// What shows a pointing hand, with its debug selector if it has one, and where it can be pressed.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pressables(&self) -> Vec<(String, Bounds<Pixels>)> {
        let own = (self.cursor_styles.iter())
            .filter(|request| request.style == CursorStyle::PointingHand)
            .filter_map(|request| {
                let hitbox = (self.hitboxes.iter()).find(|h| Some(h.id) == request.hitbox_id)?;
                let mut named = self.debug_bounds.iter();
                let name = named.find(|(_, bounds)| **bounds == hitbox.bounds);
                let name = name.map(|(name, _)| name.clone()).unwrap_or_default();
                Some((name, hitbox.bounds.intersect(&hitbox.content_mask.bounds)))
            });
        let within = self.layers.iter().flat_map(|placed| {
            let frame = placed.layer.frame.borrow();
            (frame.pressables().into_iter())
                .map(|(name, at)| (name, placed.place.bounds(at).intersect(&placed.clip)))
                .collect::<Vec<_>>()
        });
        let shows = |at: &Bounds<Pixels>| !at.is_empty();
        own.chain(within).filter(|(_, at)| shows(at)).collect()
    }

    /// Where the element with this debug selector was painted.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn debug_bounds(&self, selector: &str) -> Option<Bounds<Pixels>> {
        self.layers
            .iter()
            .rev()
            .find_map(|placed| {
                let bounds = placed.layer.frame.borrow().debug_bounds(selector)?;
                Some(placed.place.bounds(bounds))
            })
            .or_else(|| self.debug_bounds.get(selector).copied())
    }
}
