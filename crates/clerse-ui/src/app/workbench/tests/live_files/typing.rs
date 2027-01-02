use super::super::composer::drawn_in;
use super::super::new_parts::lit_rows;
use super::super::notes::letters_in;
use super::super::unsent::{Heard, finds, left};
use super::*;
use crate::state::unsent::What;
use clerse_protocol::ViewId;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const TURN: &str = "win-edit-frame-1152921504606846977";
pub(super) const HALF_A_SECOND: Duration = Duration::from_millis(500);

type Card<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

fn file_with(text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

fn on_disk(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn open_typable<'a>(path: &Path, cx: &'a mut TestAppContext) -> Card<'a> {
    let (wb, cx) = open_read(path, cx);
    wb.update(cx, |t, _| t.frozen_ms = Some(1000.));
    cx.update(|w, _| w.activate_window());
    sent(&wb, cx);
    (wb, cx)
}

pub(super) fn pass(wb: &Entity<Workbench>, cx: &mut VisualTestContext, by: Duration) {
    wb.update(cx, |t, _| {
        t.frozen_ms = t.frozen_ms.map(|ms| ms + by.as_secs_f64() * 1e3);
    });
    wait(cx, by);
    draw(cx);
}

fn first(cx: &mut VisualTestContext, letter: char) -> Point<Pixels> {
    draw(cx);
    let card = cx.debug_bounds(CARD).expect("the card is drawn");
    let head = card.top() + px(clerse_theme::tokens::VIEW_CARD_TAB_H);
    let (scale, known) = cx.update(|w, _| {
        let known = [400., 600.].map(|weight| {
            let run = gpui::TextRun {
                len: letter.len_utf8(),
                font: gpui::Font {
                    weight: gpui::FontWeight(weight),
                    ..gpui::font(clerse_theme::tokens::ui_font())
                },
                color: gpui::Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let text = gpui::SharedString::from(letter.to_string());
            let shaped = (w.text_system()).shape_text(text, px(14.), &[run], None, None);
            let run = &shaped.unwrap()[0].unwrapped_layout.runs[0];
            (run.font_id, run.glyphs[0].id)
        });
        (w.scale_factor(), known)
    });
    let glyphs = cx.glyphs();
    let found = (glyphs.iter().filter(|g| known.contains(&g.glyph)))
        .map(|g| g.at.map(|v| px(v / scale)))
        .filter(|at| card.contains(at) && at.y > head);
    found
        .min_by_key(|at| (at.y, at.x))
        .unwrap_or_else(|| panic!("no {letter} is drawn"))
}

pub(super) fn edit_at(cx: &mut VisualTestContext, letter: char) {
    let at = first(cx, letter) + point(px(9.), px(-4.));
    double_click(cx, at);
    draw(cx);
}

fn checkbox_of(cx: &mut VisualTestContext, letter: char) -> Point<Pixels> {
    first(cx, letter) + point(px(-15.), px(-5.))
}

pub(super) fn notes_made(calls: &[Call]) -> Vec<String> {
    let note = |c: &Call| match c {
        Call::ViewCreate { item, .. } if item.kind == ViewKind::Note => item.text.clone(),
        _ => None,
    };
    calls.iter().filter_map(note).collect()
}

pub(super) fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

const SAME_LINES: &str =
    "the file was changed in the same lines: what you typed is in a note of its own";

pub(super) fn change(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Model),
) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        f(&mut l.model);
        l.dirty = true;
    });
    draw(cx);
}

fn another_chat_is_made(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let node = node(4, None, Role::User);
    let made = ServerMsg::event(Event::NodeCreated { node });
    incoming(wb, cx, Incoming::msg(made));
    draw(cx);
}

fn the_chat_of_the_card_is_deleted(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    change(wb, cx, |m| m.apply(Event::NodeDeleted { node_id: 1 }));
}

fn card_is(wb: &Entity<Workbench>, cx: &mut VisualTestContext, state: ViewState) {
    change(wb, cx, |m| {
        let mut view = m.views[0].clone();
        view.state = state;
        m.apply(Event::ViewUpdated { view });
    });
}

fn read_only(path: &Path, on: bool) {
    let mode = if on { 0o444 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

pub(super) fn cards_are_read(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let cards = json!(l.model.views.clone());
            let next = (l.model).on_response(&Call::ViewList { project_id: 1 }, Ok(cards));
            l.send_all(next);
        });
    });
    draw(cx);
}

#[gpui::test]
fn what_is_typed_in_an_md_card_is_in_the_file_half_a_second_later(cx: &mut TestAppContext) {
    let text = "one **Quick** word\nmore\n";
    let (_dir, path) = file_with(text);
    let (wb, cx) = open_typable(&path, cx);
    assert_eq!(rows_without_blanks(cx), ["oneQuickwordmore"]);
    edit_at(cx, 'Q');
    assert_eq!(rows_without_blanks(cx), ["one**Quick**word", "more"]);
    cx.simulate_input("Z");
    pass(&wb, cx, Duration::from_millis(499));
    assert_eq!(on_disk(&path), text);
    pass(&wb, cx, Duration::from_millis(1));
    assert_eq!(on_disk(&path), "one **QZuick** word\nmore\n");
    pass(&wb, cx, SECOND * 2);
    cx.simulate_input("Y");
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), "one **QZYuick** word\nmore\n");
    assert_eq!(rows_without_blanks(cx), ["one**QZYuick**word", "more"]);
    let mut calls = sent(&wb, cx);
    calls.retain(|c| !matches!(c, Call::CanvasSet { .. }));
    assert_eq!(calls, [], "the daemon has nothing to do with it");
    let left_over = std::fs::read_dir(path.parent().unwrap()).unwrap();
    assert_eq!(left_over.count(), 1, "nothing is left beside the file");
}

