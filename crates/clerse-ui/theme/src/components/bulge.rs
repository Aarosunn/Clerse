use super::*;
use crate::motion::{self, Tween};
use crate::shapes::{self, CardSide, Outline};
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, Stateful, Styled, Window, canvas, deferred, div, point,
    prelude::FluentBuilder, px, size,
};
use std::{cell::Cell, rc::Rc};

pub const BULGE_H: f32 = 52.;
pub const BULGE_FILLET: f32 = 12.;
pub const BULGE_LEAD: f32 = 12.;
const CARD_JOIN: f32 = 11.;

#[derive(Debug, Clone, PartialEq)]
pub struct BulgeRow<K> {
    pub key: K,
    pub label: SharedString,
    pub note: Option<SharedString>,
    pub count: Option<u32>,
    pub alert: bool,
    pub middle: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct BulgeFrame<K> {
    row: BulgeRow<K>,
    leaving: bool,
    reveal: f32,
    middle: f32,
    width: Option<f32>,
    ink: f32,
    moving: bool,
}

#[derive(Debug, Clone)]
struct BulgeMotion<K> {
    row: Option<BulgeRow<K>>,
    open: bool,
    reveal: Tween,
    middle: Tween,
    label: Tween,
    glide: Option<(f32, f64)>,
}

impl<K> Default for BulgeMotion<K> {
    fn default() -> Self {
        Self {
            row: None,
            open: false,
            reveal: Tween::at_rest(0.),
            middle: Tween::at_rest(0.),
            label: Tween::at_rest(1.),
            glide: None,
        }
    }
}

impl<K: Clone + PartialEq> BulgeMotion<K> {
    fn aim(&mut self, target: Option<BulgeRow<K>>, natural: f32, now: f64) {
        let out = self.reveal.value(now);
        match target {
            Some(row) => {
                let showing = self.row.as_ref().filter(|_| out > 0.);
                match showing {
                    Some(old) if old.key != row.key => {
                        let width = self.width(natural, now).unwrap_or(natural);
                        self.glide = Some((width, now));
                        self.middle.go(row.middle, now, motion::BULGE_GLIDE);
                        self.label = Tween::at_rest(0.);
                        self.label.go(1., now, motion::BULGE_LABEL);
                    }
                    Some(_) => {
                        if row.middle != self.middle.target() {
                            self.middle = Tween::at_rest(row.middle);
                        }
                    }
                    None => {
                        self.middle = Tween::at_rest(row.middle);
                        self.label = Tween::at_rest(1.);
                        self.glide = None;
                    }
                }
                self.row = Some(row);
                self.open = true;
                self.reveal.go(1., now, motion::BULGE_OUT);
            }
            None if self.open => {
                self.open = false;
                self.reveal.go(0., now, motion::BULGE_BACK);
            }
            None => {}
        }
    }

    fn width(&self, natural: f32, now: f64) -> Option<f32> {
        let (from, at) = self.glide?;
        let e = motion::BULGE_GLIDE.at((now - at) as f32);
        (e < 1.).then_some(from + (natural - from) * e)
    }

    fn frame(&self, natural: f32, now: f64) -> Option<BulgeFrame<K>> {
        let row = self.row.clone()?;
        let reveal = self.reveal.value(now);
        let moving = self.reveal.running(now)
            || self.middle.running(now)
            || self.label.running(now)
            || self.width(natural, now).is_some();
        if !self.open && !moving {
            return None;
        }
        Some(BulgeFrame {
            row,
            leaving: !self.open,
            reveal,
            middle: self.middle.value(now),
            width: self.width(natural, now),
            ink: self.label.value(now),
            moving,
        })
    }
}

type BulgeBody<K> = Box<dyn FnOnce(&K) -> Stateful<Div>>;

#[derive(IntoElement)]
pub struct Bulge<K: Clone + PartialEq + 'static> {
    name: &'static str,
    target: Option<BulgeRow<K>>,
    edge: f32,
    fill: Hsla,
    card: Option<CardSide>,
    label_max: Option<f32>,
    covered: bool,
    body: BulgeBody<K>,
}

