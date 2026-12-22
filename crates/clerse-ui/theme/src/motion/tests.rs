use super::*;
use gpui::{Hsla, Rgba};

// ---- the table against the artifact ----

/// A curve as the artifact writes it.
#[derive(Debug)]
enum Css {
    Bezier([f64; 4]),
    Linear,
    /// `1 - (1 - k)^3`, and the page's `glide` (a cosine).
    Cubic,
    Cosine,
}

impl Css {
    /// The first curve named in `s`; CSS's default when none is.
    fn read(s: &str) -> Css {
        if let Some((_, rest)) = s.split_once("cubic-bezier(") {
            let args = rest.split_once(')').expect("closed").0;
            let v: Vec<f64> = (args.split(','))
                .map(|n| n.trim().parse().expect("a number"))
                .collect();
            return Css::Bezier(v.try_into().expect("four numbers"));
        }
        if s.contains("(1 - k) ** 3") || s.contains("Math.pow(1 - k, 3)") {
            return Css::Cubic;
        }
        if s.contains("glide(") {
            return Css::Cosine;
        }
        let word = |w: &str| {
            s.split(|c: char| !c.is_alphanumeric() && c != '-')
                .any(|x| x == w)
        };
        // The keywords as the CSS spec defines them.
        if word("linear") {
            Css::Linear
        } else if word("ease-in-out") {
            Css::Bezier([0.42, 0., 0.58, 1.])
        } else if word("ease-in") {
            Css::Bezier([0.42, 0., 1., 1.])
        } else if word("ease-out") {
            Css::Bezier([0., 0., 0.58, 1.])
        } else {
            Css::Bezier([0.25, 0.1, 0.25, 1.])
        }
    }

    /// The curve at `t`, worked out another way than the product does: a fine walk along it.
    fn at(&self, t: f64) -> f64 {
        match *self {
            Css::Linear => t,
            Css::Cubic => 1. - (1. - t).powi(3),
            Css::Cosine => (1. - (std::f64::consts::PI * t).cos()) / 2.,
            Css::Bezier([x1, y1, x2, y2]) => {
                let point = |s: f64, a: f64, b: f64| {
                    let r = 1. - s;
                    3. * r * r * s * a + 3. * r * s * s * b + s * s * s
                };
                let s = (0..=20_000)
                    .map(|i| i as f64 / 20_000.)
                    .find(|s| point(*s, x1, x2) >= t)
                    .unwrap_or(1.);
                point(s, y1, y2)
            }
        }
    }
}

/// `s` cut at the commas that are not inside brackets.
fn parts(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// The CSS times (`.28s`) in `s`, in ms.
fn css_times(s: &str) -> Vec<u64> {
    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
        .filter_map(|w| w.strip_suffix('s')?.parse::<f64>().ok())
        .map(|s| (s * 1000.).round() as u64)
        .collect()
}

/// The numbers in `s` that follow one of the ways the scripts write a time.
fn script_times(s: &str) -> Vec<u64> {
    let mut at: Vec<(usize, u64)> = Vec::new();
    for lead in [
        "duration: ",
        "delay: ",
        ") / ",
        "DUR = ",
        "DGLIDE = ",
        "DLAND = ",
        "}, ",
    ] {
        for (i, _) in s.match_indices(lead) {
            let digits: String = (s[i + lead.len()..].chars())
                .take_while(char::is_ascii_digit)
                .collect();
            at.extend(digits.parse().ok().map(|n| (i, n)));
        }
    }
    at.sort();
    at.into_iter().map(|(_, n)| n).collect()
}

/// `(duration, delay)` as the source says. A transition list counts by its first timed part; a
/// `transition-delay` list by its first that is not 0.
fn times(source: &str) -> (u64, u64) {
    let mut v = Vec::new();
    for piece in source.split('…') {
        let css = if piece.contains("transition-delay") {
            css_times(piece)
        } else {
            (parts(piece).into_iter().map(css_times))
                .find(|t| !t.is_empty())
                .unwrap_or_default()
        };
        v.extend(css.into_iter().filter(|t| *t > 0));
        v.extend(script_times(piece));
    }
    (v[0], v.get(1).copied().unwrap_or(0))
}

fn artifact(file: &str) -> String {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/artifact/versions/ux/"
    );
    std::fs::read_to_string(format!("{dir}{file}")).expect("the artifact")
}

