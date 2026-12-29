use super::attempts::open_said;
use super::held::a_file;
use super::refused::{narrowest, no_spaces, one_chat, read, told};
use super::*;
use clerse_protocol::{AttachmentInput, ErrorCode, NodeStatus, RpcError, TurnOptions};
use std::time::Duration;

const LINE: &str = "Also open in a terminal";
const BRANCH: &str = "also-open-branch";
const SEND: &str = "also-open-send";
const TEXT: &str = "and the timeout?";

type App<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

fn two_chats(cx: &mut TestAppContext) -> App<'_> {
    let (wb, cx) = open_said(cx);
    for n in [node(4, None, Role::User), node(5, Some(4), Role::Assistant)] {
        tell(&wb, cx, Event::NodeCreated { node: n });
    }
    go_to(&wb, cx, 1);
    (wb, cx)
}

fn with_line(cx: &mut TestAppContext) -> App<'_> {
    let (wb, cx) = two_chats(cx);
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE));
    out(&wb, cx);
    (wb, cx)
}

fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, e: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(e)));
    draw(cx);
}

fn go_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) {
    wb.update_in(cx, |t, w, cx| t.type_in(win, w, cx));
    draw(cx);
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    said: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, said);
            l.send_all(next);
        });
    });
    draw(cx);
}

fn said_open(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node_id: NodeId, open: bool) {
    let asked = Call::SessionElsewhere { node_id };
    answer(wb, cx, &asked, Ok(json!({ "open": open })));
}

fn no() -> Result<serde_json::Value, RpcError> {
    Err(RpcError::new(ErrorCode::Internal, "the disk is full"))
}

fn out(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Vec<NodeId>, Vec<Call>) {
    draw(cx);
    let (asked, mut rest): (Vec<_>, Vec<_>) =
        (sent_all(wb, cx).into_iter()).partition(|c| matches!(c, Call::SessionElsewhere { .. }));
    rest.retain(|c| matches!(c, Call::TurnSend { .. } | Call::BranchCreate { .. }));
    let of = |c| match c {
        Call::SessionElsewhere { node_id } => node_id,
        other => panic!("{other:?}"),
    };
    (asked.into_iter().map(of).collect(), rest)
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<NodeId> {
    out(wb, cx).0
}

fn attach(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| t.live_mut().unwrap().model.attach(a_file()));
}

fn boxed(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> (Option<WinId>, String, Vec<AttachmentInput>) {
    draw(cx);
    let text = box_text(wb, cx);
    wb.read_with(cx, |t, _| {
        let files = t.live_ref().unwrap().model.attachments.clone();
        (t.composer_win, text, files)
    })
}

fn queued(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| t.queue.paragraphs(1))
}

fn branch_at(reply: NodeId) -> Call {
    Call::BranchCreate {
        project_id: 1,
        parent_id: Some(reply),
        message_id: None,
        options: TurnOptions::default(),
        repos: None,
    }
}

fn turn(node_id: NodeId, prompt: &str, attachments: Vec<AttachmentInput>) -> Call {
    Call::TurnSend {
        node_id,
        prompt: prompt.into(),
        options: TurnOptions::default(),
        attachments,
        goes_on: true,
    }
}

fn new_branch(id: NodeId, at: NodeId) -> serde_json::Value {
    let mut head = heads_branch(node(id, Some(at), Role::User));
    head.status = NodeStatus::Draft;
    json!(head)
}

fn ticks(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| {
        t._tasks.push(crate::chat::connection::run_ticker(w, cx));
    });
    cx.run_until_parked();
}

fn rests(cx: &mut VisualTestContext, secs: u64) {
    for _ in 0..secs {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn next_reply_runs(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let mut reply = node(8, Some(7), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    for n in [node(7, Some(2), Role::User), reply] {
        tell(wb, cx, Event::NodeCreated { node: n });
    }
}

#[gpui::test]
fn the_answer_for_the_window_of_the_box_shows_the_line_and_takes_it_away(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    said_open(&wb, cx, 4, true);
    assert_eq!(told(&wb, cx), None, "that is another window");
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE));
    for button in [BRANCH, SEND] {
        assert!(cx.debug_bounds(button).is_some(), "{button}");
    }
    said_open(&wb, cx, 4, false);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "another window");
    said_open(&wb, cx, 1, false);
    assert_eq!(told(&wb, cx), None);
    said_open(&wb, cx, 1, true);
    answer(&wb, cx, &Call::SessionElsewhere { node_id: 1 }, no());
    assert_eq!(
        told(&wb, cx),
        None,
        "an error counts as no, and says nothing"
    );
    go_to(&wb, cx, 4);
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx), None, "the box went on to window 4");
}

