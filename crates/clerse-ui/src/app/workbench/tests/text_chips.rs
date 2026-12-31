use super::composer::{chip_names, drawn_in};
use super::refused::told;
use super::unsent::select;
use super::*;
use crate::chat::attach::TerminalText;
use clerse_protocol::{
    AttachmentInput, AttachmentKind, AttachmentRef, ErrorCode, MAX_ATTACHMENTS, MAX_TEXT_BYTES,
    Node, RpcError,
};
use clerse_theme::components::{ChipMark, PanelText};
use clerse_theme::tokens::SHELL_TEXT;

const PANEL: &str = "text-panel";
const NAME: &str = "cargo test \u{b7} 200 lines, 143 left out";
const COLOURED: &str = "\u{1b}[32mok\u{1b}[0m one\r\n\ttwo\n\nfour \u{2713}\n";

fn from_terminal(command: &str, text: &str) -> TerminalText {
    TerminalText {
        command: command.into(),
        lines: 200,
        left_out: 143,
        text: text.into(),
    }
}

fn puts(wb: &Entity<Workbench>, cx: &mut VisualTestContext, line: WinId, text: TerminalText) {
    wb.update_in(cx, |t, w, cx| t.attach_text(line, text, w, cx));
    draw(cx);
}

fn chat_and_branch(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1800.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        let node = node(4, Some(3), Role::Assistant);
        l.model.apply(Event::NodeCreated { node });
        l.dirty = true;
    });
    select(&wb, cx, 2);
    (wb, cx)
}

fn typed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, cx| {
            i.fill(text.into());
            cx.notify();
        });
    });
    draw(cx);
}

fn boxed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<WinId>, String) {
    wb.read_with(cx, |t, cx| {
        (t.composer_win, t.input.read(cx).text().to_string())
    })
}

fn files(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(AttachmentKind, String)> {
    wb.read_with(cx, |t, _| {
        let files = t.live_ref().unwrap().model.attachments.iter();
        files.map(|f| (f.kind, f.data.clone())).collect()
    })
}

fn file(name: &str, data: &str) -> AttachmentInput {
    AttachmentInput {
        kind: AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: data.into(),
    }
}

fn picks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, file: AttachmentInput) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.attach(file));
    });
    draw(cx);
}

fn lines(text: &PanelText) -> Vec<String> {
    match text {
        PanelText::Lines(lines) => lines.iter().map(ToString::to_string).collect(),
        PanelText::Says(words) => panic!("no text: {words}"),
    }
}

fn open_in_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(usize, Vec<String>)> {
    draw(cx);
    let open: Vec<_> = wb.read_with(cx, |t, cx| {
        let boxes = t.windows.values().filter_map(|w| {
            let view = w.read(cx).composer_ui.clone()?;
            Some(view.chips.into_iter().enumerate())
        });
        boxes
            .flatten()
            .filter_map(|(i, chip)| match chip.mark {
                ChipMark::File { open: Some(panel) } => Some((i, lines(panel.text()))),
                _ => None,
            })
            .collect()
    });
    assert_eq!(cx.debug_bounds(PANEL).is_some(), !open.is_empty());
    open
}

fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

fn click_chip(cx: &mut VisualTestContext, i: usize) {
    click_on(cx, sel(format!("composer-chip-{i}")));
}

fn wheel_at(cx: &mut VisualTestContext, position: Point<Pixels>, by: (f32, f32), shift: bool) {
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(by.0), px(by.1))),
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
        ..Default::default()
    });
    draw(cx);
}

#[gpui::test]
fn a_text_goes_into_the_box_of_the_branch_it_is_for(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    typed(&wb, cx, "words of the chat");
    select(&wb, cx, 4);
    typed(&wb, cx, "words of the branch");
    picks(&wb, cx, file("a.rs", "fn a() {}"));
    select(&wb, cx, 2);
    assert_eq!(boxed(&wb, cx), (Some(1), "words of the chat".into()));

    puts(&wb, cx, 3, from_terminal("cargo test", COLOURED));
    assert_eq!(boxed(&wb, cx), (Some(3), "words of the branch".into()));
    assert!(wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w)));
    assert_eq!(chip_names(&wb, cx), ["a.rs", NAME]);
    let all = [
        (AttachmentKind::File, "fn a() {}".to_string()),
        (AttachmentKind::File, COLOURED.to_string()),
    ];
    assert_eq!(files(&wb, cx), all);
    let left = wb.read_with(cx, |t, _| t.drafts[&1].clone());
    assert_eq!(
        (left.text.as_str(), left.files.len()),
        ("words of the chat", 0)
    );
}

