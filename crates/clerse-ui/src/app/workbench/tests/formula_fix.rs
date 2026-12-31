use super::stream::start_turn;
use super::*;
use clerse_protocol::{ErrorCode, NodeStatus, RpcError};
use serde_json::Value;

const BROKEN: &str = "$$\\unknown{x$$";
const OTHER: &str = "$$\\frac{1$$";
const GOOD: &str = "$$x^2 + 1$$";
const SCROLL_BAR_GONE: usize = 180;
const LIST: Call = Call::AsideList { project_id: 1 };

const ALL: [&str; 5] = [
    "formula-fix",
    "formula-fixing",
    "formula-fixed",
    "formula-as-written",
    "formula-still",
];

fn aside(id: i64, source: &str, status: &str, text: &str) -> Value {
    json!({"id": id, "project_id": 1, "node_id": 2, "question": "Correct this formula.",
        "status": status, "content": {"text": text, "formula": source}, "created_at": 0})
}

fn model<T>(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Model) -> T,
) -> T {
    let out = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        f(&mut l.model)
    });
    draw(cx);
    out
}

fn listed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, asides: &[Value]) {
    model(wb, cx, |m| m.on_response(&LIST, Ok(json!(asides))));
    advance_chats(cx, 1.);
}

fn before_the_list<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[1].content.text = text.into();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    advance_chats(cx, 1.);
    goes_out(&wb, cx);
    (wb, cx)
}

fn reply<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = before_the_list(cx, text);
    listed(&wb, cx, &[]);
    (wb, cx)
}

fn seen(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let mut all = ALL.to_vec();
    all.retain(|sel| cx.debug_bounds(sel).is_some());
    all
}

fn pictures(cx: &mut VisualTestContext) -> Vec<String> {
    let mut scene = cx.scene();
    scene.retain(|line| line.contains(" image "));
    scene
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, bool) {
    model(wb, cx, |m| (m.status.clone(), m.status_is_error()))
}

fn asks(calls: &[Call]) -> Vec<Value> {
    let calls = calls.iter().map(|c| serde_json::to_value(c).unwrap());
    calls.filter(|c| c["method"] == "aside.ask").collect()
}

fn fix(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Call {
    click_on(cx, "formula-fix");
    let calls = goes_out(wb, cx);
    assert_eq!((calls.len(), asks(&calls).len()), (1, 1), "{calls:?}");
    advance_chats(cx, 1.);
    calls[0].clone()
}

fn taken(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call, id: i64) {
    let source = asks(std::slice::from_ref(call))[0]["params"]["formula"]["source"].clone();
    let waits = aside(id, source.as_str().unwrap(), "streaming", "");
    model(wb, cx, |m| m.on_response(call, Ok(waits)));
}

fn told(wb: &Entity<Workbench>, cx: &mut VisualTestContext, aside: &Value) {
    heard(wb, cx, aside);
    advance_chats(cx, 1.);
}

fn heard(wb: &Entity<Workbench>, cx: &mut VisualTestContext, aside: &Value) {
    let aside = serde_json::from_value(aside.clone()).unwrap();
    let ev = Event::AsideUpdated { aside };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
}

fn fixed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let call = fix(wb, cx);
    taken(wb, cx, &call, 5);
    told(wb, cx, &aside(5, BROKEN, "done", GOOD));
}

#[gpui::test]
fn only_a_broken_formula_offers_fix(cx: &mut TestAppContext) {
    let code = format!("```\n{BROKEN}\n```");
    let nested = format!("> {BROKEN}\n\n1. so\n\n   {BROKEN}");
    let cases = [
        (BROKEN, &["formula-fix"][..]),
        (&nested, &["formula-fix"]),
        (GOOD, &[]),
        (&code, &[]),
    ];
    for (text, shown) in cases {
        let (_, cx) = reply(cx, text);
        assert_eq!(seen(cx), shown, "{text}");
    }
    let (wb, cx) = reply(cx, BROKEN);
    model(&wb, cx, |m| m.nodes[1].account_id = 3);
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), [""; 0], "Antigravity has no side questions");
    model(&wb, cx, |m| m.nodes[1].account_id = 1);
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fix"]);
    model(&wb, cx, |m| m.nodes[1].status = NodeStatus::Streaming);
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), [""; 0], "still being written");
}