#[gpui::test]
fn the_head_of_an_md_card_is_quiet_and_its_words_are_edited_where_they_stand(
    cx: &mut TestAppContext,
) {
    use clerse_theme::tokens::{TEXT_SECONDARY, WINDOW_HAIRLINE};
    let text = "---\nname: Quick\n\nmore: x\n---\n\nZebra **Judge**\n";
    let (_dir, path) = file_with(text);
    let (wb, cx) = open_typable(&path, cx);
    let rows = ["name:Quick", "more:x", "ZebraJudge"];
    assert_eq!(rows_without_blanks(cx), rows);
    let sizes = ['Q', 'Z'].map(|c| letters_in(CARD, cx, c)[0].size.round());
    assert_eq!(sizes, [14., 14.]);
    let scale = cx.update(|w, _| w.scale_factor());
    let card = cx.debug_bounds(CARD).unwrap().top() + px(clerse_theme::tokens::VIEW_CARD_TAB_H);
    let below = first(cx, 'Z').y - px(14.);
    let mut tops = |kind, ink| {
        let drawn = drawn_in(cx, CARD, kind, ink).into_iter();
        let tops = drawn.map(|[_, y, ..]| px(y / scale));
        tops.filter(|y| *y > card).collect::<Vec<_>>()
    };
    let quiet = tops(" sprite ", TEXT_SECONDARY);
    assert_eq!(quiet.len(), "name:Quickmore:x".len());
    assert!(quiet.iter().all(|y| *y < below), "{quiet:?} {below}");
    assert_eq!(tops(" quad ", WINDOW_HAIRLINE), [], "no line across");
    for (letter, typed) in [('J', "**JZudge**"), ('Q', "name: QZuick")] {
        edit_at(cx, letter);
        cx.simulate_input("Z");
        pass(&wb, cx, HALF_A_SECOND);
        assert!(on_disk(&path).contains(typed), "{}", on_disk(&path));
        cx.simulate_keystrokes("backspace escape");
        pass(&wb, cx, SECOND);
        assert_eq!(on_disk(&path), text);
        assert_eq!(rows_without_blanks(cx), rows);
    }
}

#[gpui::test]
fn the_pencil_opens_an_md_card_at_its_top_at_the_first_line_of_the_text(cx: &mut TestAppContext) {
    let mut top_of_plain_text = None;
    for (text, rows) in [
        ("one\n\ntwo", vec!["one", "two"]),
        (
            "---\nname: Quick\n---\n\nlast",
            vec!["---", "name:Quick", "---", "last"],
        ),
        ("```\nQuick\n```", vec!["```", "Quick", "```"]),
        ("---\n\nQuick", vec!["---", "Quick"]),
    ] {
        let (_dir, path) = file_with(text);
        let (_wb, cx) = open_typable(&path, cx);
        for time in ["first", "second"] {
            click_on(cx, TURN);
            draw(cx);
            let shown = rows_with_places(CARD, cx);
            let words: Vec<_> = shown.iter().map(|(_, row)| row.as_str()).collect();
            assert_eq!(words, rows, "{time} time");
            let top = *top_of_plain_text.get_or_insert(shown[0].0);
            let lower = shown[0].0 - top;
            assert!(lower.abs() < 1., "{text:?}, {time} time: {lower} lower");
            click_on(cx, TURN);
            draw(cx);
        }
    }
}

#[gpui::test]
fn the_pencil_keeps_the_first_line_in_sight_of_a_scrolled_md_card(cx: &mut TestAppContext) {
    let some = |count| "Some words\n\n".repeat(count);
    let (above, below) = (some(4), some(40));
    let (_dir, path) = file_with(&format!("---\nname: x\n---\n\n{above}**Quick**\n\n{below}"));
    let (_wb, cx) = open_typable(&path, cx);
    let edge = cx.debug_bounds(CARD).unwrap().top() + px(clerse_theme::tokens::VIEW_CARD_TAB_H);
    let row_top = first(cx, 'Q').y - px(16.);
    wheel(cx, f32::from(edge - row_top), 3);
    assert_eq!(rows_without_blanks(cx)[0], "Quick");
    let y = first(cx, 'Q').y;
    click_on(cx, TURN);
    draw(cx);
    assert_eq!(rows_without_blanks(cx)[0], "**Quick**");
    let moved = first(cx, 'Q').y - y;
    assert!(moved.abs() < px(1.), "moved by {moved}");
}

#[gpui::test]
fn leaving_the_editor_of_an_md_card_saves_at_once(cx: &mut TestAppContext) {
    for leave in [
        "escape",
        "the eye",
        "a click beside it",
        "the card is closed",
    ] {
        let (_dir, path) = file_with("one **Quick** word");
        let (wb, cx) = open_typable(&path, cx);
        click_on(cx, TURN);
        cx.simulate_keystrokes("end");
        cx.simulate_input(" **Zebra**");
        match leave {
            "escape" => cx.simulate_keystrokes("escape"),
            "the eye" => click_on(cx, TURN),
            "a click beside it" => click(cx, point(px(300.), px(250.))),
            _ => wb.update(cx, |t, cx| t.close_view(view_win(1), cx)),
        }
        cx.run_until_parked();
        assert_eq!(on_disk(&path), "one **Quick** word **Zebra**", "{leave}");
        if ["escape", "the eye"].contains(&leave) {
            assert_eq!(rows_without_blanks(cx), ["oneQuickwordZebra"], "{leave}");
        }
    }
}

#[gpui::test]
fn a_tick_in_an_md_card_changes_one_byte_of_the_file_and_a_second_gives_it_back(
    cx: &mut TestAppContext,
) {
    let long = "Some words\n\n".repeat(300);
    let text = format!("- [x] a\n\n{long}- [ ] b\n- [X] Quick\n- [ ] c\n");
    let (_dir, path) = file_with(&text);
    let (wb, cx) = open_typable(&path, cx);
    wheel(cx, -90_000., 40);
    let quick = checkbox_of(cx, 'Q');
    click(cx, quick);
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), text.replace("[X]", "[ ]"));
    pass(&wb, cx, SECOND);
    assert_eq!(first(cx, 'Q').y, quick.y + px(5.), "the page stays");
    click(cx, quick);
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), text);
}

#[gpui::test]
fn a_line_deep_in_an_md_card_stays_where_it_is_when_it_is_edited_and_left(cx: &mut TestAppContext) {
    let long = "Some words\n\n".repeat(300);
    let (_dir, path) = file_with(&format!("{long}**Quick** word\n\n{long}"));
    let (wb, cx) = open_typable(&path, cx);
    let has_quick = |cx: &mut VisualTestContext| {
        let rows = rows_without_blanks(cx);
        rows.into_iter().find(|row| row.contains("Quick"))
    };
    for _ in 0..200 {
        if has_quick(cx).is_some() {
            break;
        }
        wheel(cx, -400., 2);
    }
    wheel(cx, -100., 4);
    let y = first(cx, 'Q').y;
    edit_at(cx, 'Q');
    assert_eq!(has_quick(cx).as_deref(), Some("**Quick**word"));
    let in_editor = first(cx, 'Q').y;
    assert!((in_editor - y).abs() <= px(1.), "{y} {in_editor}");
    cx.simulate_keystrokes("escape");
    pass(&wb, cx, SECOND);
    assert_eq!(has_quick(cx).as_deref(), Some("Quickword"));
    let left_at = first(cx, 'Q').y;
    assert!((left_at - y).abs() <= px(1.), "{y} {left_at}");
}

