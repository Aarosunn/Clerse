use super::live_files::{CARD, SECOND, open_read, rows_with_places, wait, wheel};
use super::notes::{
    NOTE, TURN, another_window_writes, checkbox_beside, double_click_in, letters, note_with,
};
use super::*;
use clerse_theme::tokens::{CHECKBOX_FILL, LANDING_LINE_A, color_a};
use std::path::Path;
use std::time::Duration;

const FULL: f32 = 0.2;

struct Light {
    y: std::ops::Range<f32>,
    x: std::ops::Range<f32>,
    strength: f32,
}

fn hue(token: u32) -> String {
    let colour = format!("{:?}", color_a(token));
    colour.split(" a:").next().unwrap().to_string()
}

fn lights(cx: &mut VisualTestContext) -> Vec<Light> {
    quads_of(LANDING_LINE_A, cx)
}

fn quads_of(token: u32, cx: &mut VisualTestContext) -> Vec<Light> {
    let hue = hue(token);
    let scale = cx.update(|w, _| w.scale_factor());
    let mut lights: Vec<_> = (cx.scene().iter())
        .filter(|l| l.contains(" quad "))
        .filter_map(|l| {
            let mut words = l.split(' ');
            let mut number = || words.next().unwrap().to_string();
            let (x, y, size) = (number(), number(), number());
            let (w, h) = size.split_once('x').unwrap();
            let [x, y, w, h] = [&x, &y, w, h].map(|n| n.parse::<f32>().unwrap() / scale);
            let alpha = l.split_once(&hue)?.1.strip_prefix(" a: ")?;
            let digits = alpha.split(|c: char| !c.is_ascii_digit() && c != '.');
            Some(Light {
                y: y..y + h,
                x: x..x + w,
                strength: digits.into_iter().next()?.parse().unwrap(),
            })
        })
        .filter(|l| l.strength > 0.)
        .collect();
    lights.sort_by(|a, b| a.y.start.total_cmp(&b.y.start));
    lights
}

pub(super) fn lit_rows(card: &'static str, cx: &mut VisualTestContext) -> Vec<String> {
    let lights = lights(cx);
    let rows = rows_with_places(card, cx).into_iter();
    rows.filter(|(y, _)| lights.iter().any(|l| l.y.contains(y)))
        .map(|(_, text)| text)
        .collect()
}

fn place(card: &'static str, cx: &mut VisualTestContext, word: &str) -> f32 {
    let rows = rows_with_places(card, cx);
    let row = rows.iter().find(|(_, text)| text == word);
    row.unwrap_or_else(|| panic!("no {word:?} in {rows:?}")).0
}

fn claude_writes(path: &Path, cx: &mut VisualTestContext, text: &str) {
    let draws = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().draws);
    let before = draws(cx);
    std::fs::write(path, text).unwrap();
    let is_seen = (0..20).any(|_| {
        wait(cx, SECOND / 20);
        draws(cx) > before
    });
    assert!(is_seen, "the card shows what is on the disk");
}

fn file_of<'a>(
    text: &str,
    cx: &'a mut TestAppContext,
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    &'a mut VisualTestContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, text).unwrap();
    let (_wb, cx) = open_read(&path, cx);
    assert!(
        lights(cx).is_empty(),
        "nothing is new in a card just opened"
    );
    (dir, path, cx)
}

#[gpui::test]
fn one_changed_item_of_five_is_lit_with_its_marker_and_no_other(cx: &mut TestAppContext) {
    let (_dir, path, cx) = file_of("- one\n- two\n- three\n- four\n- five", cx);
    claude_writes(&path, cx, "- one\n- two\n- Zebra\n- four\n- five");
    assert_eq!(lit_rows(CARD, cx), ["Zebra"]);
    let found = lights(cx);
    assert_eq!(found.len(), 1);
    assert!(
        (found[0].strength - FULL).abs() < 1e-3,
        "at its full strength"
    );
    let word = letters_in_card(cx, 'Z');
    assert!(
        found[0].x.start < f32::from(word.x) - 14.,
        "the marker is lit too"
    );
    assert!(
        found[0].x.end > f32::from(word.x) + 300.,
        "to the right end"
    );
}

fn letters_in_card(cx: &mut VisualTestContext, letter: char) -> Point<Pixels> {
    super::notes::letters_in(CARD, cx, letter)[0].at
}

