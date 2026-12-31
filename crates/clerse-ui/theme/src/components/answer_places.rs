use super::u;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, EntityId, Global, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Placement, Point, RenderOnce, Size,
    WeakEntity, Window, point, px,
};
use std::collections::HashMap;

const BESIDE_AN_ANSWER: f32 = 4.;
const OVER_THE_POINTER: f32 = 12.;
const ROUNDED_BY: Pixels = px(0.5);

struct AnswersAt {
    view: EntityId,
    view_was_at: Option<Bounds<Pixels>>,
    buttons: Vec<Bounds<Pixels>>,
}

#[derive(Default)]
struct AllAnswers {
    rows: Vec<WeakEntity<AnswersAt>>,
    views: HashMap<EntityId, Bounds<Pixels>>,
}

impl Global for AllAnswers {}

#[derive(IntoElement)]
pub(super) struct AnswerRow(pub Div);

impl RenderOnce for AnswerRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let row = window.use_keyed_state("answers", cx, |window, cx| {
            let this = cx.weak_entity();
            let rows = &mut cx.default_global::<AllAnswers>().rows;
            rows.retain(|row| row.upgrade().is_some());
            rows.push(this);
            AnswersAt {
                view: window.current_view(),
                view_was_at: None,
                buttons: vec![],
            }
        });
        self.0.on_children_prepainted(move |buttons, window, cx| {
            let clip = window.content_mask().bounds;
            let shown = buttons.iter().map(|button| button.intersect(&clip));
            let shown = shown.filter(|button| !button.is_empty()).collect();
            row.update(cx, |row, cx| {
                row.buttons = shown;
                row.view_was_at = view_is_at(row.view, cx);
            });
        })
    }
}

fn view_is_at(view: EntityId, cx: &App) -> Option<Bounds<Pixels>> {
    let all = cx.try_global::<AllAnswers>()?;
    all.views.get(&view).copied()
}

fn moved(was: Bounds<Pixels>, is: Bounds<Pixels>) -> Placement {
    let scale = is.size.width / was.size.width;
    Placement {
        offset: is.origin - was.origin.map(|v| v * scale),
        scale,
    }
}

fn answers_shown(cx: &App) -> Vec<Bounds<Pixels>> {
    let Some(AllAnswers { rows, .. }) = cx.try_global() else {
        return vec![];
    };
    let mut all = vec![];
    for row in rows.iter().filter_map(WeakEntity::upgrade) {
        let row = row.read(cx);
        let place = (row.view_was_at.zip(view_is_at(row.view, cx)))
            .map_or_default(|(was, is)| moved(was, is));
        all.extend(row.buttons.iter().map(|button| place.bounds(*button)));
    }
    all
}

pub struct NotesPlace {
    pub view: EntityId,
    pub drawn: AnyElement,
}

impl Element for NotesPlace {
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
        (self.drawn.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        is_at: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let views = &mut cx.default_global::<AllAnswers>().views;
        views.insert(self.view, is_at);
        self.drawn.prepaint(window, cx);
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
        self.drawn.paint(window, cx);
    }
}

struct Room<'a> {
    window: Size<Pixels>,
    pointer: Point<Pixels>,
    answers: &'a [Bounds<Pixels>],
    beside: Pixels,
    over: Pixels,
}

