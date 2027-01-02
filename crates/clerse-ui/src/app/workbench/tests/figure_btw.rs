use super::figures::{made, open_with, pull_out, source};
use super::tips::hover_shows;
use super::unsent::{app, finds, left, opens, opens_with};
use super::*;
use crate::fixtures::figures::{SEARCH, TREE};
use crate::state::BtwMode;
use crate::state::unsent::{Unsent, What};
use crate::viewer::view_win;
use clerse_protocol::{Aside, NodeStatus, ViewItem};

const PILL: &str = "figure-btw";
pub(super) const ASKED: &str = "insert 7 instead";

pub(super) fn seven() -> String {
    TREE.replace("Insert 5", "Insert 7").replace("5*", "7*")
}

pub(super) fn with_card(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    with_card_of(TREE, cx)
}

fn with_card_of<'a>(
    reply: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_with(reply, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    wb.update(cx, |t, _| {
        (t.glide, t.camera_auto) = (None, false);
        t.camera.pan.x -= 700.;
    });
    goes_out(&wb, cx);
    (wb, cx)
}

pub(super) fn ask(wb: &Entity<Workbench>, cx: &mut VisualTestContext, words: &str) -> Vec<Call> {
    open_btw(wb, cx);
    cx.simulate_input(words);
    cx.simulate_keystrokes("enter");
    goes_out(wb, cx)
}

fn on_canvas(wb: &Entity<Workbench>, cx: &mut VisualTestContext, x: f32, y: f32) -> Point<Pixels> {
    wb.read_with(cx, |t, _| {
        let (pan, zoom) = (t.camera.pan, t.camera.zoom);
        point(px(x * zoom + pan.x), px(y * zoom + pan.y))
    })
}

fn pill(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    let card = rect_of(wb, cx, view_win(9));
    let at = on_canvas(wb, cx, card.x + 60., card.y + 90.);
    cx.simulate_mouse_move(at, None, Modifiers::default());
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

pub(super) fn answer(id: i64, status: NodeStatus, text: &str) -> Aside {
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

pub(super) fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, aside: Aside) -> Vec<Call> {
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

pub(super) fn model<T>(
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
    model(wb, cx, |m| {
        let view = clerse_protocol::View {
            item: item.clone(),
            ..m.figure(9).unwrap().clone()
        };
        m.apply(Event::ViewUpdated { view: view.clone() });
        m.on_response(&calls[0], Ok(json!(view)));
    });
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
        formula: None,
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
        versions: new.versions.iter().chain(&new.text).cloned().collect(),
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
fn undo_change_takes_the_line_about_the_change_away(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    open_btw(&wb, cx);
    changed(&wb, cx);
    assert_eq!(status(&wb, cx), "the figure changed: u undoes it");
    click_on(cx, "figure-before");
    let calls = goes_out(&wb, cx);
    stored(&wb, cx, &calls);
    assert_eq!(status(&wb, cx), "");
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

fn block(figure: &str) -> String {
    format!("```ui\n{figure}\n```")
}

#[gpui::test]
fn the_new_figure_is_found_among_other_blocks(cx: &mut TestAppContext) {
    let (old, new) = (block(source(TREE)), block(source(&seven())));
    let broken = block("root = Canvas([circle)");
    let in_a_list = format!("- like this:\n\n  {}", new.replace('\n', "\n  "));
    for text in [
        format!("{broken}\n\nRather:\n\n{new}"),
        format!("It was:\n\n{old}\n\nNow:\n\n{new}"),
        format!("{new}\n\nIt was:\n\n{old}"),
        in_a_list,
    ] {
        let (wb, cx) = with_card(cx);
        asked(&wb, cx);
        let calls = says(&wb, cx, answer(5, NodeStatus::Done, &text));
        assert_eq!(calls.len(), 1, "{text}");
        assert_eq!(stored(&wb, cx, &calls).title, "Insert 7");
    }
}

#[gpui::test]
fn an_open_panel_sends_nothing_once_figures_are_switched_off(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    open_btw(&wb, cx);
    model(&wb, cx, |m| m.figures = Some(false));
    cx.simulate_input(ASKED);
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), []);
    let text = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(text, Some((view_win(9), ASKED.into())));
}

#[gpui::test]
fn a_second_question_waits_while_the_first_is_on_its_way(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let first = ask(&wb, cx, ASKED);
    model(&wb, cx, |m| m.batch_tokens(&first));
    wb.update_in(cx, Workbench::close_btw);
    assert_eq!(ask(&wb, cx, "and blue"), []);
    let busy = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Busy, "2 run");
    model(&wb, cx, |m| m.on_response(&first[0], Err(busy)));
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx).len(), 1);
}

