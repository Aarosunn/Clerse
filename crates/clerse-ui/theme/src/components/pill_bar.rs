use super::*;
use crate::motion;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, Div, ElementId, Hitbox, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Rems, RenderOnce, ScrollHandle, Size, StatefulInteractiveElement,
    Styled, Window, canvas, div, fill, point, px, size,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

const PAGE_GLIDE_MS: u64 = 160;

#[derive(Default)]
struct PillState {
    bar: ScrollbarState,
    seen: Option<f32>,
    glide: Option<(f32, f32, Instant)>,
    lit: Option<motion::Tween<f32>>,
    redraw: motion::Redraw,
}

impl PillState {
    fn widen(&mut self, window: &mut Window) -> f32 {
        let now = now_ms();
        let target = f32::from(u8::from(self.bar.dragging || self.bar.hovered));
        let lit = self.lit.get_or_insert(motion::Tween::at_rest(target));
        lit.go(target, now, motion::SCROLLBAR_WIDEN);
        if lit.running(now) {
            window.request_animation_frame();
        }
        lit.value(now)
    }

    fn step_glide(&mut self) -> Option<f32> {
        let (from, to, start) = self.glide?;
        let dur = motion::dur(PAGE_GLIDE_MS).as_secs_f32();
        let t = motion::since(start).as_secs_f32() / dur;
        if dur == 0. || t >= 1. {
            self.glide = None;
            return Some(to);
        }
        Some(from + (to - from) * (1. - (1. - t).powi(3)))
    }
}

#[derive(Clone, Default)]
pub struct ScrollPill(Rc<RefCell<PillState>>);

impl ScrollPill {
    pub fn held(&self) -> bool {
        self.0.borrow().bar.dragging
    }

    pub fn stop_glide(&self) {
        self.0.borrow_mut().glide = None;
    }
}

type OnScrolled = Rc<dyn Fn(bool, &mut App)>;

#[derive(Clone)]
struct Scrolls {
    pill: ScrollPill,
    axis: ScrollAxis,
    scroll: ScrollHandle,
    on_scrolled: Option<OnScrolled>,
}

impl Scrolls {
    fn along(&self, p: Point<Pixels>) -> f32 {
        match self.axis {
            ScrollAxis::Vertical => p.y.into(),
            ScrollAxis::Horizontal => p.x.into(),
        }
    }

    fn length(&self, s: Size<Pixels>) -> f32 {
        self.along(point(s.width, s.height))
    }

    fn offset(&self, k: f32) -> f32 {
        -self.along(self.scroll.offset()) / k
    }

    fn geom(&self, bounds: Bounds<Pixels>, k: f32) -> Option<ScrollbarGeom> {
        let of = |size| self.length(size) / k;
        let (visible, over) = (of(self.scroll.bounds().size), of(self.scroll.max_offset()));
        ScrollbarGeom::compute(of(bounds.size), visible, visible + over, self.offset(k))
    }

    fn scroll_to(&self, offset: f32, k: f32, cx: &mut App) {
        let (was, to) = (self.scroll.offset(), px(-offset * k));
        let (at, back) = match self.axis {
            ScrollAxis::Vertical => (point(was.x, to), to > was.y),
            ScrollAxis::Horizontal => (point(to, was.y), to > was.x),
        };
        self.scroll.set_offset(at);
        if let Some(scrolled) = &self.on_scrolled {
            scrolled(back, cx);
        }
    }
}

#[derive(IntoElement)]
pub struct PillBar {
    id: ElementId,
    scrolls: Scrolls,
    shown_over: bool,
    clear: (f32, f32),
    top: Rems,
}

pub fn pill_bar(
    id: impl Into<ElementId>,
    axis: ScrollAxis,
    scroll: &ScrollHandle,
    pill: &ScrollPill,
) -> PillBar {
    PillBar {
        id: id.into(),
        scrolls: Scrolls {
            pill: pill.clone(),
            axis,
            scroll: scroll.clone(),
            on_scrolled: None,
        },
        shown_over: false,
        clear: (0., 0.),
        top: u(0.),
    }
}

impl PillBar {
    pub fn clear_of(mut self, right_px: f32, bottom_px: f32) -> Self {
        self.clear = (right_px, bottom_px);
        self
    }

    pub(super) fn below(mut self, head: Rems) -> Self {
        self.top = head;
        self
    }