#[gpui::test]
fn a_text_for_the_chat_goes_there_while_its_branch_is_typed_in(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    select(&wb, cx, 4);
    typed(&wb, cx, "words of the branch");
    puts(&wb, cx, 1, from_terminal("cargo test", "ok"));
    assert_eq!(boxed(&wb, cx), (Some(1), String::new()));
    assert_eq!(chip_names(&wb, cx), [NAME]);
    let left = wb.read_with(cx, |t, _| t.drafts[&3].clone());
    assert_eq!(
        (left.text.as_str(), left.files.len()),
        ("words of the branch", 0)
    );
}

#[gpui::test]
fn a_text_for_a_chat_that_is_gone_is_put_nowhere(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    puts(&wb, cx, 77, from_terminal("cargo test", "ok"));
    assert!(files(&wb, cx).is_empty());
    assert!(wb.read_with(cx, |t, _| t.drafts.is_empty()));
    assert_eq!(told(&wb, cx).unwrap(), "This chat is no longer there");
}

#[gpui::test]
fn two_texts_of_one_length_from_one_command_both_go_along(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    for text in ["ok 1", "ok 2", "ok 2"] {
        puts(&wb, cx, 1, from_terminal("cargo test", text));
    }
    let texts = files(&wb, cx).into_iter().map(|(_, text)| text);
    assert_eq!(texts.collect::<Vec<_>>(), ["ok 1", "ok 2"]);
    assert_eq!(
        told(&wb, cx).unwrap(),
        format!("{NAME} is already attached")
    );
    click_chip(cx, 1);
    assert_eq!(open_in_box(&wb, cx), [(1, owned(&["ok 2"]))]);
}

#[gpui::test]
fn a_click_on_a_chip_shows_its_text_and_the_next_one_hides_it(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    puts(&wb, cx, 1, from_terminal("cargo test", COLOURED));
    picks(&wb, cx, file("a.rs", "fn a() {}"));
    let image = crate::chat::attach::image_input("a.png", "image/png", b"x").unwrap();
    picks(&wb, cx, image);
    assert_eq!(open_in_box(&wb, cx), []);

    let terminal = (0, owned(&["ok one", "\ttwo", "", "four \u{2713}"]));
    click_chip(cx, 0);
    assert_eq!(open_in_box(&wb, cx), std::slice::from_ref(&terminal));
    let row = cx.debug_bounds("composer-chip-0").unwrap();
    let panel = cx.debug_bounds(PANEL).unwrap();
    assert!(panel.top() > row.bottom(), "{panel:?} under {row:?}");
    let glyphs = "okone two four\u{2713}".replace(' ', "").chars().count();
    assert_eq!(drawn_in(cx, PANEL, "sprite", SHELL_TEXT).len(), glyphs);
    click_chip(cx, 0);
    assert_eq!(open_in_box(&wb, cx), []);

    click_chip(cx, 0);
    click_chip(cx, 1);
    let picked = owned(&["fn a() {}"]);
    assert_eq!(open_in_box(&wb, cx), [(1, picked.clone())]);
    click_chip(cx, 2);
    assert_eq!(open_in_box(&wb, cx), [(1, picked.clone())], "a picture");
    click_on(cx, "composer-chip-x-0");
    assert_eq!(chip_names(&wb, cx), ["a.rs", "a.png"]);
    assert_eq!(open_in_box(&wb, cx), [(0, picked)], "the other one went");
    click_on(cx, "composer-chip-x-0");
    assert_eq!(chip_names(&wb, cx), ["a.png"]);
    assert_eq!(open_in_box(&wb, cx), []);
    assert_eq!(boxed(&wb, cx), (Some(1), String::new()));
}