#[gpui::test]
fn leaving_the_editor_keeps_the_line_though_a_list_above_it_grew(cx: &mut TestAppContext) {
    let long = "many words ".repeat(60);
    let text = |items: usize| {
        let list = "- item\n".repeat(items);
        format!("Top\n\n{list}\nZebra {long}\n\n**Quick** word\n\n{long}\n\n{long}\n")
    };
    let (_dir, path) = file_with(&text(1));
    let (wb, cx) = open_typable(&path, cx);
    let [top, cut] = ['T', 'Z'].map(|letter| first(cx, letter).y);
    wheel(cx, f32::from(top - cut) - 60., 3);
    edit_at(cx, 'Q');
    replaced(&path, &text(8));
    pass(&wb, cx, SECOND);
    let in_editor = first(cx, 'Q').y;
    cx.simulate_keystrokes("escape");
    for when in ["at once", "later"] {
        let y = first(cx, 'Q').y;
        assert!((y - in_editor).abs() <= px(1.), "{when}: {in_editor} {y}");
        pass(&wb, cx, SECOND);
    }
}

#[gpui::test]
fn a_new_line_of_others_lights_the_head_of_an_md_card(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("---\nname: x\n---\nlast\n");
    let (wb, cx) = open_typable(&path, cx);
    replaced(&path, "---\nname: x\nmore: y\n---\nlast\n");
    pass(&wb, cx, SECOND);
    assert_eq!(lit_rows(CARD, cx), ["name:x", "more:y"]);
}

#[gpui::test]
fn only_what_others_wrote_in_an_md_card_is_lit(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("- [ ] Quick\n- [ ] two\n\nlast\n");
    let (wb, cx) = open_typable(&path, cx);
    let none = [""; 0];
    let quick = checkbox_of(cx, 'Q');
    click(cx, quick);
    pass(&wb, cx, SECOND);
    assert_eq!(on_disk(&path), "- [x] Quick\n- [ ] two\n\nlast\n");
    assert_eq!(lit_rows(CARD, cx), none, "ticked");

    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    cx.simulate_keystrokes("escape");
    assert_eq!(lit_rows(CARD, cx), none, "typed");
    pass(&wb, cx, SECOND);
    assert_eq!(on_disk(&path), "- [x] QZuick\n- [ ] two\n\nlast\n");
    assert_eq!(lit_rows(CARD, cx), none, "saved");

    edit_at(cx, 'Q');
    cx.simulate_input("Y");
    replaced(&path, "- [x] QZuick\n- [ ] two\n\ntheirs\n");
    cx.simulate_keystrokes("escape");
    pass(&wb, cx, HALF_A_SECOND);
    let both = "- [x] QYZuick\n- [ ] two\n\ntheirs\n";
    assert_eq!(on_disk(&path), both);
    assert_eq!(lit_rows(CARD, cx), ["theirs"], "put together with ours");
}

#[gpui::test]
fn lights_on_unchanged_parts_stay_when_another_part_of_an_md_card_is_edited(
    cx: &mut TestAppContext,
) {
    let (_dir, path) = file_with("one\n\n**Quick** word\n\nlast\n");
    let (wb, cx) = open_typable(&path, cx);
    let none = [""; 0];

    replaced(&path, "Zebra\n\n**Quick** word\n\nlast\n");
    pass(&wb, cx, SECOND);
    assert_eq!(lit_rows(CARD, cx), ["Zebra"]);

    pass(&wb, cx, Duration::from_millis(1200));
    assert_eq!(lit_rows(CARD, cx), ["Zebra"]);

    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(lit_rows(CARD, cx), ["Zebra"], "left editor");

    pass(&wb, cx, Duration::from_millis(1500));
    assert_eq!(lit_rows(CARD, cx), none, "kept its remaining time");

    replaced(&path, "Zebra\n\n**QZuick** word\n\nChanged\n");
    pass(&wb, cx, SECOND);
    assert_eq!(lit_rows(CARD, cx), ["Changed"]);

    edit_at(cx, 'Q');
    cx.simulate_input("Y");
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), "Zebra\n\n**QYZuick** word\n\nChanged\n");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(lit_rows(CARD, cx), ["Changed"], "auto-saved while editing");

    pass(&wb, cx, SECOND * 3);
    replaced(&path, "Zebra\n\n**QYZuick** word\n\nLit\n");
    pass(&wb, cx, SECOND);
    assert_eq!(lit_rows(CARD, cx), ["Lit"]);

    edit_at(cx, 'Z');
    cx.simulate_keystrokes("home");
    cx.simulate_input("Added\n\n");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(lit_rows(CARD, cx), ["Lit"], "new block added above");
}

#[gpui::test]
fn lines_of_others_that_come_with_a_save_do_not_scroll_a_card_at_its_end(cx: &mut TestAppContext) {
    let long = "Some words\n\n".repeat(60);
    let (_dir, path) = file_with(&format!("{long}**Quick** word\n"));
    let (wb, cx) = open_typable(&path, cx);
    wheel(cx, -100_000., 4);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    wheel(cx, -100_000., 4);
    let y = first(cx, 'Q').y;
    let theirs = "theirs\n\n".repeat(12);
    replaced(&path, &format!("{long}**Quick** word\n\n{theirs}"));
    pass(&wb, cx, HALF_A_SECOND);
    assert!(on_disk(&path).contains("QZuick") && on_disk(&path).contains("theirs"));
    for when in ["at once", "later"] {
        let now = first(cx, 'Q').y;
        assert!((now - y).abs() <= px(1.), "{when}: {y} {now}");
        pass(&wb, cx, SECOND);
    }
}