    pub fn shown_over(mut self) -> Self {
        self.shown_over = true;
        self
    }

    pub fn on_scrolled(mut self, f: impl Fn(bool, &mut App) + 'static) -> Self {
        self.scrolls.on_scrolled = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PillBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, scrolls, shown_over) = (self.id, self.scrolls, self.shown_over);
        let step = scrolls.pill.0.borrow_mut().step_glide();
        if let Some(at) = step {
            scrolls.scroll_to(at, f32::from(window.rem_size()) / 16., cx);
            window.request_animation_frame();
        }
        let lit = scrolls.pill.0.borrow_mut().widen(window);
        let placed = scrolls.clone();
        canvas(
            move |bounds, window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                let geom = placed.geom(bounds, k)?;
                Some(placed.place(geom, bounds, k, shown_over, window))
            },
            move |_, drawn, window, cx| {
                if let Some(drawn) = drawn {
                    scrolls.paint(&id, drawn, lit, window, cx);
                }
            },
        )
        .absolute()
        .top(self.top)
        .left_0()
        .right(px(self.clear.0))
        .bottom(px(self.clear.1))
    }
}

struct Drawn {
    geom: ScrollbarGeom,
    k: f32,
    track: Hitbox,
    thumb: Hitbox,
    shown_over: Option<Hitbox>,
}

pub fn paint_thumb(
    thumb: Bounds<Pixels>,
    axis: ScrollAxis,
    lit: f32,
    opacity: f32,
    window: &mut Window,
) {
    let k = f32::from(window.rem_size()) / 16.;
    let mix = |a: f32, b: f32| a + (b - a) * lit;
    let thick = px(mix(SCROLL_THUMB_W, SCROLL_THUMB_HOVER_W) * k);
    let off = px(mix(2., 1.) * k);
    let bar = match axis {
        ScrollAxis::Vertical => Bounds::new(
            point(thumb.right() - off - thick, thumb.top()),
            size(thick, thumb.size.height),
        ),
        ScrollAxis::Horizontal => Bounds::new(
            point(thumb.left(), thumb.bottom() - off - thick),
            size(thumb.size.width, thick),
        ),
    };
    let (rest, over) = (color_a(SCROLL_THUMB_A), color_a(SCROLL_THUMB_HOVER_A));
    let color = gpui::Hsla {
        a: mix(rest.a, over.a) * opacity,
        ..rest
    };
    window.paint_quad(fill(bar, color).corner_radii(px(2. * k)));
}

impl Scrolls {
    fn place(
        &self,
        geom: ScrollbarGeom,
        bounds: Bounds<Pixels>,
        k: f32,
        shown_over: bool,
        window: &mut Window,
    ) -> Drawn {
        let across = px((SCROLL_TRACK_W * k).max(SCROLL_GRAB_MIN));
        let (start, long) = (px(SCROLL_INSET * k), px(geom.track * k));
        let (at, len) = (px(geom.thumb_pos * k), px(geom.thumb_len * k));
        let (track, thumb) = match self.axis {
            ScrollAxis::Vertical => {
                let corner = point(bounds.right() - across, bounds.top() + start);
                (
                    Bounds::new(corner, size(across, long)),
                    Bounds::new(corner + point(px(0.), at), size(across, len)),
                )
            }
            ScrollAxis::Horizontal => {
                let corner = point(bounds.left() + start, bounds.bottom() - across);
                (
                    Bounds::new(corner, size(long, across)),
                    Bounds::new(corner + point(at, px(0.)), size(len, across)),
                )
            }
        };
        let mut hitbox = |b| window.insert_hitbox(b, HitboxBehavior::Normal);
        Drawn {
            geom,
            k,
            shown_over: shown_over.then(|| hitbox(bounds)),
            track: hitbox(track),
            thumb: hitbox(thumb),
        }
    }

