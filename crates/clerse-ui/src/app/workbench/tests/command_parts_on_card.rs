use super::command_parts::{MENU, menu_is_open, rest_on, tip_is, typed};
use super::requests::{decision_of, runs, set_guard_clock, zoomed};
use super::side::settle;
use super::*;
use gpui::Bounds;

const COMMAND: &str = "sort -rh a.txt --nope | wc -l";
const STEPS: [&str; 2] = ["sort -rh a.txt --nope", "| wc -l"];
const ONE: &str = "sort -rh a.txt --nope";
const WINDOWS: [((f32, f32), f32); 3] =
    [((1440., 900.), 1.), ((896., 561.), 0.5), ((896., 561.), 2.)];
const KEYS: [&str; 5] = ["y", "a", "n", "d", "r"];

fn asks<'a>(
    commands: &[&str],
    (w, h): (f32, f32),
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(w), px(h)));
    for (n, command) in commands.iter().enumerate() {
        incoming(&wb, cx, runs(&format!("r{}", n + 1), command));
    }
    set_guard_clock(&wb, cx, 10);
    settle(&wb, cx);
    super::advance_chats(cx, 1.);
    zoomed(&wb, cx, 1.);
    sent(&wb, cx);
    (wb, cx)
}

fn part(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (id, steps): (&str, &[&str]),
    word: &str,
) -> Point<Pixels> {
    let (n, step) = (steps.iter().enumerate())
        .find(|(_, step)| step.contains(word))
        .expect("a step has it");
    let button = decision_of(wb, cx, id, "y");
    let card = button.trim_start_matches("decide-").trim_end_matches("-y");
    let words = cx
        .debug_bounds(sel(format!("perm-part-{card}-{n}-row-0")))
        .expect("the parts of the step are drawn");
    let letters = step.find(word).unwrap() as f32 + word.len() as f32 / 2.;
    let letter = words.size.width / step.len() as f32;
    point(words.left() + letter * letters, words.center().y)
}

fn click_part(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    card: (&str, &[&str]),
    word: &str,
) {
    let at = part(wb, cx, card, word);
    click(cx, at);
    assert!(menu_is_open(wb, cx), "{word}");
}

fn buttons(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    ids: &[&str],
) -> Vec<Bounds<Pixels>> {
    let mut all = vec![];
    for id in ids {
        for key in KEYS {
            let name = decision_of(wb, cx, id, key);
            all.push(cx.debug_bounds(name).expect(name));
        }
    }
    all
}

fn waits(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| {
        let asked = t.live_ref().unwrap().model.permissions.iter();
        asked.map(|p| p.request_id.clone()).collect()
    })
}

#[gpui::test]
fn a_known_part_on_a_card_says_what_it_does_and_an_unknown_one_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = asks(&[COMMAND], (1600., 1000.), cx);
    let card = ("r1", &STEPS[..]);
    let known = [
        ("sort", "Sorts lines"),
        (
            "-rh",
            "-r: Turns the order around · -h: Sorts sizes such as 2K and 1G",
        ),
        ("wc", "Counts lines, words and bytes"),
        ("-l", "Counts the lines"),
    ];
    let quads = |cx: &mut VisualTestContext| cx.update(|w, _| w.painted_quads().len());
    let unknown = part(&wb, cx, card, "a.txt");
    rest_on(cx, unknown);
    let without_tip = quads(cx);
    for (word, says) in known {
        let at = part(&wb, cx, card, word);
        rest_on(cx, at);
        assert!(tip_is(cx, says), "{word}: {says}");
        assert!(quads(cx) > without_tip, "{word}");
        for word in ["a.txt", "--nope"] {
            let at = part(&wb, cx, card, word);
            rest_on(cx, at);
            assert_eq!(quads(cx), without_tip, "{word}");
        }
    }
}

