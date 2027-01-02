use super::unsent::{App, app, chat, finds, left, select};
use super::*;
use clerse_protocol::{AttachmentInput, AttachmentKind, Author, ChatDescribed, ErrorCode};
use clerse_protocol::{NodeStatus, RpcError};

fn update(description: &str) -> Call {
    Call::ChatUpdate {
        node_id: 1,
        title: None,
        tab_named: None,
        description: Some(description.into()),
        by: Author::Owner,
        collection: None,
        state: None,
    }
}

fn described(text: &str, by: Author) -> Event {
    let mut n = node(1, None, Role::User);
    n.content.description = Some(text.into());
    n.content.described_by = Some(by);
    Event::NodeUpdated { node: n }
}

fn describe(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    turn_ends(wb, cx, described(text, Author::Owner));
    sent(wb, cx);
}

fn open_about(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    (wb, cx)
}

fn editing(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, _| t.about_edit.is_some())
}

#[gpui::test]
fn the_field_opens_in_a_fixture(cx: &mut TestAppContext) {
    let scene = crate::fixtures::load("canvas-description").unwrap();
    let (wb, cx) = open(scene, cx);
    cx.update(|w, _| w.activate_window());
    wb.update_in(cx, Workbench::show_about_edit);
    draw(cx);
    assert!(editing(&wb, cx));
    cx.simulate_input("what this is");
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
}

fn row(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let a = t.scene.windows[0]
            .about
            .clone()
            .expect("a chat with messages has a description");
        a.shown().map(str::to_owned)
    })
}

fn answered(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    r: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&Call::ChatDescribe { node_id: 1 }, r);
            l.dirty = true;
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_row_opens_a_field_that_enter_saves_and_esc_cancels(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    sent(&wb, cx);
    assert_eq!(row(&wb, cx), None, "no description: no row");
    assert!(cx.debug_bounds("about-text").is_none());
    describe(&wb, cx, "Daemon");
    assert_eq!(row(&wb, cx), Some("Daemon".into()));
    click_on(cx, "about-text");
    assert!(editing(&wb, cx), "a click opens the field");
    assert!(cx.debug_bounds("about-form").is_some());
    cx.simulate_input(" not this");
    cx.simulate_keystrokes("escape");
    assert!(!editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
    click_on(cx, "about-text");
    cx.simulate_input(" notes ");
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("Daemon notes")]);
}

#[gpui::test]
fn shift_enter_is_a_newline_and_leaving_the_field_saves(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "one");
    click_on(cx, "about-text");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("two");
    assert!(editing(&wb, cx), "Shift+Enter does not save");
    click(cx, point(px(5.), px(700.)));
    draw(cx);
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("one\ntwo")]);
}

#[gpui::test]
fn the_field_holds_200_characters_and_unchanged_text_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "a");
    click_on(cx, "about-text");
    paste(cx, &"a".repeat(195));
    cx.simulate_input(&"a".repeat(10));
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update(&"a".repeat(200))]);
    turn_ends(&wb, cx, described(&"a".repeat(200), Author::Owner));
    click_on(cx, "about-text");
    cx.simulate_keystrokes("enter");
    assert!(sent(&wb, cx).is_empty(), "the same text is not sent again");
}

#[gpui::test]
fn a_description_that_ends_in_a_space_is_not_sent_again_unchanged(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "the plan ");
    click_on(cx, "about-text");
    cx.simulate_keystrokes("enter");
    assert!(!editing(&wb, cx));
    assert!(sent(&wb, cx).is_empty());
}

#[gpui::test]
fn enter_on_the_focused_row_opens_the_field(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "Daemon notes");
    draw(cx);
    let focus = wb.read_with(cx, |t, cx| {
        t.windows[&1].read(cx).about_focus().expect("a row")
    });
    cx.update(|w, cx| w.focus(&focus, cx));
    cx.simulate_keystrokes("enter");
    assert!(editing(&wb, cx));
}

