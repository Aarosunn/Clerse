use clerse_theme::tokens::{SECTION_LINE_WIDTH, SECTION_TAB};

use crate::canvas::relax::{self, Dir, GAP};
use crate::canvas::scene::{Rect, SectionId};

pub const MAIN: SectionId = 10;

pub fn chat_section(i: usize) -> SectionId {
    MAIN + i as SectionId
}

pub const FLOW_X: f32 = 368.;
pub const FLOW_Y: f32 = 112.;

const NEW_CHAT_GAP: f32 = 120.;

pub fn next_top(bottom: f32) -> f32 {
    bottom + NEW_CHAT_GAP
}

pub const CHAT_MAX_W: f32 = 860.;
pub const CHAT_MIN_W: f32 = 390.;
pub const NEW_CHAT: (f32, f32) = (CHAT_MAX_W, 900.);

pub const NEIGHBOURS_UNSEEN_FROM_ZOOM: f32 = 0.33;
const FIT_OFF_MIDDLE_PX: f32 = 12.;

#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub place: Option<u8>,
    pub size: (f32, f32),
    pub chat_middle: (f32, f32),
    pub loose_from_corner: Vec<Rect>,
}

impl Standing {
    fn centred(&self) -> (f32, f32) {
        (-self.chat_middle.0.round(), -self.chat_middle.1.round())
    }

    fn section_and_cards(&self, at: (f32, f32)) -> Vec<Rect> {
        let with_title = Rect {
            x: 0.,
            y: -SECTION_TAB,
            w: self.size.0,
            h: self.size.1 + SECTION_TAB,
        };
        (std::iter::once(&with_title).chain(&self.loose_from_corner))
            .map(|r| whole_units(r.moved(at)))
            .collect()
    }
}

fn whole_units(r: Rect) -> Rect {
    let (x, y) = (r.x.floor(), r.y.floor());
    Rect {
        x,
        y,
        w: (r.x + r.w).ceil() - x,
        h: (r.y + r.h).ceil() - y,
    }
}

pub(crate) const PLACES: usize = 5;
pub(crate) const MIDDLE: u8 = 0;

pub fn stand_as_a_plus(chats: &[Standing], view: (f32, f32)) -> Vec<(f32, f32)> {
    let mut seats = [None::<usize>; PLACES];
    let mut left_over = vec![];
    for (i, c) in chats.iter().enumerate() {
        match c.place.and_then(|p| seats.get_mut(usize::from(p))) {
            Some(seat @ None) => *seat = Some(i),
            _ => left_over.push(i),
        }
    }
    left_over.retain(|&i| match seats.iter_mut().find(|s| s.is_none()) {
        Some(seat) => {
            *seat = Some(i);
            false
        }
        None => true,
    });

    let [middle, top, right, bottom, left] = seats;
    let arms = [
        (top, Dir::Up),
        (bottom, Dir::Down),
        (right, Dir::Right),
        (left, Dir::Left),
    ];
    let outside = (arms.into_iter())
        .filter_map(|(seat, dir)| Some((seat?, dir)))
        .chain(left_over.into_iter().map(|i| (i, Dir::Right)));

    let mut out: Vec<_> = chats.iter().map(Standing::centred).collect();
    let mut taken = vec![kept_free_around_the_middle(view)];
    taken.extend(
        middle
            .into_iter()
            .flat_map(|i| chats[i].section_and_cards(out[i])),
    );
    for (i, dir) in outside {
        let own = chats[i].section_and_cards(out[i]);
        let (far, (dx, dy)) = (relax::clr(&taken, &own, dir), dir.sign());
        let by = (dx * far, dy * far);
        out[i] = (out[i].0 + by.0, out[i].1 + by.1);
        taken.extend(own.into_iter().map(|r| r.moved(by)));
    }
    out
}