#[gpui::test]
fn an_empty_file_says_that_it_is_empty(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    picks(&wb, cx, file("empty.txt", ""));
    click_chip(cx, 0);
    draw(cx);
    let panel = cx.debug_bounds(PANEL).expect("it opens");
    assert!(panel.size.height > px(8.), "{panel:?}");
}

#[gpui::test]
fn the_text_that_is_sent_is_the_one_that_was_put_there(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    puts(&wb, cx, 1, from_terminal("cargo test", COLOURED));
    click_chip(cx, 0);
    assert_eq!(open_in_box(&wb, cx).len(), 1);
    sent(&wb, cx);
    cx.simulate_input("why?");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let turns: Vec<_> = (calls.iter())
        .filter_map(|c| match c {
            Call::TurnSend {
                prompt,
                attachments,
                ..
            } => Some((prompt.as_str(), attachments.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(turns, [("why?", vec![file(NAME, COLOURED)])]);
    assert_eq!(open_in_box(&wb, cx), [], "closed with the message");
}

#[gpui::test]
fn a_long_command_is_cut_and_its_lines_stay_in_the_name(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    let named = |command: &str, lines, left_out| TerminalText {
        lines,
        left_out,
        ..from_terminal(command, command)
    };
    let long = "\u{e9}".repeat(500);
    puts(&wb, cx, 1, named(&long, 200, 143));
    let end = "\u{2026} \u{b7} 200 lines, 143 left out";
    let kept = "\u{e9}".repeat(200 - end.chars().count());
    assert_eq!(chip_names(&wb, cx), [format!("{kept}{end}")]);
    let chip = cx.debug_bounds("composer-chip-0").unwrap();
    let count = cx.debug_bounds("chip-lines").expect("the lines");
    assert!(chip.right() >= count.right(), "{count:?} in {chip:?}");
    let letters = "\u{b7} 200 lines, 143 left out".replace(' ', "");
    let ink = clerse_theme::tokens::TEXT;
    let drawn = drawn_in(cx, "chip-lines", "sprite", ink).len();
    assert_eq!(drawn, letters.chars().count(), "all of it is in sight");

    let picked = format!("a \u{b7} {}.txt", "b".repeat(80));
    let width = |cx: &mut VisualTestContext, i: usize| {
        let chip = cx.debug_bounds(sel(format!("composer-chip-{i}")));
        chip.unwrap().size.width
    };
    picks(&wb, cx, file(&picked, "x"));
    picks(&wb, cx, file(&"b".repeat(80), "x"));
    assert_eq!(width(cx, 1), width(cx, 2), "a name with no count");
    for i in [2, 1] {
        click_on(cx, sel(format!("composer-chip-x-{i}")));
    }

    puts(&wb, cx, 1, named("cat <<E\n\ta\u{7}b\nE", 1, 0));
    puts(&wb, cx, 1, named(" \n", 0, 2));
    let names = chip_names(&wb, cx);
    assert_eq!(names[1], "cat <<E ab E \u{b7} 1 line");
    assert_eq!(names[2], "0 lines, 2 left out");
}

#[gpui::test]
fn a_text_that_is_too_much_is_refused_and_the_box_stays(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    typed(&wb, cx, "typed");
    picks(&wb, cx, file("a.rs", "fn a() {}"));
    click_chip(cx, 0);
    let before = (boxed(&wb, cx), files(&wb, cx), open_in_box(&wb, cx));
    let most = MAX_TEXT_BYTES as usize;
    for size in [300 * 1024, most + 1] {
        let text = from_terminal("cargo test", &"x".repeat(size));
        puts(&wb, cx, 1, text);
        assert_eq!(told(&wb, cx).unwrap(), format!("{NAME} is over 256 KB"));
        let now = (boxed(&wb, cx), files(&wb, cx), open_in_box(&wb, cx));
        assert_eq!(now, before);
    }
    puts(&wb, cx, 1, from_terminal("cat", &"x".repeat(most)));
    assert_eq!(files(&wb, cx).len(), 2, "the most that is allowed");
    for i in 2..MAX_ATTACHMENTS {
        picks(&wb, cx, file(&format!("{i}.rs"), "x"));
    }
    puts(&wb, cx, 1, from_terminal("cargo test", "one more"));
    assert_eq!(files(&wb, cx).len(), MAX_ATTACHMENTS);
    let why = "A message takes at most 20 attachments";
    assert_eq!(told(&wb, cx).unwrap(), why);
}

#[gpui::test]
fn after_a_change_of_chat_and_back_nothing_is_open(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    let same = || from_terminal("cargo test", "ok");
    puts(&wb, cx, 1, same());
    puts(&wb, cx, 3, same());
    click_chip(cx, 0);
    assert_eq!(boxed(&wb, cx).0, Some(3));
    assert_eq!(open_in_box(&wb, cx).len(), 1);
    select(&wb, cx, 2);
    assert_eq!(open_in_box(&wb, cx), [], "the same text in the other box");
    select(&wb, cx, 4);
    assert_eq!(chip_names(&wb, cx), [NAME]);
    assert_eq!(open_in_box(&wb, cx), []);

    select(&wb, cx, 2);
    click_chip(cx, 0);
    assert_eq!(
        boxed(&wb, cx).0,
        Some(3),
        "a chip of a box that is not typed in"
    );
    assert_eq!(open_in_box(&wb, cx).len(), 1);
}

fn numbered(n: usize) -> String {
    (0..n).map(|i| format!("line {i:05}\n")).collect()
}

#[gpui::test]
fn only_the_lines_in_sight_of_a_long_text_are_drawn(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    let all = numbered(MAX_TEXT_BYTES as usize / "line 00000\n".len());
    puts(&wb, cx, 1, from_terminal("cat", &all));
    click_chip(cx, 0);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let panel = cx.debug_bounds(PANEL).unwrap();
    assert!((panel.size.height - px(200. * zoom)).abs() < px(2.));
    let glyphs = drawn_in(cx, PANEL, "sprite", SHELL_TEXT).len();
    assert!((9 * 9..13 * 9).contains(&glyphs), "{glyphs}");
}

#[gpui::test]
fn a_line_without_an_end_is_cut_in_the_panel_and_sent_whole(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    let whole = "\u{e9}".repeat(2_000);
    let long = format!("{whole}{}", "x".repeat(200_000));
    let text = format!("{whole}\n{whole}x\n{long}\nend");
    puts(&wb, cx, 1, from_terminal("cat", &text));
    click_chip(cx, 0);
    let cut = |more: &str| format!("{whole}\u{2026} {more}");
    let shown = [
        whole.clone(),
        cut("1 more character"),
        cut("200000 more characters"),
        "end".into(),
    ];
    assert_eq!(open_in_box(&wb, cx), [(0, shown.to_vec())]);
    assert_eq!(files(&wb, cx), [(AttachmentKind::File, text)]);
}

#[gpui::test]
fn an_open_text_scrolls_in_itself(cx: &mut TestAppContext) {
    let (wb, cx) = chat_and_branch(cx);
    let wide = format!("{}\n{}", "wide ".repeat(400), numbered(60));
    puts(&wb, cx, 1, from_terminal("cat", &wide));
    click_chip(cx, 0);
    draw(cx);
    let at = cx.debug_bounds(PANEL).unwrap().center();
    let pan = wb.read_with(cx, |t, _| t.camera.pan);
    let place = |cx: &mut VisualTestContext| {
        let rows = cx.debug_bounds("text-panel-rows").unwrap();
        let panel = cx.debug_bounds(PANEL).unwrap();
        rows.origin - panel.origin
    };
    let start = place(cx);
    wheel_at(cx, at, (0., -40.), false);
    assert_eq!(place(cx) - start, point(px(0.), px(-40.)));
    wheel_at(cx, at, (0., -30.), true);
    assert_eq!(place(cx) - start, point(px(-30.), px(-40.)));
    wheel_at(cx, at, (-10., 0.), false);
    assert_eq!(place(cx) - start, point(px(-40.), px(-40.)));
    wheel_at(cx, at, (0., 900.), false);
    wheel_at(cx, at, (900., 0.), false);
    assert_eq!(place(cx), start, "no further than its start");
    assert_eq!(wb.read_with(cx, |t, _| t.camera.pan), pan);
}

fn long_chat(files: Vec<AttachmentRef>, at: usize) -> Vec<Node> {
    let nodes = (1..=16).map(|i| {
        let role = match i % 2 {
            0 => Role::Assistant,
            _ => Role::User,
        };
        let mut n = said(i, (i > 1).then(|| i - 1), role, &"Some words. ".repeat(40));
        if i as usize == at {
            n.content.attachments = files.clone();
        }
        n
    });
    nodes.collect()
}

fn text_ref(id: i64, name: &str) -> AttachmentRef {
    AttachmentRef {
        id,
        kind: AttachmentKind::File,
        name: name.into(),
        media_type: None,
        size: 8,
        view_id: None,
    }
}

fn open_with(
    nodes: Vec<Node>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    clerse_theme::motion::desktop_asks(true);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let list = Call::NodeList { project_id: 1 };
            l.model.on_response(&list, Ok(json!(nodes)));
        });
    });
    for _ in 0..4 {
        draw(cx);
    }
    (wb, cx)
}

