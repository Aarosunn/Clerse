use super::u;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, EntityId, Global, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Placement, Point, RenderOnce, Size,
    WeakEntity, Window, point,
};

const BESIDE_AN_ANSWER: f32 = 4.;
const OVER_THE_POINTER: f32 = 12.;

struct AnswersAt {
    view: EntityId,
    buttons: Vec<Bounds<Pixels>>,
    is_of_this_draw: bool,
}

#[derive(Default)]
struct AllAnswers(Vec<WeakEntity<AnswersAt>>);

impl Global for AllAnswers {}

#[derive(IntoElement)]
pub(super) struct AnswerRow(pub Div);

impl RenderOnce for AnswerRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let row = window.use_keyed_state("answers", cx, |window, cx| {
            let this = cx.weak_entity();
            let all = &mut cx.default_global::<AllAnswers>().0;
            all.retain(|row| row.upgrade().is_some());
            all.push(this);
            AnswersAt {
                view: window.current_view(),
                buttons: vec![],
                is_of_this_draw: false,
            }
        });
        self.0.on_children_prepainted(move |buttons, window, cx| {
            let clip = window.content_mask().bounds;
            let shown = buttons.iter().map(|button| button.intersect(&clip));
            let shown = shown.filter(|button| !button.is_empty()).collect();
            row.update(cx, |row, _| {
                row.buttons = shown;
                row.is_of_this_draw = true;
            });
            let row = row.downgrade();
            cx.defer(move |cx| {
                if let Some(row) = row.upgrade() {
                    row.update(cx, |row, _| row.is_of_this_draw = false);
                }
            });
        })
    }
}

fn answers_shown(window: &Window, cx: &App) -> Vec<Bounds<Pixels>> {
    let Some(AllAnswers(rows)) = cx.try_global() else {
        return vec![];
    };
    let mut all = vec![];
    for row in rows.iter().filter_map(WeakEntity::upgrade) {
        let row = row.read(cx);
        let moved = match row.is_of_this_draw {
            true => Placement::default(),
            false => window.cached_view_place(row.view),
        };
        all.extend(row.buttons.iter().map(|button| moved.bounds(*button)));
    }
    all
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
        let window = Bounds::new(Point::default(), self.window);
        popup.intersect(&window) == *popup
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
        let fits = |spot: &Point<Pixels>| {
            let there = Bounds::new(*spot, popup.size);
            self.is_inside(&there) && self.is_free(&there)
        };
        let spot = [above].into_iter().chain(nearest).find(fits);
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
            answers: &answers_shown(window, cx),
            beside: u(BESIDE_AN_ANSWER).to_pixels(rem),
            over: u(OVER_THE_POINTER).to_pixels(rem),
        };
        let by = match room.is_free(&popup) {
            true => Point::default(),
            false => (room.clear_spot(popup) - popup.origin).map(|by| by.round()),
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
    use gpui::{px, size};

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
}