#[gpui::test]
fn words_and_buttons_are_whole_in_the_narrowest_chat(cx: &mut TestAppContext) {
    for branch in ["main", "a branch with a name longer than its tab"] {
        let (wb, cx) = one_chat(cx);
        narrowest(&wb, cx, branch);
        said_open(&wb, cx, 1, true);
        let rows = read(cx, "composer-status");
        assert_eq!(rows.concat(), no_spaces(LINE), "{branch}");
        assert_eq!(rows.len(), 2, "{branch}: {rows:?}");
        let at = [
            "composer-branch",
            "composer-status",
            BRANCH,
            SEND,
            "composer-box",
        ];
        let [tab, words, branch, send, boxed] = at.map(|sel| cx.debug_bounds(sel).unwrap());
        assert!(tab.size.width > px(20.), "{tab:?}");
        for (left, right) in [(tab, words), (words, branch), (branch, send)] {
            assert!(left.right() <= right.left(), "{left:?} {right:?}");
        }
        assert!(send.right() <= boxed.right(), "{send:?} {boxed:?}");
        assert!(send.bottom() <= boxed.top(), "{send:?} {boxed:?}");
    }
}

#[gpui::test]
fn it_asks_for_a_new_window_for_the_focus_and_for_the_first_letter(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    said_open(&wb, cx, 1, false);
    out(&wb, cx);
    go_to(&wb, cx, 4);
    assert_eq!(asked(&wb, cx), [4], "the box writes to another window");
    said_open(&wb, cx, 4, false);
    cx.simulate_input("a");
    assert_eq!(asked(&wb, cx), [4], "typing starts");
    said_open(&wb, cx, 4, false);
    cx.simulate_input("bc");
    assert_eq!(asked(&wb, cx), [0; 0], "it goes on");
    cx.simulate_keystrokes("backspace backspace backspace");
    assert_eq!(asked(&wb, cx), [0; 0], "the box is empty");
    cx.simulate_input("d");
    assert_eq!(asked(&wb, cx), [4], "typing starts again");
    said_open(&wb, cx, 4, false);
    cx.deactivate_window();
    assert_eq!(asked(&wb, cx), [0; 0], "the app loses the focus");
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    assert_eq!(asked(&wb, cx), [4], "the app gets the focus");
    go_to(&wb, cx, 1);
    go_to(&wb, cx, 4);
    assert_eq!(asked(&wb, cx), [1], "window 4 has not answered yet");
}

#[gpui::test]
fn a_text_the_app_puts_back_is_no_typing(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    said_open(&wb, cx, 1, false);
    out(&wb, cx);
    wb.update(cx, |t, cx| t.give_words(1, TEXT.into(), None, cx));
    draw(cx);
    assert_eq!(boxed(&wb, cx).1, TEXT);
    assert_eq!(asked(&wb, cx), [0; 0], "the app put it there");
    cx.simulate_input("a");
    assert_eq!(asked(&wb, cx), [0; 0], "the box was not empty");
    cx.simulate_keystrokes("ctrl-a backspace");
    assert_eq!(boxed(&wb, cx).1, "");
    cx.simulate_input("a");
    assert_eq!(asked(&wb, cx), [1], "typing starts");
}

#[gpui::test]
fn it_asks_every_few_seconds_only_while_the_line_is_seen(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    ticks(&wb, cx);
    said_open(&wb, cx, 1, false);
    out(&wb, cx);
    rests(cx, 60);
    assert_eq!(asked(&wb, cx), [0; 0], "no line: at rest");

    said_open(&wb, cx, 1, true);
    rests(cx, 3);
    assert_eq!(asked(&wb, cx), [1]);
    rests(cx, 10);
    assert_eq!(asked(&wb, cx), [0; 0], "one question at a time");
    said_open(&wb, cx, 1, true);
    rests(cx, 1);
    assert_eq!(asked(&wb, cx), [1], "more than 3 s went by");
    said_open(&wb, cx, 1, true);
    rests(cx, 1);
    assert_eq!(asked(&wb, cx), [0; 0], "2 s after the last one");

    cx.deactivate_window();
    rests(cx, 60);
    assert_eq!(asked(&wb, cx), [0; 0], "another program has the focus");
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    said_open(&wb, cx, 1, true);
    out(&wb, cx);
    super::clear::show_view(&wb, cx, View::Menu);
    rests(cx, 60);
    assert_eq!(asked(&wb, cx), [0; 0], "the Hub covers it");
    super::clear::show_view(&wb, cx, View::Canvas);
    rests(cx, 1);
    assert_eq!(asked(&wb, cx), [1]);
    said_open(&wb, cx, 1, false);
    assert_eq!(told(&wb, cx), None, "the terminal closed it");
    rests(cx, 60);
    assert_eq!(asked(&wb, cx), [0; 0]);
}