fn sent_two(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let files = vec![text_ref(7, NAME), text_ref(8, "a.rs")];
    let (wb, cx) = open_with(long_chat(files, 15), cx);
    assert_eq!(asked(&wb, cx), [0i64; 0], "not before the click");
    (wb, cx)
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<i64> {
    draw(cx);
    (sent_all(wb, cx).iter())
        .filter_map(|c| match c {
            Call::AttachmentGet { id } => Some(*id),
            _ => None,
        })
        .collect()
}

fn answered(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: i64,
    got: Result<&str, ErrorCode>,
) {
    let got = got
        .map(|data| json!({"id": id, "kind": "file", "name": "p", "size": 8, "data": data}))
        .map_err(|code| RpcError::new(code, "no attachment"));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&Call::AttachmentGet { id }, got);
        });
    });
    draw(cx);
}

fn shown_in_message(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<PanelText> {
    draw(cx);
    let shown = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).sent_text_shown(cx));
    assert_eq!(cx.debug_bounds(PANEL).is_some(), shown.is_some());
    shown
}

fn click_sent(cx: &mut VisualTestContext, id: i64) {
    click_on(cx, sel(format!("sent-text-{id}")));
}

#[gpui::test]
fn a_sent_text_is_asked_for_once_and_shown(cx: &mut TestAppContext) {
    let (wb, cx) = sent_two(cx);
    click_sent(cx, 7);
    assert_eq!(asked(&wb, cx), [7]);
    let waits = PanelText::Says("Loading\u{2026}".into());
    assert_eq!(shown_in_message(&wb, cx), Some(waits));
    answered(&wb, cx, 7, Ok(COLOURED));
    let text = shown_in_message(&wb, cx).unwrap();
    assert_eq!(lines(&text), ["ok one", "\ttwo", "", "four \u{2713}"]);
    click_sent(cx, 7);
    assert_eq!(shown_in_message(&wb, cx), None);
    click_sent(cx, 7);
    assert_eq!(shown_in_message(&wb, cx), Some(text));
    assert_eq!(asked(&wb, cx), [0i64; 0], "it is here already");

    click_sent(cx, 8);
    assert_eq!(asked(&wb, cx), [8]);
    answered(&wb, cx, 8, Ok("fn a() {}"));
    let other = shown_in_message(&wb, cx).unwrap();
    assert_eq!(lines(&other), ["fn a() {}"]);
}