#[gpui::test]
fn a_light_lies_behind_the_checkbox_of_its_item(cx: &mut TestAppContext) {
    let (_dir, path, cx) = file_of("- [ ] one\n- [ ] two", cx);
    claude_writes(&path, cx, "- [ ] one\n- [x] two");
    let drawn = cx.scene();
    let nth = |token: u32| drawn.iter().position(|l| l.contains(&hue(token)));
    let light = nth(LANDING_LINE_A).expect("the item is lit");
    assert!(light < nth(CHECKBOX_FILL << 8 | 0xFF).expect("a ticked box"));
}

#[gpui::test]
fn only_what_is_new_or_different_is_lit(cx: &mut TestAppContext) {
    let table: [(&str, &str, &str, &[&str]); 19] = [
        ("a paragraph", "one\n\ntwo", "one\n\nnew\n\ntwo", &["new"]),
        ("a heading", "# one\n\ntwo", "# new\n\ntwo", &["new"]),
        ("its level", "# one\n\ntwo", "## one\n\ntwo", &["one"]),
        (
            "only bold",
            "one two\n\ntwo",
            "one **two**\n\ntwo",
            &["onetwo"],
        ),
        ("the first", "one\n\ntwo", "new\n\none\n\ntwo", &["new"]),
        ("the last", "one\n\ntwo", "one\n\ntwo\n\nnew", &["new"]),
        (
            "a tick",
            "- [ ] one\n- [ ] two",
            "- [ ] one\n- [x] two",
            &["two"],
        ),
        (
            "a new item renumbers those below",
            "1. one\n2. two\n3. three",
            "1. one\n2. new\n3. two\n4. three",
            &["new"],
        ),
        (
            "an item in an item",
            "- one\n  - two\n  - three\n- four",
            "- one\n  - two\n  - new\n- four",
            &["new"],
        ),
        (
            "an item with others in it",
            "- one\n  - two\n- three",
            "- new\n  - two\n- three",
            &["new"],
        ),
        (
            "an item moved into another",
            "- one\n- two\n- three",
            "- one\n  - two\n- three",
            &["two"],
        ),
        (
            "a second paragraph of an item",
            "- one\n\n  two\n- three",
            "- one\n\n  new\n- three",
            &["new"],
        ),
        (
            "a table row",
            "| a | b |\n|---|---|\n| one | two |\n| three | four |",
            "| a | b |\n|---|---|\n| one | two |\n| three | new |",
            &["threenew"],
        ),
        (
            "a table head",
            "| a | b |\n|---|---|\n| one | two |",
            "| a | new |\n|---|---|\n| one | two |",
            &["anew"],
        ),
        (
            "code as a whole",
            "one\n\n```\ntwo\nthree\n```",
            "one\n\n```\ntwo\nnew\n```",
            &["two", "new"],
        ),
        (
            "in a quote",
            "> one\n>\n> two\n\nthree",
            "> one\n>\n> new\n\nthree",
            &["new"],
        ),
        (
            "one that was there twice",
            "one\n\ntwo\n\none",
            "one\n\none\n\ntwo\n\none",
            &["one"],
        ),
        ("moved", "one\n\ntwo\n\nthree", "three\n\none\n\ntwo", &[]),
        ("less", "one\n\ntwo\n\nthree", "one\n\nthree", &[]),
    ];
    let (_dir, path, cx) = file_of("", cx);
    for (what, was, now, lit) in table {
        claude_writes(&path, cx, was);
        wait(cx, SECOND * 3);
        assert!(lights(cx).is_empty(), "{what}: all is old");
        claude_writes(&path, cx, now);
        let letters = |row: String| row.replace(|c: char| !c.is_alphabetic(), "");
        let rows: Vec<_> = lit_rows(CARD, cx).into_iter().map(letters).collect();
        assert_eq!(rows, lit, "{what}");
    }
}

#[gpui::test]
fn two_lit_neighbours_stand_apart(cx: &mut TestAppContext) {
    let (_dir, path, cx) = file_of("- one\n- two\n\nthree", cx);
    claude_writes(&path, cx, "- new\n- newer\n\nnewest\n\n- three\n  - four");
    let found = lights(cx);
    assert_eq!(found.len(), 5);
    for pair in found.windows(2) {
        let gap = pair[1].y.start - pair[0].y.end;
        assert!(gap > 0.5, "{:?} and {:?}", pair[0].y, pair[1].y);
    }
}

