use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, MouseButton, ParentElement, Pixels, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point, px,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabRowHit {
    Show(i64),
    Close(i64),
    Rename(i64),
    Hold(gpui::Point<gpui::Pixels>),
}

type TabRowHandler = Rc<dyn Fn(TabRowHit, &mut Window, &mut App)>;

type HoldTabHandler =
    Rc<dyn Fn(i64, gpui::Point<gpui::Pixels>, Bounds<gpui::Pixels>, &mut Window, &mut App)>;

type TabLaidHandler = Rc<dyn Fn(i64, Bounds<Pixels>, Pixels)>;

const ROW_GAP: f32 = 2.;
pub(super) const ROW_CLEAR: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabTone {
    Selected,
    Rest,
    Dim,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowTab {
    pub id: i64,
    pub label: SharedString,
    pub shown: bool,
    pub own: bool,
    pub mark: Option<SideMark>,
    pub tip: Option<SharedString>,
}

#[derive(IntoElement)]
pub struct TabRow {
    tone: TabTone,
    tabs: Vec<RowTab>,
    field: Option<AnyElement>,
    place: Option<TabRowPlace>,
    free: f32,
    all: EveryTab,
}

#[derive(Clone, Default)]
pub struct TabRowPlace(Rc<RefCell<Place>>);

#[derive(Default)]
struct Place {
    scroll: ScrollHandle,
    seen: Option<(i64, usize, Pixels)>,
    order: Rc<RefCell<Order>>,
    looks: HashMap<i64, TabLook>,
}

struct TabLook {
    grown: motion::Tween,
    fill: motion::Tween<gpui::Hsla>,
    ink: motion::Tween<gpui::Hsla>,
}

impl Place {
    fn look(
        &mut self,
        id: i64,
        (grown, fill, ink): (f32, gpui::Hsla, gpui::Hsla),
        now: f64,
    ) -> ((f32, gpui::Hsla, gpui::Hsla), bool) {
        let l = self.looks.entry(id).or_insert_with(|| TabLook {
            grown: motion::Tween::at_rest(grown),
            fill: motion::Tween::at_rest(fill),
            ink: motion::Tween::at_rest(ink),
        });
        l.grown.go(grown, now, motion::TAB_GROW);
        l.fill.go(fill, now, motion::TAB_TINT);
        l.ink.go(ink, now, motion::TAB_TINT);
        let runs = l.grown.running(now) || l.fill.running(now) || l.ink.running(now);
        let at = (l.grown.value(now), l.fill.value(now), l.ink.value(now));
        (at, runs)
    }

    fn follow(&mut self, i: usize, shown: (i64, usize), growing: bool) -> bool {
        let row = self.scroll.bounds();
        let Some(tab) = self.scroll.bounds_for_item(i) else {
            return false;
        };
        let seen = (shown.0, shown.1, row.size.width);
        if self.seen == Some(seen) {
            return false;
        }
        self.seen = (!growing).then_some(seen);
        let at = self.scroll.offset();
        let x = into_view(at.x, (tab.left(), tab.right()), (row.left(), row.right()));
        self.scroll.set_offset(point(x, at.y));
        x != at.x
    }
}

fn into_view(at: Pixels, tab: (Pixels, Pixels), row: (Pixels, Pixels)) -> Pixels {
    at.min(row.1 - tab.1).max(row.0 - tab.0).min(px(0.))
}

struct EveryTab {
    agent: AgentLook,
    name: &'static str,
    close_tip: &'static str,
    on: TabRowHandler,
    hold: Option<HoldTabHandler>,
    laid: Option<TabLaidHandler>,
    held: Option<i64>,
    mark: fn(SideMark, bool) -> AnyElement,
}

pub fn tab_row(
    name: &'static str,
    tone: TabTone,
    tabs: Vec<RowTab>,
    close_tip: &'static str,
    on: impl Fn(TabRowHit, &mut Window, &mut App) + 'static,
) -> TabRow {
    TabRow {
        tone,
        tabs,
        field: None,
        place: None,
        free: 0.,
        all: EveryTab {
            agent: AgentLook::Claude,
            name,
            close_tip,
            on: Rc::new(on),
            hold: None,
            laid: None,
            held: None,
            mark: side_mark,
        },
    }
}

impl TabRow {
    pub(super) fn agent(mut self, agent: AgentLook) -> Self {
        self.all.agent = agent;
        self
    }
    pub(super) fn marks(mut self, mark: fn(SideMark, bool) -> AnyElement) -> Self {
        self.all.mark = mark;
        self
    }
    pub fn field(mut self, field: Option<AnyElement>) -> Self {
        self.field = field;
        self
    }
    pub fn place(mut self, place: TabRowPlace) -> Self {
        self.place = Some(place);
        self
    }
    pub fn free_end(mut self) -> Self {
        self.free = STACK_ROW_FREE;
        self
    }
    pub fn on_hold_tab(
        mut self,
        f: impl Fn(i64, gpui::Point<gpui::Pixels>, Bounds<gpui::Pixels>, &mut Window, &mut App)
        + 'static,
    ) -> Self {
        self.all.hold = Some(Rc::new(f));
        self
    }
    pub fn on_laid(mut self, f: impl Fn(i64, Bounds<Pixels>, Pixels) + 'static) -> Self {
        self.all.laid = Some(Rc::new(f));
        self
    }
    pub fn held(mut self, id: Option<i64>) -> Self {
        self.all.held = id;
        self
    }
}

#[derive(Default)]
struct Order {
    ids: Vec<i64>,
    at: HashMap<i64, (f32, motion::Tween)>,
    start: Pixels,
}

impl Order {
    fn take(&mut self, tabs: &[RowTab]) -> bool {
        let same = |ids: &[i64]| ids.len() == tabs.len();
        if same(&self.ids) && self.ids.iter().zip(tabs).all(|(id, t)| *id == t.id) {
            return false;
        }
        let moved = same(&self.ids) && tabs.iter().all(|t| self.ids.contains(&t.id));
        self.ids.clear();
        self.ids.extend(tabs.iter().map(|t| t.id));
        self.at.retain(|id, _| self.ids.contains(id));
        moved
    }

    fn stand(&mut self, id: i64, x: f32, moved: bool, now: f64) -> (f32, bool) {
        let (was, off) = (self.at.entry(id)).or_insert((x, motion::Tween::at_rest(0.)));
        if moved {
            *off = motion::Tween::at_rest(*was + off.value(now) - x);
            off.go(0., now, motion::TAB_GROW);
        }
        *was = x;
        (off.value(now), off.running(now))
    }
}

struct Slot {
    id: i64,
    child: AnyElement,
    order: Rc<RefCell<Order>>,
    first: bool,
    moved: bool,
    room: f32,
    laid: Option<TabLaidHandler>,
}

impl gpui::Element for Slot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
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
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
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
        let z = f32::from(window.rem_size()) / 16.;
        let (off, runs) = {
            let mut order = self.order.borrow_mut();
            if self.first {
                order.start = bounds.left();
            }
            let x = f32::from(bounds.left() - order.start) / z;
            order.stand(self.id, x, self.moved, motion::now_ms())
        };
        if runs {
            window.request_animation_frame();
        }
        if let Some(laid) = &self.laid {
            let room = px(self.room * z);
            let mut tab = bounds;
            tab.size.width -= room;
            laid(self.id, tab, room + px(ROW_GAP * z));
        }
        window.with_element_offset(point(px(off * z), px(0.)), |w| self.child.prepaint(w, cx));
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
        self.child.paint(window, cx);
    }
}

