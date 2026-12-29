use super::*;
use crate::motion;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, Div, ElementId, Hitbox, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, RenderOnce, ScrollHandle, Size, StatefulInteractiveElement,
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
    thumb: Option<Hitbox>,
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

    pub fn shown_thumb(&self) -> Option<Hitbox> {
        self.0.borrow().thumb.clone()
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
        let visible = of(self.scroll.bounds().size);
        let over = self.along(self.scroll.max_offset()) / k;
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
    room: Option<f32>,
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
        room: None,
    }
}

impl PillBar {
    pub fn beside(mut self, room: f32) -> Self {
        self.room = Some(room);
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
        let PillBar {
            id,
            scrolls,
            shown_over,
            room,
        } = self;
        let step = scrolls.pill.0.borrow_mut().step_glide();
        if let Some(at) = step {
            scrolls.scroll_to(at, f32::from(window.rem_size()) / 16., cx);
            window.request_animation_frame();
        }
        let lit = scrolls.pill.0.borrow_mut().widen(window);
        let placed = scrolls.clone();
        canvas(
            move |bounds, window, cx| {
                let k = f32::from(window.rem_size()) / 16.;
                let geom = placed.geom(bounds, k);
                let drawn = geom.map(|geom| placed.place(geom, bounds, k, room, window, cx));
                let thumb = drawn.as_ref().and_then(|d| d.thumb.clone());
                placed.pill.0.borrow_mut().thumb = thumb.filter(|_| room.is_some());
                let over = shown_over.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
                drawn.zip(Some(over))
            },
            move |_, drawn, window, _| {
                if let Some((drawn, over)) = drawn {
                    scrolls.paint(&id, drawn, over, lit, window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

const TAKES_AROUND_PX: f32 = 1.5;
const EDGE_KEEPS_PX: f32 = 2.;
const NEXT_KEEPS_PX: f32 = 1.;

struct OutFromEdge {
    bar: (f32, f32),
    takes: (f32, f32),
}

impl OutFromEdge {
    fn of(room: Option<f32>, k: f32) -> Self {
        let far = SCROLL_OUT + SCROLL_THUMB_W;
        let wider = (SCROLL_THUMB_HOVER_W - SCROLL_THUMB_W) / 2.;
        match room {
            Some(room) if room >= far + wider => OutFromEdge {
                bar: (SCROLL_OUT * k, far * k),
                takes: (
                    (SCROLL_OUT * k - TAKES_AROUND_PX).max(EDGE_KEEPS_PX),
                    (far * k + TAKES_AROUND_PX).min(room * k - NEXT_KEEPS_PX),
                ),
            },
            _ => OutFromEdge {
                bar: (-(SCROLL_IN + SCROLL_THUMB_W) * k, -SCROLL_IN * k),
                takes: (-(SCROLL_TRACK_W * k).max(SCROLL_GRAB_MIN), 0.),
            },
        }
    }
}

struct Drawn {
    geom: ScrollbarGeom,
    k: f32,
    opacity: f32,
    track: Bounds<Pixels>,
    bar: Bounds<Pixels>,
    pages: Option<Hitbox>,
    thumb: Option<Hitbox>,
}

pub fn paint_thumb(
    bar: Bounds<Pixels>,
    axis: ScrollAxis,
    lit: f32,
    opacity: f32,
    window: &mut Window,
) {
    let k = f32::from(window.rem_size()) / 16.;
    let wider = px((SCROLL_THUMB_HOVER_W - SCROLL_THUMB_W) / 2. * lit * k);
    let by = match axis {
        ScrollAxis::Vertical => point(wider, px(0.)),
        ScrollAxis::Horizontal => point(px(0.), wider),
    };
    let bar = Bounds::from_corners(bar.origin - by, bar.bottom_right() + by);
    let (rest, over) = (color_a(SCROLL_THUMB_A), color_a(SCROLL_THUMB_HOVER_A));
    let color = gpui::Hsla {
        a: (rest.a + (over.a - rest.a) * lit) * opacity,
        ..rest
    };
    window.paint_quad(fill(bar, color).corner_radii(px(2. * k)));
}

impl Scrolls {
    fn rect(
        &self,
        of: Bounds<Pixels>,
        (at, len): (f32, f32),
        (from, to): (f32, f32),
    ) -> Bounds<Pixels> {
        let (at, len, from, thick) = (px(at), px(len), px(from), px(to - from));
        match self.axis {
            ScrollAxis::Vertical => {
                Bounds::new(point(of.right() + from, of.top() + at), size(thick, len))
            }
            ScrollAxis::Horizontal => {
                Bounds::new(point(of.left() + at, of.bottom() + from), size(len, thick))
            }
        }
    }

    fn place(
        &self,
        geom: ScrollbarGeom,
        bounds: Bounds<Pixels>,
        k: f32,
        room: Option<f32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Drawn {
        let opacity = self.opacity(k, window, cx);
        let out = OutFromEdge::of(room, k);
        let track = (SCROLL_INSET * k, geom.track * k);
        let thumb = (track.0 + geom.thumb_pos * k, geom.thumb_len * k);
        let holds = out.takes.1 > out.takes.0 && (room.is_none() || opacity > 0.);
        let mut hitbox = |along| {
            let at = self.rect(bounds, along, out.takes);
            window.insert_hitbox(at, HitboxBehavior::Normal)
        };
        Drawn {
            geom,
            k,
            opacity,
            track: self.rect(bounds, track, out.takes),
            bar: self.rect(bounds, thumb, out.bar),
            pages: room.is_none().then(|| hitbox(track)),
            thumb: holds.then(|| hitbox(thumb)),
        }
    }

    fn opacity(&self, k: f32, window: &mut Window, cx: &mut App) -> f32 {
        let (now, offset) = (now_ms(), self.offset(k));
        let (bar, redraw) = {
            let mut pill = self.pill.0.borrow_mut();
            if pill.seen.is_some_and(|s| (s - offset).abs() > 0.5) {
                pill.bar.wake(now);
            }
            pill.seen = Some(offset);
            (pill.bar, pill.redraw.clone())
        };
        if let Some(left) = bar.next_draw(now) {
            redraw.after(left, window, cx);
        }
        bar.opacity(now)
    }

    fn paint(
        self,
        id: &ElementId,
        drawn: Drawn,
        over: Option<Hitbox>,
        lit: f32,
        window: &mut Window,
    ) {
        let opacity = drawn.opacity;
        window.with_mark(
            || id.to_string(),
            drawn.track,
            opacity,
            |window| {
                let name = || format!("{id}-thumb");
                window.with_mark(name, drawn.bar, opacity, |window| {
                    if opacity > 0. {
                        paint_thumb(drawn.bar, self.axis, lit, opacity, window);
                    }
                });
            },
        );
        if let Some(thumb) = &drawn.thumb {
            window.set_cursor_style(CursorStyle::OpenHand, thumb);
        }
        self.show_under_pointer(&drawn, over, window);
        self.take_presses(&drawn, window);
        if self.pill.held() {
            self.follow_pointer(drawn.geom, drawn.k, window);
        }
    }

    fn show_under_pointer(&self, drawn: &Drawn, over: Option<Hitbox>, window: &mut Window) {
        let view = window.current_view();
        let pill = self.pill.clone();
        let bar = drawn.pages.clone().or_else(|| drawn.thumb.clone());
        let outside = drawn.pages.is_none();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let on = |h: &Option<Hitbox>| h.as_ref().is_some_and(|h| h.is_hovered(window));
            let (hovered, near) = (on(&bar), on(&over));
            let bar = &mut pill.0.borrow_mut().bar;
            if (bar.hovered, bar.near) != (hovered, near) {
                let left = bar.near && !near;
                bar.set_near(near, now_ms());
                if left && outside {
                    bar.wake(now_ms());
                }
                bar.set_hovered(hovered, now_ms());
                cx.notify(view);
            }
        });
    }

    fn take_presses(&self, drawn: &Drawn, window: &mut Window) {
        let view = window.current_view();
        let (this, geom, k) = (self.clone(), drawn.geom, drawn.k);
        let (pages, thumb) = (drawn.pages.clone(), drawn.thumb.clone());
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                return;
            }
            let from = this.offset(k);
            let mut pill = this.pill.0.borrow_mut();
            if thumb.as_ref().is_some_and(|t| t.is_hovered(window)) {
                pill.glide = None;
                pill.bar.begin_drag(this.along(e.position) / k, from);
            } else if let Some(track) = pages.as_ref().filter(|t| t.is_hovered(window)) {
                let at = this.along(e.position - track.origin) / k;
                pill.bar.wake(now_ms());
                pill.glide = (geom.page_offset(from, at)).map(|to| (from, to, motion::now()));
            } else {
                return;
            }
            cx.stop_propagation();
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
    fades: Option<(u32, f32)>,
}

pub fn sideways(id: impl Into<ElementId>, frame: Div, content: impl IntoElement) -> Sideways {
    Sideways {
        id: id.into(),
        frame,
        content: content.into_any_element(),
        fades: None,
    }
}

impl Sideways {
    pub(super) fn fades(mut self, into: u32, over: f32) -> Self {
        self.fades = Some((into, over));
        self
    }
}

const FADES_FROM: Pixels = px(2.);

fn fade_at_the_end(scroll: ScrollHandle, (into, wide): (u32, f32)) -> impl IntoElement {
    let paint = move |bounds, (), window: &mut Window, _: &mut App| {
        if scroll.max_offset().x + scroll.offset().x > FADES_FROM {
            let into = color(into);
            let fades = gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(into.alpha(0.), 0.),
                gpui::linear_color_stop(into, 1.),
            );
            window.paint_quad(gpui::fill(bounds, fades));
        }
    };
    let fade = gpui::canvas(|_, _, _| {}, paint).size_full();
    (div().absolute().top_0().bottom_0().right_0().w(u(wide))).child(fade)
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
        let fade = (self.fades).map(|fades| fade_at_the_end(scroll.clone(), fades));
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
            .on_scroll(move |e, window, cx| {
                let by = e.delta.pixel_delta(window.line_height());
                if by.x.abs() > by.y.abs() && scroll.max_offset().x > px(0.) {
                    pill.stop_glide();
                    cx.stop_propagation();
                }
            })
            .child(scroller)
            .children(fade)
            .child(bar)
    }
}