fn frames_in_a_second(cx: &mut VisualTestContext) -> gpui::DrawCounters {
    let counters = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters());
    let before = counters(cx);
    (0..60).for_each(|_| cx.next_frame());
    let after = counters(cx);
    gpui::DrawCounters {
        draws: after.draws - before.draws,
        layouts: after.layouts - before.layouts,
        ..Default::default()
    }
}

#[gpui::test]
fn a_light_holds_then_fades_and_after_2600_ms_no_frame_is_asked_for(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (_dir, path, cx) = file_of("one\n\ntwo", cx);
    claude_writes(&path, cx, "one\n\nnew");
    let strength = |cx: &mut VisualTestContext| lights(cx).first().map_or(0., |l| l.strength);
    let after = |cx: &mut VisualTestContext, ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.frame_now();
        strength(cx)
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(near(strength(cx), FULL));
    assert!(near(after(cx, 900), FULL), "still whole after 900 ms");
    let first = after(cx, 200);
    let second = after(cx, 400);
    assert!(first < FULL && second < first && second > 0.);
    let fading = frames_in_a_second(cx);
    assert!(fading.draws > 50, "{fading:?}");
    assert_eq!(fading.layouts, 0, "a frame of the fade lays nothing out");
    assert_eq!(after(cx, 101), 0.);
    assert_eq!(frames_in_a_second(cx).draws, 0);
}

#[gpui::test]
fn with_motion_off_a_light_does_not_fade_and_is_gone_after_2600_ms(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(true);
    let (_dir, path, cx) = file_of("one\n\ntwo", cx);
    cx.frame_now();
    assert_eq!(frames_in_a_second(cx).draws, 0, "the card has opened");
    claude_writes(&path, cx, "one\n\nnew");
    let whole = |cx: &mut VisualTestContext| {
        assert_eq!(lit_rows(CARD, cx), ["new"]);
        assert!((lights(cx)[0].strength - FULL).abs() < 1e-3);
    };
    whole(cx);
    for _ in 0..2 {
        assert_eq!(frames_in_a_second(cx).draws, 0, "nothing moves");
        whole(cx);
    }
    wait(cx, Duration::from_millis(590));
    whole(cx);
    wait(cx, Duration::from_millis(10));
    assert!(lights(cx).is_empty());
}

#[gpui::test]
fn what_changed_before_the_last_change_goes_out_in_its_own_time(cx: &mut TestAppContext) {
    let (_dir, path, cx) = file_of("one\n\ntwo\n\nthree", cx);
    claude_writes(&path, cx, "Zebra\n\ntwo\n\nthree");
    wait(cx, SECOND / 2);
    claude_writes(&path, cx, "above\n\nZebra\n\ntwo\n\nQuick");
    assert_eq!(lit_rows(CARD, cx), ["above", "Zebra", "Quick"]);
    wait(cx, SECOND * 2);
    assert_eq!(lit_rows(CARD, cx), ["above", "Quick"]);
    wait(cx, SECOND);
    assert!(lights(cx).is_empty());
}

#[gpui::test]
fn a_file_that_was_gone_for_a_moment_lights_only_what_changed(cx: &mut TestAppContext) {
    let (_dir, path, cx) = file_of("one\n\ntwo", cx);
    std::fs::remove_file(&path).unwrap();
    wait(cx, SECOND);
    assert!(lights(cx).is_empty());
    claude_writes(&path, cx, "one\n\nnew");
    assert_eq!(lit_rows(CARD, cx), ["new"]);
}

fn numbered(line: impl Fn(usize) -> String, end: &str) -> Vec<String> {
    (0..120).map(|i| line(i) + end).collect()
}