pub(super) fn row_label(size: f32, c: gpui::Hsla, label: SharedString) -> Div {
    text_w(size, VIEWS_WIN_LABEL, WEIGHT_BOLD)
        .text_color(c)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(label)
}

fn stack_colours(t: &RowTab, tone: TabTone, agent: AgentLook) -> (u32, u32) {
    match (t.shown, tone) {
        (true, TabTone::Selected) => (agent.colours().bar, agent.colours().title),
        (true, TabTone::Rest) => (VIEW_TAB, VIEWS_WIN_LABEL),
        (true, TabTone::Dim) => (STACK_TAB_DIM_FILL, STACK_TAB_DIM_TEXT),
        (false, _) if t.own => (VIEW_CARD_OWN_TAB, VIEW_CARD_OWN_TEXT),
        (false, _) => (agent.grey(STACK_TAB_FILL), STACK_TAB_TEXT),
    }
}

fn tab_room(k: f32) -> f32 {
    STACK_TAB_ROOM + (STACK_TAB_SHOWN_ROOM - STACK_TAB_ROOM) * k
}

fn row_tab(
    t: RowTab,
    k: f32,
    (fill, ink): (gpui::Hsla, gpui::Hsla),
    field: Option<AnyElement>,
    all: &EveryTab,
) -> impl IntoElement + use<> {
    let (name, on, hold) = (all.name, &all.on, all.hold.clone());
    let hover_fill = color(all.agent.grey(STACK_TAB_HOVER_FILL));
    let x_hover = color(all.agent.grey(STACK_X_HOVER_BG));
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let (id, shown, own) = (t.id, t.shown, t.own);
    let hot = t.mark.is_some_and(SideMark::hot);
    let group = SharedString::from(format!("stack-tab-{id}"));
    let tail = STACK_TAIL * mix(STACK_TAIL_REST, 1.);
    let h = mix(STACK_TAB_H, TILE_TAB);
    let shape = move |fill: gpui::Hsla| {
        canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let z = f32::from(window.rem_size()) / 16.;
                let (w, h) = (b.size.width / px(z), b.size.height / px(z));
                let cover = if shown { VIEWS_WIN_BORDER_W } else { 0. };
                let o = shapes::stack_tab_outline(w, h, tail, cover);
                shapes::paint_curves(window, b, &o, z, fill, None);
            },
        )
        .size_full()
    };
    let bare = field.is_none();
    let text = field.unwrap_or_else(|| {
        row_label(TYPE_STACK_TAB, ink, t.label.clone())
            .h(u((TYPE_STACK_TAB * 1.25).ceil()))
            .font_weight(if shown { WEIGHT_BOLD } else { WEIGHT_SEMIBOLD })
            .when(!shown && !own && !hot, |d| {
                d.group_hover(group.clone(), |s| s.text_color(color(STACK_TAB_HOVER_TEXT)))
            })
            .into_any_element()
    });
    let x = {
        let on = on.clone();
        div()
            .id("stack-x")
            .debug_selector(move || format!("{name}-x-{id}"))
            .flex_none()
            .size(u(STACK_X))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(5.))
            .hover(move |s| s.bg(x_hover).opacity(1.))
            .tooltip(text_tip(all.close_tip))
            .keeps_press()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(TabRowHit::Close(id), w, cx);
            })
            .child(icon(Icon::X, u(11.), ink))
            .map(|d| match shown {
                true => d.opacity(0.8),
                false => d
                    .absolute()
                    .right_0()
                    .top(u(3.))
                    .bg(if own { fill } else { hover_fill })
                    .invisible()
                    .group_hover(group.clone(), gpui::Styled::visible),
            })
    };
    let on = on.clone();
    let place = hold
        .is_some()
        .then(|| Rc::new(Cell::new(Bounds::default())));
    let tab = div()
        .id(("stack-tab", id as usize))
        .debug_selector(move || format!("{name}-{id}"))
        .group(group.clone())
        .relative()
        .h(u(h))
        .min_w(u(STACK_TAB_MIN))
        .max_w(u(mix(STACK_TAB_MAX, STACK_TAB_SHOWN_MAX)))
        .pl(u(mix(9., 11.)))
        .pr(u(4.))
        .flex()
        .items_center()
        .gap(u(6.))
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(place.clone().map(|place| {
                    canvas(move |b, _, _| place.set(b), |_, _, _, _| {})
                        .absolute()
                        .size_full()
                }))
                .child(shape(fill)),
        )
        .when(!shown && !own, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .invisible()
                    .group_hover(group.clone(), gpui::Styled::visible)
                    .child(shape(hover_fill)),
            )
        })
        .children(t.mark.map(|m| div().relative().child((all.mark)(m, shown))))
        .child(div().flex_1().min_w_0().flex().child(text))
        .when(bare, |d| d.child(x))
        .when_some(t.tip, |d, tip| d.tooltip(text_tip(tip)))
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            if let (Some(hold), Some(place), true) = (&hold, &place, bare && e.click_count == 1) {
                hold(id, e.position, place.get(), w, cx);
            }
        })
        .on_click(move |e, w, cx| {
            let hit = match e.click_count() {
                2 => TabRowHit::Rename(id),
                _ => TabRowHit::Show(id),
            };
            on(hit, w, cx);
        });
    let slot = match shown {
        true => div().flex_none(),
        false => div()
            .flex_shrink_1()
            .min_w(u(STACK_TAB_MIN + STACK_TAB_ROOM)),
    };
    slot.pr(u(tab_room(k)))
        .when(all.held == Some(id), |d| d.opacity(PULLED_OPACITY))
        .child(tab)
}

