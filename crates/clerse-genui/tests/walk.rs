use clerse_genui::figure::{Figure, draws};
use clerse_genui::node::{Button, Font, Kind, Measure};

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

const THREE: &str = r#"root = Walkthrough("Find 6", [Frame("Start at the root", a), Frame("Go left", b), Frame("Found", c)])
a = Tree("", ["8*", ["3", null, "6"], "9"])
b = Tree("", ["8", ["3*", null, ["6", "5", "7"]], "9"])
c = Array("", ["6", "7"])"#;

fn figure(source: &str, width: f32) -> Figure {
    let mut f = Figure::new(width, true);
    f.read(source, true, false, &Rough);
    assert!(f.draws(), "{source}");
    f
}

fn says(f: &Figure) -> Vec<String> {
    let text = |k: &Kind| match k {
        Kind::Text { text, .. } => Some(text.clone()),
        _ => None,
    };
    f.frame().iter().filter_map(|d| text(&d.kind)).collect()
}

fn has(f: &Figure, words: &[&str]) -> bool {
    let all = says(f);
    words.iter().all(|w| all.iter().any(|t| t == w))
}

fn turns(f: &Figure) -> Vec<([f32; 4], usize, usize)> {
    let live = |(at, b): &([f32; 4], Button)| Some((*at, b.walk, b.to?));
    f.buttons().iter().filter_map(live).collect()
}

fn goes_to(f: &Figure) -> Vec<(usize, usize)> {
    turns(f).iter().map(|t| (t.1, t.2)).collect()
}

fn turn(f: &mut Figure, walk: usize, to: usize) {
    while let Some(on) = towards(f, walk, to) {
        f.turn(walk, on, &Rough);
    }
}

fn towards(f: &Figure, walk: usize, to: usize) -> Option<bool> {
    let mut of = f.buttons().iter().filter(|(_, b)| b.walk == walk);
    let next = |b: &Button| {
        b.to.is_some_and(|there| if b.on { there <= to } else { there >= to })
    };
    of.find(|(_, b)| next(b)).map(|(_, b)| b.on)
}

#[test]
fn one_frame_shows_and_the_buttons_lead_to_its_neighbours() {
    let mut f = figure(THREE, 640.);
    assert!(has(&f, &["1 / 3", "Start", "9"]) && !has(&f, &["Go"]) && !has(&f, &["7"]));
    assert_eq!(goes_to(&f), [(0, 1)]);
    turn(&mut f, 0, 1);
    assert!(has(&f, &["2 / 3", "Go", "7"]) && !has(&f, &["Start"]));
    assert_eq!(goes_to(&f), [(0, 0), (0, 2)]);
    let (back, next) = (turns(&f)[0].0, turns(&f)[1].0);
    assert!(back[0] + back[2] < next[0] && back[1] == next[1]);
    turn(&mut f, 0, 2);
    assert!(has(&f, &["3 / 3", "Found"]) && !has(&f, &["9"]));
    assert_eq!(goes_to(&f), [(0, 1)]);
}

#[test]
fn the_buttons_stay_where_they_are() {
    for width in [180., 640.] {
        let mut f = figure(THREE, width);
        let (next, size) = (turns(&f)[0].0, f.size());
        turn(&mut f, 0, 1);
        assert_eq!((turns(&f)[1].0, f.size()), (next, size));
        for d in f.frame() {
            assert!(d.x >= -0.5 && d.x + d.w <= width + 0.5, "{d:?}");
        }
    }
}

#[test]
fn a_figure_that_still_forms_cannot_be_turned() {
    let mut f = Figure::new(640., true);
    f.read(THREE, false, false, &Rough);
    assert!(has(&f, &["Start"]) && turns(&f).is_empty());
    f.read(THREE, true, false, &Rough);
    assert_eq!(goes_to(&f), [(0, 1)]);
}