fn long_texts() -> Vec<(&'static str, Vec<String>, Vec<String>)> {
    let row = |i: usize| format!("| row{i} | yes |");
    let mut table = numbered(row, "\n");
    table.insert(0, "| a | b |\n|---|---|\n".into());
    let mut code = numbered(|i| format!("line{i}"), "\n");
    code.insert(0, "```\n".into());
    vec![
        (
            "paragraphs",
            numbered(|i| format!("part{i}"), "\n\n"),
            vec!["new\n\n".into(), "many new words ".repeat(60) + "\n\n"],
        ),
        (
            "a list",
            numbered(|i| format!("- item{i}"), "\n"),
            vec![
                "- new\n".into(),
                "- ".to_string() + &"new ".repeat(200) + "\n",
            ],
        ),
        ("a table", table, vec!["| new | yes |\n".into()]),
        ("code", code, vec!["new\n".into(), "yes\n".into()]),
    ]
}

type Written<'a> = dyn FnMut(&mut VisualTestContext, &str) + 'a;

fn stays_in_sight(
    card: &'static str,
    cx: &mut VisualTestContext,
    (what, lines, added): (&str, &[String], &[String]),
    write: &mut Written,
) {
    let rows = rows_with_places(card, cx);
    let in_sight = rows[rows.len() / 2].1.clone();
    let digits = rows[0].1.replace(|c: char| !c.is_ascii_digit(), "");
    let first: usize = digits.parse().unwrap();
    let mut lines = lines.to_vec();
    let mut both_ends = |places: &[usize]| {
        for (i, place) in places.iter().enumerate() {
            lines.insert(*place, added[i % added.len()].clone());
        }
        lines.concat()
    };
    for places in [&[first - 1][..], &[1, 2, 3], &[first + 60, first - 1, 4]] {
        let text = both_ends(places);
        let what = format!("{what}, new at {places:?}");
        does_not_move(card, cx, (&what, &in_sight), |cx| write(cx, &text));
    }
}

fn does_not_move(
    card: &'static str,
    cx: &mut VisualTestContext,
    (what, in_sight): (&str, &str),
    write: impl FnOnce(&mut VisualTestContext),
) {
    let at = place(card, cx, in_sight);
    write(cx);
    let moved = place(card, cx, in_sight) - at;
    assert!(moved.abs() < 1., "{what}: moved by {moved}");
    (0..10).for_each(|_| cx.next_frame());
    let moved = place(card, cx, in_sight) - at;
    assert!(moved.abs() < 1., "{what}: later by {moved}");
}

#[gpui::test]
fn what_comes_in_above_does_not_move_what_is_in_sight(cx: &mut TestAppContext) {
    for (what, lines, added) in long_texts() {
        let (_dir, path, cx) = file_of(&lines.concat(), cx);
        wheel(cx, -1200., 3);
        stays_in_sight(CARD, cx, (what, &lines, &added), &mut |cx, text| {
            claude_writes(&path, cx, text);
        });
    }
}

#[gpui::test]
fn what_changes_above_a_paragraph_cut_by_the_top_does_not_move_it(cx: &mut TestAppContext) {
    let list = |last: &str| "- item\n".repeat(7) + "- " + last + "\n\n";
    let code = "```\n".to_string() + &"line\n".repeat(12) + "```\n\n";
    let thin_letters = ("ill ".repeat(20) + "\n\n").repeat(10);
    let changes = [
        ("a new list", String::new(), list("item")),
        ("one item of a list", list("item"), list("new")),
        ("new code", String::new(), code),
        ("lower than guessed", String::new(), thin_letters),
        ("a list that goes", list("item"), String::new()),
    ];
    let long = "many words ".repeat(60) + "\n\n";
    for (what, was, now) in changes {
        let text = |above: &str| format!("Top\n\n{above}Quick {long}# below\n\n{long}{long}");
        let (_dir, path, cx) = file_of(&text(&was), cx);
        let [top, cut] = ['T', 'Q'].map(|letter| letters_in_card(cx, letter).y);
        wheel(cx, f32::from(top - cut) - 60., 3);
        let start = super::notes::letters_in(CARD, cx, 'Q');
        assert!(start.is_empty(), "{what}: the top cuts the paragraph");
        does_not_move(CARD, cx, (what, "below"), |cx| {
            claude_writes(&path, cx, &text(&now));
        });
    }
}