#[gpui::test]
fn a_click_asks_once(cx: &mut TestAppContext) {
    let (wb, cx) = before_the_list(cx, BROKEN);
    assert_eq!(seen(cx), [""; 0], "an earlier answer may be on its way");
    listed(&wb, cx, &[]);
    advance_chats(cx, 5.);
    assert_eq!(goes_out(&wb, cx), [], "nothing by itself");
    let at = cx.debug_bounds("formula-fix").expect("the button").center();
    click(cx, at);
    click(cx, at);
    let mut asked = asks(&goes_out(&wb, cx));
    let why = asked[0]["params"]["formula"]["why"].take();
    let why = why.as_str().expect("a reason");
    assert!(!why.trim().is_empty() && !why.contains('\n'), "{why}");
    let one = json!({"method": "aside.ask", "params": {"node_id": 2,
        "prompt": "Correct this formula.", "formula": {"source": BROKEN, "why": null}}});
    assert_eq!(asked, [one]);
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fixing"]);
    click_on(cx, "formula-fixing");
    assert_eq!(goes_out(&wb, cx), []);
}

#[gpui::test]
fn a_good_answer_stands_in_place_of_the_code(cx: &mut TestAppContext) {
    let (wb, cx) = reply(cx, &format!("{BROKEN}\n\nand\n\n{OTHER}"));
    let call = fix(&wb, cx);
    assert_eq!(pictures(cx).len(), 0);
    taken(&wb, cx, &call, 5);
    assert_eq!(seen(cx), ["formula-fix", "formula-fixing"], "the other one");
    let source = asks(&[call])[0]["params"]["formula"]["source"].clone();
    let two = format!("{GOOD}\n\n$$y$$");
    told(&wb, cx, &aside(5, source.as_str().unwrap(), "done", &two));
    assert_eq!(seen(cx), ["formula-fix", "formula-fixed"]);
    assert_eq!(pictures(cx).len(), 2, "one under the other");
    click_on(cx, "formula-fixed");
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fix", "formula-as-written"]);
    assert_eq!(pictures(cx).len(), 0);
    click_on(cx, "formula-as-written");
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fix", "formula-fixed"]);
    assert_eq!(goes_out(&wb, cx), []);
}

#[gpui::test]
fn a_listed_fix_is_drawn(cx: &mut TestAppContext) {
    let (wb, cx) = before_the_list(cx, &format!("{BROKEN}\n\nso\n\n{BROKEN}"));
    let newer = "$$x$$";
    listed(
        &wb,
        cx,
        &[
            aside(9, BROKEN, "done", "No."),
            aside(8, BROKEN, "done", newer),
            aside(7, BROKEN, "done", GOOD),
        ],
    );
    assert_eq!(seen(cx), ["formula-fixed"], "both, by one correction");
    let now = pictures(cx);
    assert_eq!(now.len(), 2);
    listed(&wb, cx, &[aside(8, BROKEN, "done", newer)]);
    assert_eq!(pictures(cx), now, "the newest that can be drawn");
    let of_another = json!({"node_id": 1});
    let mut elsewhere = aside(8, BROKEN, "done", newer);
    elsewhere["node_id"] = of_another["node_id"].clone();
    listed(&wb, cx, &[elsewhere]);
    assert_eq!(seen(cx), ["formula-fix"], "of another message");
}

#[gpui::test]
fn copy_gives_what_was_written(cx: &mut TestAppContext) {
    let text = format!("So\n\n{BROKEN}\n\nend");
    let (wb, cx) = reply(cx, &text);
    fixed(&wb, cx);
    assert_eq!(seen(cx), ["formula-fixed"]);
    let (win, item) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        *l.node_of_item.iter().find(|(_, n)| **n == 2).unwrap().0
    });
    wb.update(cx, |t, cx| t.copy_message(win, item, cx));
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(&text[..]));
    let content = model(&wb, cx, |m| m.nodes[1].content.clone());
    assert_eq!((content.text, content.display_text), (text, None));
}

