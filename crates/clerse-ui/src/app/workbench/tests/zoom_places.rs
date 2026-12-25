use super::*;
use crate::canvas::camera::Glide;
use std::collections::HashMap;
use std::time::Duration;

const REPLY: &str = "\
## What the build does

The daemon owns the conversation and writes every change down before anybody hears of it, so a client that \
comes back later finds the same tree. A window asks for what it shows and nothing else, and what it was told \
stays true until the next event says otherwise.

- Keep the reader and the writer apart, each with a queue of its own
- One event for each change, never two
  - and none for a change that was taken back before it was written
- Links such as [the protocol](https://example.org/p) and `inline code` stand in a line

1. Read the schema
2. Walk the tree from its root, breadth first, and count what each level holds

```rust
pub fn frame_step(dt_ms: f64) -> f32 {
    let quick = dt_ms.max(4.0);
    (16.667 - quick * 0.25).max(0.0)
}
```

| Module | What it does | Rows |
|---|---|---|
| `median.py` | The middle value of a list | 12 |
| `slug.py` | Lowercases a title and joins its words | 7 |
| `fetch.py` | Asks again with a longer wait each time | 31 |

A last paragraph under the table, long enough to need a second line in a window of this width, and maybe more.
";

const AT: Point<Pixels> = point(px(800.), px(500.));

const MEAN_OF_ROUNDING_AT_REST: Point<f32> = point(0.125, 0.5);

pub(super) fn with_fonts(cx: &mut TestAppContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(clerse_theme::fonts::register);
}

fn sized(scale: f32, cx: &mut VisualTestContext) {
    cx.simulate_scale(scale);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
}

fn open_reply(scale: f32, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    with_fonts(cx);
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].content.text = REPLY.into();
        l.dirty = true;
    });
    sized(scale, cx);
    (wb, cx)
}

fn open_tiles(scale: f32, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    with_fonts(cx);
    let (wb, cx) = open(fixtures::load("perf-tiles-20").unwrap(), cx);
    sized(scale, cx);
    (wb, cx)
}

fn rest_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, zoom: f32) {
    wb.update(cx, |t, cx| t.set_zoom(zoom, AT.map(f32::from), cx));
    cx.run_until_parked();
    rest(cx);
}