#[gpui::test]
fn with_the_line_enter_and_its_lit_button_send_in_a_new_branch(cx: &mut TestAppContext) {
    for text in [TEXT, "/review the parser"] {
        for by in ["enter", BRANCH] {
            let (wb, cx) = with_line(cx);
            cx.simulate_input(text);
            cx.simulate_keystrokes("escape i");
            attach(&wb, cx);
            assert_eq!(told(&wb, cx).as_deref(), Some(LINE));
            match by {
                "enter" => cx.simulate_keystrokes("enter"),
                _ => click_on(cx, by),
            }
            assert_eq!(out(&wb, cx).1, [branch_at(2)], "{text} by {by}");
            assert_eq!(boxed(&wb, cx).1, "");
            answer(&wb, cx, &branch_at(2), Ok(new_branch(7, 2)));
            assert_eq!(out(&wb, cx).1, [turn(7, text, vec![a_file()])], "{by}");
            assert_eq!(boxed(&wb, cx), (Some(7), String::new(), vec![]));
            assert_eq!(told(&wb, cx), None);
            go_to(&wb, cx, 1);
            assert_eq!(boxed(&wb, cx), (Some(1), String::new(), vec![]));
        }
    }
}

#[gpui::test]
fn with_the_line_enter_and_branch_here_run_app_commands(cx: &mut TestAppContext) {
    let cases = [
        ("/model ", "enter", true, None),
        ("/model ", BRANCH, true, None),
        (
            "/clear ",
            "enter",
            false,
            Some(Call::ChatClear { node_id: 2 }),
        ),
        (
            "/clear ",
            BRANCH,
            false,
            Some(Call::ChatClear { node_id: 2 }),
        ),
    ];
    let actual = cases.each_ref().map(|&(text, by, _, _)| {
        let (wb, cx) = with_line(cx);
        cx.simulate_input(text);
        assert_eq!(boxed(&wb, cx).1, text);
        assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "{text:?} by {by}");
        match by {
            "enter" => cx.simulate_keystrokes("enter"),
            _ => click_on(cx, BRANCH),
        }
        assert_eq!(boxed(&wb, cx).1, "", "{text:?} by {by}");
        let picker = cx.debug_bounds("picker-panel").is_some();
        let calls: Vec<_> = sent_all(&wb, cx)
            .into_iter()
            .filter(|c| {
                matches!(
                    c,
                    Call::BranchCreate { .. } | Call::TurnSend { .. } | Call::ChatClear { .. }
                )
            })
            .collect();
        (text, by, picker, calls)
    });
    let expected = cases
        .map(|(text, by, picker, clear)| (text, by, picker, clear.into_iter().collect::<Vec<_>>()));
    assert_eq!(actual, expected);
}

#[gpui::test]
fn the_branch_runs_on_what_the_box_has_picked(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    let options = TurnOptions {
        model: Some("opus".into()),
        effort: Some("low".into()),
        ..Default::default()
    };
    wb.update(cx, |t, _| t.controls.seed(1, options));
    let picked = wb.read_with(cx, |t, _| t.controls.options(1));
    assert_eq!(picked.model.as_deref(), Some("opus"));
    cx.simulate_input(TEXT);
    cx.simulate_keystrokes("enter");
    let Call::BranchCreate { options, .. } = out(&wb, cx).1.remove(0) else {
        panic!("no branch");
    };
    assert_eq!(options, picked);
}

#[gpui::test]
fn a_text_behind_a_command_for_the_new_branch_waits_in_its_box(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    cx.simulate_input("/review the parser");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("then this");
    cx.simulate_keystrokes("enter");
    out(&wb, cx);
    answer(&wb, cx, &branch_at(2), Ok(new_branch(7, 2)));
    let command = turn(7, "/review the parser", vec![]);
    assert_eq!(out(&wb, cx).1, [command]);
    assert_eq!(boxed(&wb, cx).1, "then this");
}