#[gpui::test]
fn a_change_of_another_line_and_what_is_typed_both_stand(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one\n\ntwo\n\n**Quick** word\n\nlast\n");
    let (wb, cx) = open_typable(&path, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    replaced(&path, "one\nnew\nand new\n\n**Quick** word\n\nend\n");
    pass(&wb, cx, HALF_A_SECOND);
    let both = "one\nnew\nand new\n\n**QZuick** word\n\nend\n";
    assert_eq!(on_disk(&path), both);
    let rows = ["one", "new", "andnew", "**QZuick**word", "end"];
    assert_eq!(rows_without_blanks(cx), rows);

    cx.simulate_input("Y");
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), both.replace('Z', "ZY"), "the caret stays");

    let quick = first(cx, 'Q');
    replaced(&path, &format!("first\n{}", on_disk(&path)));
    pass(&wb, cx, SECOND);
    assert_eq!(first(cx, 'Q'), quick, "the line of the caret stays");
    wheel(cx, 90., 1);
    assert_eq!(rows_without_blanks(cx)[0], "first", "a change is shown");
    cx.simulate_input("X");
    pass(&wb, cx, HALF_A_SECOND);
    let all = format!("first\n{}", both.replace('Z', "ZYX"));
    assert_eq!(on_disk(&path), all);
    assert_eq!(notes_made(&sent(&wb, cx)), [""; 0]);
}

#[gpui::test]
fn a_change_of_the_same_line_stands_and_what_was_typed_is_in_a_note(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one\n\n**Quick** word\n");
    let (wb, cx) = open_typable(&path, cx);
    cards_are_read(&wb, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    let theirs = "one\n\n**Slow** word\n";
    std::fs::write(&path, theirs).unwrap();
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), theirs);
    assert_eq!(rows_without_blanks(cx), ["one", "**Slow**word"]);
    assert_eq!(notes_made(&sent(&wb, cx)), ["one\n\n**QZuick** word\n"]);
    assert_eq!(says(&wb, cx), SAME_LINES);
    pass(&wb, cx, SECOND);
    assert_eq!(on_disk(&path), theirs);
    assert_eq!(notes_made(&sent(&wb, cx)), [""; 0], "one note is enough");
}

#[gpui::test]
fn what_is_typed_in_a_card_whose_chat_is_gone_is_in_a_note_of_another_chat(
    cx: &mut TestAppContext,
) {
    let (_dir, path) = file_with("**Quick** word\n");
    let (wb, cx) = open_typable(&path, cx);
    cards_are_read(&wb, cx);
    another_chat_is_made(&wb, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    std::fs::write(&path, "**Slow** word\n").unwrap();
    the_chat_of_the_card_is_deleted(&wb, cx);
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), "**Slow** word\n");
    assert_eq!(says(&wb, cx), SAME_LINES);
    let in_chats = |calls: Vec<Call>| {
        let of_note = |c: &Call| match c {
            Call::ViewCreate { node_id, item, .. } => Some((*node_id, item.text.clone())),
            _ => None,
        };
        calls.iter().filter_map(of_note).collect::<Vec<_>>()
    };
    let note = [(Some(4), Some("**QZuick** word\n".to_string()))];
    assert_eq!(in_chats(sent(&wb, cx)), note);

    let all = left(&wb, cx);
    let mut app = cx.cx.clone();
    let (wb, cx) = open_typable(&path, &mut app);
    another_chat_is_made(&wb, cx);
    the_chat_of_the_card_is_deleted(&wb, cx);
    finds(&wb, cx, all);
    cards_are_read(&wb, cx);
    assert_eq!(in_chats(sent(&wb, cx)), note, "restarted");
}

#[gpui::test]
fn typed_text_stays_kept_until_there_is_a_chat_for_its_note(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("**Quick** word\n");
    let (wb, cx) = open_typable(&path, cx);
    cards_are_read(&wb, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    std::fs::write(&path, "**Slow** word\n").unwrap();
    the_chat_of_the_card_is_deleted(&wb, cx);
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(notes_made(&sent(&wb, cx)), [""; 0]);
    let waits = "the file was changed in the same lines: what you typed is kept until there is a chat for its note";
    assert_eq!(says(&wb, cx), waits);

    let all = left(&wb, cx);
    let mut app = cx.cx.clone();
    let (wb, cx) = open_typable(&path, &mut app);
    the_chat_of_the_card_is_deleted(&wb, cx);
    finds(&wb, cx, all);
    cards_are_read(&wb, cx);
    assert_eq!(notes_made(&sent(&wb, cx)), [""; 0], "still no chat");
    another_chat_is_made(&wb, cx);
    assert_eq!(notes_made(&sent(&wb, cx)), ["**QZuick** word\n"]);
}

#[gpui::test]
fn a_deletion_of_all_text_that_does_not_reach_the_file_is_told(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one\n\n**Quick** word\n");
    let (wb, cx) = open_typable(&path, cx);
    cards_are_read(&wb, cx);
    edit_at(cx, 'Q');
    cx.simulate_keystrokes("ctrl-a backspace");
    let theirs = "one\n\n**Slow** word\n";
    std::fs::write(&path, theirs).unwrap();
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), theirs);
    assert_eq!(shown_in(&wb, cx, 1), theirs);
    assert_eq!(
        notes_made(&sent(&wb, cx)),
        [""; 0],
        "there is no text to keep"
    );
    let told = "a.md keeps its text: your change to it is not saved";
    assert_eq!(says(&wb, cx), told);
}

#[gpui::test]
fn what_is_typed_and_taken_back_in_a_deleted_file_is_not_unsaved(cx: &mut TestAppContext) {
    for wait_ms in [0, 500, 5600] {
        let (_dir, path) = file_with("one **Quick** word\n");
        let (wb, cx) = open_typable(&path, cx);
        edit_at(cx, 'Q');
        std::fs::remove_file(&path).unwrap();
        cx.simulate_input("Z");
        pass(&wb, cx, Duration::from_millis(wait_ms));
        let was_told = rows_without_blanks(cx)[0] == "Notsaved:thefileisgone";
        assert_eq!(was_told, wait_ms > 0, "{wait_ms} ms");
        cx.simulate_keystrokes("backspace");
        pass(&wb, cx, HALF_A_SECOND);
        pass(&wb, cx, SECOND);
        let shown = ["Notlive:thefileisgone", "one**Quick**word"];
        assert_eq!(rows_without_blanks(cx), shown, "{wait_ms} ms");
        assert_eq!(left(&wb, cx), [], "{wait_ms} ms");
        let tries = wb.read_with(cx, |t, _| !t.note_saves.is_empty());
        assert!(!tries, "{wait_ms} ms: it is tried again");
    }
}