fn rest(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

fn wheel(cx: &mut VisualTestContext, by: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: AT,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        modifiers: Modifiers::control(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
}

#[derive(Clone, Copy)]
struct Letter {
    on_canvas: Point<f32>,
    size: f32,
    whole: bool,
}

struct Shot {
    zoom: f32,
    pan: Point<f32>,
    letters: HashMap<(gpui::FontId, gpui::GlyphId), Vec<Letter>>,
}

impl Shot {
    fn shows(&self, at: Point<f32>) -> bool {
        let on = at.map(|v| v * self.zoom) + self.pan;
        (100. ..1500.).contains(&on.x) && (80. ..840.).contains(&on.y)
    }
}

fn shot(wb: &Entity<Workbench>, cx: &mut VisualTestContext, scale: f32) -> Shot {
    let cam = wb.read_with(cx, |t, _| t.drawn_camera());
    let mut letters: HashMap<_, Vec<_>> = HashMap::new();
    for g in cx.glyphs() {
        letters.entry(g.glyph).or_default().push(Letter {
            on_canvas: ((g.at + MEAN_OF_ROUNDING_AT_REST).map(|v| v / scale) - cam.pan)
                .map(|v| v / cam.zoom),
            size: g.size / scale / cam.zoom,
            whole: g.whole,
        });
    }
    Shot {
        zoom: cam.zoom,
        pan: cam.pan,
        letters,
    }
}

fn far(p: &Point<f32>) -> f32 {
    p.x.hypot(p.y)
}

fn device_px_moved_of_those_in_sight(
    was: &Shot,
    now: &Shot,
    scale: f32,
) -> Vec<Option<Point<f32>>> {
    let mut all = vec![];
    for (glyph, letters) in &was.letters {
        let now_at = now.letters.get(glyph);
        all.extend(letters.iter().map(|l| {
            let seen = l.whole && was.shows(l.on_canvas) && now.shows(l.on_canvas);
            let off = (now_at.filter(|_| seen)?.iter())
                .filter(|now| (now.size / l.size - 1.).abs() < 0.02)
                .map(|now| now.on_canvas - l.on_canvas)
                .min_by(|a, b| far(a).total_cmp(&far(b)))?;
            Some(off.map(|v| v * now.zoom * scale))
        }));
    }
    all
}

fn most(moved: impl Iterator<Item = Option<Point<f32>>>) -> f32 {
    moved.flatten().map(|p| far(&p)).fold(0., f32::max)
}

fn zoom_in_and_out(
    (wb, cx): (Entity<Workbench>, &mut VisualTestContext),
    from: f32,
    scale: f32,
    by: f32,
) {
    let zoom = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.drawn_camera().zoom);
    rest_at(&wb, cx, from);
    wheel(cx, -by);
    let first = shot(&wb, cx, scale);
    let mut last = device_px_moved_of_those_in_sight(&first, &first, scale);
    for by in [-by, by, -by] {
        while if by < 0. {
            zoom(cx) > 0.3
        } else {
            zoom(cx) < 1.6
        } {
            wheel(cx, by);
            let now = shot(&wb, cx, scale);
            let off = device_px_moved_of_those_in_sight(&first, &now, scale);
            let at = format!("at {} by {by}", now.zoom);
            let seen = off.iter().flatten().count();
            assert!(seen > 100, "{seen} letters {at}");
            let worst = most(off.iter().copied());
            let hop = most(
                off.iter()
                    .zip(&last)
                    .map(|(now, last)| Some((*now)? - (*last)?)),
            );
            assert!(worst < 0.25, "{worst} px off {at}");
            assert!(hop < 0.25, "{hop} px in one frame {at}");
            last = off;
        }
    }
}

#[gpui::test]
fn letters_keep_their_places_while_a_reply_is_zoomed(cx: &mut TestAppContext) {
    zoom_in_and_out(open_reply(1.5, cx), 0.97, 1.5, 12.);
}

#[gpui::test]
fn letters_keep_their_places_in_a_fast_zoom_from_100_percent(cx: &mut TestAppContext) {
    zoom_in_and_out(open_reply(1., cx), 1., 1., 45.);
}

#[gpui::test]
fn letters_keep_their_places_while_many_windows_are_zoomed(cx: &mut TestAppContext) {
    zoom_in_and_out(open_tiles(1.5, cx), 1., 1.5, 25.);
}

#[gpui::test]
fn letters_keep_their_places_while_many_windows_are_zoomed_at_scale_1(cx: &mut TestAppContext) {
    zoom_in_and_out(open_tiles(1., cx), 0.9, 1., 12.);
}

#[gpui::test]
fn text_settles_near_its_place_when_a_zoom_rests(cx: &mut TestAppContext) {
    let scale = 1.5;
    let (wb, cx) = open_reply(scale, cx);
    for percent in (23..180).step_by(6) {
        rest_at(&wb, cx, percent as f32 / 100. + 0.03);
        wheel(cx, -4.);
        let moving = shot(&wb, cx, scale);
        rest(cx);
        let off = device_px_moved_of_those_in_sight(&moving, &shot(&wb, cx, scale), scale);
        assert!(off.iter().flatten().count() > 300, "at {percent}%");
        let most = most(off.into_iter());
        assert!(most < 1.8, "{most} px at {percent}%");
    }
}

fn nothing_is_lost(cx: &mut VisualTestContext, when: &str) {
    let letters = cx.glyphs();
    assert!(letters.len() > 20, "{} letters {when}", letters.len());
    for g in letters.iter().filter(|g| g.whole) {
        assert!(g.seen > 0.15, "{g:?} is lost {when}");
    }
}

fn every_letter_shows_in_every_frame_of_a_zoom(scale: f32, cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_reply(scale, cx);
    let zoom = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.drawn_camera().zoom);
    rest_at(&wb, cx, 1.);
    for percent in (25..100).rev() {
        wb.update(cx, |t, cx| {
            t.set_zoom(percent as f32 / 100., AT.map(f32::from), cx);
        });
        cx.run_until_parked();
        nothing_is_lost(cx, &format!("at {percent}% by hand"));
    }
    for (from, to) in [(1., 0.42), (1.52, 0.42), (0.35, 1.2), (1., 0.8)] {
        rest_at(&wb, cx, from);
        wb.update(cx, |t, cx| {
            let shown = ((t.camera.pan.x, t.camera.pan.y), t.camera.zoom);
            let end = (shown.0, to);
            t.glide = Some(Glide::retarget(None, shown, end, t.now_ms(), 400.));
            cx.notify();
        });
        for _ in 0..30 {
            cx.next_frame();
            let when = format!("at {} from {from} to {to}", zoom(cx));
            nothing_is_lost(cx, &when);
        }
        assert_eq!(zoom(cx), to);
    }
}

#[gpui::test]
fn no_thin_letter_blinks_in_a_zoom_at_scale_1(cx: &mut TestAppContext) {
    every_letter_shows_in_every_frame_of_a_zoom(1., cx);
}

#[gpui::test]
fn no_thin_letter_blinks_in_a_zoom_at_scale_125(cx: &mut TestAppContext) {
    every_letter_shows_in_every_frame_of_a_zoom(1.25, cx);
}

#[gpui::test]
fn no_thin_letter_blinks_in_a_zoom_at_scale_15(cx: &mut TestAppContext) {
    every_letter_shows_in_every_frame_of_a_zoom(1.5, cx);
}

#[gpui::test]
fn no_thin_letter_blinks_in_a_zoom_at_scale_2(cx: &mut TestAppContext) {
    every_letter_shows_in_every_frame_of_a_zoom(2., cx);
}