#[gpui::test]
fn a_failed_fix_says_why(cx: &mut TestAppContext) {
    let (wb, cx) = reply(cx, BROKEN);
    let busy = RpcError::new(
        ErrorCode::Busy,
        "2 side questions are already running".to_owned(),
    );
    let call = fix(&wb, cx);
    model(&wb, cx, |m| m.on_response(&call, Err(busy)));
    advance_chats(cx, 1.);
    let said = "2 side questions are already running";
    assert_eq!(status(&wb, cx), (said.into(), true));
    assert_eq!(seen(cx), ["formula-fix"]);
    assert_eq!(box_text(&wb, cx), "");
    let late = "side question timed out";
    let ends = [
        ("done", "No.", None, ""),
        ("done", BROKEN, None, ""),
        ("done", &format!("{GOOD}\n\n{OTHER}"), None, ""),
        (
            "error",
            "",
            Some("API Error: Overloaded"),
            "formula not fixed: API Error: Overloaded",
        ),
        (
            "error",
            GOOD,
            Some(late),
            &format!("formula not fixed: {late}"),
        ),
    ];
    for (id, (ended, text, error, says)) in (5..).zip(ends) {
        let call = fix(&wb, cx);
        assert_eq!(status(&wb, cx).0, "", "a click clears the line");
        assert_eq!(seen(cx), ["formula-fixing"]);
        taken(&wb, cx, &call, id);
        let mut end = aside(id, BROKEN, ended, text);
        if let Some(e) = error {
            end["content"]["error"] = json!(e);
        }
        told(&wb, cx, &end);
        assert_eq!(status(&wb, cx), (says.into(), error.is_some()));
        assert_eq!(seen(cx), ["formula-fix", "formula-still"], "{text}");
        assert_eq!(pictures(cx).len(), 0);
    }
}

#[gpui::test]
fn undo_takes_the_fix_away(cx: &mut TestAppContext) {
    let (wb, cx) = reply(cx, BROKEN);
    let call = fix(&wb, cx);
    taken(&wb, cx, &call, 4);
    told(&wb, cx, &aside(4, BROKEN, "done", "No."));
    fixed(&wb, cx);
    told(&wb, cx, &aside(5, BROKEN, "done", GOOD));
    let step = |cx: &mut VisualTestContext, wb: &Entity<Workbench>, back: bool, says: &str| {
        let calls = model(wb, cx, |m| if back { m.undo() } else { m.redo() });
        assert_eq!(status(wb, cx).0, says);
        calls
    };
    for _ in 0..2 {
        let calls = step(cx, &wb, true, "undid fix formula");
        let gone = [5, 4].map(|aside_id| Call::AsideDelete { aside_id });
        assert_eq!(calls, gone);
        for call in &calls {
            model(&wb, cx, |m| m.on_response(call, Ok(Value::Null)));
        }
        advance_chats(cx, 1.);
        assert_eq!(seen(cx), ["formula-fix"], "as before the first click");
        let calls = step(cx, &wb, false, "redid fix formula");
        let back = [5, 4].map(|aside_id| Call::AsideRestore { aside_id });
        assert_eq!(calls, back);
        for (call, text) in calls.iter().zip([GOOD, "No."]) {
            let Call::AsideRestore { aside_id } = call else {
                unreachable!()
            };
            let there = aside(*aside_id, BROKEN, "done", text);
            model(&wb, cx, |m| m.on_response(call, Ok(there)));
        }
        advance_chats(cx, 1.);
        assert_eq!(seen(cx), ["formula-fixed"]);
    }
    step(cx, &wb, true, "undid fix formula");
    assert_eq!(step(cx, &wb, true, "nothing to undo"), [], "one step");
}