#[gpui::test]
fn a_part_on_a_card_offers_a_btw_and_the_request_still_waits(cx: &mut TestAppContext) {
    for (command, steps, word, named) in [
        (COMMAND, &STEPS[..], "wc", "`wc`"),
        (COMMAND, &STEPS, "|", "`|`"),
        (COMMAND, &STEPS, "--nope", "`--nope` of `sort`"),
        (ONE, &[ONE], "-rh", "`-rh` of `sort`"),
    ] {
        let (wb, cx) = asks(&[command], (1600., 1000.), cx);
        click_part(&wb, cx, ("r1", steps), word);
        cx.simulate_keystrokes("y");
        assert!(menu_is_open(&wb, cx), "a key answers nothing");
        click_on(cx, MENU);
        settle(&wb, cx);
        let question = format!("What does {named} do in this command?\n\n```\n{command}\n```");
        assert_eq!(typed(&wb, cx), Some((1, question.clone())));
        cx.simulate_input("y");
        let typed_on = question.replace("command?", "command?y");
        assert_eq!(typed(&wb, cx), Some((1, typed_on)));
        assert_eq!(sent(&wb, cx), [], "{word}");
        assert_eq!(waits(&wb, cx), ["r1"]);
        buttons(&wb, cx, &["r1"]);
    }
}

#[gpui::test]
fn a_command_shown_as_written_explains_the_parts_that_are_known(cx: &mut TestAppContext) {
    let written = "sort -r data | bash";
    let (wb, cx) = asks(&[written], (1600., 1000.), cx);
    let card = ("r1", &[written][..]);
    for (word, says) in [("sort", "Sorts lines"), ("-r", "Turns the order around")] {
        let at = part(&wb, cx, card, word);
        rest_on(cx, at);
        assert!(tip_is(cx, says), "{word}: {says}");
    }
    click_part(&wb, cx, card, "sort");
    click_on(cx, MENU);
    settle(&wb, cx);
    let question = format!("What does `sort` do in this command?\n\n```\n{written}\n```");
    assert_eq!(typed(&wb, cx), Some((1, question)));
    assert_eq!(waits(&wb, cx), ["r1"]);
}

#[gpui::test]
fn a_btw_about_a_part_has_the_tabs_of_the_command(cx: &mut TestAppContext) {
    for command in ["cut -d'\t' -f2 a.txt", "cut -d'\t' -f2 a.txt | bash"] {
        let (wb, cx) = asks(&[command], (1600., 1000.), cx);
        let shown = command.replace('\t', "    ");
        click_part(&wb, cx, ("r1", &[&shown]), "-f2");
        click_on(cx, MENU);
        settle(&wb, cx);
        let question =
            format!("What does `-f2` of `cut` do in this command?\n\n```\n{command}\n```");
        assert_eq!(typed(&wb, cx), Some((1, question)));
    }
}

#[gpui::test]
fn a_click_on_a_button_beside_the_menu_only_closes_it(cx: &mut TestAppContext) {
    for key in KEYS {
        let (wb, cx) = asks(&[ONE], (1600., 1000.), cx);
        click_part(&wb, cx, ("r1", &[ONE]), "sort");
        let button = decision_of(&wb, cx, "r1", key);
        click_on(cx, button);
        assert!(!menu_is_open(&wb, cx), "{key}");
        assert_eq!(sent(&wb, cx), [], "{key}");
        assert_eq!(waits(&wb, cx), ["r1"], "{key}");
        assert_eq!(typed(&wb, cx), None, "{key}");
        assert!(wb.read_with(cx, |t, _| t.perm_reply.is_none()), "{key}");
    }
    let (wb, cx) = asks(&[ONE], (1600., 1000.), cx);
    click_part(&wb, cx, ("r1", &[ONE]), "sort");
    let button = decision_of(&wb, cx, "r1", "y");
    click_on(cx, button);
    click_on(cx, button);
    let allowed = [("r1".to_string(), Decision::Allow)];
    assert_eq!(responses(&sent(&wb, cx)), allowed, "the next click answers");
}

fn middle_of_the_chat_in_sight(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (w, h): (f32, f32),
    zoom: f32,
) {
    wb.update(cx, |t, _| {
        let chat = t.scene.windows.iter().find(|win| win.id == 1).unwrap().rect;
        t.camera.pan = point(
            w / 2. - (chat.x + chat.w / 2.) * zoom,
            h / 2. - (chat.y + chat.h / 2.) * zoom,
        );
    });
    zoomed(wb, cx, zoom);
}

fn brought_to(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    to: Point<Pixels>,
) {
    wb.update(cx, |t, cx| {
        let by = (to - from).map(f32::from);
        t.camera.pan += by;
        t.sync(cx);
        cx.notify();
    });
    super::advance_chats(cx, 0.2);
}