#[gpui::test]
fn equal_items_in_sight_stay_when_all_around_their_list_changes(cx: &mut TestAppContext) {
    let mut items = vec!["- [ ] item\n"; 120];
    items[45] = "- [x] item\n";
    let items = items.concat();
    let after = "after\n\n".repeat(5);
    let was = format!("# Above\n\n{items}\n# Below\n\n{after}");
    let many = "many new words ".repeat(60);
    let now = format!("{many}\n\n# Above\n\n{many}\n\n{items}\n# Below\n\n{many}\n\n{after}");
    let (_dir, path, cx) = file_of(&was, cx);
    wheel(cx, -1200., 3);
    let ticked = |cx: &mut VisualTestContext| {
        let found = quads_of(CHECKBOX_FILL << 8 | 0xFF, cx);
        assert_eq!(found.len(), 1, "the ticked item is in sight");
        found[0].y.start
    };
    let only_items = |cx: &mut VisualTestContext| {
        let rows = rows_with_places(CARD, cx);
        assert!(rows.iter().all(|(_, text)| text == "item"), "{rows:?}");
    };
    only_items(cx);
    let at = ticked(cx);
    claude_writes(&path, cx, &now);
    for when in ["at once", "later"] {
        only_items(cx);
        let moved = ticked(cx) - at;
        assert!(moved.abs() < 1., "{when}: moved by {moved}");
        (0..10).for_each(|_| cx.next_frame());
    }
}

fn cut_by_the_top_stays(
    card: &'static str,
    cx: &mut VisualTestContext,
    what: &str,
    write: impl FnOnce(&mut VisualTestContext),
) {
    let zebra = |cx: &mut VisualTestContext| {
        let found = super::notes::letters_in(card, cx, 'Z');
        found.first().map(|letter| f32::from(letter.at.y))
    };
    let at = zebra(cx).unwrap_or_else(|| panic!("{what}: the end of the paragraph is in sight"));
    let start = super::notes::letters_in(card, cx, 'Q');
    assert!(start.is_empty(), "{what}: the top cuts the paragraph");
    write(cx);
    for when in ["at once", "later"] {
        let now = zebra(cx);
        let is_there = now.is_some_and(|now| (now - at).abs() < 1.);
        assert!(is_there, "{what}, {when}: from {at} to {now:?}");
        (0..10).for_each(|_| cx.next_frame());
    }
}

fn to_the_cut(card: &'static str, cx: &mut VisualTestContext, under_top: f32) -> f32 {
    let head = px(clerse_theme::tokens::VIEW_CARD_TAB_H);
    let top = cx.debug_bounds(card).unwrap().top() + head;
    let end = super::notes::letters_in(card, cx, 'Z')[0].at.y;
    f32::from(top - end) + under_top
}

#[gpui::test]
fn what_changes_below_a_paragraph_cut_by_the_top_does_not_move_it(cx: &mut TestAppContext) {
    let words = "many words ".repeat(20);
    let text = |between: &str| {
        let after = "more words\n\n".repeat(40);
        format!("Top\n\nQuick {words}Zebra\n\n{between}# below\n\n{after}")
    };
    let list = "- item\n".repeat(8) + "\n";
    let long = "after ".repeat(200) + "\n\n";
    for (what, under_top, was, now) in [
        ("a new list", 60., "", &*list),
        (
            "a longer paragraph, half a row in sight",
            4.,
            "after\n\n",
            &long,
        ),
    ] {
        let (_dir, path, cx) = file_of(&text(was), cx);
        let by = to_the_cut(CARD, cx, under_top);
        wheel(cx, by, 3);
        cut_by_the_top_stays(CARD, cx, what, |cx| claude_writes(&path, cx, &text(now)));
        let (wb, cx) = note_with(&text(was), cx);
        let by = to_the_cut(NOTE, cx, under_top);
        wheel_on_the_note(cx, by);
        cut_by_the_top_stays(NOTE, cx, &format!("{what}, in a note"), |cx| {
            another_window_writes(&wb, cx, &text(now));
        });
    }
}

#[gpui::test]
fn a_note_scrolled_to_its_end_stays_when_another_window_writes(cx: &mut TestAppContext) {
    let long = numbered(|i| format!("part{i}"), "\n\n").concat();
    let more = "- new\n".repeat(12);
    for (what, was, now, in_sight) in [
        ("at its end", long.clone(), long.clone() + &more, "part119"),
        ("short", "one\n\n".into(), format!("one\n\n{long}"), "one"),
    ] {
        let (wb, cx) = note_with(&was, cx);
        wheel_on_the_note(cx, -100_000.);
        does_not_move(NOTE, cx, (what, in_sight), |cx| {
            another_window_writes(&wb, cx, &now);
        });
    }
}