#[gpui::test]
fn a_sent_text_that_does_not_come_says_so(cx: &mut TestAppContext) {
    let (wb, cx) = sent_two(cx);
    let status = |t: &Workbench| t.live_ref().unwrap().model.status.clone();
    let before = wb.read_with(cx, |t, _| status(t));
    click_sent(cx, 7);
    assert_eq!(asked(&wb, cx), [7]);
    answered(&wb, cx, 7, Err(ErrorCode::NotFound));
    let gone = PanelText::Says("This text is no longer there".into());
    assert_eq!(shown_in_message(&wb, cx), Some(gone.clone()));
    click_sent(cx, 7);
    click_sent(cx, 7);
    assert_eq!(asked(&wb, cx), [0i64; 0]);
    assert_eq!(shown_in_message(&wb, cx), Some(gone));

    click_sent(cx, 8);
    assert_eq!(asked(&wb, cx), [8]);
    answered(&wb, cx, 8, Err(ErrorCode::Internal));
    let failed = PanelText::Says("This text could not be loaded".into());
    assert_eq!(shown_in_message(&wb, cx), Some(failed));
    assert_eq!(asked(&wb, cx), [0i64; 0], "not again by itself");
    click_sent(cx, 8);
    click_sent(cx, 8);
    assert_eq!(asked(&wb, cx), [8], "a new click tries again");
    assert_eq!(wb.read_with(cx, |t, _| status(t)), before);
}

