use std::collections::HashMap;

use clerse_genui::figure::Figure;
use clerse_genui::motion::Drawn;
use clerse_genui::node::{Font, Kind, Measure, P};
use clerse_theme::tokens::Grey;

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

const WIDTH: f32 = 640.;
const NARROW: f32 = 310.;

fn draws(source: &str) -> bool {
    let mut f = Figure::new(WIDTH, true);
    f.read(source, true, false, &Rough);
    f.draws()
}

fn drawn(source: &str, width: f32) -> Vec<Drawn> {
    let mut f = Figure::new(width, true);
    f.read(&format!("root = {source}"), true, false, &Rough);
    assert!(f.draws(), "{source}");
    let frame = f.frame();
    for d in &frame {
        let points = match &d.kind {
            Kind::Line { pts, .. } => pts.iter().map(|p| p.0).collect(),
            _ => vec![d.x, d.x + d.w],
        };
        let within = |x: &f32| (-0.5..=width + 0.5).contains(x);
        assert!(points.iter().all(within), "{points:?} in {width}: {source}");
    }
    frame
}

fn word<'a>(frame: &'a [Drawn], word: &str) -> &'a Drawn {
    let is = |d: &&Drawn| matches!(&d.kind, Kind::Text { text, .. } if text == word);
    let mut found = frame.iter().filter(is);
    let one = found
        .next()
        .unwrap_or_else(|| panic!("{word} is not drawn"));
    assert!(found.next().is_none(), "{word} is drawn twice");
    one
}

fn arrows(frame: &[Drawn]) -> Vec<(Vec<P>, Grey)> {
    let arrow = |d: &Drawn| match &d.kind {
        Kind::Line {
            pts,
            color,
            arrow: true,
            ..
        } => Some((pts.clone(), *color)),
        _ => None,
    };
    frame.iter().filter_map(arrow).collect()
}

#[test]
fn messages_go_down_the_page_in_their_order_between_their_two_ends() {
    let f = drawn(
        r#"Sequence("t", ["ui[App] -> d[Daemon]: ask", "d -> d: store", "d -->> ui: told*"])"#,
        WIDTH,
    );
    let middle = |d: &Drawn| d.x + d.w / 2.;
    let (app, daemon) = (middle(word(&f, "App")), middle(word(&f, "Daemon")));
    let near = |a: f32, b: f32| (a - b).abs() < 1.;
    let sent = arrows(&f);
    assert_eq!(sent.len(), 3, "{sent:?}");
    let ends = |i: usize| (sent[i].0[0], sent[i].0[sent[i].0.len() - 1]);
    let (ask, store, told) = (ends(0), ends(1), ends(2));
    assert!(near(ask.0.0, app) && near(ask.1.0, daemon), "{ask:?}");
    assert!(near(store.0.0, daemon) && near(store.1.0, daemon));
    assert!(near(told.0.0, daemon) && near(told.1.0, app), "{told:?}");
    assert!(ask.0.1 < store.0.1 && store.0.1 < store.1.1 && store.1.1 < told.0.1);
    assert_ne!(sent[2].1, sent[0].1, "the marked one has the colour");
    assert!(word(&f, "ask").y < ask.0.1 && word(&f, "told").y < told.0.1);
    assert!(word(&f, "ask").y > word(&f, "App").y);
}