#[test]
fn a_turn_moves_the_figure_and_does_not_draw_it_again() {
    let mut f = Figure::new(640., false);
    f.read(THREE, true, false, &Rough);
    let stands = |f: &Figure, word: &str| {
        let is = |k: &Kind| matches!(k, Kind::Text { text, .. } if text == word);
        let mut found = f.frame().into_iter().filter(|d| is(&d.kind));
        found.any(|d| d.alpha > 0.9 && d.show > 0.9)
    };
    f.step(1. / 60.);
    assert!(!stands(&f, "8"), "it is drawn at first");
    while f.step(1. / 60.) {}
    turn(&mut f, 0, 1);
    assert!(f.step(1. / 60.));
    assert!(stands(&f, "8") && stands(&f, "9") && !stands(&f, "7"));
    while f.step(1. / 60.) {}
    assert!(stands(&f, "7"));
}

#[test]
fn two_walks_in_one_figure_are_turned_by_themselves() {
    let two = r#"root = Col([a, b])
a = Walkthrough("one", [Frame("first", Array("", ["1"])), Frame("second", Array("", ["2"]))])
b = Walkthrough("two", [Frame("third", Array("", ["3"])), Frame("fourth", Array("", ["4"]))])"#;
    let mut f = figure(two, 640.);
    assert_eq!(goes_to(&f), [(0, 1), (1, 1)]);
    turn(&mut f, 1, 1);
    assert!(has(&f, &["first", "fourth"]) && !has(&f, &["second"]) && !has(&f, &["third"]));
}