#[gpui::test]
fn a_fix_that_is_over_before_its_click_is_answered_stays_and_can_be_undone(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = reply(cx, BROKEN);
    let call = fix(&wb, cx);
    told(&wb, cx, &aside(5, BROKEN, "done", GOOD));
    taken(&wb, cx, &call, 5);
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fixed"]);
    let gone = Call::AsideDelete { aside_id: 5 };
    assert_eq!(model(&wb, cx, Model::undo), [gone]);
}

#[gpui::test]
fn another_window_shows_the_fix_and_has_nothing_to_undo(cx: &mut TestAppContext) {
    let (wb, cx) = reply(cx, BROKEN);
    told(&wb, cx, &aside(5, BROKEN, "streaming", ""));
    assert_eq!(seen(cx), ["formula-fixing"]);
    told(&wb, cx, &aside(5, BROKEN, "done", GOOD));
    assert_eq!(seen(cx), ["formula-fixed"]);
    assert_eq!(model(&wb, cx, Model::undo), []);
    assert_eq!(status(&wb, cx).0, "nothing to undo");
    let gone = Event::AsideDeleted { aside_id: 5 };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(gone)));
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fix"]);
}

#[gpui::test]
fn a_lost_fix_is_not_typed_text(cx: &mut TestAppContext) {
    for arrived in [true, false] {
        let (wb, cx) = reply(cx, BROKEN);
        listed(&wb, cx, &[aside(3, BROKEN, "error", "")]);
        let call = fix(&wb, cx);
        let unsent = model(&wb, cx, |m| {
            m.batch_tokens(std::slice::from_ref(&call));
            m.on_sent(1, None);
            let unsent = m.sent_unanswered([(1, &call)].into_iter());
            m.on_lost(1, &call);
            m.on_closed("gone");
            m.on_connected();
            unsent
        });
        assert!(unsent.is_empty(), "nobody typed it");
        assert_eq!(seen(cx), ["formula-fixing"], "until the list tells");
        let mut all = vec![aside(3, BROKEN, "error", "")];
        if arrived {
            all.insert(0, aside(4, BROKEN, "done", GOOD));
        }
        goes_out(&wb, cx);
        listed(&wb, cx, &all);
        let shown = match arrived {
            true => &["formula-fixed"][..],
            false => &["formula-fix", "formula-still"],
        };
        assert_eq!(seen(cx), shown);
        assert_eq!(box_text(&wb, cx), "");
        assert_eq!(
            asks(&goes_out(&wb, cx)),
            [Value::Null; 0],
            "none goes again"
        );
    }
    let (wb, cx) = reply(cx, BROKEN);
    let call = fix(&wb, cx);
    model(&wb, cx, |m| {
        m.batch_tokens(std::slice::from_ref(&call));
        m.on_unwritten(&call, None);
        m.not_connected(&call, false);
    });
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fix"]);
    assert_eq!(status(&wb, cx), ("not connected".into(), true));
    assert_eq!(box_text(&wb, cx), "");
}

#[gpui::test]
fn a_fix_beside_a_running_reply(cx: &mut TestAppContext) {
    let (wb, cx) = reply(cx, BROKEN);
    start_turn(&wb, cx);
    let says = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str| {
        let delta = Event::AssistantDelta {
            node_id: 4,
            text: text.into(),
            offset: None,
        };
        incoming(wb, cx, Incoming::msg(ServerMsg::event(delta)));
    };
    says(&wb, cx, "one ");
    fixed(&wb, cx);
    assert_eq!(seen(cx), ["formula-fixed"]);
    says(&wb, cx, "two");
    let (text, runs) = model(&wb, cx, |m| {
        let n = m.nodes.iter().find(|n| n.id == 4).unwrap();
        (n.content.text.clone(), n.status)
    });
    assert_eq!((&text[..], runs), ("one two", NodeStatus::Streaming));
}

#[gpui::test]
fn the_btw_list_has_no_fix(cx: &mut TestAppContext) {
    let (wb, cx) = before_the_list(cx, BROKEN);
    let mut typed = aside(6, BROKEN, "done", "Yes.");
    typed["content"] = json!({"text": "Yes."});
    listed(&wb, cx, &[aside(7, BROKEN, "done", GOOD), typed]);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let win = l.win_of_node[&2];
        let ids: Vec<i64> = t.history_of(win).0.iter().map(|r| r.id).collect();
        assert_eq!(ids, [6]);
        let m = &l.model;
        let counted = crate::btw::window_asides(&m.nodes, &l.win_of_node, &m.asides, win);
        assert_eq!(counted.len(), 1);
    });
}