impl Room<'_> {
    fn is_free(&self, popup: &Bounds<Pixels>) -> bool {
        !self.answers.iter().any(|answer| answer.intersects(popup))
    }

    fn is_inside(&self, popup: &Bounds<Pixels>) -> bool {
        popup.left() >= -ROUNDED_BY
            && popup.top() >= -ROUNDED_BY
            && popup.right() <= self.window.width + ROUNDED_BY
            && popup.bottom() <= self.window.height + ROUNDED_BY
    }

    fn clear_spot(&self, popup: Bounds<Pixels>) -> Point<Pixels> {
        let Size { width, height } = popup.size;
        let above = point(popup.left(), self.pointer.y - self.over - height);
        let mut xs = vec![popup.left()];
        let mut ys = vec![popup.top()];
        for answer in self.answers {
            xs.extend([
                answer.left() - self.beside - width,
                answer.right() + self.beside,
            ]);
            ys.extend([
                answer.top() - self.beside - height,
                answer.bottom() + self.beside,
            ]);
        }
        let from_popup = |spot: &Point<Pixels>| {
            let covers_pointer = Bounds::new(*spot, popup.size).contains(&self.pointer);
            (covers_pointer, (*spot - popup.origin).magnitude())
        };
        let mut nearest: Vec<_> = (xs.iter())
            .flat_map(|x| ys.iter().map(|y| point(*x, *y)))
            .collect();
        nearest.sort_by(|a, b| {
            let (a, b) = (from_popup(a), from_popup(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        let on_whole_pixels =
            |spot: Point<Pixels>| popup.origin + (spot - popup.origin).map(|by| by.round());
        let fits = |spot: &Point<Pixels>| {
            let there = Bounds::new(*spot, popup.size);
            self.is_inside(&there) && self.is_free(&there)
        };
        let spot = [above].into_iter().chain(nearest);
        let spot = spot.map(on_whole_pixels).find(fits);
        spot.unwrap_or(popup.origin)
    }
}

struct ClearOfAnswers {
    pointer: Point<Pixels>,
    popup: AnyElement,
}

pub(super) fn clear_of_answers(
    pointer: Option<Point<Pixels>>,
    popup: impl IntoElement,
) -> AnyElement {
    let popup = popup.into_any_element();
    match pointer {
        Some(pointer) => ClearOfAnswers { pointer, popup }.into_any_element(),
        None => popup,
    }
}

impl Element for ClearOfAnswers {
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
        (self.popup.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        popup: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rem = window.rem_size();
        let room = Room {
            window: window.viewport_size(),
            pointer: self.pointer,
            answers: &answers_shown(cx),
            beside: u(BESIDE_AN_ANSWER).to_pixels(rem),
            over: u(OVER_THE_POINTER).to_pixels(rem),
        };
        let by = match room.is_free(&popup) {
            true => Point::default(),
            false => room.clear_spot(popup) - popup.origin,
        };
        window.with_element_offset(by, |window| self.popup.prepaint(window, cx));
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
        self.popup.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        AnyView, AppContext, Context, Entity, InteractiveElement, ParentElement, Render,
        StyleRefinement, Styled, TestAppContext, anchored, deferred, div, size,
    };

    fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn goes_to(pointer: (f32, f32), answers: &[Bounds<Pixels>]) -> (f32, f32) {
        let room = Room {
            window: size(px(800.), px(600.)),
            pointer: point(px(pointer.0), px(pointer.1)),
            answers,
            beside: px(4.),
            over: px(12.),
        };
        let spot = room.clear_spot(at(pointer.0, pointer.1 + 12., 200., 46.));
        (spot.x.into(), spot.y.into())
    }

    #[test]
    fn a_popup_goes_over_the_pointer_then_to_the_nearest_free_place() {
        let own = at(290., 320., 300., 26.);
        let over = goes_to((300., 300.), &[own]);
        assert_eq!(over, (300., 242.));
        let of_the_card_above = at(290., 230., 300., 26.);
        let under = goes_to((300., 300.), &[own, of_the_card_above]);
        assert_eq!(under, (300., 350.));
        let at_the_top = goes_to((300., 20.), &[at(290., 40., 300., 26.)]);
        assert_eq!(at_the_top, (300., 70.));
        let around = [at(290., 570., 100., 26.), at(290., 480., 100., 26.)];
        assert_eq!(goes_to((300., 550.), &around), (394., 520.));
        let beside = goes_to((300., 20.), &[at(290., 40., 100., 550.)]);
        assert_eq!(beside, (394., 32.));
    }

    #[test]
    fn a_popup_without_a_free_place_stays() {
        assert_eq!(
            goes_to((300., 300.), &[at(0., 0., 800., 600.)]),
            (300., 312.)
        );
    }

    #[test]
    fn a_popup_finds_a_free_place_at_every_display_scale() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let mut stays = vec![];
            for n in 0..400_u16 {
                let on_screen = |pixels: f32| pixels / scale;
                let n = f32::from(n);
                let popup = at(
                    on_screen(200. + n),
                    on_screen(300. + (n * 7.) % 100.),
                    on_screen(301. + n % 13.),
                    on_screen(57. + n % 5.),
                );
                let below = popup.top() + px(10.);
                let own = Bounds::new(point(px(0.), below), size(px(2000.), px(26.)));
                let room = Room {
                    window: size(px(2000.), px(1200.)),
                    pointer: popup.origin - point(px(0.), px(12.)),
                    answers: &[own],
                    beside: px(4.),
                    over: px(12.),
                };
                let spot = Bounds::new(room.clear_spot(popup), popup.size);
                if spot.intersects(&own) {
                    stays.push(popup);
                }
            }
            assert!(stays.is_empty(), "{} at scale {scale}", stays.len());
        }
    }

    #[test]
    fn a_popup_at_the_very_edge_of_the_window_is_inside() {
        let answers = [at(0., 100., 800., 26.)];
        let room = Room {
            window: size(px(800.), px(600.)),
            pointer: point(px(700.), px(90.)),
            answers: &answers,
            beside: px(4.),
            over: px(12.),
        };
        for (left, moves) in [(600., true), (600.4, true), (601., false)] {
            let spot = room.clear_spot(at(left, 102., 200., 46.));
            assert_eq!(spot.y != px(102.), moves, "{left}");
        }
    }

    struct Chat;

    impl Render for Chat {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            AnswerRow(div().child(div().w(px(300.)).h(px(26.))))
        }
    }

    struct Canvas {
        chat: Entity<Chat>,
        chat_y: f32,
    }

    impl Render for Canvas {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let chat = AnyView::from(self.chat.clone());
            let chat = NotesPlace {
                view: self.chat.entity_id(),
                drawn: (chat.cached(StyleRefinement::default().size_full())).into_any_element(),
            };
            let popup = div()
                .debug_selector(|| "popup".into())
                .w(px(200.))
                .h(px(46.));
            let popup = clear_of_answers(Some(point(px(50.), px(288.))), popup);
            div()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top(px(self.chat_y))
                        .w(px(300.))
                        .h(px(26.))
                        .child(chat),
                )
                .child(deferred(
                    anchored().position(point(px(50.), px(300.))).child(popup),
                ))
        }
    }

    #[gpui::test]
    fn a_popup_steps_aside_in_the_draw_in_which_a_chat_glides_under_it(cx: &mut TestAppContext) {
        let (canvas, cx) = cx.add_window_view(|_, cx| Canvas {
            chat: cx.new(|_| Chat),
            chat_y: 100.,
        });
        for (chat_y, popup_y) in [(100., 300.), (310., 230.), (500., 300.)] {
            cx.update(|window, cx| {
                canvas.update(cx, |canvas, _| canvas.chat_y = chat_y);
                window.draw(cx).clear(cx);
            });
            let popup = cx.debug_bounds("popup").expect("the popup is drawn");
            assert_eq!(popup, at(50., popup_y, 200., 46.), "chat at {chat_y}");
        }
    }
}