#[gpui::test]
fn let_claude_write_it_asks_and_waits_for_the_answer(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "Old");
    click_on(cx, "about-text");
    cx.simulate_input(", typed, then handed over");
    click_on(cx, "about-hand");
    assert!(!editing(&wb, cx));
    assert_eq!(
        sent(&wb, cx),
        vec![Call::ChatDescribe { node_id: 1 }],
        "the typed text is not saved: Claude is asked"
    );
    assert_eq!(row(&wb, cx), Some("Old".into()));
    turn_ends(
        &wb,
        cx,
        described("Why the replay drops lines", Author::Agent),
    );
    answered(
        &wb,
        cx,
        Ok(json!(ChatDescribed {
            description: "Why the replay drops lines".into()
        })),
    );
    assert_eq!(row(&wb, cx), Some("Why the replay drops lines".into()));
}

#[gpui::test]
fn a_busy_answer_keeps_the_owners_text(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    turn_ends(&wb, cx, described("mine", Author::Owner));
    click_on(cx, "about-text");
    click_on(cx, "about-hand");
    sent(&wb, cx);
    answered(
        &wb,
        cx,
        Err(RpcError::new(ErrorCode::Busy, "edited meanwhile")),
    );
    assert_eq!(row(&wb, cx), Some("mine".into()));
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(status.contains("kept"), "{status}");
}

#[gpui::test]
fn a_daemon_event_in_insert_mode_leaves_the_field_open_and_focused(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "it is");
    cx.simulate_keystrokes("enter");
    sent(&wb, cx);
    click_on(cx, "about-text");
    cx.simulate_input(" half");
    turn_ends(&wb, cx, described("it is", Author::Owner));
    draw(cx);
    assert!(editing(&wb, cx), "the field stays open");
    assert!(sent(&wb, cx).is_empty(), "nothing is saved half-typed");
    cx.simulate_input(" typed");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update("it is half typed")]);
}

#[gpui::test]
fn a_press_inside_a_window_but_outside_the_field_saves_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "it is");
    click_on(cx, "about-text");
    cx.simulate_input(" mine");
    let field = wb.read_with(cx, |t, cx| {
        t.about_edit.as_ref().unwrap().editor.read(cx).bounds
    });
    let body = cx.debug_bounds("body-1").unwrap();
    let at = point(body.center().x, body.bottom() - px(30.));
    assert!(!field.contains(&at) && body.contains(&at));
    click(cx, at);
    draw(cx);
    assert!(!editing(&wb, cx));
    assert_eq!(sent(&wb, cx), vec![update("it is mine")]);
}

#[gpui::test]
fn shift_press_in_the_field_selects_and_does_not_pan(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "some");
    click_on(cx, "about-text");
    cx.simulate_input(" words");
    draw(cx);
    let field = wb.read_with(cx, |t, cx| {
        t.about_edit.as_ref().unwrap().editor.read(cx).bounds
    });
    assert!(field.size.width > px(0.), "the field was painted");
    let pan0 = wb.read_with(cx, |t, _| t.camera.pan);
    let shift = Modifiers::shift();
    let from = field.center();
    let to = from + point(px(30.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, shift);
    cx.simulate_mouse_move(to, MouseButton::Left, shift);
    cx.simulate_mouse_up(to, MouseButton::Left, shift);
    assert_eq!(wb.read_with(cx, |t, _| t.camera.pan), pan0);
    assert!(editing(&wb, cx), "a press in the field keeps it open");
}

#[gpui::test]
fn a_description_with_newlines_shows_on_one_line(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    let one_line = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.debug_bounds("about-text").expect("the row").size.height
    };
    describe(&wb, cx, "one");
    let single = one_line(cx);
    turn_ends(&wb, cx, described("one\ntwo\nthree", Author::Owner));
    assert_eq!(
        row(&wb, cx).as_deref(),
        Some("one\ntwo\nthree"),
        "the stored text is kept"
    );
    assert_eq!(one_line(cx), single, "drawn on one line");
}