#[gpui::test]
fn figures_of_one_name_go_into_the_message_side_by_side(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, _| i.fill("why \\(n^2\\)?".into()));
    });
    let new = changed(&wb, cx);
    let other = clerse_protocol::AttachmentInput {
        kind: clerse_protocol::AttachmentKind::Note,
        name: new.title,
        media_type: None,
        data: block("root = Stat(\"Insert 7\", 1)"),
        upload: None,
    };
    model(&wb, cx, |m| m.attach(other));
    click_on(cx, "figure-to-message");
    assert_eq!(files(&wb, cx).len(), 2);
    assert_eq!(box_text(&wb, cx), "why \\(n^2\\)?");
}

fn restarted<'a>(
    a: &Aside,
    view: &clerse_protocol::View,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let nodes = vec![
        said(3, None, Role::User, "draw it"),
        said(4, Some(3), Role::Assistant, TREE),
    ];
    let (wb, cx) = app(cx, nodes);
    let (asides, views) = (
        Call::AsideList { project_id: 1 },
        Call::ViewList { project_id: 1 },
    );
    model(&wb, cx, |m| m.on_response(&asides, Ok(json!([a]))));
    model(&wb, cx, |m| m.on_response(&views, Ok(json!([view]))));
    (wb, cx)
}

fn card_since(updated_at: i64) -> clerse_protocol::View {
    let item = ViewItem {
        kind: clerse_protocol::ViewKind::Figure,
        title: "Insert 5".into(),
        node_id: Some(4),
        tool_use_id: None,
        path: None,
        text: Some(source(TREE).into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    clerse_protocol::View {
        updated_at,
        node_id: Some(4),
        ..a_view(9, item)
    }
}

#[gpui::test]
fn an_answer_that_came_around_a_restart_of_the_app_still_changes_the_card(cx: &mut TestAppContext) {
    let mut done = answer(5, NodeStatus::Done, &seven());
    done.content.finished_at = Some(20);
    {
        let (wb, cx) = restarted(&answer(5, NodeStatus::Streaming, ""), &card_since(10), cx);
        assert_eq!(goes_out(&wb, cx), []);
        let calls = says(&wb, cx, done.clone());
        assert_eq!(stored(&wb, cx, &calls).title, "Insert 7");
    }
    {
        let (wb, cx) = restarted(&done, &card_since(10), cx);
        let calls = goes_out(&wb, cx);
        assert_eq!(stored(&wb, cx, &calls).title, "Insert 7");
        let again = Call::AsideList { project_id: 1 };
        model(&wb, cx, |m| m.on_response(&again, Ok(json!([done]))));
        assert_eq!(goes_out(&wb, cx), [], "once");
    }
    let (wb, cx) = restarted(&done, &card_since(20), cx);
    assert_eq!(goes_out(&wb, cx), [], "changed or undone since");
}

#[gpui::test]
fn a_question_typed_on_a_card_comes_back_on_it_after_a_restart(cx: &mut TestAppContext) {
    let (wb, cx_) = with_card(cx);
    open_btw(&wb, cx_);
    cx_.simulate_input(ASKED);
    let all = left(&wb, cx_);
    let none = answer(5, NodeStatus::Error, "");
    let (wb, cx) = restarted(&none, &card_since(10), cx);
    finds(&wb, cx, all);
    let text = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(text, Some((view_win(9), ASKED.into())));
}

#[gpui::test]
fn the_panel_says_what_an_answer_did(cx: &mut TestAppContext) {
    for (text, selector, pin) in [
        (seven(), "figure-changed", false),
        (block(source(TREE)), "figure-same", false),
        (block("root = Canvas([circle)"), "figure-not-drawn", false),
        ("It is balanced.".into(), "btw-pin", true),
    ] {
        let (wb, cx) = with_card(cx);
        asked(&wb, cx);
        let calls = says(&wb, cx, answer(5, NodeStatus::Done, &text));
        if !calls.is_empty() {
            stored(&wb, cx, &calls);
        }
        settle(cx);
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        assert_eq!(cx.debug_bounds("btw-pin").is_some(), pin, "{text}");
        if selector == "figure-changed" {
            let undo = model(&wb, cx, crate::state::Model::undo);
            stored(&wb, cx, &undo);
            settle(cx);
            assert!(cx.debug_bounds("figure-as-before").is_some());
        }
    }
}

#[gpui::test]
fn an_answer_in_words_on_a_changed_figure_can_be_pinned(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    changed(&wb, cx);
    let call = ask(&wb, cx, "why 7?");
    let waits = Aside {
        question: "why 7?".into(),
        ..answer(6, NodeStatus::Streaming, "")
    };
    model(&wb, cx, |m| m.on_response(&call[0], Ok(json!(waits))));
    let words = Aside {
        question: "why 7?".into(),
        ..answer(6, NodeStatus::Done, "You asked for it.")
    };
    assert_eq!(says(&wb, cx, words), []);
    settle(cx);
    assert!(cx.debug_bounds("btw-pin").is_some());
    let buttons: Vec<String> = cx.pressables().into_iter().map(|b| b.0).collect();
    assert!(!buttons.iter().any(|b| b == "figure-before"), "{buttons:?}");
}

#[gpui::test]
fn undo_goes_back_change_by_change_also_while_the_next_question_runs(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let first = item(&wb, cx);
    let second = changed(&wb, cx);
    let waits = answer(6, NodeStatus::Streaming, "");
    let call = ask(&wb, cx, ASKED);
    model(&wb, cx, |m| m.on_response(&call[0], Ok(json!(waits))));
    let undo = model(&wb, cx, crate::state::Model::undo);
    assert_eq!(stored(&wb, cx, &undo), first);
    let nine = seven().replace('7', "9");
    let calls = says(&wb, cx, answer(6, NodeStatus::Done, &nine));
    let third = stored(&wb, cx, &calls);
    assert_eq!(third.versions, [first.text.clone().unwrap()]);
    let undo = model(&wb, cx, crate::state::Model::undo);
    assert_eq!(stored(&wb, cx, &undo), first);
    assert_ne!(second.text, third.text);

    let redo = model(&wb, cx, crate::state::Model::redo);
    assert_eq!(stored(&wb, cx, &redo), third);
    click_on(cx, "figure-before");
    let calls = goes_out(&wb, cx);
    assert_eq!(stored(&wb, cx, &calls), first);
    let undo = model(&wb, cx, crate::state::Model::undo);
    assert_eq!(
        stored(&wb, cx, &undo),
        third,
        "Undo change is a step as well"
    );
}

#[gpui::test]
fn two_cards_asked_at_once_get_their_own_answers(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let first = asked(&wb, cx);
    let other = clerse_protocol::View {
        node_id: Some(4),
        ..a_view(10, item(&wb, cx))
    };
    view_answer(&wb, cx, other);
    wb.update_in(cx, |t, w, cx| t.open_btw_on(view_win(10), w, cx));
    cx.simulate_input(ASKED);
    cx.simulate_keystrokes("enter");
    let calls = goes_out(&wb, cx);
    let [
        second @ Call::AsideAsk {
            view_id: Some(10), ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?} after {first:?}")
    };
    let of_the_other = |status, text: &str| Aside {
        view_id: Some(10),
        ..answer(6, status, text)
    };
    let waits = of_the_other(NodeStatus::Streaming, "");
    model(&wb, cx, |m| m.on_response(second, Ok(json!(waits))));
    assert_eq!(says(&wb, cx, of_the_other(NodeStatus::Done, "No.")), []);
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    assert_eq!(stored(&wb, cx, &calls).title, "Insert 7");
    let kept = model(&wb, cx, |m| m.figure(10).unwrap().item.title.clone());
    assert_eq!(kept, "Insert 5");
}

#[gpui::test]
fn a_card_that_was_put_away_meanwhile_is_changed_and_stays_away(cx: &mut TestAppContext) {
    use clerse_protocol::ViewState;
    for state in [ViewState::Minimised, ViewState::Closed] {
        let (wb, cx) = with_card(cx);
        asked(&wb, cx);
        let away = clerse_protocol::View {
            state,
            node_id: Some(4),
            ..a_view(9, item(&wb, cx))
        };
        view_answer(&wb, cx, away);
        goes_out(&wb, cx);
        let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
        assert!(
            matches!(&calls[..], [Call::ViewUpdate { state: None, item: Some(i), .. }] if i.title == "Insert 7"),
            "{calls:?}"
        );
    }
}

#[gpui::test]
fn a_card_whose_reply_is_gone_offers_no_btw(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    model(&wb, cx, |m| {
        m.apply(Event::AsideDeleted { aside_id: 5 });
        m.apply(Event::NodeDeleted { node_id: 3 });
    });
    let card = item(&wb, cx);
    let of_the_reply = clerse_protocol::View {
        node_id: Some(4),
        ..a_view(9, card)
    };
    view_answer(&wb, cx, of_the_reply);
    assert!(!pill(&wb, cx));
}

#[gpui::test]
fn a_card_that_is_dragged_changes_under_the_pointer(cx: &mut TestAppContext) {
    let drag = |changes: bool, cx: &mut TestAppContext| {
        let (wb, cx) = with_card(cx);
        asked(&wb, cx);
        wb.update_in(cx, Workbench::close_btw);
        settle(cx);
        let card = rect_of(&wb, cx, view_win(9));
        let head = on_canvas(&wb, cx, card.x + 90., card.y + 16.);
        let to = |by: f32| head + point(px(by), px(by));
        let m = Modifiers::default();
        cx.simulate_mouse_move(head, None, m);
        cx.simulate_mouse_down(head, MouseButton::Left, m);
        cx.simulate_mouse_move(to(40.), Some(MouseButton::Left), m);
        if changes {
            let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
            assert_eq!(stored(&wb, cx, &calls).title, "Insert 7");
        }
        cx.simulate_mouse_move(to(80.), Some(MouseButton::Left), m);
        cx.simulate_mouse_up(to(80.), MouseButton::Left, m);
        settle(cx);
        (card, rect_of(&wb, cx, view_win(9)))
    };
    let (still, moving) = (drag(false, cx), drag(true, cx));
    assert_eq!(still, moving);
    assert_ne!(still.0, still.1);
}

fn conflict() -> clerse_protocol::RpcError {
    clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Conflict, "another window")
}

fn lists(wb: &Entity<Workbench>, cx: &mut VisualTestContext, views: &[clerse_protocol::View]) {
    let list = Call::ViewList { project_id: 1 };
    model(wb, cx, |m| m.on_response(&list, Ok(json!(views))));
    settle(cx);
}

fn offers(cx: &mut VisualTestContext, button: &str) -> bool {
    settle(cx);
    cx.pressables().iter().any(|b| b.0 == button)
}

fn in_another_window(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    number: &str,
) -> clerse_protocol::View {
    let was = model(wb, cx, |m| m.figure(9).unwrap().clone());
    let text = was.item.text.clone().unwrap();
    let mut versions = was.item.versions.clone();
    versions.push(text.clone());
    let item = ViewItem {
        text: Some(text.replace("\"14\"", &format!("\"{number}\""))),
        versions,
        ..was.item.clone()
    };
    let view = clerse_protocol::View { item, ..was };
    view_answer(wb, cx, view.clone());
    view
}

fn questions(all: &[Unsent]) -> Vec<(i64, i64, &str)> {
    all.iter()
        .filter_map(|u| match &u.what {
            What::Question { text, view, .. } => Some((u.project?.id, (*view)?.id, &**text)),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn a_question_typed_on_a_card_waits_for_its_workspace(cx: &mut TestAppContext) {
    let all = {
        let (wb, cx) = with_card(cx);
        open_btw(&wb, cx);
        cx.simulate_input(ASKED);
        opens(&wb, cx, 2);
        let all = left(&wb, cx);
        assert_eq!(questions(&all), [(1, 9, ASKED)]);
        assert_eq!(questions(&left(&wb, cx)), [(1, 9, ASKED)], "every time");
        all
    };
    let none = answer(5, NodeStatus::Error, "");
    let (wb, cx) = restarted(&none, &card_since(10), cx);
    finds(&wb, cx, all);
    open_btw(&wb, cx);
    let text = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(text, Some((view_win(9), ASKED.into())));
}

#[gpui::test]
fn a_question_refused_while_another_workspace_is_open_is_kept(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let calls = ask(&wb, cx, ASKED);
    model(&wb, cx, |m| m.batch_tokens(&calls));
    opens(&wb, cx, 2);
    let busy = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Busy, "3 run");
    model(&wb, cx, |m| m.on_response(&calls[0], Err(busy)));
    assert_eq!(questions(&left(&wb, cx)), [(1, 9, ASKED)]);
}

#[gpui::test]
fn a_question_that_comes_back_leaves_what_is_typed_meanwhile(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let calls = ask(&wb, cx, ASKED);
    wb.update_in(cx, Workbench::close_btw);
    open_btw(&wb, cx);
    cx.simulate_input("and blue");
    let busy = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Busy, "3 run");
    model(&wb, cx, |m| m.on_response(&calls[0], Err(busy)));
    let both = Some((view_win(9), format!("{ASKED}\n\nand blue")));
    assert_eq!(wb.read_with(cx, |t, cx| t.btw.typed(cx)), both);
    wb.update_in(cx, Workbench::close_btw);
    open_btw(&wb, cx);
    assert_eq!(wb.read_with(cx, |t, cx| t.btw.typed(cx)), both);
}

#[gpui::test]
fn a_question_of_the_last_run_does_not_replace_what_is_typed(cx: &mut TestAppContext) {
    let all = {
        let (wb, cx) = with_card(cx);
        open_btw(&wb, cx);
        cx.simulate_input(ASKED);
        left(&wb, cx)
    };
    let none = answer(5, NodeStatus::Error, "");
    let (wb, cx) = restarted(&none, &card_since(10), cx);
    open_btw(&wb, cx);
    cx.simulate_input("and blue");
    finds(&wb, cx, all);
    wb.update_in(cx, Workbench::close_btw);
    open_btw(&wb, cx);
    let text = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(text, Some((view_win(9), format!("{ASKED}\n\nand blue"))));
}

#[gpui::test]
fn an_answer_goes_on_top_of_what_another_window_changed(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    let theirs = in_another_window(&wb, cx, "15");
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    let next = model(&wb, cx, |m| m.on_response(&calls[0], Err(conflict())));
    assert_eq!(next, [Call::ViewList { project_id: 1 }]);
    assert_eq!(goes_out(&wb, cx), [], "not before the list was read");
    assert!(!offers(cx, "figure-before"), "it would take back theirs");

    lists(&wb, cx, std::slice::from_ref(&theirs));
    let calls = goes_out(&wb, cx);
    let new = stored(&wb, cx, &calls);
    assert_eq!(new.title, "Insert 7");
    assert_eq!(new.versions.last(), theirs.item.text.as_ref());
    assert!(offers(cx, "figure-before"));
    let undo = model(&wb, cx, crate::state::Model::undo);
    assert_eq!(stored(&wb, cx, &undo), theirs.item);
}

#[gpui::test]
fn a_walkthrough_keeps_its_frame_when_a_refused_change_is_made_again(cx: &mut TestAppContext) {
    const SIDES: [&str; 2] = ["back-0-6-0--0", "on-0-6-0--0"];
    let leads = |cx: &mut VisualTestContext| SIDES.map(|s| cx.debug_bounds(s).is_some());
    let (wb, cx) = with_card_of(SEARCH, cx);
    settle(cx);
    assert_eq!(leads(cx), [false, true], "the first of three");
    for _ in 0..2 {
        click_on(cx, SIDES[1]);
        settle(cx);
    }
    let last = [true, false];
    assert_eq!(leads(cx), last);
    asked(&wb, cx);
    let mine = SEARCH.replace("\"72\"]", "\"91\"]");
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &mine));
    model(&wb, cx, |m| m.on_response(&calls[0], Err(conflict())));
    assert_eq!(leads(cx), last, "refused");

    let mut theirs = model(&wb, cx, |m| m.figure(9).unwrap().clone());
    theirs.item.text = Some(source(&SEARCH.replace("\"72\"]", "\"80\"]")).into());
    lists(&wb, cx, &[theirs]);
    assert_eq!(leads(cx), last, "changed in another window");
    let calls = goes_out(&wb, cx);
    let new = stored(&wb, cx, &calls);
    settle(cx);
    assert_eq!(new.text.as_deref().map(str::trim), Some(source(&mine)));
    assert_eq!(leads(cx), last, "made again");
    let undo = model(&wb, cx, crate::state::Model::undo);
    stored(&wb, cx, &undo);
    settle(cx);
    assert_eq!(leads(cx), last, "undone");
}

