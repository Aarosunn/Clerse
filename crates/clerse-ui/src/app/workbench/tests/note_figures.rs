use super::figure_btw::model;
use super::live_files::{CARD, open_read, rows_inside, rows_with_places};
use super::notes::{
    NOTE, TURN, another_window_writes, checkbox_beside, double_click_in, letters, note_with,
};
use super::*;
use crate::viewer::view_win;

const TREE: &str = "```ui\nroot = Tree(\"Numbers\", [\"8\", \"3\", \"10\"])\n```";
const STEPS: &str = "```ui
root = Walkthrough(\"Steps\", [f1, f2, f3])
f1 = Frame(\"One.\", Stat(\"Crates\", 1))
f2 = Frame(\"Two.\", Stat(\"Crates\", 2))
f3 = Frame(\"Three.\", Stat(\"Crates\", 3))
```";
const ON: &str = "on-0-6-0-1-0";
const BACK: &str = "back-0-6-0-1-0";

fn rows(cx: &mut VisualTestContext) -> Vec<String> {
    draw(cx);
    let rows = rows_with_places(NOTE, cx).into_iter();
    rows.map(|(_, row)| row).collect()
}

fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    rows(cx).iter().any(|row| row.contains(text))
}

fn top_of(cx: &mut VisualTestContext, text: &str) -> f32 {
    draw(cx);
    let rows = rows_with_places(NOTE, cx);
    let found = rows.iter().find(|(_, row)| row.contains(text));
    found.unwrap_or_else(|| panic!("no {text} in {rows:?}")).0
}

fn text_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    let id = view_win(3);
    wb.read_with(cx, |t, cx| t.windows[&id].read(cx).note_text(cx).unwrap())
}

fn is_edited(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    cx.update(|w, app| wb.read(app).note_focused(w, app))
}

fn wheel(cx: &mut VisualTestContext, by: f32) {
    let position = cx.debug_bounds(NOTE).unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    draw(cx);
}

#[gpui::test]
fn a_note_draws_every_figure_in_it(cx: &mut TestAppContext) {
    let alone = TREE.to_string();
    let quoted = TREE.replace('\n', "\n> ");
    let in_a_list = TREE.replace('\n', "\n  ");
    let unfinished = TREE.trim_end_matches('`').to_string();
    let tree = ["Numbers", "8", "310"];
    for (text, times) in [
        (alone.clone(), 1),
        (format!("> {quoted}"), 1),
        (format!("- {in_a_list}"), 1),
        (format!("{alone}\n\n{alone}"), 2),
        (unfinished, 1),
    ] {
        let (wb, cx) = note_with(&text, cx);
        assert_eq!(rows(cx), tree.repeat(times), "{text}");
        for zoom in [0.2, 2.] {
            let r = rect_of(&wb, cx, view_win(3));
            wb.update(cx, |t, _| {
                t.camera.zoom = zoom;
                t.camera.pan = point(100. - r.x * zoom, 20. - r.y * zoom);
            });
            opened(cx);
            let card = cx.debug_bounds(NOTE).unwrap();
            let rows = rows_inside(card, cx);
            let has = |word: &str| rows.iter().any(|(_, row)| row.contains(word));
            let seen = [has("Numbers"), has("root=")];
            assert_eq!(seen, [true, false], "{text} at {zoom}");
        }
    }
}

#[gpui::test]
fn a_figure_in_a_note_is_code_while_figures_are_off(cx: &mut TestAppContext) {
    let (wb, cx) = note_with(TREE, cx);
    for on in [false, true] {
        model(&wb, cx, |m| m.figures = Some(on));
        let seen = [shows(cx, "root=Tree("), rows(cx)[0] == "Numbers"];
        assert_eq!(seen, [!on, on]);
    }
}

#[gpui::test]
fn a_figure_that_cannot_be_drawn_stays_code_in_a_note_and_is_edited_there(cx: &mut TestAppContext) {
    let (wb, cx) = note_with("```ui\nroot = Canvas([Quick)\n```", cx);
    assert_eq!(rows(cx), ["ui", "root=Canvas([Quick)"]);
    double_click_in(cx, 'Q');
    cx.simulate_input("Z");
    assert_eq!(text_of(&wb, cx), "```ui\nroot = Canvas([QZuick)\n```");
}

#[gpui::test]
fn a_figure_in_a_markdown_file_stays_code(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, TREE).unwrap();
    let (_wb, cx) = open_read(&path, cx);
    let rows = rows_with_places(CARD, cx);
    assert!(
        rows.iter().any(|(_, row)| row.starts_with("root=Tree(")),
        "{rows:?}"
    );
}

#[gpui::test]
fn a_double_click_on_a_figure_in_a_note_edits_its_source(cx: &mut TestAppContext) {
    let text = format!("Before\n\n{TREE}\n\nBelow");
    let (wb, cx) = note_with(&text, cx);
    double_click_in(cx, 'N');
    assert!(is_edited(&wb, cx) && shows(cx, "root=Tree("));
    cx.simulate_input("Z");
    assert_eq!(text_of(&wb, cx), text.replace("root", "Zroot"));
    cx.simulate_keystrokes("backspace escape");
    assert_eq!(rows(cx), ["Before", "Numbers", "8", "310", "Below"]);
}

#[gpui::test]
fn words_beside_a_figure_in_a_note_are_edited_where_they_are_pressed(cx: &mut TestAppContext) {
    let text = format!("Quick\n\n{TREE}\n\nJudge");
    for (letter, typed) in [('Q', "QZuick"), ('J', "JZudge")] {
        let (wb, cx) = note_with(&text, cx);
        assert!(!shows(cx, "root="));
        let before = letters(cx, letter)[0].at.y;
        double_click_in(cx, letter);
        assert!(shows(cx, "root="));
        let moved = f32::from(letters(cx, letter)[0].at.y - before);
        assert!(moved.abs() < 1., "moved by {moved}");
        cx.simulate_input("Z");
        assert!(text_of(&wb, cx).contains(typed));
    }
}

#[gpui::test]
fn the_source_is_in_sight_after_a_double_click_low_on_a_tall_figure(cx: &mut TestAppContext) {
    let nodes = "[\"1\", ".repeat(12) + "\"Q\"" + &"]".repeat(12);
    let tall = format!("```ui\nroot = Tree(\"\", {nodes})\n```");
    let some = "Some words\n\n".repeat(20);
    let (wb, cx) = note_with(&format!("{tall}\n\n{some}"), cx);
    wheel(cx, -300.);
    let card = cx.debug_bounds(NOTE).unwrap();
    let on_it = card.origin + point(px(230.), px(70.));
    assert!(!shows(cx, "root=") && !shows(cx, "Some"));
    double_click(cx, on_it);
    assert!(is_edited(&wb, cx));
    let source = top_of(cx, "root=Tree(");
    assert!(source < f32::from(card.top()) + 80., "{source} in {card:?}");
}

#[gpui::test]
fn the_steps_of_a_figure_in_a_note_are_turned_and_not_edited(cx: &mut TestAppContext) {
    let text = format!("- [ ] Quick\n\n{STEPS}\n\nBelow");
    let (wb, cx) = note_with(&text, cx);
    let turn = |cx: &mut VisualTestContext, button: &'static str| {
        let at = cx.debug_bounds(button).expect(button).center();
        double_click(cx, at);
        advance_chats(cx, 2.);
    };
    turn(cx, ON);
    assert!(shows(cx, "Three.") && !shows(cx, "One."), "two clicks");
    assert!(!is_edited(&wb, cx));
    click_on(cx, BACK);
    advance_chats(cx, 2.);
    let tick = checkbox_beside(&letters(cx, 'Q')[0]);
    click(cx, tick);
    assert_eq!(text_of(&wb, cx), text.replace("[ ]", "[x]"));
    assert!(shows(cx, "Two."), "a tick leaves the step");
    click_on(cx, TURN);
    cx.simulate_keystrokes("escape");
    assert!(shows(cx, "Two."), "so does a look at the source");
}

#[gpui::test]
fn a_figure_in_a_note_cannot_be_dragged_out(cx: &mut TestAppContext) {
    let (wb, cx) = note_with(TREE, cx);
    let at = letters(cx, 'N')[0].at;
    drag_by(cx, at, point(px(-300.), px(300.)));
    assert_eq!(goes_out(&wb, cx), []);
    assert_eq!(rows(cx), ["Numbers", "8", "310"]);
}

#[gpui::test]
fn a_changed_figure_is_there_at_once_and_what_is_in_sight_below_it_stays(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let some = "Some words\n\n".repeat(30);
    let with = |figure: &str| format!("{figure}\n\n{some}Zebra\n\n{some}");
    let (wb, cx) = note_with(&with(TREE), cx);
    let figure = cx.debug_bounds(NOTE).unwrap().origin + point(px(60.), px(70.));
    assert!(!shows(cx, "root="));
    wheel(cx, -1100.);
    let before = top_of(cx, "Zebra");
    let taller = "```ui\nroot = Tree(\"Sizes\", [\"8\", [\"3\", [\"2\", \"1\"]], \"10\"])\n```";
    another_window_writes(&wb, cx, &with(taller));
    for later in [0.1, 0.1, 0.1, 1.] {
        advance_chats(cx, later);
        let moved = top_of(cx, "Zebra") - before;
        assert!(moved.abs() < 1., "moved by {moved}");
    }
    wheel(cx, 10_000.);
    assert_eq!(rows(cx)[0], "Sizes");
    double_click(cx, figure);
    assert!(is_edited(&wb, cx) && shows(cx, "Sizes"));
}
