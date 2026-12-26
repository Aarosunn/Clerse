use super::figures::{made, open_with, pull_out, source};
use super::*;
use crate::fixtures::figures::TREE;
use crate::viewer::view_win;
use clerse_protocol::{Aside, NodeStatus, ViewItem};

const PILL: &str = "figure-btw";
const ASKED: &str = "insert 7 instead";

fn seven() -> String {
    TREE.replace("Insert 5", "Insert 7").replace("5*", "7*")
}

fn goes_out(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| !matches!(c, Call::CanvasSet { .. }));
    calls
}

fn with_card(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    wb.update(cx, |t, _| {
        (t.glide, t.camera_auto) = (None, false);
        t.camera.pan.x -= 700.;
    });
    goes_out(&wb, cx);
    (wb, cx)
}

fn ask(wb: &Entity<Workbench>, cx: &mut VisualTestContext, words: &str) -> Vec<Call> {
    open_btw(wb, cx);
    cx.simulate_input(words);
    cx.simulate_keystrokes("enter");
    goes_out(wb, cx)
}

fn pill(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    let card = rect_of(wb, cx, view_win(9));
    let at = wb.read_with(cx, |t, _| {
        let (pan, zoom) = (t.camera.pan, t.camera.zoom);
        let of = |v: f32, by: f32| v * zoom + by;
        (of(card.x + 60., pan.x), of(card.y + 90., pan.y))
    });
    cx.simulate_mouse_move(point(px(at.0), px(at.1)), None, Modifiers::default());
    draw(cx);
    cx.debug_bounds(PILL).is_some()
}

fn open_btw(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    assert!(pill(wb, cx), "the button on the card");
    click_on(cx, PILL);
    settle(cx);
}

fn settle(cx: &mut VisualTestContext) {
    advance_chats(cx, 0.5);
}

fn answer(id: i64, status: NodeStatus, text: &str) -> Aside {
    Aside {
        id,
        project_id: 1,
        node_id: Some(4),
        question: ASKED.into(),
        status,
        content: clerse_protocol::NodeContent {
            text: text.into(),
            ..Default::default()
        },
        created_at: 0,
        account_id: 1,
        branch_node_id: None,
        view_id: Some(9),
    }
}

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, aside: Aside) -> Vec<Call> {
    let ev = Event::AsideUpdated { aside };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    draw(cx);
    goes_out(wb, cx)
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Call {
    let calls = ask(wb, cx, ASKED);
    let [call @ Call::AsideAsk { .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    let waits = answer(5, NodeStatus::Streaming, "");
    model(wb, cx, |m| m.on_response(call, Ok(json!(waits))));
    call.clone()
}

fn model<T>(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut crate::state::Model) -> T,
) -> T {
    let out = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        f(&mut l.model)
    });
    draw(cx);
    out
}

fn item(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> ViewItem {
    model(wb, cx, |m| m.figure(9).unwrap().item.clone())
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    model(wb, cx, |m| m.status.clone())
}

fn stored(wb: &Entity<Workbench>, cx: &mut VisualTestContext, calls: &[Call]) -> ViewItem {
    let [
        Call::ViewUpdate {
            view_id: 9,
            item: Some(item),
            ..
        },
    ] = calls
    else {
        panic!("{calls:?}")
    };
    let view = a_view(9, item.clone());
    model(wb, cx, |m| m.apply(Event::ViewUpdated { view }));
    item.clone()
}

fn changed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> ViewItem {
    asked(wb, cx);
    let calls = says(wb, cx, answer(5, NodeStatus::Done, &seven()));
    stored(wb, cx, &calls)
}

fn files(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    let all = model(wb, cx, |m| m.attachments.clone());
    all.into_iter().map(|a| (a.name, a.data)).collect()
}

#[gpui::test]
fn a_change_asked_on_a_card_changes_the_card_and_nothing_else(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let old = item(&wb, cx);
    let call = asked(&wb, cx);
    let expected = Call::AsideAsk {
        node_id: 4,
        prompt: ASKED.into(),
        view_id: Some(9),
    };
    assert_eq!(call, expected);
    let half = &seven()[..200];
    assert_eq!(says(&wb, cx, answer(5, NodeStatus::Streaming, half)), []);
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    let new = stored(&wb, cx, &calls);
    let expected = ViewItem {
        title: "Insert 7".into(),
        text: new.text.clone(),
        versions: vec![old.text.clone().unwrap()],
        ..old.clone()
    };
    assert_eq!(new, expected);
    assert_eq!(new.text.as_deref().map(str::trim), Some(source(&seven())));
    assert_eq!(status(&wb, cx), "the figure changed: u undoes it");
    assert_eq!(says(&wb, cx, answer(5, NodeStatus::Done, &seven())), []);
    assert_eq!((box_text(&wb, cx), files(&wb, cx)), (String::new(), vec![]));

    let undo = model(&wb, cx, crate::state::Model::undo);
    assert_eq!(stored(&wb, cx, &undo), old);
    let redo = model(&wb, cx, crate::state::Model::redo);
    assert_eq!(stored(&wb, cx, &redo), new);
}

#[gpui::test]
fn an_answer_that_is_no_change_leaves_the_figure_as_it_is(cx: &mut TestAppContext) {
    let broken = "Here.\n\n```ui\nroot = Canvas([circle)\n```";
    let same = format!("The same.\n\n```ui\n{}\n```", source(TREE));
    for (status_, text, says_) in [
        (NodeStatus::Done, "It is balanced.", "btw: It is balanced."),
        (
            NodeStatus::Done,
            broken,
            "the change cannot be drawn: the figure stays as it was",
        ),
        (NodeStatus::Done, &same, "the answer is the same figure"),
        (NodeStatus::Error, "", ""),
    ] {
        let (wb, cx) = with_card(cx);
        let old = item(&wb, cx);
        asked(&wb, cx);
        let mut a = answer(5, status_, text);
        if status_ == NodeStatus::Error {
            a.content.text = seven();
            a.content.error = Some("cut off".into());
        }
        assert_eq!(says(&wb, cx, a), [], "{text}");
        assert_eq!(item(&wb, cx), old);
        if status_ == NodeStatus::Done {
            assert_eq!(status(&wb, cx), says_);
        }
    }
}

#[gpui::test]
fn only_the_app_that_asked_changes_the_figure(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    says(&wb, cx, answer(5, NodeStatus::Streaming, ""));
    assert_eq!(says(&wb, cx, answer(5, NodeStatus::Done, &seven())), []);
}

#[gpui::test]
fn a_change_waits_for_a_card_that_is_not_listed_yet(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    let views = model(&wb, cx, |m| {
        m.listed.clear();
        std::mem::take(&mut m.views)
    });
    assert_eq!(says(&wb, cx, answer(5, NodeStatus::Done, &seven())), []);
    let list = Call::ViewList { project_id: 1 };
    model(&wb, cx, |m| m.on_response(&list, Ok(json!(views))));
    let calls = goes_out(&wb, cx);
    assert_eq!(stored(&wb, cx, &calls).title, "Insert 7");
}

#[gpui::test]
fn a_deleted_card_is_not_brought_back_by_its_answer(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    let list = Call::ViewList { project_id: 1 };
    model(&wb, cx, |m| m.on_response(&list, Ok(json!([]))));
    assert_eq!(says(&wb, cx, answer(5, NodeStatus::Done, &seven())), []);
    assert!(model(&wb, cx, |m| m.figure_asks.is_empty()));
}

#[gpui::test]
fn a_figure_takes_one_question_at_a_time(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    assert_eq!(ask(&wb, cx, "and blue"), []);
    let text = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(text, Some((view_win(9), "and blue".into())));
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, "No."));
    assert_eq!(calls, []);
    cx.simulate_keystrokes("enter");
    let calls = goes_out(&wb, cx);
    assert!(matches!(&calls[..], [Call::AsideAsk { prompt, .. }] if prompt == "and blue"));
}