fn no_answer_is_under(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    popup: Bounds<Pixels>,
    case: &str,
) {
    for answer in buttons(wb, cx, &["r1", "r2"]) {
        assert!(!popup.intersects(&answer), "{case}: {popup:?} {answer:?}");
    }
}

#[gpui::test]
fn no_tip_and_no_menu_lies_over_an_answer(cx: &mut TestAppContext) {
    let cards = [("r1", &STEPS[..], "wc"), ("r2", &[ONE][..], "-rh")];
    for ((w, h), zoom) in WINDOWS {
        let (wb, cx) = asks(&[COMMAND, ONE], (w, h), cx);
        middle_of_the_chat_in_sight(&wb, cx, (w, h), zoom);
        let canvas = crate::canvas::fit::canvas_rect(w, h);
        for y in [canvas.y + 14., h / 2., canvas.y + canvas.h - 14.] {
            for (id, steps, word) in cards {
                let case = format!("{id} at {y} of {w}x{h}, zoom {zoom}");
                let from = part(&wb, cx, (id, steps), word);
                brought_to(&wb, cx, from, point(px(canvas.x + 100.), px(y)));
                let at = part(&wb, cx, (id, steps), word);
                rest_on(cx, at);
                let tip = cx.debug_bounds("text-tip").expect(&case);
                no_answer_is_under(&wb, cx, tip, &case);
                click(cx, at);
                assert!(menu_is_open(&wb, cx), "{case}");
                let menu = cx.debug_bounds(MENU).expect(&case).dilate(px(6.));
                no_answer_is_under(&wb, cx, menu, &case);
                let window = Bounds::new(point(px(0.), px(0.)), gpui::size(px(w), px(h)));
                assert_eq!(menu.intersect(&window), menu, "{case}: it can be read");
                cx.simulate_keystrokes("escape");
                assert!(!menu_is_open(&wb, cx), "{case}");
            }
        }
    }
}

#[gpui::test]
fn the_menu_is_free_of_the_answers_in_each_draw_of_a_glide(cx: &mut TestAppContext) {
    let (wb, cx) = asks(&[COMMAND, ONE], (1600., 1000.), cx);
    click_part(&wb, cx, ("r1", &STEPS), "sort");
    let menu = cx.debug_bounds(MENU).expect("the menu");
    let button = decision_of(&wb, cx, "r1", "y");
    let rested = cx.debug_bounds(button).expect("a button");
    let onto_the_menu = menu.center().y - rested.center().y;
    for part_of_the_way in [0.5, 0.8, 1., 1.2, 0.] {
        let by = onto_the_menu * part_of_the_way;
        let start = cx.update(|window, cx| {
            let start = wb.update(cx, |t, _| {
                let start = t.camera.pan;
                t.camera.pan.y += f32::from(by);
                start
            });
            window.draw(cx).clear(cx);
            start
        });
        let menu = cx.debug_bounds(MENU).expect("the menu").dilate(px(6.));
        let mut answer = rested;
        answer.origin.y += by;
        assert!(!menu.intersects(&answer), "{by}: {menu:?} {answer:?}");
        wb.update(cx, |t, _| t.camera.pan = start);
    }
}

#[gpui::test]
fn only_the_rows_of_a_long_command_that_show_can_be_pressed(cx: &mut TestAppContext) {
    let long = format!("echo{}", " word".repeat(20_000));
    let (wb, cx) = asks(&[&long], (1440., 900.), cx);
    let button = decision_of(&wb, cx, "r1", "y");
    let card = button.trim_start_matches("decide-").trim_end_matches("-y");
    let shown = cx.debug_bounds("perm-box").expect("a cut command");
    let row = |cx: &mut VisualTestContext, n: usize| {
        cx.debug_bounds(sel(format!("perm-part-{card}-0-row-{n}")))
    };
    assert!(row(cx, 0).is_some());
    let rows = (0..2_000).filter_map(|n| row(cx, n)).count() as f32;
    let fits = f32::from(shown.size.height) / clerse_theme::tokens::PERM_COMMAND_LINE;
    assert!(
        (1.0..=fits + 1.).contains(&rows),
        "{rows} rows where {fits} fit"
    );
}