#[gpui::test]
fn a_change_that_is_refused_again_and_again_is_given_up(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    let mut calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    let mut tries = 0;
    let mut theirs = item(&wb, cx);
    while let [call] = &calls[..] {
        tries += 1;
        assert!(tries < 10, "it does not end");
        model(&wb, cx, |m| m.on_response(call, Err(conflict())));
        let view = in_another_window(&wb, cx, &format!("{}", 20 + tries));
        theirs = view.item.clone();
        lists(&wb, cx, &[view]);
        calls = goes_out(&wb, cx);
    }
    assert_eq!((tries, &calls[..]), (3, &[][..]));
    assert_eq!(item(&wb, cx), theirs);
    assert!(model(&wb, cx, |m| m.figure_asks.is_empty()));
    assert!(offers(cx, "btw-pin"), "the answer is paid for");
    assert!(!offers(cx, "figure-before"));
    assert!(cx.debug_bounds("figure-not-saved").is_some());
}

#[gpui::test]
fn a_refused_change_of_a_card_that_is_gone_is_forgotten(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    asked(&wb, cx);
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    model(&wb, cx, |m| m.on_response(&calls[0], Err(conflict())));
    lists(&wb, cx, &[]);
    assert_eq!(goes_out(&wb, cx), []);
    assert!(model(&wb, cx, |m| m.figure_asks.is_empty()));
}

