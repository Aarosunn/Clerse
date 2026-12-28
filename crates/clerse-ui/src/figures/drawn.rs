use clerse_genui::node::Button;
use clerse_genui::paint::{Place, paint};
use clerse_theme::components::{AgentLook, KeepsPress as _};
use clerse_theme::motion;
use clerse_theme::tokens::{FIGURE_LINE_HOVER, TYPE_BODY, color, u};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Div, Element, ElementId, EntityId, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, MouseButton,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Style, Styled as _,
    Window, canvas, div, px, relative, size,
};

use super::shown::Shown;
use super::{FigureGrab, Key, OnGrab, Shared};

const AROUND: f32 = 6.;
const HELD_OPACITY: f32 = 0.35;

pub(super) struct InPlace {
    pub figures: Shared,
    pub key: Key,
    pub name: String,
    pub source: String,
    pub ended: bool,
    pub goes_on: bool,
    pub size: f32,
    pub agent: AgentLook,
    pub on_grab: Option<OnGrab>,
    pub held: bool,
    pub code: Option<AnyElement>,
    pub drawn: Option<AnyElement>,
}

impl InPlace {
    fn scale(&self, window: &Window) -> f32 {
        f32::from(window.rem_size()) / 16. * self.size / TYPE_BODY
    }

    fn at_rest(&self) -> impl IntoElement + use<> {
        let (figures, key, agent) = (self.figures.clone(), self.key.clone(), self.agent);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if let Some(shown) = figures.borrow().shown.get(&key) {
                    draw(shown, agent, bounds, window, cx);
                }
            },
        )
        .size_full()
    }

    fn moving(&self, window: &Window) -> impl IntoElement + use<> {
        let (figures, key, agent) = (self.figures.clone(), self.key.clone(), self.agent);
        let (view, laid_out) = (window.current_view(), self.height());
        gpui::live(move |bounds, window, cx| {
            let mut figures = figures.borrow_mut();
            let Some(shown) = figures.shown.get_mut(&key) else {
                return;
            };
            shown.advance(motion::now());
            draw(shown, agent, bounds, window, cx);
            if shown.moving() {
                window.request_animation_frame();
            }
            if !shown.moving() || shown.height() != laid_out {
                cx.defer(move |cx| cx.notify(view));
            }
        })
        .size_full()
    }

    fn buttons(&self, bounds: Bounds<Pixels>, view: EntityId) -> Vec<impl IntoElement + use<>> {
        let shared = self.figures.borrow();
        let Some(shown) = shared.shown.get(&self.key) else {
            return vec![];
        };
        let figure = shown.figure();
        let scale = f32::from(bounds.size.width) / figure.width().max(1.);
        let line = color(self.agent.grey(FIGURE_LINE_HOVER));
        let button = |(at, button): &([f32; 4], Button)| {
            let &Button { walk, on, to } = button;
            let [x, y, w, h] = at.map(|v| px(v * scale));
            let side = if on { "on" } else { "back" };
            let name = format!("{side}-{}-{}-{walk}", self.key.0, self.key.1);
            let (figures, key) = (self.figures.clone(), self.key.clone());
            let area = div()
                .id(SharedString::from(name.clone()))
                .absolute()
                .left(x)
                .top(y)
                .w(w)
                .h(h)
                .keeps_press();
            if to.is_none() {
                return area.cursor_default();
            }
            area.debug_selector(|| name)
                .rounded(px(7. * scale))
                .cursor_pointer()
                .border_1()
                .border_color(gpui::transparent_black())
                .hover(move |s| s.border_color(line))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    figures.borrow_mut().turn(&key, walk, on, window);
                    cx.notify(view);
                })
        };
        figure.buttons().iter().map(button).collect()
    }

    fn to_grab(&self, bounds: Bounds<Pixels>, window: &Window) -> Div {
        let whole = div().size_full().relative();
        let Some(on_grab) = self.on_grab.clone() else {
            return whole;
        };
        let group = SharedString::from(format!("figure-{}-{}", self.key.0, self.key.1));
        let row = self.key.0;
        let name = format!("figure-{}-{}.{}", row.node, row.n, self.key.1);
        let grab = FigureGrab {
            block: self.name.clone(),
            source: self.source.clone(),
            ended: self.ended,
            seen: bounds.intersect(&window.content_mask().bounds),
            size: (bounds.size.width.into(), bounds.size.height.into()),
            at: bounds.origin,
        };
        let line = color(self.agent.grey(FIGURE_LINE_HOVER));
        let outline = div()
            .absolute()
            .inset(u(-AROUND))
            .rounded(u(16.))
            .border_1()
            .border_color(gpui::transparent_black())
            .group_hover(group.clone(), move |s| s.border_color(line));
        whole
            .group(group)
            .debug_selector(|| name)
            .when(self.ended, |d| d.cursor_grab().child(outline))
            .when(self.held, |d| d.opacity(HELD_OPACITY))
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                if e.modifiers.control {
                    return;
                }
                let at = e.position;
                on_grab(row, FigureGrab { at, ..grab.clone() }, w, cx);
                cx.stop_propagation();
            })
    }

    fn height(&self) -> f32 {
        let figures = self.figures.borrow();
        figures.shown.get(&self.key).map_or(0., Shown::height)
    }
}

fn draw(
    shown: &Shown,
    agent: AgentLook,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let figure = shown.figure();
    let place = Place {
        at: (bounds.left().into(), bounds.top().into()),
        scale: f32::from(bounds.size.width) / figure.width().max(1.),
    };
    let look = (figure.pulse(), agent);
    paint(&figure.frame(), place, bounds, look, window, cx);
}

impl Element for InPlace {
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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let ruler = self.figures.borrow_mut().ruler(window);
        let draws = (self.figures.borrow_mut()).show(&self.key, &self.source, self.ended, &ruler);
        (self.figures.borrow_mut()).hold_buttons(&self.key, self.goes_on, &ruler);
        if !draws && let Some(code) = &mut self.code {
            return (code.request_layout(window, cx), ());
        }
        self.code = None;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let (figures, key, scale) = (self.figures.clone(), self.key.clone(), self.scale(window));
        let id = window.request_measured_layout(style, move |known, room, _, _| {
            let room = match room.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            };
            let Some(width) = known.width.or(room) else {
                return size(px(0.), px(0.));
            };
            let units = f32::from(width) / scale;
            let height = figures.borrow_mut().fit(&key, units, &ruler);
            size(width, px(height * scale))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(code) = &mut self.code {
            code.prepaint(window, cx);
            return;
        }
        let moving = (self.figures.borrow().shown.get(&self.key)).is_some_and(Shown::moving);
        let figure = match moving {
            true => self.moving(window).into_any_element(),
            false => self.at_rest().into_any_element(),
        };
        let mut drawn = self
            .to_grab(bounds, window)
            .child(figure)
            .children(self.buttons(bounds, window.current_view()))
            .into_any_element();
        let room = bounds.size.map(AvailableSpace::Definite);
        drawn.prepaint_as_root(bounds.origin, room, window, cx);
        self.drawn = Some(drawn);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(el) = self.code.as_mut().or(self.drawn.as_mut()) {
            el.paint(window, cx);
        }
    }
}