#[gpui::test]
fn a_tall_field_stops_growing_and_scrolls(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, "first");
    click_on(cx, "about-text");
    let lines = |cx: &mut VisualTestContext, n: usize| {
        paste(cx, &"line\n".repeat(n - 1));
        cx.simulate_input("line");
        cx.simulate_keystrokes("shift-enter");
        draw(cx);
        cx.debug_bounds("about-form").expect("the form").size.height
    };
    let short = lines(cx, 2);
    let tall = lines(cx, 10);
    assert!(tall > short, "it grew: {short} to {tall}");
    let taller = lines(cx, 12);
    assert!(editing(&wb, cx));
    assert_eq!(taller, tall, "capped: more lines scroll inside the field");
}

const OLD: &str = "The old description";
const MESSAGE: &str = "please fix the login page";

fn with_message<'a>(cx: &'a mut TestAppContext, about: &str) -> App<'a> {
    let mut nodes = chat(NodeStatus::Done);
    nodes[0].content.description = Some(about.into()).filter(|t: &String| !t.is_empty());
    nodes.push(said(4, None, Role::User, "another chat"));
    nodes.push(said(5, Some(4), Role::Assistant, "ok"));
    let (wb, cx) = app(cx, nodes);
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input(MESSAGE);
    cx.simulate_keystrokes("escape");
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

fn press_e(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("shift-e");
    draw(cx);
}

fn shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    draw(cx);
    box_text(wb, cx)
}

fn turn(node_id: NodeId, prompt: &str) -> Call {
    Call::TurnSend {
        node_id,
        prompt: prompt.into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    }
}

#[gpui::test]
fn e_shows_the_description_and_then_the_unsent_message_is_back(cx: &mut TestAppContext) {
    for old in [OLD, ""] {
        let (wb, cx) = with_message(cx, old);
        press_e(cx);
        assert_eq!(shown(&wb, cx), old);
        cx.simulate_input(" and more");
        cx.simulate_keystrokes("escape");
        assert_eq!(shown(&wb, cx), MESSAGE, "after Esc");
        assert_eq!(sent(&wb, cx), vec![]);

        press_e(cx);
        assert_eq!(shown(&wb, cx), old, "Esc gave up what was typed");
        cx.simulate_input(" and more");
        cx.simulate_keystrokes("enter");
        let new = format!("{old} and more");
        assert_eq!(sent(&wb, cx), vec![update(new.trim())]);
        assert_eq!(shown(&wb, cx), MESSAGE, "after Enter");

        cx.simulate_keystrokes("enter enter");
        assert_eq!(sent(&wb, cx), vec![turn(2, MESSAGE)]);
        assert_eq!(shown(&wb, cx), "");
    }
}

#[gpui::test]
fn esc_leaves_no_description_in_an_empty_box(cx: &mut TestAppContext) {
    let (wb, cx) = open_about(cx);
    describe(&wb, cx, OLD);
    press_e(cx);
    assert_eq!(shown(&wb, cx), OLD);
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&wb, cx), "");
}

#[gpui::test]
fn a_file_of_the_unsent_message_waits_with_it(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    let file = |name: &str| AttachmentInput {
        kind: AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: "a file".into(),
        upload: None,
    };
    let files = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let files = &t.live_ref().unwrap().model.attachments;
            files.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
        })
    };
    let attach = |cx: &mut VisualTestContext, name: &str| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.model.attach(file(name)));
        });
    };
    attach(cx, "notes.txt");
    press_e(cx);
    assert_eq!(files(cx), Vec::<String>::new());
    attach(cx, "late.txt");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(files(cx), ["notes.txt", "late.txt"]);
    assert_eq!(shown(&wb, cx), MESSAGE);
}

#[gpui::test]
fn the_model_picked_for_the_unsent_message_outlives_the_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    let model = clerse_theme::components::PickAt::Model(1);
    super::composer::pick_model(&wb, cx, 1, model);
    let before = left(&wb, cx);
    assert_eq!(before.len(), 2, "the message and the pick: {before:?}");
    cx.simulate_keystrokes("escape");
    press_e(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    sent(&wb, cx);
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_response(&update(OLD), Ok(json!(m.nodes[0])));
    });
    assert_eq!(left(&wb, cx), before);
}