#[gpui::test]
fn a_refused_question_waits_on_its_card(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let calls = ask(&wb, cx, ASKED);
    wb.update_in(cx, Workbench::close_btw);
    let busy = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Busy, "3 run");
    model(&wb, cx, |m| m.on_response(&calls[0], Err(busy)));
    assert_eq!(box_text(&wb, cx), "", "not in the chat's message");
    open_btw(&wb, cx);
    let text = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(text, Some((view_win(9), ASKED.into())));
}

#[gpui::test]
fn a_changed_figure_goes_into_the_message_only_by_its_button(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    open_btw(&wb, cx);
    assert!(cx.debug_bounds("figure-to-message").is_none());
    let new = changed(&wb, cx);
    assert_eq!(files(&wb, cx), []);
    let block = |i: &ViewItem| format!("```ui\n{}\n```", i.text.as_deref().unwrap().trim());
    click_on(cx, "figure-to-message");
    assert_eq!(files(&wb, cx), [("Insert 7".into(), block(&new))]);
    assert_eq!(goes_out(&wb, cx), []);

    let newer = ViewItem {
        text: new.text.as_deref().map(|t| t.replace("\"14\"", "\"15\"")),
        ..new
    };
    let view = a_view(9, newer.clone());
    model(&wb, cx, |m| m.apply(Event::ViewUpdated { view }));
    open_btw(&wb, cx);
    click_on(cx, "figure-to-message");
    assert_eq!(files(&wb, cx), [("Insert 7".into(), block(&newer))]);
}

#[gpui::test]
fn the_figure_before_comes_back_without_the_undo_of_this_run(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let old = item(&wb, cx);
    changed(&wb, cx);
    model(&wb, cx, |m| m.undo = Default::default());
    click_on(cx, "figure-before");
    let calls = goes_out(&wb, cx);
    assert_eq!(stored(&wb, cx, &calls), old);
}

#[gpui::test]
fn the_btw_is_not_offered_where_nobody_can_answer(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let there = |cx: &mut VisualTestContext| pill(&wb, cx);
    assert!(there(cx));
    model(&wb, cx, |m| m.figures = Some(false));
    assert!(!there(cx), "switched off");
    model(&wb, cx, |m| m.figures = Some(true));
    assert!(there(cx));
    model(&wb, cx, |m| m.accounts[0].capabilities.asides = false);
    assert!(!there(cx), "an agent without side questions");
}

#[gpui::test]
fn a_card_lists_its_own_questions(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let of_the_chat = Aside {
        view_id: None,
        question: "of the chat".into(),
        ..answer(6, NodeStatus::Done, "yes")
    };
    says(&wb, cx, of_the_chat);
    says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    let rows = wb.read_with(cx, |t, _| t.history_of(view_win(9)).0);
    let rows: Vec<_> = rows.iter().map(|r| &*r.question).collect();
    assert_eq!(rows, [ASKED]);
}