#[gpui::test]
fn what_is_taken_back_while_a_save_of_it_fails_is_not_unsaved(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one");
    let (wb, cx) = open_typable(&path, cx);
    std::fs::remove_file(&path).unwrap();
    wb.update(cx, |t, cx| {
        write_in_card(t, 1, "ONE", cx);
        t.flush_note_saves(cx);
        write_in_card(t, 1, "one", cx);
    });
    cx.run_until_parked();
    assert_eq!(left(&wb, cx), []);
    assert!(wb.read_with(cx, |t, _| t.note_saves.is_empty()));
}

#[gpui::test]
fn a_closed_card_says_once_that_its_file_cannot_be_written(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one **Quick** word\n");
    read_only(&path, true);
    let (wb, cx) = open_typable(&path, cx);
    let before = says(&wb, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    pass(&wb, cx, SECOND * 6);
    assert_eq!(says(&wb, cx), before, "the card says it itself");

    let told = "what you typed in a.md is not saved, it is tried again: Permission denied";
    for time in ["first", "second"] {
        wb.update(cx, |t, cx| t.close_view(view_win(1), cx));
        card_is(&wb, cx, ViewState::Closed);
        pass(&wb, cx, SECOND * 6);
        assert_eq!(says(&wb, cx), told, "closed for the {time} time");
        change(&wb, cx, |m| m.status = "another line".into());
        for _ in 0..3 {
            pass(&wb, cx, SECOND * 6);
            assert_eq!(says(&wb, cx), "another line", "once is enough");
        }
        card_is(&wb, cx, ViewState::Open);
        pass(&wb, cx, SECOND * 6);
        assert_eq!(says(&wb, cx), "another line", "the card says it again");
    }

    std::fs::remove_file(&path).unwrap();
    card_is(&wb, cx, ViewState::Closed);
    pass(&wb, cx, SECOND * 6);
    let gone = "what you typed in a.md is not saved, it is tried again: the file is gone";
    assert_eq!(says(&wb, cx), gone);
    std::fs::write(&path, "one **Quick** word\n").unwrap();
    pass(&wb, cx, SECOND * 6);
    assert_eq!(on_disk(&path), "one **QZuick** word\n");
    assert_eq!(says(&wb, cx), "", "it is saved");
}

#[gpui::test]
fn typed_text_too_long_for_one_note_is_in_several(cx: &mut TestAppContext) {
    const MOST: usize = clerse_protocol::MAX_TEXT_BYTES as usize;
    let line = "ü é ".repeat(50) + "\n";
    let long = line.repeat(MOST / line.len() + 2);
    let (_dir, path) = file_with(&format!("**Quick** word\n{long}"));
    let (wb, cx) = open_typable(&path, cx);
    cards_are_read(&wb, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    std::fs::write(&path, format!("**Slow** word\n{long}")).unwrap();
    pass(&wb, cx, HALF_A_SECOND);
    let notes = notes_made(&sent(&wb, cx));
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|n| n.len() <= MOST));
    assert_eq!(notes.concat(), format!("**QZuick** word\n{long}"));
}

#[gpui::test]
fn a_file_that_cannot_be_written_leaves_the_text_in_the_card_and_is_tried_again(
    cx: &mut TestAppContext,
) {
    let text = "one **Quick** word\n";
    let (_dir, path) = file_with(text);
    read_only(&path, true);
    let (wb, cx) = open_typable(&path, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), text);
    let why = "Notsaved:Permissiondenied";
    assert_eq!(rows_without_blanks(cx), [why, "one**QZuick**word"]);
    cx.simulate_keystrokes("escape");
    pass(&wb, cx, SECOND);
    assert_eq!(rows_without_blanks(cx), [why, "oneQZuickword"]);
    assert_eq!(on_disk(&path), text);

    let all = left(&wb, cx);
    let mut app = cx.cx.clone();
    let (wb, cx) = open_typable(&path, &mut app);
    finds(&wb, cx, all);
    cards_are_read(&wb, cx);
    pass(&wb, cx, SECOND);
    assert_eq!(rows_without_blanks(cx), [why, "oneQZuickword"], "restarted");

    read_only(&path, false);
    pass(&wb, cx, SECOND * 6);
    assert_eq!(on_disk(&path), "one **QZuick** word\n");
    assert_eq!(rows_without_blanks(cx), ["oneQZuickword"]);
}

#[gpui::test]
fn a_file_that_is_deleted_while_one_types_is_not_made_again(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one **Quick** word\n");
    let (wb, cx) = open_typable(&path, cx);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    std::fs::remove_file(&path).unwrap();
    pass(&wb, cx, SECOND * 6);
    assert!(!path.exists());
    let shown = ["Notsaved:thefileisgone", "one**QZuick**word"];
    assert_eq!(rows_without_blanks(cx), shown);
    std::fs::write(&path, "zero\none **Quick** word\n").unwrap();
    pass(&wb, cx, SECOND * 6);
    assert_eq!(on_disk(&path), "zero\none **QZuick** word\n");
}

#[gpui::test]
fn a_saved_file_keeps_its_rights_its_line_ends_and_the_link_to_it(cx: &mut TestAppContext) {
    let table = [
        ("a\r\n**Quick**\r\nb\r\n", "a\r\n**QZ\r\nuick**\r\nb\r\n"),
        ("a\r\n**Quick**", "a\r\n**QZ\r\nuick**"),
        ("a\n**Quick**\nb", "a\n**QZ\nuick**\nb"),
        ("a\n**Quick**\r\nb\r\n\n", "a\n**QZ\r\nuick**\nb\r\n\n"),
        ("\u{feff}ü\n**Quick**\n", "\u{feff}ü\n**QZ\nuick**\n"),
    ];
    for (text, saved) in table {
        let (dir, real) = file_with(text);
        let mode = std::fs::Permissions::from_mode(0o640);
        std::fs::set_permissions(&real, mode).unwrap();
        std::fs::create_dir(dir.path().join("links")).unwrap();
        let link = dir.path().join("links/b.md");
        std::os::unix::fs::symlink("../a.md", &link).unwrap();
        let (wb, cx) = open_typable(&link, cx);
        edit_at(cx, 'Q');
        let shown = rows_without_blanks(cx).concat();
        let unknown = shown.contains('?');
        assert_eq!(unknown, text.contains('ü'), "{text:?}: a line end is drawn");
        cx.simulate_input("Z");
        cx.simulate_keystrokes("enter");
        pass(&wb, cx, HALF_A_SECOND);
        assert_eq!(on_disk(&real), saved);
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("../a.md"));
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
}