pub fn bulge<K: Clone + PartialEq + 'static>(
    name: &'static str,
    target: Option<BulgeRow<K>>,
    edge: f32,
    fill: Hsla,
    body: impl FnOnce(&K) -> Stateful<Div> + 'static,
) -> Bulge<K> {
    Bulge {
        name,
        target,
        edge,
        fill,
        card: None,
        label_max: None,
        covered: false,
        body: Box::new(body),
    }
}

impl<K: Clone + PartialEq + 'static> Bulge<K> {
    pub fn covered(mut self, covered: bool) -> Self {
        self.covered = covered;
        self
    }

    pub fn grows_from(mut self, card: CardSide) -> Self {
        self.card = Some(card);
        self
    }

    pub fn label_max(mut self, width: f32) -> Self {
        self.label_max = Some(width);
        self
    }

    fn element(self, f: BulgeFrame<K>, natural: Rc<Cell<f32>>) -> AnyElement {
        let width = f.width.unwrap_or(natural.get());
        let left = self.edge - BULGE_LEAD;
        let card = self.card;
        let behind = card.map_or(0., |c| f.reveal * (left - (c.right - c.radius)));
        let out = (f.reveal < 1.).then_some(behind + f.reveal * width);
        let body = (!f.leaving).then(|| {
            (self.body)(&f.row.key)
                .absolute()
                .top(u(BULGE_FILLET))
                .right_0()
                .when_some(card, |d, c| d.left(u(behind + c.right - left)))
                .h(u(BULGE_H))
                .occlude()
                .cursor_pointer()
        });
        let name = self.name;
        let (edge, top) = (self.edge, f.middle - BULGE_H / 2. - BULGE_FILLET);
        let outline = move |b| bulge_outline(b, card, edge, top);
        deferred(
            div()
                .debug_selector(move || name.into())
                .absolute()
                .left(u(left - behind))
                .pl(u(behind))
                .top(u(top))
                .flex()
                .overflow_hidden()
                .when_some(out, |d, w| d.w(u(w)))
                .child(bulge_shape(&f, self.fill, outline, self.label_max, natural))
                .children(body),
        )
        .with_priority(1)
        .into_any_element()
    }
}

impl<K: Clone + PartialEq + 'static> RenderOnce for Bulge<K> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::Name(format!("{}-motion", self.name).into());
        let state = window.use_keyed_state(id, cx, |_, _| {
            (BulgeMotion::<K>::default(), Rc::new(Cell::new(0_f32)))
        });
        let natural = state.read(cx).1.clone();
        if self.covered {
            state.update(cx, |(m, _), _| *m = BulgeMotion::default());
        }
        let target = self.target.take();
        let frame = if motion::disabled() {
            target.map(|row| BulgeFrame {
                middle: row.middle,
                row,
                leaving: false,
                reveal: 1.,
                width: None,
                ink: 1.,
                moving: false,
            })
        } else {
            let now = motion::now_ms();
            state.update(cx, |(m, natural), _| {
                m.aim(target, natural.get(), now);
                m.frame(natural.get(), now)
            })
        };
        if frame.as_ref().is_some_and(|f| f.moving) {
            window.request_animation_frame();
        }
        match frame {
            Some(f) => self.element(f, natural),
            None => div().absolute().into_any_element(),
        }
    }
}

fn bulge_outline(b: Bounds<Pixels>, card: Option<CardSide>, edge: f32, top: f32) -> Outline {
    let k = f32::from(b.size.height) / (BULGE_H + 2. * BULGE_FILLET);
    let radius = BULGE_FILLET * k;
    let body = Bounds::new(
        b.origin + point(px(0.), px(radius)),
        size(b.size.width, px(BULGE_H * k)),
    );
    let Some(card) = card else {
        return shapes::rail_drawer(body, px(radius), px(radius));
    };
    let x = |v: f32| f32::from(b.origin.x) + (v - edge) * k;
    let y = |v: f32| f32::from(b.origin.y) + (v - top) * k;
    let card = CardSide {
        right: x(card.right),
        top: y(card.top),
        bottom: y(card.bottom),
        radius: card.radius * k,
    };
    shapes::card_popout(card, body.map(f32::from), radius, CARD_JOIN * k)
}