#[gpui::test]
fn a_message_that_comes_back_meanwhile_stays_out_of_the_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    wb.update(cx, |t, cx| t.return_to_box(1, "queued".into(), cx));
    assert_eq!(shown(&wb, cx), OLD);
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update(OLD)]);
    assert_eq!(shown(&wb, cx), format!("queued\n\n{MESSAGE}"));
}

#[gpui::test]
fn a_description_that_is_not_taken_stays_and_the_message_waits_on(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, "");
    press_e(cx);
    let long = "a".repeat(201);
    paste(cx, &long);
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![]);
    assert_eq!(shown(&wb, cx), long);
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&wb, cx), MESSAGE);
}

#[gpui::test]
fn another_chat_gets_its_own_text_and_not_the_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    cx.simulate_input(", half");
    select(&wb, cx, 5);
    assert_eq!(shown(&wb, cx), "");
    cx.simulate_input("for the other");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![turn(5, "for the other")]);
    select(&wb, cx, 2);
    assert_eq!(shown(&wb, cx), MESSAGE);
    cx.simulate_keystrokes("escape");
    press_e(cx);
    assert_eq!(shown(&wb, cx), format!("{OLD}, half"), "typed and not lost");
}

#[gpui::test]
fn a_click_beside_the_box_keeps_half_a_description_for_the_next_e(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    let leave = |cx: &mut VisualTestContext| {
        wb.update_in(cx, Workbench::leave_box);
    };
    press_e(cx);
    leave(cx);
    assert_eq!(shown(&wb, cx), MESSAGE);
    assert_eq!(left(&wb, cx).len(), 1, "an unchanged one is not kept");
    press_e(cx);
    cx.simulate_input(", half");
    leave(cx);
    assert_eq!(shown(&wb, cx), MESSAGE);
    let all = left(&wb, cx);
    press_e(cx);
    assert_eq!(shown(&wb, cx), format!("{OLD}, half"));
    cx.simulate_keystrokes("escape");
    press_e(cx);
    assert_eq!(shown(&wb, cx), OLD);

    let (wb, cx) = with_message(cx, OLD);
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("ctrl-a backspace escape");
    finds(&wb, cx, all);
    assert_eq!(shown(&wb, cx), format!("{OLD}, half"));
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&wb, cx), MESSAGE);
}

#[gpui::test]
fn the_next_app_has_the_description_and_the_message_behind_it(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    cx.simulate_input(", half");
    let all = left(&wb, cx);
    assert_eq!(all.len(), 2, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all);
    assert_eq!(shown(&wb, cx), format!("{OLD}, half"));
    assert_eq!(left(&wb, cx).len(), 2);
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update(&format!("{OLD}, half"))]);
    assert_eq!(shown(&wb, cx), MESSAGE);
}

#[gpui::test]
fn a_message_that_was_sent_after_all_leaves_from_behind_the_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    let all = left(&wb, cx);
    let mut nodes = chat(NodeStatus::Done);
    nodes[0].content.description = Some(OLD.into());
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, all);
    assert_eq!(shown(&wb, cx), MESSAGE);
    press_e(cx);
    let node = said(6, Some(2), Role::User, MESSAGE);
    turn_ends(&wb, cx, Event::NodeCreated { node });
    assert_eq!(shown(&wb, cx), OLD);
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&wb, cx), "");
}

#[gpui::test]
fn up_brings_no_message_into_the_description(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Streaming));
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter escape");
    press_e(cx);
    let queued = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.queue.paragraphs(1));
    assert_eq!(queued(cx), ["held"]);
    cx.simulate_keystrokes("up");
    assert_eq!(shown(&wb, cx), "");
    assert_eq!(queued(cx), ["held"]);
    cx.simulate_keystrokes("escape enter up");
    assert_eq!(shown(&wb, cx), "held", "Up is for messages again");
}

#[gpui::test]
fn another_workspace_does_not_see_the_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    cx.simulate_input(", half");
    open_workspace(&wb, cx, 2, &[]);
    assert_eq!(shown(&wb, cx), "");
    let armed = |t: &Workbench| t.live_ref().unwrap().model.desc_armed;
    assert_eq!(wb.read_with(cx, |t, _| armed(t)), None);
}

