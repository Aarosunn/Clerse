use clerse_genui::figure::Figure;
use clerse_genui::motion::Drawn;
use clerse_genui::node::{Font, Kind, Measure, P};

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

const WIDTH: f32 = 640.;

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

fn arrows(frame: &[Drawn]) -> Vec<(Vec<P>, u32)> {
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
            Kind::Text { color, .. } => *color,
            _ => 0,
        };
        assert_ne!(ink(noon), ink(c), "the marked one stands out");
        let end = word(&f, "end");
        assert!(end.y > us.y + 10. && (end.x - c.x).abs() < 1.);
    }
}

#[test]
fn a_kind_without_any_entry_is_no_figure() {
    for kind in ["Sequence", "Timeline"] {
        assert!(!clerse_genui::figure::draws(&format!(
            "root = {kind}(\"t\", [])"
        )));
    }
}