fn bulge_shape<K>(
    f: &BulgeFrame<K>,
    fill: Hsla,
    outline: impl Fn(Bounds<Pixels>) -> Outline + 'static,
    label_max: Option<f32>,
    natural: Rc<Cell<f32>>,
) -> Div {
    let shape = canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            if let Some(path) = outline(b).to_path(None) {
                window.paint_path(path, fill);
            }
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .left(u(BULGE_LEAD));
    let (width, ink, row) = (f.width, f.ink, &f.row);
    let label = row.label.clone();
    let measure = canvas(
        move |b, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            natural.set(f32::from(b.size.width) / scale + BULGE_LEAD);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    div()
        .relative()
        .flex_none()
        .pl(u(BULGE_LEAD))
        .h(u(BULGE_H + 2. * BULGE_FILLET))
        .when_some(width, |d, w| d.w(u(w)))
        .flex()
        .items_center()
        .child(shape)
        .child(
            div()
                .relative()
                .flex_none()
                .pl(u(6.))
                .pr(u(18.))
                .flex()
                .items_center()
                .gap(u(12.))
                .opacity(ink)
                .child(measure)
                .child(
                    text(TYPE_BODY, TEXT)
                        .debug_selector(move || format!("bulge-name-{label}"))
                        .when_some(label_max, |d, w| d.max_w(u(w)).truncate())
                        .child(row.label.clone()),
                )
                .children(row.note.clone().map(|note| {
                    let named = note.clone();
                    text(TYPE_META, TEXT_HINT)
                        .debug_selector(move || format!("bulge-note-{named}"))
                        .when_some(label_max, |d, w| d.max_w(u(w / 2.)).truncate())
                        .child(note)
                }))
                .children(row.count.map(|n| {
                    if row.alert {
                        side_badge(n).into_any_element()
                    } else {
                        mono(TYPE_META, TEXT_HINT)
                            .child(SharedString::from(n.to_string()))
                            .into_any_element()
                    }
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: usize, middle: f32) -> BulgeRow<usize> {
        BulgeRow {
            key,
            note: None,
            label: "Recent".into(),
            count: None,
            alert: false,
            middle,
        }
    }

    #[test]
    fn it_slides_out_over_240_ms_and_back_over_180() {
        if motion::disabled() {
            return;
        }
        let mut m = BulgeMotion::default();
        assert_eq!(m.frame(100., 0.), None);
        m.aim(Some(row(0, 0.)), 0., 1000.);
        assert_eq!(m.frame(100., 1000.).unwrap().reveal, 0.);
        let half = m.frame(100., 1120.).unwrap();
        assert!(half.reveal > 0.5 && half.reveal < 1. && half.moving);
        let out = m.frame(100., 1240.).unwrap();
        assert_eq!((out.reveal, out.moving, out.leaving), (1., false, false));
        m.aim(None, 100., 2000.);
        let going = m.frame(100., 2090.).unwrap();
        assert!(going.leaving && going.reveal > 0.5, "{}", going.reveal);
        assert_eq!(m.frame(100., 2180.), None);
    }

    #[test]
    fn another_row_makes_it_glide_and_cross_fade_its_label() {
        if motion::disabled() {
            return;
        }
        let mut m = BulgeMotion::default();
        m.aim(Some(row(0, 0.)), 0., 0.);
        m.aim(Some(row(1, 38.)), 100., 1000.);
        let start = m.frame(160., 1000.).unwrap();
        assert_eq!((start.middle, start.ink, start.width), (0., 0., Some(100.)));
        let mid = m.frame(160., 1110.).unwrap();
        assert!(mid.middle > 19. && mid.middle < 38.);
        assert!(mid.width.unwrap() > 100. && mid.width.unwrap() < 160.);
        assert_eq!(mid.reveal, 1.);
        let end = m.frame(160., 1220.).unwrap();
        assert_eq!((end.middle, end.ink, end.width), (38., 1., None));
        m.aim(Some(row(1, 20.)), 160., 2000.);
        assert_eq!(m.frame(160., 2000.).unwrap().middle, 20.);
    }
}