#[gpui::test]
fn with_an_empty_box_the_branch_opens_and_has_the_caret(cx: &mut TestAppContext) {
    for by in ["enter", BRANCH] {
        for files in [vec![], vec![a_file()]] {
            let (wb, cx) = with_line(cx);
            if !files.is_empty() {
                attach(&wb, cx);
            }
            match by {
                "enter" => cx.simulate_keystrokes("enter"),
                _ => click_on(cx, by),
            }
            assert_eq!(out(&wb, cx).1, [branch_at(2)], "{by}");
            answer(&wb, cx, &branch_at(2), Ok(new_branch(7, 2)));
            assert_eq!(out(&wb, cx).1, [], "nothing was typed");
            cx.simulate_input("now");
            assert_eq!(boxed(&wb, cx), (Some(7), "now".into(), files));
        }
    }
}

#[gpui::test]
fn send_anyway_sends_here_until_the_terminal_opens_it_anew(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    cx.simulate_input(TEXT);
    attach(&wb, cx);
    click_on(cx, SEND);
    assert_eq!(out(&wb, cx).1, [turn(2, TEXT, vec![a_file()])]);
    assert_eq!(boxed(&wb, cx), (Some(1), String::new(), vec![]));
    assert_eq!(told(&wb, cx), None);
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx), None, "still the same terminal");
    go_to(&wb, cx, 4);
    said_open(&wb, cx, 4, true);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "of this window only");
    go_to(&wb, cx, 1);
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx), None, "still the same terminal");
    said_open(&wb, cx, 1, false);
    assert_eq!(told(&wb, cx), None);
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "opened anew");
}

#[gpui::test]
fn send_anyway_with_an_empty_box_only_takes_the_line_away(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    attach(&wb, cx);
    click_on(cx, SEND);
    assert_eq!(out(&wb, cx).1, []);
    assert_eq!(told(&wb, cx), None);
    assert_eq!(boxed(&wb, cx), (Some(1), String::new(), vec![a_file()]));
}

#[gpui::test]
fn a_refused_branch_gives_text_and_files_back_and_says_why(cx: &mut TestAppContext) {
    for (code, why) in [
        (ErrorCode::Internal, "The disk is full: "),
        (ErrorCode::CanvasFull, "The disk is full"),
    ] {
        let (wb, cx) = with_line(cx);
        cx.simulate_input(TEXT);
        attach(&wb, cx);
        cx.simulate_keystrokes("enter");
        assert_eq!(out(&wb, cx).1, [branch_at(2)]);
        let no = RpcError::new(code, "the disk is full");
        answer(&wb, cx, &branch_at(2), Err(no));
        assert_eq!(boxed(&wb, cx), (Some(1), TEXT.into(), vec![a_file()]));
        let said = told(&wb, cx).expect("the reason");
        assert!(said.starts_with(why), "{said}");
        assert_eq!(out(&wb, cx).1, []);
    }
}

#[gpui::test]
fn a_lost_connection_gives_text_and_files_back(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    cx.simulate_input(TEXT);
    attach(&wb, cx);
    cx.simulate_keystrokes("enter");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_lost(1, &branch_at(2));
            l.model.on_closed("gone");
        });
    });
    assert_eq!(boxed(&wb, cx), (Some(1), TEXT.into(), vec![a_file()]));
    assert_ne!(told(&wb, cx).as_deref(), Some(LINE), "nobody can say it");
    out(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.connected = true);
    });
    assert_eq!(asked(&wb, cx), [1], "the daemon is back");
}

#[gpui::test]
fn without_the_line_enter_sends_here_and_waits_for_no_answer(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    said_open(&wb, cx, 1, false);
    out(&wb, cx);
    cx.simulate_input(TEXT);
    cx.simulate_keystrokes("enter");
    let (asked, went) = out(&wb, cx);
    assert_eq!(asked, [1]);
    assert_eq!(went, [turn(2, TEXT, vec![])]);
    said_open(&wb, cx, 1, true);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE));
    assert_eq!(out(&wb, cx).1, []);
}

#[gpui::test]
fn while_a_reply_runs_the_branch_starts_at_the_one_before_it(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    next_reply_runs(&wb, cx);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE));
    cx.simulate_input(TEXT);
    cx.simulate_keystrokes("enter");
    assert_eq!(out(&wb, cx).1, [branch_at(2)]);
    assert_eq!(queued(&wb, cx), [""; 0]);
    go_to(&wb, cx, 1);
    said_open(&wb, cx, 1, true);
    cx.simulate_input(TEXT);
    click_on(cx, SEND);
    assert_eq!(out(&wb, cx).1, []);
    assert_eq!(queued(&wb, cx), [TEXT], "it waits here, as always");
}

#[gpui::test]
fn before_the_first_reply_is_over_there_is_nothing_to_branch_from(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].status = NodeStatus::Streaming;
        l.dirty = true;
    });
    cx.simulate_input(TEXT);
    attach(&wb, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(out(&wb, cx).1, []);
    assert_eq!(boxed(&wb, cx), (Some(1), TEXT.into(), vec![a_file()]));
    let said = told(&wb, cx).expect("the reason");
    assert!(said.contains("first reply"), "{said}");
}