#[test]
fn a_label_may_hold_an_arrow_and_a_colon() {
    let f = drawn(r#"Sequence("t", ["a -> b: x->y:z"])"#, WIDTH);
    word(&f, "x->y:z");
    assert_eq!(arrows(&f).len(), 1);
}

#[test]
fn the_text_of_a_message_may_stand_between_bars() {
    let f = drawn(r#"Sequence("t", ["a ->|x->y:z| b"])"#, WIDTH);
    word(&f, "x->y:z");
    assert_eq!((arrows(&f).len(), boxes(&f).len()), (1, 2));
}

#[test]
fn a_long_label_moves_its_ends_apart() {
    let apart = |label: &str| {
        let source = format!(r#"Sequence("t", ["a -> b: {label}", "b -> c"])"#);
        let f = drawn(&source, WIDTH);
        let gap = word(&f, "b").x - word(&f, "a").x;
        let line = &arrows(&f)[0].0;
        let last = label.split(' ').next_back().unwrap();
        let last = word(&f, last);
        let right = line[0].0.max(line[1].0);
        assert!(last.x + last.w <= right, "{label} stands over its line");
        gap
    };
    assert!(apart("one two three four five six") > apart("one") + 20.);
}

#[test]
fn a_message_to_oneself_keeps_its_label_off_the_next_line() {
    let source =
        r#"Sequence("t", ["a -> b", "a -> a: one two three four five six", "b -> b: seven"])"#;
    let f = drawn(source, WIDTH);
    let six = word(&f, "six");
    assert!(six.x + six.w < word(&f, "b").x, "{six:?}");
    word(&f, "seven");
}

#[test]
fn many_ends_and_narrow_places_still_fit() {
    let lines: Vec<String> = (0..12)
        .map(|i| format!(r#""n{i}[Service {i}] -> n{}: call{i}""#, i + 1))
        .collect();
    let source = format!(r#"Sequence("t", [{}])"#, lines.join(", "));
    for width in [180., 340., WIDTH] {
        let f = drawn(&source, width);
        assert_eq!(arrows(&f).len(), 12);
    }
}

#[test]
fn events_stand_beside_their_time_and_long_ones_wrap() {
    let source =
        r#"Timeline("t", ["1972: C", "10:42: noon came late that day for all of us*", "end"])"#;
    for width in [180., WIDTH] {
        let f = drawn(source, width);
        let (year, c) = (word(&f, "1972"), word(&f, "C"));
        assert!(year.x + year.w < c.x && (year.y - c.y).abs() < 3.);
        let (time, noon, us) = (word(&f, "10:42"), word(&f, "noon"), word(&f, "us"));
        assert!((time.y - noon.y).abs() < 3. && noon.y > c.y);
        assert_eq!(us.y > noon.y + 10., width < 200.);
        let ink = |d: &Drawn| match &d.kind {
            Kind::Text { color, .. } => Some(*color),
            _ => None,
        };
        assert_ne!(ink(noon), ink(c), "the marked one stands out");
        let end = word(&f, "end");
        assert!(end.y > us.y + 10. && (end.x - c.x).abs() < 1.);
    }
}

#[test]
fn a_kind_without_any_entry_is_no_figure() {
    for kind in ["Sequence", "Timeline"] {
        for entries in ["", r#""""#, r#""", "*""#] {
            let source = format!("root = {kind}(\"t\", [{entries}])");
            assert!(!draws(&source), "{source}");
        }
    }
}

fn lives(frame: &[Drawn]) -> Vec<Vec<P>> {
    let life = |d: &Drawn| match &d.kind {
        Kind::Line { pts, arrow, .. } if !arrow && d.alpha > 0.05 => Some(pts.clone()),
        _ => None,
    };
    frame.iter().filter_map(life).collect()
}

fn boxes(frame: &[Drawn]) -> Vec<&Drawn> {
    let is = |d: &&Drawn| {
        matches!(
            d.kind,
            Kind::Rect {
                stroke: Some(_),
                ..
            }
        )
    };
    frame.iter().filter(is).skip(1).collect()
}

fn smallest(frame: &[Drawn]) -> f32 {
    let size = |d: &Drawn| match &d.kind {
        Kind::Text { font, .. } => Some(font.size),
        _ => None,
    };
    frame.iter().filter_map(size).fold(f32::MAX, f32::min)
}

#[test]
fn a_message_past_a_party_goes_all_the_way() {
    let source = r#"Sequence("t", ["a -> b: one", "b -> c: two", "c -> a: past"])"#;
    let f = drawn(source, WIDTH);
    let middle = |d: &Drawn| d.x + d.w / 2.;
    let past = &arrows(&f)[2].0;
    assert!((past[0].0 - middle(word(&f, "c"))).abs() < 1.);
    assert!((past[1].0 - middle(word(&f, "a"))).abs() < 1.);
    assert!((middle(word(&f, "past")) - middle(word(&f, "b"))).abs() < 1.);
}

#[test]
fn parties_come_closer_before_their_text_gets_small() {
    let source = r#"Sequence("t", ["ui[Client] -> d[Daemon]: ask", "d -> db[SQLite]: store the reply", "d -> cli[Claude]: start"])"#;
    assert!(smallest(&drawn(source, NARROW)) > 9.);
    assert!(smallest(&drawn(source, WIDTH)) >= 12.);
}

#[test]
fn a_line_of_life_begins_at_its_own_box_also_beside_a_tall_one() {
    let source =
        r#"Sequence("t", ["a -> b[a name that is far too long for one line of its box]"])"#;
    for width in [NARROW, WIDTH] {
        let f = drawn(source, width);
        let boxes = boxes(&f);
        assert!(boxes[1].h > boxes[0].h + 10.);
        for (life, b) in lives(&f).iter().zip(boxes) {
            assert!((life[0].1 - b.y - b.h).abs() < 1., "{life:?} {b:?}");
        }
    }
}

#[test]
fn many_messages_are_drawn_and_far_too_many_parties_stay_code() {
    let lines = |n: usize, parties: usize| {
        let line = |i: usize| format!(r#""n{} -> n{}: m""#, i * 7 % parties, i * 5 % parties);
        let lines: Vec<String> = (0..n).map(line).collect();
        format!(r#"root = Sequence("t", [{}])"#, lines.join(", "))
    };
    assert!(draws(&lines(200, 9)) && draws(&lines(900, 6)));
    assert!(!draws(&lines(900, 997)));
}

#[test]
fn a_string_without_a_message_only_names_a_party() {
    let f = drawn(
        r#"Sequence("t", ["db[SQLite]", "", "-> x", "a -> db: ask"])"#,
        WIDTH,
    );
    assert_eq!((arrows(&f).len(), boxes(&f).len()), (1, 2));
    assert!(word(&f, "SQLite").x < word(&f, "a").x);
}

#[test]
fn a_port_in_a_name_is_not_the_text_of_the_message() {
    let f = drawn(r#"Sequence("t", ["localhost:3000 -> db: ask"])"#, WIDTH);
    word(&f, "ask");
    assert_eq!((arrows(&f).len(), boxes(&f).len()), (1, 2));
}

#[test]
fn in_a_chain_the_text_belongs_to_the_last_message_as_in_a_flow() {
    let f = drawn(r#"Sequence("t", ["a -> b -> c: tell"])"#, WIDTH);
    assert_eq!(arrows(&f).len(), 2);
    assert!(word(&f, "tell").x > word(&f, "b").x);
}

#[test]
fn a_party_called_by_its_label_is_the_same_one() {
    let source = r#"Sequence("t", ["ui[Client] -> d[Daemon]: ask", "Daemon -> Client: answer"])"#;
    let f = drawn(source, WIDTH);
    assert_eq!((arrows(&f).len(), boxes(&f).len()), (2, 2));
    let graph = drawn(r#"Graph("t", ["1[0] -> 2[4]", "2 -> 4"])"#, WIDTH);
    assert_eq!(boxes(&graph).len(), 3, "a number beside a node is no name");
}

#[test]
fn an_event_may_have_a_time_alone_or_no_time() {
    let f = drawn(
        r#"Timeline("t", ["1969:", "", "10:30: start", "noon"])"#,
        WIDTH,
    );
    let (year, time, start) = (word(&f, "1969"), word(&f, "10:30"), word(&f, "start"));
    assert!(year.x < start.x && time.x < start.x);
    assert!((word(&f, "noon").x - start.x).abs() < 1.);
}

#[test]
fn only_one_star_at_the_end_marks() {
    let colour = |event: &str, shown: &str| {
        let f = drawn(&format!(r#"Timeline("t", ["1969: {event}"])"#), WIDTH);
        let dot = f.iter().rev().find_map(|d| match d.kind {
            Kind::Rect { fill, .. } if d.w < 12. => fill,
            _ => None,
        });
        word(&f, shown);
        dot
    };
    let plain = colour("start", "start");
    assert_ne!(colour("start*", "start"), plain);
    assert_eq!(colour("2*3 made", "2*3"), plain);
    assert_eq!(colour("**start**", "start"), plain);
}

#[test]
fn a_star_in_place_of_the_text_marks_the_message() {
    let marked = |label: &str| {
        let f = drawn(&format!(r#"Sequence("t", ["a -> b{label}"])"#), WIDTH);
        let texts = f.iter().filter(|d| matches!(d.kind, Kind::Text { .. }));
        assert_eq!(texts.count(), 3, "{label}");
        arrows(&f)[0].1
    };
    assert_ne!(marked(": *"), marked(""));
}

fn step(f: &mut Figure, seconds: f32) {
    for _ in 0..(seconds * 60.) as usize {
        f.step(1. / 60.);
    }
}

const FORMING: [&str; 2] = [
    r#"root = Sequence("How a reply comes", ["ui[Client] -> d[Daemon]: ask", "d -> d: store", "d -> cli[The official Claude binary]: start it with the text of the question", "cli -> d: words", "d -> ui: words*", "d -> db[SQLite]: store the whole reply"])"#,
    r#"root = Timeline("C", ["1969: first version", "1972", "November 1973: the kernel is written anew in it, which nobody had done before*", "1978: the book", "1989: ANSI"])"#,
];

#[test]
fn nothing_jumps_or_leaves_while_the_text_comes() {
    type Was = (P, Option<P>);
    for (source, width) in FORMING
        .iter()
        .flat_map(|s| [NARROW, WIDTH].map(|w| (*s, w)))
    {
        let mut f = Figure::new(width, false);
        let mut last: HashMap<u64, Was> = HashMap::new();
        for n in 1..=source.len() + 60 {
            let end = n.min(source.len());
            f.read(&source[..end], n > source.len(), false, &Rough);
            f.step(1. / 60.);
            let mut now = HashMap::new();
            for d in f.frame() {
                if matches!(d.kind, Kind::Text { .. } | Kind::Outline) || d.alpha < 0.05 {
                    continue;
                }
                let at = match &d.kind {
                    Kind::Line { pts, .. } => pts[0],
                    _ => (d.x, d.y),
                };
                let was = last.get(&d.id);
                let step = was.map(|w| (at.0 - w.0.0, at.1 - w.0.1));
                if let (Some(s), Some((_, Some(b)))) = (step, was) {
                    let jerk = (s.0 - b.0).hypot(s.1 - b.1);
                    assert!(jerk < 16., "{jerk} px at {end}: {:?}", d.kind);
                }
                now.insert(d.id, (at, step));
            }
            let left = last.keys().filter(|id| !now.contains_key(id)).count();
            assert_eq!(left, 0, "gone at {}", &source[..end]);
            last = now;
        }
        step(&mut f, 3.);
        let mut whole = Figure::new(width, true);
        whole.read(source, true, false, &Rough);
        let places = |f: &Figure| -> Vec<String> {
            let place = |d: &Drawn| format!("{:.1} {:.1} {:.1} {:.1}", d.x, d.y, d.w, d.h);
            f.frame().iter().map(place).collect()
        };
        assert_eq!(places(&f), places(&whole));
    }
}

#[test]
fn a_message_holds_on_to_its_parties_while_they_move() {
    for width in [NARROW, WIDTH] {
        let mut f = Figure::new(width, false);
        for end in 1..=FORMING[0].len() {
            f.read(&FORMING[0][..end], false, false, &Rough);
            f.step(1. / 60.);
            let frame = f.frame();
            let lives = lives(&frame);
            for d in frame.iter().filter(|d| d.alpha > 0.05) {
                let Kind::Line { pts, arrow, .. } = &d.kind else {
                    continue;
                };
                let off = lives.iter().map(|l| (l[0].0 - pts[0].0).abs());
                let off = off.fold(f32::MAX, f32::min);
                assert!(!arrow || off < 2., "{off} px beside its line at {end}");
            }
        }
    }
}

#[test]
fn a_message_is_level_and_below_its_text_from_the_start() {
    for width in [NARROW, WIDTH] {
        let mut f = Figure::new(width, false);
        for end in 1..=FORMING[0].len() {
            f.read(&FORMING[0][..end], false, false, &Rough);
            f.step(1. / 60.);
            let frame = f.frame();
            let texts = |d: &&Drawn| matches!(d.kind, Kind::Text { .. }) && d.alpha > 0.05;
            let texts: Vec<&Drawn> = frame.iter().filter(texts).collect();
            for (pts, _) in arrows(&frame) {
                let [a, b] = pts[..] else { continue };
                assert!((a.1 - b.1).abs() < 1., "{a:?} to {b:?} at {end}");
                let (left, right) = (a.0.min(b.0), a.0.max(b.0));
                let on = |d: &&&Drawn| {
                    d.x > left && d.x + d.w < right && d.y + 4. < a.1 && d.y + d.h - 4. > a.1
                };
                let on = texts.iter().find(on);
                assert!(on.is_none(), "{on:?} on the line at {end}");
            }
        }
    }
}

#[test]
fn what_stays_after_an_edit_moves_there() {
    let pairs = [
        (
            r#"Sequence("t", ["ui -> d: ask", "d -> ui: told"])"#,
            r#"Sequence("t", ["cli -> ui: before", "ui -> d: ask", "d -> d: store", "d -> ui: told"])"#,
            ["ask", "told"],
        ),
        (
            r#"Timeline("t", ["1969: first", "C", "1989: last"])"#,
            r#"Timeline("t", ["1960: before", "1969: first", "1978: book", "C", "1989: last"])"#,
            ["first", "last"],
        ),
    ];
    for (old, new, words) in pairs {
        let mut f = Figure::new(WIDTH, false);
        f.read(&format!("root = {old}"), true, false, &Rough);
        step(&mut f, 3.);
        let before = f.frame();
        f.read(&format!("root = {new}"), true, true, &Rough);
        f.step(1. / 60.);
        let after = f.frame();
        for w in words {
            let (a, b) = (word(&before, w), word(&after, w));
            assert_eq!(a.id, b.id, "{w} is another one now");
            assert!((a.y - b.y).abs() < 8., "{w} jumped");
        }
        let gone = |d: &&Drawn| !after.iter().any(|a| a.id == d.id);
        let gone: Vec<_> = before.iter().filter(gone).collect();
        assert!(gone.is_empty(), "{gone:?}");
        step(&mut f, 3.);
        assert!(word(&f.frame(), words[0]).y > word(&before, words[0]).y + 10.);
    }
}