#[test]
fn the_frame_stays_when_the_width_or_the_text_changes() {
    let mut f = figure(THREE, 640.);
    turn(&mut f, 0, 2);
    f.widen(300., &Rough);
    assert!(has(&f, &["3 / 3", "Found"]));
    let shorter = THREE.replace(r#", Frame("Found", c)"#, "");
    f.read(&shorter, true, true, &Rough);
    assert!(has(&f, &["2 / 2", "Go"]), "the last one there is");
}

#[test]
fn a_walk_with_a_frame_that_cannot_be_drawn_is_no_figure() {
    assert!(!draws(&THREE.replace("Array(", "Canvas(")));
    assert!(!draws(r#"root = Walkthrough("t", [Frame("only words")])"#));
    assert!(!draws(r#"root = Walkthrough("t", [])"#));
    assert!(draws(&THREE.replace(r#""Found", c"#, r#""Found""#)));
}

#[test]
fn figures_without_a_frame_are_frames_too() {
    let bare = r#"root = Walkthrough("t", [Flow("", ["one -> two"]), Frame(Flow("", ["six -> two"])), Frame(Flow("", ["ten -> two"]), "last")])"#;
    let mut f = figure(bare, 640.);
    assert!(has(&f, &["1 / 3", "one", "two"]), "{:?}", says(&f));
    turn(&mut f, 0, 1);
    assert!(has(&f, &["2 / 3", "six"]));
    turn(&mut f, 0, 2);
    assert!(has(&f, &["3 / 3", "ten", "last"]));
}

#[test]
fn the_number_of_frames_is_known_before_they_are_written() {
    let mut f = Figure::new(640., true);
    let first = THREE.find("b = ").unwrap();
    let named = r#"root = Walkthrough("Find 6", [f1, f2, f3])
f1 = Frame("Start", Array("", ["1"]))
f2 = Frame("#;
    for text in [&THREE[..first], named] {
        f.read(text, false, false, &Rough);
        assert!(has(&f, &["Start", "1 / 3"]), "{:?}", says(&f));
    }
}

#[test]
fn a_reply_that_was_cut_off_shows_the_frames_it_has() {
    let cut = &THREE[..THREE.find(r#", "7"]"#).unwrap()];
    let mut f = figure(cut, 640.);
    assert!(has(&f, &["1 / 3", "Start"]), "{:?}", says(&f));
    turn(&mut f, 0, 2);
    assert!(has(&f, &["3 / 3", "Found"]));
    let f = figure(&THREE[..THREE.find("b = ").unwrap()], 640.);
    assert!(has(&f, &["1 / 3", "Start", "9"]), "{:?}", says(&f));
}

#[test]
fn one_frame_alone_has_a_caption_and_no_buttons() {
    let f = figure(
        r#"root = Walkthrough("t", [Frame("all", Array("", ["5"]))])"#,
        640.,
    );
    assert!(has(&f, &["all", "5"]) && !has(&f, &["1 / 1"]));
    assert!(f.buttons().is_empty());
}

#[test]
fn a_turn_to_a_figure_of_another_kind_rests_as_soon_as_it_stands() {
    let mut f = Figure::new(640., false);
    f.read(THREE, true, false, &Rough);
    f.settle(640., &Rough);
    turn(&mut f, 0, 2);
    while f.step(1. / 60.) {}
    f.turn(0, false, &Rough);
    let (mut frames, mut stands) = (0, 0);
    let mut before = String::new();
    while f.step(1. / 60.) {
        let now = format!("{:?}", f.frame());
        stands = if now == before { stands + 1 } else { 0 };
        (before, frames) = (now, frames + 1);
    }
    assert!(stands < 20, "{stands} of {frames} frames show the same");
}

fn many(frames: usize, cells: usize) -> String {
    let cells: Vec<_> = (0..cells).map(|c| format!("\"{c}\"")).collect();
    let names: Vec<_> = (1..=frames).map(|i| format!("f{i}")).collect();
    let frame = |f: &String| {
        format!(
            "{f} = Frame(\"at {f}\", Array(\"\", [{}]))",
            cells.join(", ")
        )
    };
    let all: Vec<_> = names.iter().map(frame).collect();
    format!(
        "root = Walkthrough(\"t\", [{}])\n{}",
        names.join(", "),
        all.join("\n")
    )
}

#[test]
fn a_hundred_frames_are_turned_to_the_last_with_the_buttons_in_place() {
    let mut f = figure(&many(100, 9), 640.);
    assert!(has(&f, &["1 / 100"]));
    let (on, size) = (turns(&f)[0].0, f.size());
    turn(&mut f, 0, 98);
    assert_eq!((turns(&f)[1].0, f.size()), (on, size));
    turn(&mut f, 0, 99);
    assert!(has(&f, &["100 / 100", "f100"]));
    assert_eq!(goes_to(&f), [(0, 98)]);
}

#[test]
fn a_long_walk_is_never_shown_as_text_while_it_comes() {
    let text = many(110, 16);
    let mut f = Figure::new(640., true);
    for end in (text.find("f2 = ").unwrap()..text.len()).step_by(7) {
        f.read(&text[..end], false, false, &Rough);
        let said = says(&f);
        assert!(said.iter().any(|t| t == "1 / 110"), "at {end}: {said:?}");
    }
}

#[test]
fn a_walk_within_a_frame_has_buttons_of_its_own() {
    let nested = r#"root = Walkthrough("out", [Frame("one", inner), Frame("two", Array("", ["3"]))])
inner = Walkthrough("in", [Frame("a", Array("", ["1"])), Frame("b", Array("", ["2"]))])"#;
    let mut f = figure(nested, 640.);
    let size = f.size();
    assert_eq!(goes_to(&f), [(1, 1), (0, 1)]);
    turn(&mut f, 1, 1);
    assert!(has(&f, &["one", "b"]) && !has(&f, &["a"]));
    turn(&mut f, 0, 1);
    assert!(has(&f, &["two"]) && goes_to(&f) == [(0, 0)]);
    turn(&mut f, 0, 0);
    assert!(has(&f, &["one", "b"]) && f.size() == size);
}

#[test]
fn a_walk_with_a_frame_that_would_be_empty_stays_text() {
    let own = r#"root = Walkthrough("t", [Frame("a", Array("", ["1"])), Frame("b", root)])"#;
    assert!(!draws(own));
    for empty in ["Tree(\"\", [])", "Circuit(\"\", [])", "Col([])"] {
        assert!(
            !draws(&THREE.replace("Array(\"\", [\"6\", \"7\"])", empty)),
            "{empty}"
        );
    }
}