pub(super) const SIGN: &str = "description: Enter saves, Esc cancels";

fn line(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<String> {
    draw(cx);
    let status = wb.read_with(cx, |t, cx| t.windows[&win].read(cx).status.clone());
    status.map(|(words, _)| words)
}

fn sign_after_a_letter(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.simulate_input("x");
    assert_eq!(line(wb, cx, 1).as_deref(), Some(SIGN));
}

#[gpui::test]
fn full_screen_does_not_hide_that_the_box_holds_a_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    cx.simulate_input(", in");
    for full_screen in [true, false, true, false] {
        click_on(cx, "win-max-frame-1");
        assert_eq!(line(&wb, cx, 1).as_deref(), Some(SIGN));
        let expanded = wb.read_with(cx, |t, _| t.expanded_win());
        assert_eq!(expanded, full_screen.then_some(1));
    }
    cx.simulate_input(" and out");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![update(&format!("{OLD}, in and out"))]);
    assert_eq!(line(&wb, cx, 1), None);
    assert_eq!(shown(&wb, cx), MESSAGE);
}

#[gpui::test]
fn the_end_of_a_turn_does_not_hide_that_the_box_holds_a_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    turn_ends(&wb, cx, super::held::done_at(2));
    assert_eq!(line(&wb, cx, 1).as_deref(), Some(SIGN));
    cx.simulate_keystrokes("escape");
    assert_eq!(line(&wb, cx, 1), None);
}

#[gpui::test]
fn the_line_of_another_chat_does_not_hide_that_the_box_holds_a_description(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    for status in [NodeStatus::Streaming, NodeStatus::Done] {
        let aside = json!({
            "id": 9, "project_id": 1, "node_id": 5, "question": "why",
            "status": status, "content": {"text": "because"}, "created_at": 0,
        });
        let aside = serde_json::from_value(aside).unwrap();
        turn_ends(&wb, cx, Event::AsideUpdated { aside });
    }
    assert_eq!(line(&wb, cx, 1).as_deref(), Some(SIGN));
    sign_after_a_letter(&wb, cx);
    cx.simulate_keystrokes("escape");
    select(&wb, cx, 5);
    assert_eq!(line(&wb, cx, 4).as_deref(), Some("btw: because"));
}

#[gpui::test]
fn typing_on_shows_again_that_the_box_holds_a_description(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    wb.update(cx, |t, cx| t.copy_message(1, 0, cx));
    assert_eq!(line(&wb, cx, 1).as_deref(), Some("message copied"));
    sign_after_a_letter(&wb, cx);

    click_on(cx, "win-max-frame-1");
    wb.update(cx, |t, cx| {
        assert!(t.fold_refused(Some(1)));
        cx.notify();
    });
    let refused = "an expanded window does not fold: put it back first";
    assert_eq!(line(&wb, cx, 1).as_deref(), Some(refused));
    sign_after_a_letter(&wb, cx);

    paste(cx, &"a".repeat(201));
    cx.simulate_keystrokes("enter");
    let too_long = "a description has at most 200 characters";
    assert_eq!(line(&wb, cx, 1).as_deref(), Some(too_long));
    cx.simulate_keystrokes("backspace");
    assert_eq!(line(&wb, cx, 1).as_deref(), Some(SIGN));
}

#[gpui::test]
fn typing_a_description_ends_no_error_and_no_lost_connection(cx: &mut TestAppContext) {
    let (wb, cx) = with_message(cx, OLD);
    press_e(cx);
    let mut stays = |change: fn(&mut Model), words: &str| {
        wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| change(&mut l.model)));
        assert_eq!(line(&wb, cx, 1).as_deref(), Some(words));
        cx.simulate_input("x");
        assert_eq!(line(&wb, cx, 1).as_deref(), Some(words));
    };
    stays(|m| m.set_error("no quota".into()), "no quota");
    let lost = "daemon disconnected (gone); reconnecting…";
    stays(|m| m.on_disconnected("gone"), lost);
}