#[gpui::test]
fn a_change_lost_with_the_connection_is_made_when_the_card_is_read(cx: &mut TestAppContext) {
    for arrived in [false, true] {
        let (wb, cx) = with_card(cx);
        let old = model(&wb, cx, |m| m.figure(9).unwrap().clone());
        asked(&wb, cx);
        let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
        let Call::ViewUpdate {
            item: Some(new), ..
        } = calls[0].clone()
        else {
            panic!("{calls:?}")
        };
        model(&wb, cx, |m| m.on_lost(77, &calls[0]));
        assert_eq!(goes_out(&wb, cx), []);
        let item = if arrived {
            new.clone()
        } else {
            old.item.clone()
        };
        lists(
            &wb,
            cx,
            &[clerse_protocol::View {
                item,
                ..old.clone()
            }],
        );
        let calls = goes_out(&wb, cx);
        if arrived {
            assert_eq!(calls, []);
        } else {
            assert_eq!(stored(&wb, cx, &calls), new);
        }
        assert!(offers(cx, "figure-before"));
        let said = status(&wb, cx);
        assert!(!said.contains("connection lost"), "{said}");
        let undo = model(&wb, cx, crate::state::Model::undo);
        assert_eq!(stored(&wb, cx, &undo), old.item);
        let next = model(&wb, cx, crate::state::Model::undo);
        assert!(
            !matches!(&next[..], [Call::ViewUpdate { item: Some(_), .. }]),
            "one step"
        );
    }
}