fn kept_free_around_the_middle(view: (f32, f32)) -> Rect {
    let seen = |len: f32| len / (2. * NEIGHBOURS_UNSEEN_FROM_ZOOM) + SECTION_LINE_WIDTH / 2.;
    let half = |len: f32| seen(len).ceil() - GAP;
    let (w, h) = (half(view.0), half(view.1 + 2. * FIT_OFF_MIDDLE_PX));
    Rect {
        x: -w,
        y: -h,
        w: 2. * w,
        h: 2. * h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy)]
    struct SidesWithTitle {
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    }

    impl SidesWithTitle {
        fn of(c: &Standing, (x, y): (f32, f32)) -> SidesWithTitle {
            SidesWithTitle {
                left: x,
                top: y - SECTION_TAB,
                right: x + c.size.0,
                bottom: y + c.size.1,
            }
        }
    }

    fn chat(place: Option<u8>, w: f32, h: f32) -> Standing {
        Standing {
            place,
            size: (w, h),
            chat_middle: (444., h / 2. - 1.),
            loose_from_corner: vec![],
        }
    }

    fn boxes(all: &[Standing], view: (f32, f32)) -> Vec<SidesWithTitle> {
        let at = stand_as_a_plus(all, view);
        all.iter()
            .zip(at)
            .map(|(c, at)| SidesWithTitle::of(c, at))
            .collect()
    }

    fn apart(a: &SidesWithTitle, b: &SidesWithTitle) -> f32 {
        let across = (b.left - a.right).max(a.left - b.right);
        across.max((b.top - a.bottom).max(a.top - b.bottom))
    }

    fn assert_apart(all: &[SidesWithTitle]) {
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(apart(a, b) >= GAP - 0.01, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn left_and_right_make_room_for_a_wide_top() {
        let mut all: Vec<_> = (0..5).map(|p| chat(Some(p), 888., 926.)).collect();
        let narrow = boxes(&all, (600., 400.));
        all[1].size.0 = 3000.;
        all[2].size.1 = 3000.;
        all[2].chat_middle.1 = 1500.;
        let wide = boxes(&all, (600., 400.));
        assert_eq!(wide[2].left, wide[1].right + GAP);
        assert_eq!(wide[4].right, narrow[4].right, "the left one is clear");
        assert_apart(&wide);
    }

    #[test]
    fn the_neighbours_stand_where_the_owner_chose_them_to() {
        let all: Vec<_> = (0..5).map(|p| chat(Some(p), 888., 926.)).collect();
        let got = boxes(&all, (1518., 976.));
        assert_eq!((got[4].right, got[2].left), (-2301., 2301.));
        assert_eq!((got[1].bottom, got[3].top), (-1516., 1516.));
    }

    #[test]
    fn at_half_size_no_neighbour_is_seen_where_the_app_itself_puts_the_view() {
        use crate::canvas::camera::{cam_fit, chat_fit_box, start_camera};
        for (w, h) in [(760., 552.), (896., 561.), (1600., 1000.), (3840., 2160.)] {
            let c = crate::canvas::fit::canvas_rect(w, h);
            let all: Vec<_> = (0..5).map(|p| chat(Some(p), 888., 926.)).collect();
            let at = stand_as_a_plus(&all, (c.w, c.h));
            let section = Rect {
                x: at[0].0,
                y: at[0].1,
                w: 888.,
                h: 926.,
            };
            let middle = (c.x + c.w / 2., c.y + c.h / 2.);
            for ((x, y), zoom) in [
                start_camera(section, c, None),
                cam_fit(chat_fit_box(section), c),
            ] {
                let farthest = 0.33;
                assert!(zoom >= farthest, "{w}x{h}: {zoom}");
                let out = farthest / zoom;
                let pan = |mid: f32, pan: f32| mid - (mid - pan) * out;
                let zoom = farthest;
                let (x, y) = (pan(middle.0, x), pan(middle.1, y));
                let boxes = boxes(&all, (c.w, c.h));
                assert!(y + boxes[1].bottom * zoom < c.y, "{w}x{h}");
                assert!(x + boxes[2].left * zoom > c.x + c.w, "{w}x{h}");
                assert!(y + boxes[3].top * zoom > c.y + c.h, "{w}x{h}");
                assert!(x + boxes[4].right * zoom < c.x, "{w}x{h}");
            }
        }
    }

    #[test]
    fn a_chat_without_a_free_place_never_stands_on_another() {
        assert_eq!(stand_as_a_plus(&[], (1500., 900.)), []);
        let lone = chat(None, 888., 926.);
        assert_eq!(
            stand_as_a_plus(std::slice::from_ref(&lone), (1500., 900.)),
            [(-444., -462.)],
            "the middle"
        );
        let places = [Some(0), Some(0), None, Some(9), Some(3), None, Some(1)];
        let all = places.map(|p| chat(p, 888., 926.));
        let got = boxes(&all, (1500., 900.));
        assert_apart(&got);
        assert_eq!((got[0].left, got[0].top + SECTION_TAB), (-444., -462.));
        assert!(got[4].top > 900. && got[6].bottom < -900.);
        assert!(
            got[5].left > 1500.,
            "the sixth and seventh are further right"
        );
    }

    proptest::proptest! {
        #[test]
        fn five_chats_of_any_size_stand_apart_each_on_its_own_side(
            sizes in proptest::collection::vec((418f32..6000., 326f32..4000., 0f32..1., 0f32..1.), 5),
            there in proptest::collection::vec(proptest::bool::ANY, 5),
            view in (300f32..4000., 200f32..2500.),
        ) {
            let all: Vec<Standing> = (sizes.iter().zip(0..).zip(&there))
                .filter(|(_, there)| **there)
                .map(|((&(w, h, kx, ky), place), _)| Standing {
                    place: Some(place),
                    size: (w.round(), h.round()),
                    chat_middle: (195. + kx * (w.round() - 390.), 150. + ky * (h.round() - 300.)),
                    loose_from_corner: vec![],
                })
                .collect();
            let got = boxes(&all, view);
            assert_apart(&got);
            for (c, b) in all.iter().zip(&got) {
                let middle = (b.left + c.chat_middle.0, b.top + SECTION_TAB + c.chat_middle.1);
                let on_axis = |v: f32| assert!(v.abs() <= 0.51, "{middle:?}");
                match c.place {
                    Some(0) => { on_axis(middle.0); on_axis(middle.1); }
                    Some(1) => { on_axis(middle.0); assert!(b.bottom <= -view.1 / 0.66); }
                    Some(2) => { on_axis(middle.1); assert!(b.left >= view.0 / 0.66); }
                    Some(3) => { on_axis(middle.0); assert!(b.top >= view.1 / 0.66); }
                    _ => { on_axis(middle.1); assert!(b.right <= -view.0 / 0.66); }
                }
            }
        }
    }

    fn gap_between(a: Rect, b: Rect) -> f32 {
        let across = (b.x - a.x - a.w).max(a.x - b.x - b.w);
        across.max((b.y - a.y - a.h).max(a.y - b.y - b.h))
    }

    #[test]
    fn a_chat_leaves_room_for_the_loose_cards_of_every_other_and_no_more() {
        let card = |x, y| Rect {
            x,
            y,
            w: 460.,
            h: 400.,
        };
        let plain: Vec<_> = (0..5).map(|p| chat(Some(p), 888., 926.)).collect();
        let view = (330., 264.);
        let alone = stand_as_a_plus(&plain, view);
        let moved = |owner: usize, at: Rect| {
            let mut all = plain.clone();
            all[owner].loose_from_corner.push(at);
            let now = stand_as_a_plus(&all, view);
            let by = |i: usize| (now[i].0 - alone[i].0, now[i].1 - alone[i].1);
            [0, 1, 2, 3, 4].map(by)
        };
        let still = (0., 0.);
        let only = |i: usize, by| {
            let mut all = [still; 5];
            all[i] = by;
            all
        };
        let below = card(200., 966.);
        assert_eq!(moved(0, below), only(3, (0., 440.)), "under the middle");
        assert_eq!(moved(1, below), only(1, (0., -440.)), "under the top");
        assert_eq!(
            moved(0, card(200., -500.)),
            only(1, (0., -500. + SECTION_TAB))
        );
        assert_eq!(
            moved(3, card(200., -500.)),
            only(3, (0., 500. - SECTION_TAB))
        );
        assert_eq!(moved(0, card(928., 0.)), only(2, (500., 0.)));
        assert_eq!(moved(4, card(928., 0.)), only(4, (-500., 0.)));
        let far_below_the_lower_chat = card(200., 4000.);
        assert_eq!(moved(0, far_below_the_lower_chat), [still; 5]);
    }

    fn drawn_boxes(c: &Standing, at: (f32, f32)) -> Vec<Rect> {
        let with_title = Rect {
            x: 0.,
            y: -SECTION_TAB,
            w: c.size.0,
            h: c.size.1 + SECTION_TAB,
        };
        std::iter::once(&with_title)
            .chain(&c.loose_from_corner)
            .map(|r| r.moved(at))
            .collect()
    }

    proptest::proptest! {
        #[test]
        fn no_chat_or_card_ever_lies_on_those_of_another_chat(
            cards in proptest::collection::vec(
                (0usize..7, -3000f32..3000., -3000f32..3000., 300f32..900., 200f32..900.), 0..12),
            places in proptest::collection::vec(proptest::option::of(0u8..5), 7),
            view in (300f32..4000., 200f32..2500.),
        ) {
            let mut all: Vec<_> = places.into_iter().map(|p| chat(p, 888., 926.)).collect();
            for (owner, x, y, w, h) in cards {
                all[owner].loose_from_corner.push(Rect { x, y, w, h });
            }
            let at = stand_as_a_plus(&all, view);
            let own: Vec<_> = all.iter().zip(at).map(|(c, at)| drawn_boxes(c, at)).collect();
            for (i, a) in own.iter().enumerate() {
                for b in &own[i + 1..] {
                    for (a, b) in a.iter().flat_map(|a| b.iter().map(move |b| (*a, *b))) {
                        assert!(gap_between(a, b) >= GAP - 0.01, "{a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_new_chats_section_starts_120_under_the_last() {
        assert_eq!(next_top(500.), 620.);
    }
}