#[gpui::test]
fn a_fix_above_keeps_the_line(cx: &mut TestAppContext) {
    let lines = |n| "a line of the reply\n\n".repeat(n);
    let tall = "$$\\begin{matrix}a\\\\b\\\\c\\\\d\\\\e\\\\f\\end{matrix}$$";
    let end = format!("{}{GOOD}\n\n{}", lines(3), lines(35));
    for (first, then) in [
        (format!("So\n\n{BROKEN}\n\n{end}"), None),
        (BROKEN.to_owned(), Some(end.clone())),
        (format!("{}{BROKEN}", lines(9)), Some(end)),
    ] {
        let (wb, cx) = reply(cx, &first);
        if let Some(text) = then {
            below(&wb, cx, text);
        }
        told(&wb, cx, &aside(5, BROKEN, "streaming", ""));
        scrolls_up_to(&wb, cx, |cx| pictures(cx).len() == 1);
        assert_eq!(seen(cx), ["formula-fixing"], "drawn, but above the view");
        let before = pictures(cx);
        heard(&wb, cx, &aside(5, BROKEN, "done", tall));
        assert_eq!(pictures(cx), before, "in the first frame");
        for _ in 0..20 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(16));
            draw(cx);
            assert_eq!(pictures(cx), before);
        }
        scrolls_up_to(&wb, cx, |cx| seen(cx) == ["formula-fixed"]);
    }
}

fn below(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: String) {
    let mut last = node(4, Some(3), Role::Assistant);
    last.content.text = text;
    let last = [node(3, Some(2), Role::User), last];
    model(wb, cx, |m| m.nodes.extend(last));
    advance_chats(cx, 1.);
}

fn above_the_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext, sel: &'static str) -> f32 {
    let body = cx.debug_bounds("body-1").expect("the chat is drawn").top();
    let row = cx
        .debug_bounds(sel)
        .map_or(f32::NAN, |b| (body - b.top()).into());
    row / wb.read_with(cx, |t, _| t.camera.zoom)
}

fn hide(wb: &mut Workbench, hidden: bool) {
    let l = wb.live_mut().unwrap();
    l.model.nodes[1].content.hidden = hidden;
    l.dirty = true;
}

fn fails_when_it_asks_for_frames_without_end(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let chat = wb.read_with(cx, |t, _| t.windows[&1].clone());
    let mut asked = 0;
    cx.update(|_, cx| {
        let counts = cx.observe(&chat, move |_, _| {
            asked += 1;
            assert!(asked < 200, "the chat asks for one frame after the other");
        });
        counts.detach();
    });
}