#[gpui::test]
fn a_change_undone_on_its_way_is_not_made_again(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let old = model(&wb, cx, |m| m.figure(9).unwrap().clone());
    asked(&wb, cx);
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &seven()));
    let undo = model(&wb, cx, crate::state::Model::undo);
    assert_eq!(undo.len(), 1);
    model(&wb, cx, |m| m.on_response(&calls[0], Err(conflict())));
    lists(&wb, cx, &[old]);
    assert_eq!(goes_out(&wb, cx), []);
}

#[gpui::test]
fn undo_change_is_offered_only_while_the_answer_is_on_the_card(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    changed(&wb, cx);
    assert!(offers(cx, "figure-before"));
    in_another_window(&wb, cx, "15");
    assert!(!offers(cx, "figure-before"), "it would take back theirs");
    assert!(offers(cx, "figure-to-message"));
}

fn drawn_reply() -> Vec<clerse_protocol::Node> {
    vec![
        said(3, None, Role::User, "draw it"),
        said(4, Some(3), Role::Assistant, TREE),
    ]
}

fn never_arrived(cx: &mut TestAppContext) -> Vec<Unsent> {
    let (wb, cx) = with_card(cx);
    let calls = ask(&wb, cx, ASKED);
    model(&wb, cx, |m| {
        m.batch_tokens(&calls);
        m.on_lost(77, &calls[0]);
    });
    left(&wb, cx)
}