#[gpui::test]
fn a_card_at_its_top_stays_there_and_shows_the_new_line(cx: &mut TestAppContext) {
    let text = numbered(|i| format!("part{i}"), "\n\n").concat();
    let (_dir, path, cx) = file_of(&text, cx);
    let top = place(CARD, cx, "part0");
    claude_writes(&path, cx, &format!("new\n\n{text}"));
    assert_eq!(place(CARD, cx, "new"), top);
    assert_eq!(lit_rows(CARD, cx), ["new"]);
}

fn wheel_on_the_note(cx: &mut VisualTestContext, by: f32) {
    let position = cx.debug_bounds(NOTE).unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
}

#[gpui::test]
fn a_note_lights_what_another_window_wrote_and_its_text_in_sight_stays(cx: &mut TestAppContext) {
    let one_paragraph = numbered(|i| format!("row{i}"), "\n");
    let mut texts = long_texts();
    texts.push(("lines", one_paragraph, vec!["new\n".into()]));
    for (what, lines, added) in texts {
        let (wb, cx) = note_with(&lines.concat(), cx);
        assert!(lights(cx).is_empty());
        wheel_on_the_note(cx, -1200.);
        stays_in_sight(NOTE, cx, (what, &lines, &added), &mut |cx, text| {
            another_window_writes(&wb, cx, text);
        });
    }
    let (wb, cx) = note_with("one\n\n- two\n- three", cx);
    another_window_writes(&wb, cx, "one\n\n- two\n- Zebra");
    assert_eq!(lit_rows(NOTE, cx), ["Zebra"]);
}

#[gpui::test]
fn what_the_user_types_and_ticks_is_not_lit(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [ ] Quick\n- [ ] two", cx);
    let tick = checkbox_beside(&letters(cx, 'Q')[0]);
    click(cx, tick);
    assert!(lights(cx).is_empty(), "ticked");
    double_click_in(cx, 'Q');
    cx.simulate_input("Z");
    click_on(cx, TURN);
    assert!(lights(cx).is_empty(), "typed");
    let ours = wb.read_with(cx, |t, cx| {
        t.windows[&crate::viewer::view_win(3)]
            .read(cx)
            .note_text(cx)
    });
    let ours = ours.unwrap();
    assert!(ours.contains("[x] QZuick"), "{ours}");
    another_window_writes(&wb, cx, &ours);
    assert!(lights(cx).is_empty(), "the same text again");

    double_click_in(cx, 'Q');
    cx.simulate_input("Y");
    wb.update(cx, Workbench::flush_note_saves);
    let note = wb.read_with(cx, |t, _| t.windows[&crate::viewer::view_win(3)].clone());
    let ours = note.read_with(cx, |note, cx| note.note_text(cx).unwrap());
    assert!(ours.contains('Y'));
    wb.update_in(cx, |t, w, cx| {
        w.blur(cx);
        note.update(cx, crate::chat::window::ThreadWindow::read_note);
        t.with_live(w, cx, |l| {
            for text in [ours.clone(), ours + "\n- theirs"] {
                let mut view = l.model.views[0].clone();
                view.item.text = Some(text);
                l.model.apply(Event::ViewUpdated { view });
            }
        });
    });
    cx.run_until_parked();
    assert_eq!(lit_rows(NOTE, cx), ["theirs"], "in one frame with ours");
}

#[gpui::test]
fn lights_on_unchanged_parts_stay_when_a_note_is_edited_or_ticked(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("- [ ] Quick\n\ntwo", cx);
    another_window_writes(&wb, cx, "- [ ] New\n\nZebra");
    assert_eq!(lit_rows(NOTE, cx), ["New", "Zebra"]);

    let tick = checkbox_beside(&letters(cx, 'N')[0]);
    click(cx, tick);
    assert_eq!(
        lit_rows(NOTE, cx),
        ["Zebra"],
        "ticking a lit item unlights it"
    );

    double_click_in(cx, 'N');
    cx.simulate_input("Y");
    click_on(cx, TURN);
    assert_eq!(lit_rows(NOTE, cx), ["Zebra"], "leaving the editor");
}