#[test]
fn every_motion_is_the_artifacts() {
    let files = ["index.html", "menu.css", "menu.js"].map(|f| (f, artifact(f)));
    let has = |file: &str, piece: &str| {
        let (_, text) = files
            .iter()
            .find(|(f, _)| *f == file)
            .expect("a known file");
        text.contains(piece.trim())
    };
    for r in MOTIONS {
        for piece in r.source.split('…') {
            assert!(
                has(r.file, piece),
                "{}: {piece:?} is not in {}",
                r.name,
                r.file
            );
        }
        let m = r.motion;
        assert_eq!(
            (m.ms, m.delay_ms),
            times(r.source),
            "{}: {}",
            r.name,
            r.source
        );
        let css = Css::read(r.source);
        for t in [0.1, 0.25, 0.5, 0.75, 0.9] {
            let (ours, page) = ((m.ease)(t) as f64, css.at(t as f64));
            assert!(
                (ours - page).abs() < 1e-3,
                "{} at {t}: {ours}, the page {page} ({css:?})",
                r.name
            );
        }
        assert_eq!(((m.ease)(0.), (m.ease)(1.)), (0., 1.), "{}", r.name);
    }
    for w in WAITS {
        assert!(has(w.file, w.source), "{}: {:?}", w.name, w.source);
        let numbers = w.source.split(|c: char| !c.is_ascii_digit());
        assert!(
            numbers
                .filter_map(|n| n.parse().ok())
                .any(|n: u64| n == w.ms),
            "{}: {} is not in {:?}",
            w.name,
            w.ms,
            w.source
        );
    }
}

#[test]
fn a_motion_waits_runs_and_stays_at_its_end() {
    let m = Motion {
        ms: 100,
        delay_ms: 50,
        ease: linear,
    };
    assert_eq!(
        [0., 50., 100., 150., 900.].map(|ms| m.at(ms)),
        [0., 0., 0.5, 1., 1.]
    );
    assert_eq!(m.total_ms(), 150);
}

// ---- tweens ----

const STEADY: Motion = Motion {
    ms: 100,
    delay_ms: 0,
    ease: linear,
};

fn head<T: Mix>(t: &mut Tween<T>, to: T, now: f64, m: Motion) {
    // Not `go`: these hold with `CLERSE_NO_MOTION=1` too.
    t.head_for(to, now, Duration::from_millis(m.ms), m.ease);
}

#[test]
fn a_tween_rests_until_retargeted_and_goes_on_from_where_it_is() {
    let mut t = Tween::at_rest(2_f32);
    assert_eq!((t.value(0.), t.running(0.)), (2., false));
    head(&mut t, 4., 1000., STEADY);
    assert_eq!((t.value(1050.), t.running(1050.)), (3., true));
    // Somewhere else: a full run from here. The same target again does not restart it.
    head(&mut t, 0., 1050., STEADY);
    head(&mut t, 0., 1090., STEADY);
    assert_eq!(t.value(1050.), 3.);
    assert_eq!(t.value(1100.), 1.5);
    assert_eq!((t.value(1150.), t.running(1150.)), (0., false));
}

/// CSS Transitions, "faster reversing of interrupted transitions".
#[test]
fn a_tween_turned_round_takes_only_the_time_it_had_used() {
    let mut t = Tween::at_rest(0_f32);
    head(&mut t, 1., 0., STEADY);
    head(&mut t, 0., 30., STEADY);
    assert!((t.value(30.) - 0.3).abs() < 1e-6 && t.running(59.));
    assert_eq!((t.value(60.5), t.running(60.5)), (0., false));
    // Turned again on the way back, 15 ms in: 0.15 up, 85 ms to go.
    let mut t = Tween::at_rest(0_f32);
    head(&mut t, 1., 0., STEADY);
    head(&mut t, 0., 30., STEADY);
    head(&mut t, 1., 45., STEADY);
    assert!((t.value(45.) - 0.15).abs() < 1e-6);
    assert!(t.running(129.) && !t.running(130.5));
    // Once it stood still, the way back is a full run.
    head(&mut t, 0., 500., STEADY);
    assert!(t.running(599.));
}