#[gpui::test]
fn a_sent_text_is_asked_for_again_after_the_connection_was_lost(cx: &mut TestAppContext) {
    let (wb, cx) = sent_two(cx);
    click_sent(cx, 7);
    assert_eq!(asked(&wb, cx), [7]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_lost(1, &Call::AttachmentGet { id: 7 });
        });
    });
    assert_eq!(asked(&wb, cx), [7]);
    answered(&wb, cx, 7, Ok("late"));
    answered(&wb, cx, 7, Err(ErrorCode::NotFound));
    let text = shown_in_message(&wb, cx).unwrap();
    assert_eq!(lines(&text), ["late"], "the first answer counts");
}

#[gpui::test]
fn a_sent_text_goes_with_its_message(cx: &mut TestAppContext) {
    let (wb, cx) = sent_two(cx);
    click_sent(cx, 7);
    answered(&wb, cx, 7, Ok("secret"));
    assert_eq!(wb.read_with(cx, |t, cx| t.pictures.read(cx).kept()), 1);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let list = Call::NodeList { project_id: 1 };
            let nodes = long_chat(vec![], 15);
            l.model.on_response(&list, Ok(json!(nodes[..2].to_vec())));
        });
    });
    draw(cx);
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, cx| t.pictures.read(cx).kept()), 0);
}

#[gpui::test]
fn a_sent_chip_stays_under_the_mouse_when_it_opens(cx: &mut TestAppContext) {
    let (wb, cx) = sent_two(cx);
    chip_stays(&wb, cx);
}

#[gpui::test]
fn a_sent_chip_stays_under_the_mouse_in_a_chat_that_fits(cx: &mut TestAppContext) {
    let nodes = long_chat(vec![text_ref(7, NAME)], 1);
    let (wb, cx) = open_with(nodes[..2].to_vec(), cx);
    asked(&wb, cx);
    chip_stays(&wb, cx);
}

#[gpui::test]
fn a_sent_chip_stays_under_the_mouse_in_a_short_message(cx: &mut TestAppContext) {
    let mut asks = said(1, None, Role::User, "Why?");
    asks.content.attachments = vec![text_ref(7, NAME)];
    let (wb, cx) = open_with(vec![asks], cx);
    asked(&wb, cx);
    chip_stays(&wb, cx);
    let chip = cx.debug_bounds("sent-text-7").unwrap();
    let panel = cx.debug_bounds(PANEL).unwrap();
    assert!(panel.top() > chip.bottom(), "{panel:?} under {chip:?}");
}

fn chip_stays(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let place = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            draw(cx);
        }
        cx.debug_bounds("sent-text-7").expect("the chip").origin
    };
    let before = place(cx);
    click_sent(cx, 7);
    assert_eq!(place(cx), before);
    answered(
        wb,
        cx,
        7,
        Ok(&format!("{}\n{}", "wide ".repeat(40), numbered(100))),
    );
    assert_eq!(place(cx), before, "also when the text comes later");
}

#[gpui::test]
fn what_is_read_stays_when_a_text_opens_in_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(long_chat(vec![], 1), cx);
    puts(&wb, cx, 1, from_terminal("cat", &numbered(100)));
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, cx| {
            w.follow_tail = false;
            let half = w.scroll.max_offset().y / 2.;
            w.scroll.set_offset(point(px(0.), -half));
            cx.notify();
        });
    });
    let read = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            draw(cx);
        }
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.offset())
    };
    let before = read(cx);
    assert!(before.y < px(-200.), "{before:?}");
    click_chip(cx, 0);
    assert_eq!(read(cx), before);
    assert_eq!(open_in_box(&wb, cx).len(), 1);
    click_chip(cx, 0);
    assert_eq!(read(cx), before);
}