#[gpui::test]
fn an_error_a_refused_drop_and_the_list_go_before_the_line(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    let hides = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, what: &str| {
        cx.simulate_keystrokes("enter");
        assert_eq!(out(wb, cx).1, [turn(2, TEXT, vec![])], "{what}");
    };
    let error = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, why: &str| {
        wb.update_in(cx, |t, w, cx| t.attach_note(why.into(), w, cx));
    };
    cx.simulate_input(TEXT);
    error(&wb, cx, "it broke");
    assert_eq!(told(&wb, cx).as_deref(), Some("it broke"));
    hides(&wb, cx, "Enter does what it did, for the line is not seen");
    error(&wb, cx, "");
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "it comes back");

    let folder = tempfile::tempdir().unwrap();
    let paths = [folder.path().to_path_buf()];
    wb.update_in(cx, |t, w, cx| t.attach_paths(&paths, false, w, cx));
    draw(cx);
    let refused = told(&wb, cx).unwrap();
    assert!(refused.starts_with("Folders can't"), "{refused}");
    cx.simulate_input("x");
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "it comes back");
    cx.simulate_keystrokes("backspace");

    said_open(&wb, cx, 1, true);
    let commands = Event::ChatCommandsUpdated {
        node_id: 1,
        account_id: 1,
        commands: serde_json::from_value(json!([{ "name": "review" }])).unwrap(),
    };
    tell(&wb, cx, commands);
    cx.simulate_input("/review");
    assert!(wb.read_with(cx, |t, _| t.slash.shows()));
    cx.simulate_keystrokes("enter");
    let command = turn(2, "/review", vec![]);
    assert_eq!(out(&wb, cx).1, [command], "the list covers the line");
}

#[gpui::test]
fn what_the_app_only_mentions_goes_behind_the_line(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    let status = |cx: &mut VisualTestContext, said: &str| {
        wb.update(cx, |t, cx| {
            t.live_mut().unwrap().model.status = said.into();
            t.sync(cx);
        });
        told(&wb, cx)
    };
    assert_eq!(status(cx, "message copied").as_deref(), Some(LINE));
    said_open(&wb, cx, 1, false);
    assert_eq!(told(&wb, cx).as_deref(), Some("message copied"));
}

#[gpui::test]
fn a_box_that_holds_a_description_has_no_line(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    wb.update_in(cx, |t, w, cx| {
        w.focus(&t.focus, cx);
        t.adopt_focus(w, cx);
    });
    cx.simulate_keystrokes("shift-e");
    assert_ne!(told(&wb, cx).as_deref(), Some(LINE));
    cx.simulate_input("about it");
    cx.simulate_keystrokes("enter");
    assert_eq!(out(&wb, cx).1, []);
    assert_eq!(told(&wb, cx).as_deref(), Some(LINE), "a message again");
}

#[gpui::test]
fn a_box_that_holds_an_edit_to_send_again_has_no_line(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    for (resend, line) in [(Some(1), false), (None, true)] {
        wb.update(cx, |t, cx| {
            t.live_mut().unwrap().model.resend = resend;
            t.sync(cx);
        });
        assert_eq!(told(&wb, cx).as_deref() == Some(LINE), line);
    }
}

#[gpui::test]
fn a_file_that_is_still_read_goes_along_to_the_box_of_the_branch(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("late.txt");
    std::fs::write(&path, "one").unwrap();
    cx.simulate_input(TEXT);
    wb.update_in(cx, |t, w, cx| {
        t.attach_paths(&[path], false, w, cx);
        t.on_submit(TEXT.into(), w, cx);
    });
    assert_eq!(out(&wb, cx).1, [branch_at(2)]);
    answer(&wb, cx, &branch_at(2), Ok(new_branch(7, 2)));
    assert_eq!(out(&wb, cx).1, [], "it would go without its file");
    let (win, text, files) = boxed(&wb, cx);
    let names: Vec<_> = files.into_iter().map(|f| f.name).collect();
    assert_eq!((win, text.as_str()), (Some(7), TEXT));
    assert_eq!(names, ["late.txt"]);
}

#[gpui::test]
fn a_cleared_chat_has_no_line(cx: &mut TestAppContext) {
    let (wb, cx) = with_line(cx);
    tell(&wb, cx, super::clear::cleared(1));
    assert_ne!(told(&wb, cx).as_deref(), Some(LINE));
}