#[test]
fn going_with_a_wait_holds_first_and_with_motion_off_is_there_at_once() {
    let mut t = Tween::at_rest(0_f32);
    t.go(
        1.,
        0.,
        Motion {
            delay_ms: 40,
            ..STEADY
        },
    );
    if disabled() {
        assert_eq!((t.value(0.), t.running(0.)), (1., false));
    } else {
        assert_eq!((t.value(40.), t.running(20.)), (0., true));
        assert_eq!(
            (t.value(90.), t.value(140.), t.running(140.)),
            (0.5, 1., false)
        );
    }
}

#[test]
fn a_rect_and_a_colour_move_as_one() {
    let mut t = Tween::at_rest([0_f32, 0., 100., 50.]);
    head(&mut t, [10., 20., 200., 50.], 0., STEADY);
    assert_eq!(t.value(50.), [5., 10., 150., 50.]);

    // Plain channel values: this is about the sums, not a colour of the app.
    let of = |[r, g, b, a]: [f32; 4]| Rgba { r, g, b, a };
    let clear = of([0., 0., 0., 0.]);
    let mut c = Tween::at_rest(clear);
    head(&mut c, of([1., 0.5, 0., 1.]), 0., STEADY);
    // Out of `transparent` it is the colour itself, half there, not a darker one.
    assert_eq!(c.value(50.), of([1., 0.5, 0., 0.5]));
    assert_eq!(c.value(100.), of([1., 0.5, 0., 1.]));
    let red = Hsla::from(of([1., 0., 0., 1.]));
    let mid = Rgba::from(red.mix(Hsla::from(of([0., 0., 1., 1.])), 0.5));
    // Through purple, not round the colour wheel.
    assert!((mid.r - 0.5).abs() < 0.01 && mid.g < 0.01 && (mid.b - 0.5).abs() < 0.01);
}

#[test]
fn a_spring_runs_past_its_target_and_lands_on_it() {
    let mut t = Tween::at_rest(0_f32);
    head(&mut t, 1., 0., LOGO_TURN);
    let top = (0..420).map(|ms| t.value(ms as f64)).fold(0., f32::max);
    assert!(top > 1.05, "{top}");
    assert_eq!(t.value(420.), 1.);
}

// ---- shapes ----

#[test]
fn the_splash_waits_a_beat_then_eases_out() {
    let at = |ms: f32| splash_out(ms / SPLASH_OUT_MS as f32);
    assert_eq!((at(0.), at(120.)), (1., 1.));
    assert!(at(120. + 350. / 3.) < 0.5);
    assert!(at(400.) > 0. && at(400.) < at(300.));
    assert_eq!(at(470.), 0.);
}

#[test]
fn a_branch_slides_in_from_the_left_and_a_card_rises() {
    assert_eq!((Entry::Branch.ms(), Entry::Card.ms()), (320, 240));
    assert_eq!(Entry::Branch.at(0.), (0., -26., 0.));
    assert_eq!(Entry::Card.at(0.), (0., 0., 8.));
    for e in [Entry::Fade, Entry::Branch, Entry::Card] {
        assert_eq!(e.at(1.), (1., 0., 0.));
    }
}

#[test]
fn a_lingering_thing_comes_in_stays_and_goes() {
    assert_eq!(linger_opacity(0.), 0.);
    assert_eq!(linger_opacity(0.1), 1.);
    assert_eq!(linger_opacity(0.5), 1.);
    assert!((linger_opacity(0.7) - 1.).abs() < 1e-5);
    assert!((linger_opacity(0.85) - 0.5).abs() < 1e-5);
    assert_eq!(linger_opacity(1.), 0.);
}

#[test]
fn a_breath_starts_and_ends_at_rest() {
    assert_eq!((breath(0.), breath(0.5), breath(1.)), (0., 1., 0.));
    assert!((breath(0.25) - 0.5).abs() < 1e-3 && (breath(0.75) - 0.5).abs() < 1e-3);
}

#[test]
fn an_expanding_label_waits_130_ms_then_fades_in() {
    let at = |ms| SIDEBAR_LABEL_IN.at(ms);
    assert_eq!([0., 130., 195., 260.].map(at), [0., 0., 0.5, 1.]);
}