    fn paint(self, id: &ElementId, drawn: Drawn, lit: f32, window: &mut Window, cx: &mut App) {
        let (now, offset) = (now_ms(), self.offset(drawn.k));
        let (bar, left, redraw) = {
            let mut pill = self.pill.0.borrow_mut();
            if pill.seen.is_some_and(|s| (s - offset).abs() > 0.5) {
                pill.bar.wake(now);
            }
            pill.seen = Some(offset);
            (pill.bar, pill.bar.next_draw(now), pill.redraw.clone())
        };
        if let Some(left) = left {
            redraw.after(left, window, cx);
        }
        let opacity = bar.opacity(now);
        window.with_mark(
            || id.to_string(),
            drawn.track.bounds,
            opacity,
            |window| {
                let name = || format!("{id}-thumb");
                window.with_mark(name, drawn.thumb.bounds, opacity, |window| {
                    if opacity > 0. {
                        paint_thumb(drawn.thumb.bounds, self.axis, lit, opacity, window);
                    }
                });
            },
        );
        window.set_cursor_style(CursorStyle::OpenHand, &drawn.thumb);
        self.show_under_pointer(&drawn, window);
        self.take_presses(&drawn, window);
        if bar.dragging {
            self.follow_pointer(drawn.geom, drawn.k, window);
        }
    }

    fn show_under_pointer(&self, drawn: &Drawn, window: &mut Window) {
        let view = window.current_view();
        let (pill, track, area) = (
            self.pill.clone(),
            drawn.track.clone(),
            drawn.shown_over.clone(),
        );
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let hovered = track.is_hovered(window);
            let near = area.as_ref().is_some_and(|a| a.is_hovered(window));
            let bar = &mut pill.0.borrow_mut().bar;
            if (bar.hovered, bar.near) != (hovered, near) {
                bar.set_near(near, now_ms());
                bar.set_hovered(hovered, now_ms());
                cx.notify(view);
            }
        });
    }

    fn take_presses(&self, drawn: &Drawn, window: &mut Window) {
        let view = window.current_view();
        let (this, geom, k) = (self.clone(), drawn.geom, drawn.k);
        let (track, thumb) = (drawn.track.clone(), drawn.thumb.clone());
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            let left = phase == DispatchPhase::Bubble && e.button == MouseButton::Left;
            if !left || !track.is_hovered(window) {
                return;
            }
            cx.stop_propagation();
            let from = this.offset(k);
            let mut pill = this.pill.0.borrow_mut();
            if thumb.is_hovered(window) {
                pill.glide = None;
                pill.bar.begin_drag(this.along(e.position) / k, from);
            } else {
                let at = this.along(e.position - track.origin) / k;
                pill.bar.wake(now_ms());
                pill.glide = (geom.page_offset(from, at)).map(|to| (from, to, motion::now()));
            }
            cx.notify(view);
        });
    }

    fn follow_pointer(self, geom: ScrollbarGeom, k: f32, window: &mut Window) {
        window.set_window_cursor_style(CursorStyle::ClosedHand);
        let view = window.current_view();
        let up = self.pill.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let bar = self.pill.0.borrow().bar;
            if let Some(to) = bar.drag_to(geom, self.along(e.position) / k) {
                self.scroll_to(to, k, cx);
                cx.notify(view);
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
            up.0.borrow_mut().bar.end_drag(now_ms());
            cx.notify(view);
        });
    }
}

#[derive(IntoElement)]
pub struct Sideways {
    id: ElementId,
    frame: Div,
    content: AnyElement,
}

pub fn sideways(id: impl Into<ElementId>, frame: Div, content: impl IntoElement) -> Sideways {
    Sideways {
        id: id.into(),
        frame,
        content: content.into_any_element(),
    }
}

#[derive(Clone, Default)]
struct SidewaysState {
    scroll: ScrollHandle,
    pill: ScrollPill,
    rem: Rc<Cell<Pixels>>,
}

impl RenderOnce for Sideways {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| SidewaysState::default());
        let SidewaysState { scroll, pill, rem } = state.read(cx).clone();
        let was = rem.replace(window.rem_size());
        if was > px(0.) && was != window.rem_size() {
            scroll.set_offset(scroll.offset() * (window.rem_size() / was));
        }
        let bar = pill_bar("sideways", ScrollAxis::Horizontal, &scroll, &pill).shown_over();
        let mut scroller = div()
            .id("scrolled")
            .w_full()
            .flex()
            .items_start()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .child(self.content);
        scroller.style().restrict_scroll_to_axis = Some(true);
        self.frame
            .id(self.id)
            .relative()
            .on_scroll_wheel(move |e, window, cx| {
                let by = e.delta.pixel_delta(window.line_height());
                if by.x.abs() > by.y.abs() && scroll.max_offset().width > px(0.) {
                    pill.stop_glide();
                    cx.stop_propagation();
                }
            })
            .child(scroller)
            .child(bar)
    }
}