fn a_fix_of_a_reply_without_its_text_lets_the_chat_rest(
    cx: &mut TestAppContext,
    row: &'static str,
    take_the_text_away: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>),
    show_it_again: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>),
) {
    let tall = "$$\\begin{matrix}a\\\\b\\\\c\\\\d\\\\e\\\\f\\end{matrix}$$";
    let lines = |n| "a line of the reply\n\n".repeat(n);
    let [unfixed, fixed] = [false, true].map(|is_fixed| {
        let (wb, cx) = reply(cx, BROKEN);
        told(&wb, cx, &aside(5, BROKEN, "streaming", ""));
        assert_eq!(seen(cx), ["formula-fixing"], "drawn once");
        below(&wb, cx, format!("{}{GOOD}\n\n{}", lines(3), lines(35)));
        wb.update_in(cx, |t, w, cx| take_the_text_away(t, w, cx));
        advance_chats(cx, 1.);
        scrolls_up_to(&wb, cx, |cx| above_the_view(&wb, cx, row) < 0.);
        scrolls(&wb, cx, -20., |cx| above_the_view(&wb, cx, row) >= 100.);
        assert_eq!(seen(cx), [""; 0], "its formula is not drawn");
        let before = pictures(cx);
        assert_eq!(before.len(), 1, "of the reply below");

        fails_when_it_asks_for_frames_without_end(&wb, cx);
        if is_fixed {
            heard(&wb, cx, &aside(5, BROKEN, "done", tall));
        }
        (0..SCROLL_BAR_GONE).for_each(|_| cx.next_frame());
        let views = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().views);
        let drawn = views(cx);
        (0..20).for_each(|_| cx.next_frame());
        assert_eq!(views(cx) - drawn, 0, "the chat rests");
        assert!(cx.debug_bounds(row).is_some(), "still built");
        assert_eq!(pictures(cx), before);

        wb.update_in(cx, |t, w, cx| show_it_again(t, w, cx));
        (0..20).for_each(|_| cx.next_frame());
        let shown = pictures(cx);
        let state = if is_fixed {
            "formula-fixed"
        } else {
            "formula-fixing"
        };
        scrolls_up_to(&wb, cx, |cx| seen(cx) == [state]);
        shown
    });
    assert_eq!(fixed, unfixed, "the fix does not move the text in sight");
}

#[gpui::test]
fn a_fix_of_a_hidden_reply_lets_the_chat_rest(cx: &mut TestAppContext) {
    a_fix_of_a_reply_without_its_text_lets_the_chat_rest(
        cx,
        "hidden-reply-0",
        |t, _, _| hide(t, true),
        |t, _, _| hide(t, false),
    );
}

#[gpui::test]
fn a_fix_of_a_reply_in_the_editor_lets_the_chat_rest(cx: &mut TestAppContext) {
    use clerse_theme::components::EditEnd;
    a_fix_of_a_reply_without_its_text_lets_the_chat_rest(
        cx,
        "reply-1-0",
        |t, w, cx| t.edit_reply(1, 0, w, cx),
        |t, w, cx| t.finish_msg_edit(EditEnd::Cancel, w, cx),
    );
}

#[gpui::test]
fn only_a_reply_with_a_formula_keeps_a_click_handler(cx: &mut TestAppContext) {
    let (wb, cx) = reply(cx, "one");
    for (id, text) in [(4, BROKEN), (6, "two"), (8, "three")] {
        let mut said = node(id, Some(id - 1), Role::Assistant);
        said.content.text = text.into();
        let turn = [node(id - 1, Some(id - 2), Role::User), said];
        model(&wb, cx, |m| m.nodes.extend(turn));
    }
    advance_chats(cx, 1.);
    assert_eq!(seen(cx), ["formula-fix"]);
    let handlers = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).formula_handlers())
    };
    let first = handlers(cx);
    let of: Vec<i64> = first.iter().map(|(row, _)| row.node).collect();
    assert_eq!(of, [4]);

    model(&wb, cx, |m| m.nodes.retain(|n| n.id < 7));
    advance_chats(cx, 1.);
    let then = handlers(cx);
    assert_eq!(then.len(), 1);
    assert!(std::rc::Rc::ptr_eq(&first[0].1, &then[0].1), "the same one");

    model(&wb, cx, |m| m.nodes.retain(|n| n.id < 3));
    advance_chats(cx, 1.);
    assert_eq!(handlers(cx).len(), 0, "its reply is gone");
}

fn scrolls_up_to(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    there: impl Fn(&mut VisualTestContext) -> bool,
) {
    scrolls(wb, cx, 60., there);
}

fn scrolls(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    by: f32,
    there: impl Fn(&mut VisualTestContext) -> bool,
) {
    let at = rect_of(wb, cx, 1);
    let at = wb.read_with(cx, |t, _| {
        let (pan, zoom) = (t.camera.pan, t.camera.zoom);
        point(
            px((at.x + at.w / 2.) * zoom + pan.x),
            px((at.y + at.h / 2.) * zoom + pan.y),
        )
    });
    for _ in 0..200 {
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        advance_chats(cx, 0.2);
        if there(cx) {
            return;
        }
    }
    panic!("not there after a long way");
}