fn as_the_version_before_wrote_it() -> Vec<Unsent> {
    let ask = Call::AsideAsk {
        node_id: 4,
        prompt: ASKED.into(),
        view_id: Some(9),
        formula: None,
    };
    let what = json!({"is": "sent", "call": ask, "request": 77, "stood": null, "newest": 0});
    let of_the_reply = json!({"id": 4, "at": 0});
    let project = json!({"id": 1, "at": 0});
    let one = json!({"project": project, "node": of_the_reply, "what": what});
    serde_json::from_value(json!([one])).unwrap()
}

#[gpui::test]
fn a_question_that_never_arrived_keeps_its_card_after_a_restart(cx: &mut TestAppContext) {
    let asides = (Call::AsideList { project_id: 1 }, json!([]));
    let views = (Call::ViewList { project_id: 1 }, json!([card_since(10)]));
    for old in [false, true] {
        for lists in [[&asides, &views], [&views, &asides]] {
            let all = match old {
                true => as_the_version_before_wrote_it(),
                false => never_arrived(cx),
            };
            let (wb, cx_) = app(cx, drawn_reply());
            finds(&wb, cx_, all);
            for (list, there) in lists {
                model(&wb, cx_, |m| m.on_response(list, Ok(there.clone())));
            }
            draw(cx_);
            opens(&wb, cx_, 2);
            let all = left(&wb, cx_);
            assert_eq!(questions(&all), [(1, 9, ASKED)], "{old} {lists:?}");

            let none = answer(5, NodeStatus::Error, "");
            let (wb, cx_) = restarted(&none, &card_since(10), cx);
            finds(&wb, cx_, all);
            open_btw(&wb, cx_);
            let text = wb.read_with(cx_, |t, cx| t.btw.typed(cx));
            assert_eq!(text, Some((view_win(9), ASKED.into())));
        }
    }
}

#[gpui::test]
fn a_question_that_never_arrived_waits_for_the_list_of_cards(cx: &mut TestAppContext) {
    let asides = Call::AsideList { project_id: 1 };
    for old in [false, true] {
        let all = match old {
            true => as_the_version_before_wrote_it(),
            false => never_arrived(cx),
        };
        let (wb, cx) = app(cx, drawn_reply());
        finds(&wb, cx, all);
        model(&wb, cx, |m| m.on_response(&asides, Ok(json!([]))));
        opens(&wb, cx, 2);
        let all = json!(left(&wb, cx)).to_string();
        assert!(all.contains(ASKED), "{old} {all}");

        opens_with(&wb, cx, 1, drawn_reply());
        lists(&wb, cx, &[card_since(10)]);
        model(&wb, cx, |m| m.on_response(&asides, Ok(json!([]))));
        assert_eq!(questions(&left(&wb, cx)), [(1, 9, ASKED)], "{old}");
    }
}