#[gpui::test]
fn what_was_typed_just_before_the_app_closed_is_saved_by_the_next(cx: &mut TestAppContext) {
    let (dir, path) = file_with("one **Quick** word\n");
    let root = dir.path().join("unsent");
    let (wb, cx) = open_typable(&path, cx);
    let _heard = Heard::keeping(&wb, cx, &root);
    edit_at(cx, 'Q');
    cx.simulate_input("Z");
    let mut app = cx.cx.clone();
    drop(wb);
    cx.update(|w, _| w.remove_window());
    cx.run_until_parked();
    assert_eq!(on_disk(&path), "one **Quick** word\n");

    std::fs::write(&path, "zero\none **Quick** word\n").unwrap();
    let (wb, cx) = open_typable(&path, &mut app);
    let mut heard = Heard::keeping(&wb, cx, &root);
    cards_are_read(&wb, cx);
    let both = "zero\none **QZuick** word\n";
    let until = std::time::Instant::now() + SECOND * 10;
    while on_disk(&path) != both && std::time::Instant::now() < until {
        std::thread::yield_now();
        heard.pass_on(cx);
        draw(cx);
    }
    assert_eq!(on_disk(&path), both);
    assert_eq!(rows_without_blanks(cx), ["zerooneQZuickword"]);
}

fn write_in_card(t: &mut Workbench, card: ViewId, text: &str, cx: &mut Context<Workbench>) {
    let window = t.windows[&view_win(card)].clone();
    window.update(cx, |w, cx| w.fill_note(text.into(), cx));
    t.note_edited(view_win(card), cx);
}

fn shown_in(wb: &Entity<Workbench>, cx: &mut VisualTestContext, card: ViewId) -> String {
    let window = wb.read_with(cx, |t, _| t.windows[&view_win(card)].clone());
    let text = window.read_with(cx, ThreadWindow::note_text);
    text.unwrap()
}

#[gpui::test]
fn text_typed_while_the_file_is_being_saved_is_saved_after_it(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one\ntwo\nthree");
    let (wb, cx) = open_typable(&path, cx);
    wb.update(cx, |t, cx| {
        write_in_card(t, 1, "ONE\ntwo\nthree", cx);
        t.flush_note_saves(cx);
        write_in_card(t, 1, "ONE!\ntwo\nthree", cx);
    });
    cx.run_until_parked();
    assert_eq!(on_disk(&path), "ONE\ntwo\nthree");
    assert_eq!(shown_in(&wb, cx, 1), "ONE!\ntwo\nthree");
    replaced(&path, "ONE\ntwo\nTHREE");
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(on_disk(&path), "ONE!\ntwo\nTHREE");
    assert_eq!(shown_in(&wb, cx, 1), on_disk(&path));
}

#[gpui::test]
fn text_typed_in_another_file_of_the_card_while_the_first_is_saved_is_in_its_own_file(
    cx: &mut TestAppContext,
) {
    for (a_at_the_save, typed_in_b) in [
        ("one", "ONE"),
        ("one", "TWO"),
        ("theirs", "ONE"),
        ("theirs", "TWO"),
    ] {
        let case = format!("a.md has {a_at_the_save}, {typed_in_b} is typed in b.md");
        let (dir, a) = file_with("one");
        let b = dir.path().join("b.md");
        std::fs::write(&b, "two").unwrap();
        let (wb, cx) = open_typable(&a, cx);
        std::fs::write(&a, a_at_the_save).unwrap();
        wb.update_in(cx, |t, w, cx| {
            write_in_card(t, 1, "ONE", cx);
            t.flush_note_saves(cx);
            t.with_live(w, cx, |l| {
                let mut view = l.model.views[0].clone();
                view.item.path = Some(b.display().to_string());
                l.model.apply(Event::ViewUpdated { view });
                let calls = l.model.type_in_file(1, &b, "two", typed_in_b);
                l.send_all(calls);
            });
        });
        cx.run_until_parked();
        pass(&wb, cx, SECOND * 6);
        assert_eq!(on_disk(&b), typed_in_b, "{case}");
        assert_eq!(shown_in(&wb, cx, 1), typed_in_b, "{case}");
        assert_eq!(notes_made(&sent(&wb, cx)), ["ONE"], "{case}");
        let mut unsaved = left(&wb, cx);
        unsaved.retain(|u| !matches!(u.what, What::OtherText(_)));
        assert_eq!(unsaved, [], "{case}");
    }
}

#[gpui::test]
fn two_cards_of_one_file_save_one_after_the_other(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one\ntwo\nthree");
    let (wb, cx) = open_typable(&path, cx);
    let (item, pan) = wb.read_with(cx, |t, _| {
        let card = &t.live_ref().unwrap().model.views[0];
        (card.item.clone(), t.camera.pan)
    });
    view_answer(&wb, cx, a_view(2, item));
    super::super::windows::stand_free(&wb, cx, view_win(2), 4500., 124.);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan = pan;
    });
    draw(cx);
    pass(&wb, cx, SECOND);
    assert_eq!(shown_in(&wb, cx, 2), on_disk(&path));
    wb.update(cx, |t, cx| {
        write_in_card(t, 1, "ONE\ntwo\nthree", cx);
        write_in_card(t, 2, "one\ntwo\nTHREE", cx);
        t.flush_note_saves(cx);
    });
    pass(&wb, cx, SECOND);
    pass(&wb, cx, SECOND);
    assert_eq!(on_disk(&path), "ONE\ntwo\nTHREE");
    assert_eq!(shown_in(&wb, cx, 1), on_disk(&path));
    assert_eq!(shown_in(&wb, cx, 2), on_disk(&path));
}

#[gpui::test]
fn a_file_is_written_only_when_something_is_typed(cx: &mut TestAppContext) {
    use std::os::unix::fs::MetadataExt;
    let (_dir, path) = file_with("one\r\n**Quick** word");
    let written = |path: &Path| {
        let meta = std::fs::metadata(path).unwrap();
        (meta.ino(), meta.mtime_nsec(), on_disk(path))
    };
    let was = written(&path);
    let (wb, cx) = open_typable(&path, cx);
    edit_at(cx, 'Q');
    cx.simulate_keystrokes("right");
    pass(&wb, cx, SECOND);
    cx.simulate_keystrokes("escape");
    pass(&wb, cx, SECOND * 6);
    assert_eq!(rows_without_blanks(cx), ["oneQuickword"]);
    assert_eq!(written(&path), was);
}

