use clerse_theme::tokens::{SECTION_LINE_WIDTH, SECTION_TAB};

use crate::canvas::relax::GAP;
use crate::canvas::scene::SectionId;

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

pub const NEIGHBOURS_UNSEEN_FROM_ZOOM: f32 = 0.5;
const FIT_OFF_MIDDLE_PX: f32 = 12.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standing {
    pub place: Option<u8>,
    pub size: (f32, f32),
    pub chat_middle: (f32, f32),
}

pub(crate) const PLACES: usize = 5;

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

    let out_of_view = |len: f32| len / (2. * NEIGHBOURS_UNSEEN_FROM_ZOOM) + SECTION_LINE_WIDTH / 2.;
    let away = |view: f32, middle: f32| out_of_view(view).max(middle + GAP).ceil();
    let up_or_down = |middle: f32| away(view.1 + 2. * FIT_OFF_MIDDLE_PX, middle);
    let centred = |c: &Standing| (-c.chat_middle.0.round(), -c.chat_middle.1.round());
    let [middle, top, right, bottom, left] = seats.map(|s| s.map(|i| &chats[i]));

    let m = middle.map_or(SidesWithTitle::default(), |c| {
        SidesWithTitle::of(c, centred(c))
    });
    let above = top.map(|c| (centred(c).0, -up_or_down(-m.top) - c.size.1));
    let below = bottom.map(|c| (centred(c).0, up_or_down(m.bottom) + SECTION_TAB));
    let ends = [top.zip(above), bottom.zip(below)];
    let ends = ends.map(|e| e.map(|(c, at)| SidesWithTitle::of(c, at)));
    let beside = |c: &Standing, from: f32, reach: fn(&SidesWithTitle) -> f32| {
        let (_, y) = centred(c);
        let own = SidesWithTitle::of(c, (0., y));
        let touching = (ends.iter().flatten())
            .filter(|e| own.top < e.bottom + GAP && e.top < own.bottom + GAP);
        touching
            .map(|e| (reach(e) + GAP).ceil())
            .fold(from, f32::max)
    };
    let to_right = right.map(|c| {
        let x = beside(c, away(view.0, m.right), |e| e.right);
        (x, centred(c).1)
    });
    let to_left = left.map(|c| {
        let x = beside(c, away(view.0, -m.left), |e| -e.left);
        (-x - c.size.0, centred(c).1)
    });

    let mut out = vec![(0., 0.); chats.len()];
    let spots = [middle.map(centred), above, to_right, below, to_left];
    for (seat, spot) in seats.into_iter().zip(spots) {
        if let (Some(i), Some(at)) = (seat, spot) {
            out[i] = at;
        }
    }
    let ends_at = |i: &usize| out[*i].0 + chats[*i].size.0;
    let mut edge = (seats.iter().flatten()).map(ends_at).fold(0., f32::max);
    for i in left_over {
        let x = (edge + GAP).ceil();
        out[i] = (x, centred(&chats[i]).1);
        edge = x + chats[i].size.0;
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::Rect;

    fn chat(place: Option<u8>, w: f32, h: f32) -> Standing {
        Standing {
            place,
            size: (w, h),
            chat_middle: (444., h / 2. - 1.),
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
                let to_half = NEIGHBOURS_UNSEEN_FROM_ZOOM / zoom.max(NEIGHBOURS_UNSEEN_FROM_ZOOM);
                let pan = |mid: f32, pan: f32| mid - (mid - pan) * to_half;
                let zoom = zoom * to_half;
                let (x, y) = (pan(middle.0, x), pan(middle.1, y));
                if zoom < NEIGHBOURS_UNSEEN_FROM_ZOOM {
                    continue;
                }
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
            stand_as_a_plus(&[lone], (1500., 900.)),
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
                })
                .collect();
            let got = boxes(&all, view);
            assert_apart(&got);
            for (c, b) in all.iter().zip(&got) {
                let middle = (b.left + c.chat_middle.0, b.top + SECTION_TAB + c.chat_middle.1);
                let on_axis = |v: f32| assert!(v.abs() <= 0.51, "{middle:?}");
                match c.place {
                    Some(0) => { on_axis(middle.0); on_axis(middle.1); }
                    Some(1) => { on_axis(middle.0); assert!(b.bottom <= -view.1); }
                    Some(2) => { on_axis(middle.1); assert!(b.left >= view.0); }
                    Some(3) => { on_axis(middle.0); assert!(b.top >= view.1); }
                    _ => { on_axis(middle.1); assert!(b.right <= -view.0); }
                }
            }
        }
    }

    #[test]
    fn a_new_chats_section_starts_120_under_the_last() {
        assert_eq!(next_top(500.), 620.);
    }
}