#[gpui::test]
fn questions_on_their_way_are_kept_each_with_its_own_card(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    let about = |view_id| Call::AsideAsk {
        node_id: 4,
        prompt: ASKED.into(),
        view_id,
        formula: None,
    };
    let calls = [about(None), about(Some(9))];
    let kept = model(&wb, cx, |m| {
        m.batch_tokens(&calls);
        json!(m.sent_unanswered((7..).zip(&calls)))
    });
    assert_eq!(kept[0][1]["card"], json!(null));
    assert_eq!(kept[1][1]["card"]["view"]["id"], 9);
}

#[gpui::test]
fn a_refused_question_is_kept_from_the_first_moment(cx: &mut TestAppContext) {
    let (wb, cx) = with_card(cx);
    for view_id in [Some(9), None] {
        let ask = Call::AsideAsk {
            node_id: 4,
            prompt: ASKED.into(),
            view_id,
            formula: None,
        };
        let all = wb.update(cx, |t, cx| {
            let m = &mut t.live_mut().unwrap().model;
            m.batch_tokens(std::slice::from_ref(&ask));
            let busy = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Busy, "3 run");
            m.on_response(&ask, Err(busy));
            let all = t.unsent(cx);
            t.live_mut().unwrap().model.refused_asks.clear();
            all
        });
        assert!(json!(all).to_string().contains(ASKED), "{view_id:?}");
    }
}

const OF_THE_FIGURE: &str = "text-tip: btw history: past side questions about this figure";
const OF_THE_CHAT: &str = "text-tip: btw history: past side questions of this chat";

#[gpui::test]
fn the_history_button_says_whose_questions_it_lists(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    wb.update_in(cx, |t, w, cx| t.open_btw_on(1, w, cx));
    settle(cx);
    assert!(hover_shows(cx, "btw-history", OF_THE_CHAT));
    assert!(cx.debug_bounds(OF_THE_FIGURE).is_none());

    let (wb, cx) = with_card(cx);
    open_btw(&wb, cx);
    assert!(hover_shows(cx, "btw-history", OF_THE_FIGURE));
    assert!(cx.debug_bounds(OF_THE_CHAT).is_none());
}

const CHAT_GONE: &str = "the chat of this figure is gone";

fn with_card_of_a_branch(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let nodes = vec![
        said(1, None, Role::User, "a question"),
        said(2, Some(1), Role::Assistant, "an answer"),
        heads_branch(said(3, Some(2), Role::User, "draw it")),
        said(4, Some(3), Role::Assistant, TREE),
    ];
    let (wb, cx) = app(cx, nodes);
    lists(&wb, cx, &[card_since(10)]);
    goes_out(&wb, cx);
    (wb, cx)
}

fn branch_goes(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let ev = Event::NodeDeleted { node_id: 3 };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    settle(cx);
    let card = |t: &Workbench| t.scene.windows.iter().any(|w| w.id == view_win(9));
    assert!(wb.read_with(cx, |t, _| card(t)), "the card stays");
    assert_ne!(status(wb, cx), CHAT_GONE, "nobody asked yet");
}

fn panel(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> (Option<BtwMode>, Option<(u64, String)>) {
    wb.read_with(cx, |t, cx| (t.btw_mode(), t.btw.typed(cx)))
}

#[gpui::test]
fn enter_on_a_card_whose_chat_is_gone_says_so_and_keeps_the_question(cx: &mut TestAppContext) {
    let (wb, cx) = with_card_of_a_branch(cx);
    open_btw(&wb, cx);
    cx.simulate_input(ASKED);
    branch_goes(&wb, cx);
    let typed = Some((view_win(9), ASKED.to_string()));
    for _ in 0..2 {
        cx.simulate_keystrokes("enter");
        assert_eq!(goes_out(&wb, cx), []);
        assert_eq!(status(&wb, cx), CHAT_GONE);
        assert_eq!(panel(&wb, cx), (Some(BtwMode::Ask), typed.clone()));
    }
}

#[gpui::test]
fn a_card_whose_chat_is_gone_says_so_instead_of_opening_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = with_card_of_a_branch(cx);
    branch_goes(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.open_btw_on(view_win(9), w, cx));
    assert_eq!(status(&wb, cx), CHAT_GONE);
    assert_eq!(panel(&wb, cx), (None, None));
}