#[gpui::test]
fn a_file_that_is_not_markdown_is_only_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, OLD).unwrap();
    let (wb, cx) = open_typable(&path, cx);
    assert!(cx.debug_bounds(TURN).is_none());
    let middle = cx.debug_bounds(CARD).unwrap().center();
    double_click(cx, middle);
    cx.simulate_input("Z");
    pass(&wb, cx, SECOND);
    assert_eq!(on_disk(&path), OLD);
}

#[gpui::test]
fn a_card_goes_on_following_its_file_after_what_was_typed_is_taken_back(cx: &mut TestAppContext) {
    for since_the_last_look in [0, 300, 600] {
        let text = "**Quick** word\n\none\n";
        let (_dir, path) = file_with(text);
        let (wb, cx) = open_typable(&path, cx);
        pass(&wb, cx, SECOND * 2);
        sent(&wb, cx);
        edit_at(cx, 'Q');
        pass(&wb, cx, Duration::from_millis(since_the_last_look));
        cx.simulate_input("Z");
        cx.simulate_keystrokes("backspace");
        let theirs = "**Quick** word\n\none\nnew\n";
        replaced(&path, theirs);
        pass(&wb, cx, Duration::from_millis(499));
        pass(&wb, cx, Duration::from_millis(1));
        pass(&wb, cx, SECOND);
        assert_eq!(on_disk(&path), theirs);
        assert_eq!(rows_without_blanks(cx), ["**Quick**word", "one", "new"]);

        replaced(&path, text);
        cx.simulate_input("Z");
        pass(&wb, cx, HALF_A_SECOND);
        assert_eq!(on_disk(&path), "**QZuick** word\n\none\n");
        assert_eq!(rows_without_blanks(cx), ["**QZuick**word", "one"]);
        assert_eq!(notes_made(&sent(&wb, cx)), [""; 0]);

        replaced(&path, theirs);
        pass(&wb, cx, SECOND);
        assert_eq!(rows_without_blanks(cx), ["**Quick**word", "one", "new"]);
    }
}

#[derive(Debug, Clone)]
enum Step {
    Type {
        row: usize,
        new_line: bool,
    },
    TypeAndTakeBack {
        row: usize,
        after_ms: u64,
        is_gone: bool,
    },
    Pass(u64),
    Leave,
    Change {
        row: usize,
        how: How,
    },
    Rights(bool),
    Restart,
}

#[derive(Debug, Clone, Copy)]
enum How {
    Replace,
    Insert,
    Remove,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let how = prop::sample::select(vec![How::Replace, How::Insert, How::Remove]);
    let taken_back = (
        0..6usize,
        prop::sample::select(vec![0, 500, 5100]),
        any::<bool>(),
    );
    let step = prop_oneof![
        5 => (0..6usize, any::<bool>()).prop_map(|(row, new_line)| Step::Type { row, new_line }),
        2 => taken_back.prop_map(|(row, after_ms, is_gone)| Step::TypeAndTakeBack {
            row,
            after_ms,
            is_gone
        }),
        3 => prop::sample::select(vec![50, 500, 950, 5100]).prop_map(Step::Pass),
        1 => Just(Step::Leave),
        4 => (0..6usize, how).prop_map(|(row, how)| Step::Change { row, how }),
        1 => any::<bool>().prop_map(Step::Rights),
        1 => Just(Step::Restart),
    ];
    prop::collection::vec(step, 1..16)
}

fn caret_to_the_end_of(row: usize, wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    if !cx.update(|w, app| wb.read(app).note_focused(w, app)) {
        click_on(cx, TURN);
    }
    let to_its_end = [vec!["ctrl-home"], vec!["down"; row], vec!["end"]];
    cx.simulate_keystrokes(&to_its_end.concat().join(" "));
}

struct TakenBack {
    letter: char,
    notes_then: usize,
}

fn letter_that_is_back(taken_back: &[TakenBack], notes: &str, text: &str) -> Option<char> {
    let mut since_the_last_note = taken_back.iter().filter(|t| t.notes_then == notes.len());
    since_the_last_note
        .find(|t| text.contains(t.letter))
        .map(|t| t.letter)
}