impl RenderOnce for TabRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (tone, tabs, mut field, all) = (self.tone, self.tabs, self.field, self.all);
        let name = all.name;
        let shown = tabs.iter().position(|t| t.shown).unwrap_or(0);
        let place = self.place.unwrap_or_else(|| {
            let kept = window.use_keyed_state("stack-place", cx, |_, _| TabRowPlace::default());
            kept.read(cx).clone()
        });
        let at = tabs.get(shown).map(|t| (t.id, tabs.len()));
        let (handle, order, moved) = {
            let mut p = place.0.borrow_mut();
            p.looks.retain(|id, _| tabs.iter().any(|t| t.id == *id));
            let moved = p.order.borrow_mut().take(&tabs);
            (p.scroll.clone(), p.order.clone(), moved)
        };
        let now = motion::now_ms();
        let mut moves = false;
        let row: Vec<AnyElement> = (tabs.into_iter().enumerate())
            .map(|(i, t)| {
                let (fill, mut ink) = stack_colours(&t, tone, all.agent);
                if !t.shown && t.mark.is_some_and(SideMark::hot) {
                    ink = SIDE_HOT_TEXT;
                }
                let to = (if t.shown { 1. } else { 0. }, color(fill), color(ink));
                let ((k, fill, ink), runs) = place.0.borrow_mut().look(t.id, to, now);
                moves |= runs;
                let field = if t.shown { field.take() } else { None };
                Slot {
                    id: t.id,
                    order: order.clone(),
                    first: i == 0,
                    moved,
                    room: tab_room(k),
                    laid: all.laid.clone(),
                    child: row_tab(t, k, (fill, ink), field, &all).into_any_element(),
                }
                .into_any_element()
            })
            .collect();
        if moves {
            window.request_animation_frame();
        }
        let (end, scrolls) = (self.free, handle.clone());
        let free = all.on;
        div()
            .on_children_prepainted(move |_, window, _| {
                let follows = at.is_some_and(|at| place.0.borrow_mut().follow(shown, at, moves));
                if follows {
                    window.request_animation_frame();
                }
            })
            .id("stack-row")
            .debug_selector(move || format!("{name}-row"))
            .w_full()
            .h(u(TILE_TAB))
            .pr(u(end))
            .flex()
            .items_end()
            .gap(u(ROW_GAP))
            .overflow_x_scroll()
            .track_scroll(&handle)
            .on_scroll(move |_, _, cx| {
                if scrolls.max_offset().x > px(0.) {
                    cx.stop_propagation();
                }
            })
            .cursor(gpui::CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                free(TabRowHit::Hold(e.position), w, cx);
            })
            .children(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(ids: &[i64]) -> Vec<RowTab> {
        let tab = |id: &i64| RowTab {
            id: *id,
            label: "Views".into(),
            shown: false,
            own: false,
            mark: None,
            tip: None,
        };
        ids.iter().map(tab).collect()
    }

    #[test]
    fn a_row_scrolls_no_further_than_the_shown_tab_needs() {
        let x = |at: f32, l: f32, r: f32| {
            f32::from(into_view(px(at), (px(l), px(r)), (px(10.), px(110.))))
        };
        assert_eq!(x(0., 20., 90.), 0.);
        assert_eq!(x(0., 90., 150.), -40., "its end");
        assert_eq!(x(-80., 40., 100.), -30., "its start");
        assert_eq!(x(0., 60., 200.), -50., "too wide: its start");
    }

    #[test]
    fn tabs_glide_to_a_new_order_only() {
        if motion::disabled() {
            return;
        }
        let mut o = Order::default();
        assert!(!o.take(&tabs(&[1, 2])));
        assert_eq!(o.stand(1, 0., false, 0.), (0., false));
        assert_eq!(o.stand(2, 100., false, 0.), (0., false));
        assert!(!o.take(&tabs(&[1, 2])));
        assert_eq!(o.stand(2, 120., false, 10.), (0., false), "tab 1 grew");
        assert!(o.take(&tabs(&[2, 1])));
        assert_eq!(o.stand(2, 0., true, 1000.), (120., true));
        assert_eq!(o.stand(1, 90., true, 1000.), (-90., true));
        let (mid, _) = o.stand(1, 90., false, 1060.);
        assert!(mid > -90. && mid < 0.);
        assert!(o.take(&tabs(&[1, 2])));
        let (back, _) = o.stand(1, 0., true, 1060.);
        assert!((back - (90. + mid)).abs() < 0.01);
        assert_eq!(o.stand(1, 0., false, 1300.), (0., false));
        assert!(!o.take(&tabs(&[1, 2, 3])) && !o.take(&tabs(&[1, 3])));
    }
}