#[gpui::test]
fn the_history_of_a_card_whose_chat_is_gone_says_so_and_stays(cx: &mut TestAppContext) {
    let (wb, cx) = with_card_of_a_branch(cx);
    open_btw(&wb, cx);
    cx.simulate_input(ASKED);
    click_on(cx, "btw-history");
    settle(cx);
    branch_goes(&wb, cx);
    click_on(cx, "btw-history");
    assert_eq!(status(&wb, cx), CHAT_GONE);
    let history = Some(BtwMode::History { open: None });
    let typed = Some((view_win(9), ASKED.to_string()));
    assert_eq!(panel(&wb, cx), (history, typed));
}

#[gpui::test]
fn the_btw_of_a_card_keeps_the_colour_of_the_card_in_a_chat_of_another_cli(
    cx: &mut TestAppContext,
) {
    use super::agent_mark::{frame_of_popup, said_as};
    let (wb, cx) = with_card(cx);
    model(&wb, cx, |m| {
        m.nodes.iter_mut().for_each(|n| n.account_id = 4);
    });
    open_btw(&wb, cx);
    let [seam, line, body] = &frame_of_popup(cx, "btw-panel")[..] else {
        panic!("a seam, a line and a body")
    };
    use clerse_theme::tokens::{CHAT_WINDOW, POPOUT_LINE_FOCUS};
    let [card, lit] = [CHAT_WINDOW.claude, POPOUT_LINE_FOCUS].map(said_as);
    assert_eq!([seam, line, body], [&card, &lit, &card]);
}

const FLAT: &str = r#"A message is stored first.

```ui
root = Sequence("Saving", ["ui[App] -> d[Daemon]: send", "d -> db[SQLite]: store", "db -> d: saved"])
```"#;

fn foot_of_the_panel(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Pixels {
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let (_, _, room) = clerse_theme::components::LEFT_POPUP_ROOM;
    cx.debug_bounds("btw-panel").expect("it is open").bottom() - px(room * zoom)
}

fn wheel_in_the_answer(cx: &mut VisualTestContext, by: f32) {
    let position = cx.debug_bounds("btw-question").unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    settle(cx);
}

#[gpui::test]
fn the_btw_of_a_flat_card_shows_the_whole_box(cx: &mut TestAppContext) {
    let (wb, cx) = with_card_of(FLAT, cx);
    let card = rect_of(&wb, cx, view_win(9));
    assert!(card.h < 320., "a flat card: {card:?}");
    open_btw(&wb, cx);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let typed = cx.debug_bounds("btw-box").unwrap();
    let foot = foot_of_the_panel(&wb, cx);
    assert!(typed.size.height >= px(80. * zoom), "{typed:?}");
    assert!(typed.bottom() < foot, "{typed:?} ends above {foot:?}");
}

#[gpui::test]
fn the_btw_of_a_flat_card_shows_a_long_answer_and_its_buttons(cx: &mut TestAppContext) {
    let (wb, cx) = with_card_of(FLAT, cx);
    let old = item(&wb, cx);
    let more = FLAT.replace(
        r#""db -> d: saved""#,
        r#""db -> d: saved", "d -> ui: shown""#,
    );
    let long = "The daemon tells the app when it is stored. ".repeat(20) + "\n\n" + &more;
    asked(&wb, cx);
    let calls = says(&wb, cx, answer(5, NodeStatus::Done, &long));
    stored(&wb, cx, &calls);
    settle(cx);

    let foot = foot_of_the_panel(&wb, cx);
    let button = cx.debug_bounds("figure-to-message").unwrap();
    assert!(button.bottom() < foot, "{button:?} ends above {foot:?}");
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let card = cx.debug_bounds("win-1152921504606846985").unwrap();
    let side = f32::from(card.bottom()) - clerse_theme::tokens::WINDOW_RADIUS * zoom;
    let seam = super::agent_mark::end_of_the_seam(cx, "btw-panel");
    assert!(foot > card.bottom(), "the panel is longer than the card");
    assert!((seam - side).abs() < 1., "one piece with it: {seam} {side}");
    let question = cx.debug_bounds("btw-question").unwrap();
    assert!(question.bottom() < button.top(), "{question:?} {button:?}");
    let end = |cx: &mut VisualTestContext| cx.debug_bounds("figure-changed").unwrap().bottom();
    assert!(end(cx) > button.top(), "the answer is longer than its room");
    wheel_in_the_answer(cx, -2000.);
    assert!(end(cx) < button.top(), "its end can be reached");
    click_on(cx, "figure-before");
    let calls = goes_out(&wb, cx);
    assert_eq!(stored(&wb, cx, &calls), old);
}