fn no_text_is_lost(
    steps: Vec<Step>,
    chat_ends: bool,
    cx: &TestAppContext,
) -> Result<(), TestCaseError> {
    let (_dir, path) = file_with("w0a\nw1a\nw2a\nw3a\nw4a");
    let mut app = cx.clone();
    let mut kept = vec![];
    let (mut typed, mut theirs, mut notes): (Vec<String>, Vec<String>, String) = Default::default();
    let mut removed: Vec<String> = vec![];
    let mut taken_back: Vec<TakenBack> = vec![];
    let mut steps = steps.into_iter().enumerate();
    loop {
        let (wb, cx) = open_typable(&path, &mut app);
        another_chat_is_made(&wb, cx);
        finds(&wb, cx, std::mem::take(&mut kept));
        cards_are_read(&wb, cx);
        let mut restarts = false;
        for (n, step) in steps.by_ref() {
            match step {
                Step::Type { row, new_line } => {
                    caret_to_the_end_of(row, &wb, cx);
                    if new_line {
                        cx.simulate_keystrokes("enter");
                    }
                    cx.simulate_input(&format!("t{n}b"));
                    typed.push(format!("t{n}b"));
                }
                Step::TypeAndTakeBack {
                    row,
                    after_ms,
                    is_gone,
                } => {
                    caret_to_the_end_of(row, &wb, cx);
                    let away = path.with_extension("away");
                    let letter = char::from(b'A' + u8::try_from(n).unwrap());
                    if is_gone {
                        std::fs::rename(&path, &away).unwrap();
                    }
                    cx.simulate_input(&letter.to_string());
                    pass(&wb, cx, Duration::from_millis(after_ms));
                    if shown_in(&wb, cx, 1).contains(letter) {
                        cx.simulate_keystrokes("backspace");
                    }
                    if is_gone {
                        pass(&wb, cx, HALF_A_SECOND);
                        std::fs::rename(&away, &path).unwrap();
                    }
                    let shown = shown_in(&wb, cx, 1);
                    assert!(!shown.contains(letter), "it is taken back");
                    taken_back.push(TakenBack {
                        letter,
                        notes_then: notes.len(),
                    });
                }
                Step::Pass(ms) => pass(&wb, cx, Duration::from_millis(ms)),
                Step::Leave => cx.simulate_keystrokes("escape"),
                Step::Change { row, how } => {
                    let text = on_disk(&path);
                    let mut lines: Vec<_> = text.split('\n').map(str::to_string).collect();
                    let row = row.min(lines.len() - 1);
                    let new = format!("c{n}d");
                    let gone = match how {
                        How::Insert => {
                            lines.insert(row, new.clone());
                            String::new()
                        }
                        How::Replace => std::mem::replace(&mut lines[row], new.clone()),
                        How::Remove if lines.len() > 1 => lines.remove(row),
                        How::Remove => continue,
                    };
                    typed.retain(|t| !gone.contains(&**t));
                    theirs.retain(|t| !gone.contains(&**t));
                    removed.extend(Some(gone).filter(|line| !line.is_empty()));
                    if !matches!(how, How::Remove) {
                        theirs.push(new);
                    }
                    read_only(&path, false);
                    replaced(&path, &lines.join("\n"));
                }
                Step::Rights(on) => read_only(&path, on),
                Step::Restart => {
                    restarts = true;
                    break;
                }
            }
            cx.run_until_parked();
            notes += &notes_made(&sent(&wb, cx)).concat();
            let shown = wb.read_with(cx, |t, cx| {
                let card = t.windows[&view_win(1)].read(cx);
                card.note_text(cx).unwrap_or_default()
            });
            let all = [&*notes, &*shown, &*on_disk(&path)].concat();
            for t in &typed {
                prop_assert!(all.contains(&**t), "{t} is lost: {all}");
            }
            let back = letter_that_is_back(&taken_back, &notes, &shown);
            prop_assert_eq!(back, None, "it was taken back: {}", shown);
        }
        if restarts {
            kept = left(&wb, cx);
            cx.update(|w, _| w.remove_window());
            continue;
        }
        read_only(&path, false);
        if chat_ends {
            the_chat_of_the_card_is_deleted(&wb, cx);
        }
        cx.simulate_keystrokes("escape");
        pass(&wb, cx, SECOND * 6);
        notes += &notes_made(&sent(&wb, cx)).concat();
        let file = on_disk(&path);
        for t in &typed {
            prop_assert!(notes.contains(&**t) || file.contains(&**t), "{t}: {file}");
        }
        let back = letter_that_is_back(&taken_back, &notes, &file);
        prop_assert_eq!(back, None, "it was taken back: {}", file);
        for t in &theirs {
            prop_assert!(file.contains(&**t), "{t} was written over: {file}");
        }
        for line in &removed {
            let is_back = file.split('\n').any(|l| l == line);
            prop_assert!(!is_back, "{line} was written back: {file}");
        }
        let mut unsaved = left(&wb, cx);
        unsaved.retain(|u| !matches!(u.what, What::OtherText(_)));
        prop_assert_eq!(unsaved, vec![]);
        if !chat_ends {
            prop_assert_eq!(shown_in(&wb, cx, 1), file);
        }
        cx.update(|w, _| w.remove_window());
        return Ok(());
    }
}

#[gpui::test]
fn no_order_of_typing_saving_and_changes_from_outside_loses_a_text(cx: &mut TestAppContext) {
    let config = Config {
        failure_persistence: None,
        ..Config::with_cases(16)
    };
    let shared = std::cell::RefCell::new(cx);
    let outcome = TestRunner::new(config).run(&(steps(), any::<bool>()), |(steps, chat_ends)| {
        no_text_is_lost(steps, chat_ends, &shared.borrow())
    });
    if let Err(e) = outcome {
        panic!("{e}");
    }
}

#[gpui::test]
fn a_letter_taken_back_is_not_mistaken_for_an_older_one_the_file_kept(cx: &mut TestAppContext) {
    let take_back = |row| Step::TypeAndTakeBack {
        row,
        after_ms: 500,
        is_gone: false,
    };
    let steps = vec![
        take_back(3),
        Step::Type {
            row: 2,
            new_line: false,
        },
        Step::Change {
            row: 2,
            how: How::Remove,
        },
        take_back(0),
    ];
    no_text_is_lost(steps, false, cx).unwrap();
}

fn open_docked<'a>(path: &Path, cx: &'a mut TestAppContext) -> Card<'a> {
    let (wb, cx) = open_typable(path, cx);
    wb.update(cx, |t, _| {
        let card = &mut t.live_mut().unwrap().model.views[0];
        (card.linked_id, card.item.node_id) = (Some(1), None);
    });
    (wb, cx)
}

fn stored_with_a_message(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    let mut calls = sent_from_the_reply(wb, cx);
    let mut stored = None;
    if let Call::ViewUpdate { item, .. } = &calls[0] {
        let mut now = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views[0].clone());
        now.item = item.clone().unwrap();
        stored = now.item.text.clone();
        view_made(wb, cx, &calls[0], now);
        calls = sent_but_the_layout(wb, cx);
    }
    assert!(matches!(calls[..], [Call::TurnSend { .. }]), "{calls:?}");
    stored
}

#[gpui::test]
fn a_message_brings_what_is_typed_in_its_docked_card(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one **Quick** word");
    let (wb, cx) = open_docked(&path, cx);
    wb.update_in(cx, |t, w, cx| {
        t._tasks.push(crate::chat::connection::run_ticker(w, cx));
    });
    edit_at(cx, 'Q');
    wait(cx, 2 * SECOND);
    wb.update(cx, |t, _| t.live_mut().unwrap().derives = 0);
    cx.simulate_input("Z");
    wait(cx, SECOND);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(l.derives > 0, "the chat shows it");
        let counted = crate::viewer::linked_tokens(&l.model, |id| l.model.message(id), 1, 2);
        assert_eq!(counted, 19_u64.div_ceil(4) + 12, "the meter counts it");
    });
    let typed = Some("one **QZuick** word".into());
    assert_eq!(stored_with_a_message(&wb, cx), typed, "not saved yet");
    pass(&wb, cx, HALF_A_SECOND);
    assert_eq!(Some(on_disk(&path)), typed);
    assert_eq!(stored_with_a_message(&wb, cx), None, "the chat has it");
}

#[gpui::test]
fn a_docked_file_with_windows_line_ends_goes_along_once_open_or_not(cx: &mut TestAppContext) {
    let (_dir, path) = file_with("one\r\ntwo\r\n");
    let (wb, cx) = open_docked(&path, cx);
    assert_eq!(stored_with_a_message(&wb, cx).unwrap(), "one\ntwo\n");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.views[0].state = ViewState::Minimised;
        l.dirty = true;
    });
    pass(&wb, cx, SECOND);
    assert_eq!(stored_with_a_message(&wb, cx), None, "nothing changed");
}