#[test]
fn a_count_bump_peaks_at_40_percent_and_rests_at_both_ends() {
    assert_eq!(count_bump(0.), 0.);
    assert!((count_bump(0.4) - 1.).abs() < 1e-3);
    assert!(count_bump(1.).abs() < 1e-3);
    assert!(count_bump(0.2) > 0.5 && count_bump(0.7) < 0.5);
}

#[test]
fn a_bump_rises_twelve_px_and_fades_in_on_one_curve() {
    assert_eq!(bump(0.), (12., 0.));
    assert_eq!(bump(1.), (0., 1.));
    assert_eq!(bump(0.5), (6., 0.5));
}

/// menu.css `.rule.out`: opacity .2s; height .3s after a .1s delay.
#[test]
fn a_removed_rule_fades_first_and_folds_from_its_first_quarter() {
    assert_eq!(rule_out(0.), (1., 1.));
    let (o, h) = rule_out(100.);
    assert!(o > 0. && o < 0.5 && h == 1., "{o} {h}");
    let (o, h) = rule_out(200.);
    assert!(o == 0. && h > 0. && h < 1., "{o} {h}");
    assert_eq!(rule_out(400.), (0., 0.));
}

/// menu.css `.wr.out`: opacity .2s; height .38s after a .12s delay.
#[test]
fn an_answered_waiting_row_fades_then_collapses() {
    assert_eq!(wait_leave(0.), (1., 1.));
    let (o, h) = wait_leave(100.);
    assert!(o > 0. && o < 0.5 && h == 1., "{o} {h}");
    let (o, h) = wait_leave(200.);
    assert!(o == 0. && h > 0. && h < 1., "{o} {h}");
    assert_eq!(wait_leave(500.), (0., 0.));
}

#[test]
fn clear_schedule_staggers_messages_and_reduced_motion_drops_it_all() {
    let s = ClearSchedule::new(10, false);
    assert_eq!((s.fade_ms, s.lines_ms), (260, 700));
    assert_eq!(CLEAR_COMPOSER.ms, 600);
    assert_eq!(s.item_delays_ms[..2], [0, 18]);
    assert_eq!(s.item_delays_ms[8..], [144, 144], "stagger caps at 8 items");
    assert_eq!((s.out_total_ms(true), s.out_total_ms(false)), (700, 404));

    let r = ClearSchedule::new(5, true);
    assert_eq!((r.fade_ms, r.lines_ms), (0, 0));
    assert!(r.item_delays_ms.iter().all(|&d| d == 0));
    assert_eq!(r.out_total_ms(true), 0);
}

/// REF `P9-clear`: the label holds for 480 ms, is gone at 700, and the new one is in at 960.
#[test]
fn a_cut_branchs_label_goes_out_with_the_line_and_the_new_one_comes_in() {
    assert_eq!(clear_label(0.), (false, 1.));
    assert_eq!(clear_label(480.), (false, 1.));
    let (new, o) = clear_label(590.);
    assert!(!new && o > 0. && o < 1., "{o}");
    assert_eq!(clear_label(700.), (true, 0.));
    assert_eq!(clear_label(960.), (true, 1.));
}

#[test]
fn a_branch_flash_holds_a_third_then_eases_out_and_a_card_goes_out_at_once() {
    assert_eq!((branch_flash(0.), branch_flash(455.)), (1., 1.));
    let (a, b) = (branch_flash(700.), branch_flash(1000.));
    assert!(a > b && b > 0. && a < 1., "{a} {b}");
    assert_eq!(branch_flash(1300.), 0.);
    assert_eq!((card_flash(899., 900), card_flash(900., 900)), (1., 0.));
}

/// `@keyframes sent`: from its place down by 3 px, and back.
#[test]
fn a_send_pushes_the_composer_down_and_lets_it_back() {
    let at = |k: f32| send_recoil(k * SEND_RECOIL.ms as f32);
    assert_eq!([at(0.), at(1.), at(2.)], [0.; 3]);
    assert!((at(0.4) - 3.).abs() < 1e-3);
    assert!(at(0.1) > 0.5 && at(0.1) < at(0.2) && at(0.6) > at(0.8));
}
