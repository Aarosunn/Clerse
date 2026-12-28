use super::*;
use clerse_theme::components::AgentLook;

#[gpui::test]
fn the_copy_button_under_a_message_of_yours_copies_its_text(cx: &mut TestAppContext) {
    const TEXT: &str = "Make the timeout **configurable**.\n\n- up to 120 s";
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = format!("\u{1b}[1m{TEXT}\u{1b}[0m");
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    let (win, item) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        *l.node_of_item.iter().find(|(_, n)| **n == 1).unwrap().0
    });
    assert!(
        cx.debug_bounds("copy-1-1").is_none(),
        "only your own messages"
    );
    cx.update(|w, _| w.refresh());
    let msg = cx
        .debug_bounds(Box::leak(format!("msg-{win}-{item}").into_boxed_str()))
        .expect("the message is drawn");
    cx.simulate_mouse_move(msg.center(), None, Modifiers::default());
    cx.run_until_parked();
    click_on(cx, Box::leak(format!("copy-{win}-{item}").into_boxed_str()));
    assert_eq!(copied(cx).as_deref(), Some(TEXT), "the text as it is shown");
}

#[gpui::test]
fn a_failed_reply_has_a_retry_button_that_resends_its_prompt(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    turn_ends(
        &wb,
        cx,
        Event::Error {
            node_id: Some(2),
            message: "API Error: 529".into(),
            reason: Some(clerse_protocol::EndReason::Overloaded),
        },
    );
    camera_saved(&wb, cx);
    land_rows(&wb, cx);
    assert!(super::tips::hover_shows(
        cx,
        "retry",
        "text-tip: Ask the same message again"
    ));
    click_on(cx, "retry");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnResend {
            node_id: 1,
            prompt: None,
            options: Default::default(),
        }]
    );
}

#[gpui::test]
fn a_margin_icon_opens_only_its_own_tools_view(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    for (id, path) in [("t0", "a.rs"), ("t1", "b.rs")] {
        tool_ran(&wb, cx, id, "Read", json!({"file_path": path}));
    }
    draw(cx);
    let (win, reply) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l.node_of_item.iter().filter(|(_, n)| **n == 2);
        at.map(|(k, _)| *k).min_by_key(|k| k.1).unwrap()
    });
    sent(&wb, cx);
    click_on(cx, sel(format!("tools-{win}-{}", reply + 1)));
    click_on(cx, "tools-row-1");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewCreate { item, .. }] if item.tool_use_id.as_deref() == Some("t1")),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_pinned_file_is_read_off_the_window_thread(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.rs");
    std::fs::write(&file, "fn a() {}").unwrap();
    let (wb, cx) = open_live(cx);
    tool_ran(&wb, cx, "t0", "Read", json!({"file_path": file}));
    draw(cx);
    sent(&wb, cx);
    let now = wb.update(cx, |t, cx| {
        let l = t.live_ref().unwrap();
        let at = l.node_of_item.iter().filter(|(_, n)| **n == 2);
        t.cursor = at.map(|(k, _)| *k).min_by_key(|k| k.1);
        t.pin_file(cx);
        std::mem::take(&mut t.live_mut().unwrap().outbox)
    });
    assert!(
        now.is_empty(),
        "the press did not wait for the file: {now:?}"
    );
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewCreate { item, .. }] if item.text.as_deref() == Some("fn a() {}")),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_file_pinned_just_before_another_workspace_opens_stays_in_its_own(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.rs");
    std::fs::write(&file, "fn a() {}").unwrap();
    let (wb, cx) = open_live(cx);
    tool_ran(&wb, cx, "t0", "Read", json!({"file_path": file}));
    draw(cx);
    sent(&wb, cx);
    wb.update(cx, |t, cx| {
        let l = t.live_ref().unwrap();
        let at = l.node_of_item.iter().filter(|(_, n)| **n == 2);
        t.cursor = at.map(|(k, _)| *k).min_by_key(|k| k.1);
        t.pin_file(cx);
        let m = &mut t.live_mut().unwrap().model;
        m.projects.push(crate::state::tests::project(2, "b"));
        m.open_project(2);
    });
    cx.run_until_parked();
    let made: Vec<_> = (sent(&wb, cx).into_iter())
        .filter_map(|c| match c {
            Call::ViewCreate {
                project_id,
                node_id,
                ..
            } => Some((project_id, node_id)),
            _ => None,
        })
        .collect();
    assert_eq!(made, [(1, Some(2))]);
}

fn hovered_reply(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (u64, usize) {
    let ev = |e| Incoming::msg(ServerMsg::event(e));
    incoming(
        wb,
        cx,
        ev(Event::AssistantDelta {
            node_id: 2,
            text: "Checking.".into(),
            offset: None,
        }),
    );
    tool_runs(wb, cx, "t0", "Bash", json!({"command": "ls"}));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.status = clerse_protocol::NodeStatus::Done;
        l.dirty = true;
    });
    draw(cx);
    let (win, reply) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l.node_of_item.iter().filter(|(_, n)| **n == 2);
        at.map(|(k, _)| *k).min_by_key(|k| k.1).unwrap()
    });
    let text = drawn(cx, format!("reply-{win}-{reply}")).expect("drawn");
    cx.simulate_mouse_move(text.center(), None, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    (win, reply)
}

fn drawn(cx: &mut VisualTestContext, selector: String) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

#[gpui::test]
fn the_replys_action_row_does_not_sit_on_the_tool_line_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let (win, reply) = hovered_reply(&wb, cx);
    let button = drawn(cx, format!("rhide-{win}-{reply}")).expect("drawn");
    let line = drawn(cx, format!("tool-{win}-{}-0", reply + 1)).expect("drawn");
    assert!(
        button.bottom() <= line.top(),
        "the action row {button:?} overlaps the tool line {line:?}"
    );
}

#[gpui::test]
fn the_replys_buttons_stay_when_the_pointer_jumps_onto_them(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let (win, reply) = hovered_reply(&wb, cx);
    let hide = drawn(cx, format!("rhide-{win}-{reply}")).expect("drawn");
    sent(&wb, cx);
    cx.simulate_mouse_move(hide.center(), None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            2 * clerse_theme::tokens::MSG_ACTIONS_HIDE_MS,
        ));
    cx.run_until_parked();
    cx.simulate_click(hide.center(), Modifiers::none());
    let calls = sent(&wb, cx);
    assert!(
        calls.iter().any(|c| matches!(c, Call::ReplyUpdate { .. })),
        "the press on hide was lost: {calls:?}"
    );
}

#[gpui::test]
fn a_tool_summary_line_unfolds_and_a_single_line_opens_its_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    for (id, name, input) in [
        ("t0", "Read", json!({"file_path": "a.rs"})),
        ("t1", "Grep", json!({"pattern": "x"})),
        (
            "t2",
            "Edit",
            json!({"file_path": "b.rs", "old_string": "a", "new_string": "b"}),
        ),
    ] {
        tool_ran(&wb, cx, id, name, input);
    }
    draw(cx);
    let (win, reply) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l
            .node_of_item
            .iter()
            .filter(|(_, n)| **n == 2)
            .map(|(k, _)| *k);
        at.min_by_key(|k| k.1).unwrap()
    });
    let group: &'static str = Box::leak(format!("tools-{win}-{}", reply + 1).into_boxed_str());
    let edit: &'static str = Box::leak(format!("tool-{win}-{}-2", reply + 2).into_boxed_str());
    sent(&wb, cx);
    click_on(cx, group);
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().model.tools_open());
        assert!(t.tools.panel.is_some());
    });
    assert!(
        cx.debug_bounds("tools-panel").is_some(),
        "the panel is drawn"
    );
    assert!(sent(&wb, cx).is_empty(), "opening it is the UI's own");
    click_on(cx, "tools-row-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewCreate { item, .. }] if item.tool_use_id.as_deref() == Some("t0")),
        "{calls:?}"
    );
    click_on(cx, group);
    wb.read_with(cx, |t, _| {
        assert!(!t.live_ref().unwrap().model.tools_open());
    });
    click_on(cx, group);
    wb.read_with(cx, |t, _| assert!(t.tools.panel.is_some()));
    cx.simulate_keystrokes("escape");
    wb.read_with(cx, |t, _| {
        assert!(t.tools.panel.is_none());
        assert!(!t.live_ref().unwrap().model.tools_open());
    });
    camera_saved(&wb, cx);
    click_on(cx, edit);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewCreate { item, .. }] if item.tool_use_id.as_deref() == Some("t2")),
        "{calls:?}"
    );

    let min: &'static str = Box::leak(format!("tool-min-{win}-{}-2", reply + 2).into_boxed_str());
    let chip: &'static str = Box::leak(format!("wrench-{win}-{}-0", reply + 1).into_boxed_str());
    assert!(cx.debug_bounds(chip).is_none());
    assert!(super::tips::hover_shows(
        cx,
        min,
        "text-tip: Minimise to a wrench"
    ));
    click_on(cx, min);
    wb.read_with(cx, |t, _| assert!(t.live_ref().unwrap().ui.tools_min));
    draw(cx);
    if !clerse_theme::motion::disabled() {
        assert!(
            cx.debug_bounds(chip).is_none(),
            "the lines are still folding"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(
                clerse_theme::motion::TOOL_FOLD.ms + 20,
            ));
        cx.run_until_parked();
        draw(cx);
    }
    assert!(cx.debug_bounds(chip).is_some());
    assert!(sent(&wb, cx).is_empty());
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        assert!(
            !items
                .iter()
                .any(|i| matches!(i, Item::Tool(_) | Item::ToolGroup(_))),
            "{items:?}"
        );
        assert!(
            matches!(&items[reply + 1], Item::ToolsFolded(v) if v.len() == 2),
            "{items:?}"
        );
    });
    let chip: &'static str =
        Box::leak(format!("tools-unfold-{win}-{}", reply + 1).into_boxed_str());
    assert!(super::tips::hover_shows(
        cx,
        chip,
        "text-tip: Show the full line"
    ));
    click_on(cx, chip);
    wb.read_with(cx, |t, _| assert!(!t.live_ref().unwrap().ui.tools_min));
    draw(cx);
}

pub(super) fn add_plan(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    tool_runs(wb, cx, "p", "TaskCreate", json!({"subject": "b"}));
    let task = |id: &str, status| clerse_protocol::PlanTask {
        id: id.into(),
        subject: id.into(),
        description: String::new(),
        active_form: None,
        status,
    };
    incoming(
        wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::PlanUpdated {
            node_id: 2,
            tasks: vec![
                task("a", clerse_protocol::TaskStatus::Completed),
                task("b", clerse_protocol::TaskStatus::Pending),
            ],
        })),
    );
}

fn long_reply_read_from_top(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.text = "a line\n\n".repeat(80);
        l.dirty = true;
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(0.)));
        });
    });
    draw(cx);
}

fn item_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    pick: fn(&Item) -> bool,
) -> Option<usize> {
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        items.iter().position(pick)
    })
}

fn shown(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    i: usize,
) -> (Pixels, Pixels, gpui::Bounds<Pixels>) {
    wb.read_with(cx, |t, cx| {
        let s = t.windows[&1].read(cx).scroll.clone();
        let (b, off) = (s.bounds_for_item(i).unwrap(), s.offset().y);
        (b.top() + off, b.bottom() + off, s.bounds())
    })
}

#[gpui::test]
fn the_plan_card_under_a_long_reply_is_drawn_when_scrolled_to(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    long_reply_read_from_top(&wb, cx);
    add_plan(&wb, cx);
    draw(cx);
    assert!(item_of(&wb, cx, |i| i.plan_card().is_some()).is_some());
    let view = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.bounds());
    let pill = cx.debug_bounds("plan-pill");
    assert!(
        pill.is_some_and(|b| b.top() >= view.top() && b.bottom() <= view.bottom()),
        "floating plan pill is pinned in view: {pill:?} vs {view:?}"
    );
    click_on(cx, "plan-pill");
    draw(cx);
    let card = cx.debug_bounds("plan-dismiss");
    assert!(
        card.is_some_and(|b| b.top() >= view.top() && b.bottom() <= view.bottom()),
        "expanded plan card is drawn in view: {card:?} vs {view:?}"
    );
    let of = |cx: &mut VisualTestContext, s| cx.debug_bounds(s).unwrap();
    let (float, pin) = (of(cx, "plan-float"), of(cx, "plan-pin"));
    let (left, right) = (
        pin.left() - float.left(),
        float.right() - card.unwrap().right(),
    );
    assert!((left - right).abs() < px(1.), "{left:?} {right:?}");
}

#[gpui::test]
fn scrolling_to_a_reply_that_grew_while_culled_shows_its_end(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    add_plan(&wb, cx);
    draw(cx);
    click_on(cx, "plan-pill");
    click_on(cx, "plan-dismiss");
    draw(cx);
    long_reply_read_from_top(&wb, cx);
    let note = item_of(&wb, cx, |i| i.plan_note().is_some()).expect("the note");
    wb.update(cx, |t, cx| {
        t.tool_click(1, note, crate::chat::items::ToolClick::Plan, cx);
        t.scroll_to(1, note, cx);
    });
    cx.run_until_parked();
    let card = item_of(&wb, cx, |i| i.plan_card().is_some()).expect("the card");
    let (_, bottom, view) = shown(&wb, cx, card);
    assert!(
        bottom > view.top() && bottom <= view.bottom(),
        "{bottom:?} in {view:?}"
    );
    assert!(cx.debug_bounds("plan-pill").is_some());
}

#[gpui::test]
fn the_plan_card_dismisses_to_a_note_and_the_note_reopens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    add_plan(&wb, cx);
    let has = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, plan: bool| {
        wb.read_with(cx, |t, _| {
            t.scene.windows.iter().any(|w| match &w.body {
                Body::Thread { items, .. } => items
                    .iter()
                    .any(|i| i.plan_note() == Some((1, 2)) && i.plan_card().is_some() == plan),
                _ => false,
            })
        })
    };
    draw(cx);
    assert!(has(&wb, cx, true));
    click_on(cx, "plan-pill");
    click_on(cx, "plan-dismiss");
    draw(cx);
    assert!(has(&wb, cx, false), "the card became the note");
    long_reply_read_from_top(&wb, cx);
    let note = item_of(&wb, cx, |i| i.plan_note().is_some()).unwrap();
    wb.update(cx, |t, cx| {
        t.tool_click(1, note, crate::chat::items::ToolClick::Plan, cx);
    });
    cx.run_until_parked();
    assert!(has(&wb, cx, true), "the note brought the card back");
    let open = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).plan_open)
    };
    assert!(open(&wb, cx), "unfolded");
    draw(cx);
    click_on(cx, "plan-pill");
    assert!(!open(&wb, cx));
    wb.update(cx, |t, cx| {
        t.tool_click(1, note, crate::chat::items::ToolClick::Plan, cx);
    });
    cx.run_until_parked();
    assert!(open(&wb, cx) && has(&wb, cx, true));
}

#[gpui::test]
fn the_plan_card_pins_to_a_progress_view_and_its_note_shows_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    add_plan(&wb, cx);
    draw(cx);
    sent(&wb, cx);
    click_on(cx, "plan-pill");
    click_on(cx, "plan-pin");
    let calls = sent(&wb, cx);
    let [
        Call::ViewCreate {
            node_id: Some(node),
            item,
            ..
        },
    ] = &calls[..]
    else {
        panic!("expected ViewCreate for Progress card: {calls:?}")
    };
    assert_eq!(item.kind, clerse_protocol::ViewKind::Progress);
    let v = clerse_protocol::View {
        id: 9,
        project_id: 1,
        node_id: Some(*node),
        linked_id: None,
        state: clerse_protocol::ViewState::Open,
        item: item.clone(),
        place: None,
        calls: vec![],
        plan: vec![],
        created_at: 0,
        updated_at: 0,
    };
    wb.update(cx, |t, cx| {
        t.live_mut()
            .unwrap()
            .model
            .apply(Event::ViewUpdated { view: v.clone() });
        t.live_mut().unwrap().dirty = true;
        cx.notify();
    });
    draw(cx);
    assert!(
        item_of(&wb, cx, |i| i.plan_card().is_some()).is_none(),
        "plan card hidden while pinned"
    );
    assert!(
        item_of(&wb, cx, |i| i.plan_note() == Some((1, 2))).is_some(),
        "quiet Progress note stands in"
    );
    let mut min_v = v;
    min_v.state = clerse_protocol::ViewState::Minimised;
    wb.update(cx, |t, cx| {
        t.live_mut()
            .unwrap()
            .model
            .apply(Event::ViewUpdated { view: min_v });
        t.live_mut().unwrap().dirty = true;
        cx.notify();
    });
    draw(cx);
    sent(&wb, cx);
    click_on(cx, "plan-note");
    let calls = sent(&wb, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                view_id: 9,
                state: Some(clerse_protocol::ViewState::Open),
                ..
            }]
        ),
        "clicking Progress note while pinned opens the View: {calls:?}"
    );
}

#[gpui::test]
fn editing_a_reply_in_pieces_edits_the_whole_reply(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.status = clerse_protocol::NodeStatus::Done;
        n.content.text = "First.\n\nDone.".into();
        n.content.tools = vec![clerse_protocol::ToolCall {
            id: "t0".into(),
            name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
            input: json!({"command": "ls"}),
            result: Some("ok".into()),
            text_offset: Some(6),
            ..Default::default()
        }];
        l.dirty = true;
    });
    draw(cx);
    let of_reply = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            let mut v: Vec<_> = (l.node_of_item.iter())
                .filter(|(_, n)| **n == 2)
                .map(|(k, _)| *k)
                .collect();
            v.sort();
            v
        })
    };
    let pieces = of_reply(cx);
    assert_eq!(pieces.len(), 3, "words, the command, words");
    wb.update_in(cx, |t, w, cx| t.edit_reply(pieces[0].0, pieces[0].1, w, cx));
    cx.run_until_parked();
    assert_eq!(of_reply(cx).len(), 2, "the command and the editor");
    let text = wb.read_with(cx, |t, cx| {
        let e = t.msg_edit.as_ref().expect("still open");
        e.editor.read(cx).text().to_string()
    });
    assert_eq!(text, "First.\n\nDone.");
    wb.update_in(cx, |t, w, cx| {
        t.finish_msg_edit(clerse_theme::components::EditEnd::Cancel, w, cx);
    });
    cx.run_until_parked();
    assert_eq!(of_reply(cx), pieces, "cancelled: in pieces again");
}

#[gpui::test]
fn a_long_status_ends_in_an_ellipsis(cx: &mut TestAppContext) {
    use clerse_theme::components::{composer_status, status_words};
    let (_wb, cx) = open_live(cx);
    let mut drawn = |status: &str, error| {
        let words = status_words(status, error);
        let layout = words.layout().clone();
        cx.draw(
            gpui::point(px(0.), px(0.)),
            gpui::size(px(400.), px(40.)),
            |_, _| gpui::div().flex().w(px(400.)).child(composer_status(words)),
        );
        layout.text()
    };
    assert_eq!(drawn("btw: short", false), "btw: short");
    let long = "word ".repeat(60);
    for error in [false, true] {
        let got = drawn(&long, error);
        assert!(got.ends_with('\u{2026}') && got.len() < long.len(), "{got}");
        assert_eq!(got.starts_with("error"), error);
    }
}

fn chosen_height(
    cx: &mut TestAppContext,
    questions: serde_json::Value,
    answers: Option<serde_json::Value>,
    next_message: Option<&str>,
) -> Pixels {
    let mut m = live_model();
    let mut input = json!({ "questions": questions });
    if let Some(answers) = answers {
        input["answers"] = answers;
    }
    m.nodes[1].content.tools = vec![clerse_protocol::ToolCall {
        id: "q".into(),
        name: "AskUserQuestion".into(),
        kind: clerse_protocol::ToolKind::Question,
        input,
        result: Some(String::new()),
        ..Default::default()
    }];
    if let Some(text) = next_message {
        let mut next = node(3, Some(2), Role::User);
        next.content.text = text.into();
        m.nodes.push(next);
    }
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    let row = wb.read_with(cx, |t, _| {
        let threads = t.scene.windows.iter().filter_map(|w| match &w.body {
            Body::Thread { items, .. } => Some(items.iter()),
            _ => None,
        });
        let chose = |i: &&Item| matches!(i, Item::Tool(r) if r.verb == "You chose:");
        threads.flatten().find(chose).expect("a row").clone()
    });
    height_in_chat(cx, || {
        let none = None::<fn(usize) -> Vec<gpui::AnyElement>>;
        crate::chat::items::tool_view(
            &row,
            (14., AgentLook::Claude),
            "0",
            None,
            false,
            false,
            none,
        )
    })
}

fn whole_height(cx: &mut TestAppContext, text: String) -> Pixels {
    height_in_chat(cx.add_empty_window(), || {
        clerse_theme::components::text(14., clerse_theme::tokens::TEXT_SECONDARY)
            .whitespace_normal()
            .child(text)
            .into_any_element()
    })
}

fn height_in_chat(cx: &mut VisualTestContext, row: impl FnOnce() -> gpui::AnyElement) -> Pixels {
    cx.draw(
        gpui::point(px(0.), px(0.)),
        gpui::size(px(400.), px(400.)),
        |_, _| {
            let chat = gpui::div().flex().flex_col().w(px(400.)).child(row());
            gpui::div()
                .flex()
                .items_start()
                .child(chat.debug_selector(|| "answers".into()))
        },
    );
    cx.debug_bounds("answers").unwrap().size.height
}

fn asks(question: &str, label: &str) -> serde_json::Value {
    json!({"question": question, "header": question, "options": [{"label": label}]})
}

#[gpui::test]
fn long_answers_wrap_inside_the_chat(cx: &mut TestAppContext) {
    let two = json!([asks("Base", "Tomato"), asks("Sauce", "Pesto")]);
    let short = json!({"Base": "Tomato", "Sauce": "Pesto"});
    let one_line = chosen_height(cx, two.clone(), Some(short), None);
    let long = json!({"Base": "Tomato", "Sauce": "not too much of it ".repeat(9)});
    let long = chosen_height(cx, two, Some(long), None);
    assert!(long >= one_line * 2., "{long:?} {one_line:?}");
}

#[gpui::test]
fn one_answer_and_answers_in_the_next_message_stay_on_one_line(cx: &mut TestAppContext) {
    let words = "not too much of it ".repeat(9);
    let words = words.trim();
    let one = json!([asks("Sauce", "Pesto")]);
    let short = json!({"Sauce": "Pesto"});
    let one_line = chosen_height(cx, one.clone(), Some(short), None);
    let long = chosen_height(cx, one, Some(json!({ "Sauce": words })), None);
    assert!(long >= one_line * 2., "one long answer wraps: {long:?}");
    let whole = whole_height(cx, format!("You chose: \u{201c}{words}\u{201d}"));
    assert_eq!(long, whole, "one long answer is shown to its last word");
    let two = |sauce: &str| json!([asks("Base", "Tomato"), asks("Sauce", sauce)]);
    let next = |sauce: &str| format!("Base: Tomato\nSauce: {sauce}");
    let long = chosen_height(cx, two(words), None, Some(&next(words)));
    assert!(long >= one_line * 2., "a long next message wraps: {long:?}");
    let whole = whole_height(cx, format!("You chose: Tomato, {words}"));
    assert_eq!(long, whole, "a long next message is shown to its last word");
    let fits = chosen_height(cx, two("Pesto"), None, Some(&next("Pesto")));
    assert_eq!(fits, one_line, "only what fits stays on one line");
}

#[gpui::test]
fn a_diffs_head_keeps_its_gaps_and_ends_at_the_right(cx: &mut TestAppContext) {
    let (_wb, cx) = open_live(cx);
    for w in [230., 290., 700.] {
        cx.draw(
            gpui::point(px(0.), px(0.)),
            gpui::size(px(1600.), px(40.)),
            |_, _| {
                let head = clerse_theme::components::diff_head;
                let head = head("crates/clerse-ui/src/views/input.rs", w, false, 4, 5, 2);
                let row = gpui::div().w(clerse_theme::tokens::u(w)).child(head);
                gpui::div()
                    .flex()
                    .child(row.debug_selector(|| "row".into()))
            },
        );
        let row = cx.debug_bounds("row").unwrap();
        let k = row.size.width / px(w);
        let path = cx.debug_bounds("diff-path").unwrap();
        let counts = cx.debug_bounds("diff-counts").unwrap();
        let hunks = cx.debug_bounds("diff-hunks").unwrap();
        let gap = clerse_theme::tokens::DIFF_HEAD_GAP * k;
        assert!((counts.left() - path.right()).abs() >= px(gap - 1.), "{w}");
        assert!(hunks.left() - counts.right() >= px(gap - 1.), "{w}");
        let end = row.right() - hunks.right();
        assert!((end - px(10. * k)).abs() < px(1.), "{w}: {end:?}");
    }
}

#[gpui::test]
fn only_j_and_k_mark_a_message_and_a_chats_reply_has_no_mark(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = "Make the timeout configurable.".into();
    m.nodes[1].content.text = "Done: it reads the setting now.".into();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    let at = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, node| {
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            *l.node_of_item.iter().find(|(_, n)| **n == node).unwrap().0
        })
    };
    let (win, mine) = at(&wb, cx, 1);
    let (_, reply) = at(&wb, cx, 2);
    let marked = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| {
            let w = t.windows[&win].read(cx);
            [mine, reply].map(|i| w.mark(i))
        })
    };
    assert_eq!(marked(&wb, cx), [None, None], "nothing is marked at rest");
    assert!(cx.debug_bounds("message-mark").is_none());
    let sel = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    for item in [mine, reply] {
        let target = cx
            .debug_bounds(sel(if item == mine {
                format!("msg-{win}-{mine}")
            } else {
                format!("reply-{win}-{reply}")
            }))
            .expect("the message is drawn")
            .center();
        click(cx, target);
        assert_eq!(
            wb.read_with(cx, |t, _| t.cursor),
            Some((win, item)),
            "the click moved the cursor"
        );
        assert_eq!(marked(&wb, cx), [None, None], "a click marks nothing");
    }
    assert!(cx.debug_bounds("message-mark").is_none());
    cx.simulate_keystrokes("k");
    assert_eq!(wb.read_with(cx, |t, _| t.cursor), Some((win, mine)));
    assert_eq!(
        marked(&wb, cx),
        [Some(clerse_theme::components::MessageMark::Bar), None]
    );
    let bar = cx.debug_bounds("message-mark").expect("drawn");
    let row = cx
        .debug_bounds(sel(format!("msg-{win}-{mine}")))
        .expect("the message is drawn");
    let k = wb.read_with(cx, |t, cx| t.windows[&win].read(cx).drawn_scale());
    assert!(
        (f32::from(bar.size.width) - 3. * k).abs() <= 0.5,
        "{bar:?} at scale {k}"
    );
    assert!(
        bar.left() > row.left() + px(40.),
        "beside the bubble: {bar:?} in {row:?}"
    );
    cx.simulate_keystrokes("j");
    assert_eq!(wb.read_with(cx, |t, _| t.cursor), Some((win, reply)));
    assert_eq!(marked(&wb, cx), [None, None]);
}

fn failed_on_codex(
    cx: &mut TestAppContext,
    more: impl FnOnce(&mut Model),
) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[0].content.text = "Fix it".into();
    for n in &mut m.nodes {
        n.account_id = 4;
    }
    m.nodes[1].status = clerse_protocol::NodeStatus::Error;
    m.nodes[1].content.error = Some("You've hit your usage limit".into());
    more(&mut m);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    camera_saved(&wb, cx);
    land_rows(&wb, cx);
    (wb, cx)
}

fn resent_on(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> clerse_protocol::TurnOptions {
    match &sent(wb, cx)[..] {
        [
            Call::TurnResend {
                node_id: 1,
                options,
                ..
            },
        ] => options.clone(),
        calls => panic!("{calls:?}"),
    }
}

#[gpui::test]
fn retry_and_edit_run_on_what_the_text_box_shows(cx: &mut TestAppContext) {
    let (wb, cx) = failed_on_codex(cx, |_| {});
    click_on(cx, "composer-model");
    draw(cx);
    click_on(cx, "picker-account-0");
    draw(cx);
    click_on(cx, "picker-model-2");
    draw(cx);
    sent(&wb, cx);
    let shown = wb.read_with(cx, |t, _| t.controls.options(1));
    assert_eq!(shown.account_id, Some(1));
    assert!(shown.model.is_some());

    let cue = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let own = crate::app::picker::Own::first("");
            t.controls.composer(1, own).cue
        })
    };
    assert!(cue(cx).is_some(), "the next message reads the chat again");
    click_on(cx, "retry");
    assert_eq!(resent_on(&wb, cx), shown);
    assert_eq!(cue(cx), None, "said until something is sent");
    save_edit(&wb, cx);
    assert_eq!(resent_on(&wb, cx), shown);
}

fn save_edit(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let (w, i) = wb.read_with(cx, |t, _| {
        let of = &t.live_ref().unwrap().node_of_item;
        *of.iter().find(|(_, n)| **n == 1).unwrap().0
    });
    wb.update_in(cx, |t, window, cx| {
        t.start_msg_edit(w, i, window, cx);
        let editor = t.msg_edit.as_ref().unwrap().editor.clone();
        editor.update(cx, |e, cx| e.set_text("Fix it now", cx));
        t.finish_msg_edit(clerse_theme::components::EditEnd::Save, window, cx);
    });
}

#[gpui::test]
fn the_folder_is_asked_about_the_cli_that_a_retry_goes_to(cx: &mut TestAppContext) {
    use clerse_protocol::{Driver, FolderChoice, RpcError};
    let ways = [
        (1, "picker-account-2", Driver::Antigravity),
        (4, "picker-account-0", Driver::Claude),
    ];
    for ((ran_on, pick, driver), edit) in ways.into_iter().flat_map(|w| [(w, false), (w, true)]) {
        let says = format!("{ran_on} to {driver:?}, edit: {edit}");
        let (wb, cx) = failed_on_codex(cx, |m| {
            for n in &mut m.nodes {
                n.account_id = ran_on;
            }
        });
        for sel in ["composer-model", pick, "picker-model-0"] {
            click_on(cx, sel);
            draw(cx);
        }
        sent(&wb, cx);
        match edit {
            true => save_edit(&wb, cx),
            false => click_on(cx, "retry"),
        }
        let calls = sent(&wb, cx);
        let [again @ Call::TurnResend { .. }] = &calls[..] else {
            panic!("{says}: {calls:?}");
        };
        let mut answered = |call: &Call, with| {
            wb.update_in(cx, |t, w, cx| {
                let mut next = vec![];
                t.with_live(w, cx, |l| {
                    next = l.model.on_response(call, with);
                    l.dirty = true;
                });
                next
            })
        };
        let get = Call::FolderGet {
            project_id: 1,
            path: Some("/w".into()),
            driver,
        };
        let why = RpcError::folder_question(driver, "/w", "ask");
        assert_eq!(
            answered(again, Err(why)),
            std::slice::from_ref(&get),
            "{says}"
        );
        let mut record = json!({"project_id": 1, "driver": driver, "seen": "ab",
            "files": ["AGENTS.md"], "found": [], "problems": []});
        assert_eq!(answered(&get, Ok(record.clone())), [], "{says}");
        draw(cx);
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(
                crate::state::MODAL_GRACE_MS + 50,
            ));
        click_on(cx, "folder-yes-1");
        let yes = Call::FolderAnswer {
            project_id: 1,
            path: Some("/w".into()),
            driver,
            answer: FolderChoice::Yes,
            seen: Some("ab".into()),
        };
        assert_eq!(sent(&wb, cx), std::slice::from_ref(&yes), "{says}");
        record["answer"] = json!("yes");
        let next = wb.update_in(cx, |t, w, cx| {
            let mut next = vec![];
            t.with_live(w, cx, |l| next = l.model.on_response(&yes, Ok(record)));
            next
        });
        assert_eq!(next, calls, "{says}");
        draw(cx);
        assert_eq!(cx.debug_bounds("folder-yes-1"), None, "{says}");
    }
}

#[gpui::test]
fn retry_without_a_pick_runs_on_the_chats_own_account(cx: &mut TestAppContext) {
    let (wb, cx) = failed_on_codex(cx, |_| {});
    click_on(cx, "retry");
    assert_eq!(resent_on(&wb, cx).account_id, Some(4));

    let on_claude = |m: &mut Model| {
        let more = [
            node(3, Some(2), Role::User),
            node(4, Some(3), Role::Assistant),
        ];
        m.nodes.extend(more);
    };
    let (wb, cx) = failed_on_codex(cx, on_claude);
    click_on(cx, "retry");
    assert_eq!(resent_on(&wb, cx).account_id, Some(1));
}

fn card_outside(wb: &Entity<Workbench>, cx: &mut VisualTestContext, tool: usize) {
    let mut card = a_view(1, tool_item(wb, cx, tool));
    card.linked_id = Some(2);
    card.place = Some(clerse_protocol::ViewPlace {
        x: 2000.,
        y: 0.,
        w: 420.,
        h: 300.,
    });
    view_answer(wb, cx, card);
}

fn fold_ends(cx: &mut VisualTestContext) {
    let folds = std::time::Duration::from_millis(clerse_theme::motion::TOOL_FOLD.ms + 20);
    cx.executor().advance_clock(folds);
}

fn line_painted_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Pixels {
    wb.update(cx, |t, cx| {
        t.last.borrow_mut().clear();
        cx.notify();
    });
    draw(cx);
    let chat = drawn(cx, "win-1".into()).expect("the chat");
    wb.read_with(cx, |t, _| {
        let last = t.last.borrow();
        let [from_top] = last.values().copied().collect::<Vec<_>>()[..] else {
            panic!("one line: {last:?}")
        };
        chat.top() + px(from_top * t.camera.zoom)
    })
}

#[gpui::test]
fn the_line_of_a_linked_card_starts_at_the_row_that_made_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    for (id, command) in [("t0", "ls"), ("t1", "pwd")] {
        tool_ran(&wb, cx, id, "Bash", json!({ "command": command }));
    }
    wb.update(cx, |t, _| {
        let nodes = &mut t.live_mut().unwrap().model.nodes;
        let reply = nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.status = clerse_protocol::NodeStatus::Done;
        reply.content.text = "Both ran.".into();
    });
    card_outside(&wb, cx, 1);
    let starts_at = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, _| {
            let drawn = t.scene.links.iter().filter(|l| t.scene.line_drawn(l));
            let [line] = &drawn.collect::<Vec<_>>()[..] else {
                panic!("one line: {:?}", t.scene.links)
            };
            t.anchors.borrow()[&Anchor::Line(line.from_win, line.to_win)].center()
        })
    };
    let at = starts_at(cx);
    let row = drawn(cx, "tool-1-2-1".into()).expect("the second row");
    assert!(row.contains(&at), "{at:?} in {row:?}");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.tools_min = true;
        l.dirty = true;
    });
    draw(cx);
    fold_ends(cx);
    let at = starts_at(cx);
    let reply = drawn(cx, "reply-1-0".into()).expect("the reply");
    assert!(reply.contains(&at), "{at:?} in {reply:?}");
}

#[gpui::test]
fn the_text_of_a_narrow_chat_has_the_same_room_on_both_sides(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    tool_ran(&wb, cx, "t0", "Bash", json!({"command": "ls"}));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.status = clerse_protocol::NodeStatus::Done;
        l.ui.win_size.insert(1, (480., 900.));
        l.dirty = true;
    });
    draw(cx);
    let chat = drawn(cx, "win-1".into()).expect("the chat");
    let text = drawn(cx, "reply-1-0".into()).expect("the reply");
    let (left, right) = (text.left() - chat.left(), chat.right() - text.right());
    assert!((left - right).abs() < px(1.), "{left} left, {right} right");
}

fn rows_open_what_their_calls_made(full: bool, cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2400.), px(1300.)));
    let made = |of: NodeId| {
        let input = json!({"file_path": "/w/a.rs", "old_string": "a", "new_string": "b"});
        json!([
            {"id": format!("b{of}"), "name": "Bash", "kind": "command", "input": {"command": "ls"}, "result": "a.rs"},
            {"id": format!("e{of}"), "name": "Edit", "kind": "edit", "input": input, "result": "ok"},
            {"id": format!("r{of}"), "name": "Read", "kind": "read", "input": {"file_path": "/w/b.rs"}, "result": "x"},
        ])
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        let node = said(4, Some(3), Role::Assistant, "Done.");
        l.model.apply(Event::NodeCreated { node });
        for n in l.model.nodes.iter_mut().filter(|n| [2, 4].contains(&n.id)) {
            n.content.text = "Done.".into();
            n.content.tools = serde_json::from_value(made(n.id)).unwrap();
        }
        l.dirty = true;
    });
    super::sections::settle(&wb, cx);
    let folds = std::time::Duration::from_millis(clerse_theme::motion::TOOL_UNFOLD.ms + 100);
    for (win, reply) in [(1, 2), (3, 4)] {
        if full {
            wb.update_in(cx, |t, w, cx| t.toggle_expand(win, w, cx));
            super::sections::settle(&wb, cx);
        }
        for folded in [false, true] {
            if folded {
                wb.update(cx, |t, _| {
                    let l = t.live_mut().unwrap();
                    l.ui.tools_min = true;
                    l.dirty = true;
                });
                draw(cx);
                cx.executor().advance_clock(folds);
                click_on(cx, sel(format!("tools-unfold-{win}-0")));
                cx.executor().advance_clock(folds);
                draw(cx);
            }
            for (i, call) in ["b", "e", "r"].into_iter().enumerate() {
                sent(&wb, cx);
                click_on(cx, sel(format!("tool-{win}-{}-{i}", i + 1)));
                let calls = sent(&wb, cx);
                let id = format!("{call}{reply}");
                let opens = |c: &Call| matches!(c, Call::ViewCreate { item, .. } if item.tool_use_id.as_ref() == Some(&id));
                assert!(
                    calls.iter().any(opens),
                    "{id} in {win}, folded first {folded}: {calls:?}"
                );
            }
        }
        if full {
            wb.update_in(cx, |t, w, cx| t.toggle_expand(win, w, cx));
            super::sections::settle(&wb, cx);
        }
    }
}

#[gpui::test]
fn a_row_opens_what_its_call_made_in_a_tiled_chat_and_its_branch(cx: &mut TestAppContext) {
    rows_open_what_their_calls_made(false, cx);
}

#[gpui::test]
fn a_row_opens_what_its_call_made_in_full_screen(cx: &mut TestAppContext) {
    rows_open_what_their_calls_made(true, cx);
}

#[gpui::test]
fn the_line_of_a_folded_call_starts_at_the_words_below_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    for (id, command) in [("t0", "ls"), ("t1", "pwd")] {
        tool_ran(&wb, cx, id, "Bash", json!({ "command": command }));
    }
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.tools_min = true;
        let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.status = clerse_protocol::NodeStatus::Done;
        reply.content.text = "Both ran.".into();
        for t in &mut reply.content.tools {
            t.text_offset = Some(0);
        }
    });
    card_outside(&wb, cx, 1);
    draw(cx);
    fold_ends(cx);
    let y = line_painted_at(&wb, cx);
    let words = drawn(cx, "reply-1-1".into()).expect("the words under the wrenches");
    assert!(words.top() < y && y < words.bottom(), "{y:?} in {words:?}");
}

#[gpui::test]
fn the_line_of_a_card_stays_at_its_own_row_while_the_rows_fold(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_live(cx);
    for (id, command) in [("t0", "ls"), ("t1", "pwd")] {
        tool_ran(&wb, cx, id, "Bash", json!({ "command": command }));
    }
    wb.update(cx, |t, _| {
        let nodes = &mut t.live_mut().unwrap().model.nodes;
        let reply = nodes.iter_mut().find(|n| n.id == 2).unwrap();
        reply.status = clerse_protocol::NodeStatus::Done;
        reply.content.text = "Both ran.".into();
        for t in &mut reply.content.tools {
            t.text_offset = Some(0);
        }
    });
    for (view, tool, y) in [(1, 0, 0.), (2, 1, 400.)] {
        let mut card = a_view(view, tool_item(&wb, cx, tool));
        card.linked_id = Some(2);
        card.place = Some(clerse_protocol::ViewPlace {
            x: 2000.,
            y,
            w: 420.,
            h: 300.,
        });
        view_answer(&wb, cx, card);
    }
    super::clear::later(cx, 1000);
    let lines = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            t.last.borrow_mut().clear();
            cx.notify();
        });
        draw(cx);
        let chat = drawn(cx, "win-1".into()).expect("the chat");
        let mut lines = wb.read_with(cx, |t, _| {
            let at = |y: &f32| chat.top() + px(y * t.camera.zoom);
            t.last.borrow().values().map(at).collect::<Vec<_>>()
        });
        lines.sort_by(|a, b| a.partial_cmp(b).unwrap());
        lines
    };
    let own_rows = |when: &str, cx: &mut VisualTestContext| {
        let lines = lines(cx);
        let rows = ["tool-1-0-0", "tool-1-1-1"].map(|r| drawn(cx, r.into()).expect(r));
        assert_eq!(lines.len(), 2, "{when}: {lines:?}");
        for (y, row) in lines.iter().zip(rows) {
            assert!(row.top() < *y && *y < row.bottom(), "{when}: {y:?} {row:?}");
        }
    };
    own_rows("before", cx);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.ui.tools_min = true;
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    let folds =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).in_hold());
    assert!(folds(cx), "the fold plays");
    own_rows("while they fold", cx);
    super::clear::later(cx, 300);
    assert!(!folds(cx), "the fold is over");
    let ys = lines(cx);
    let words = drawn(cx, "reply-1-1".into()).expect("the words");
    let inside = |y: &Pixels| words.top() < *y && *y < words.bottom();
    assert!(!ys.is_empty() && ys.iter().all(inside), "{ys:?} {words:?}");
}

#[gpui::test]
fn the_line_of_a_call_in_an_open_group_starts_at_its_own_row(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let nodes = &mut t.live_mut().unwrap().model.nodes;
        nodes.iter_mut().find(|n| n.id == 2).unwrap().status =
            clerse_protocol::NodeStatus::Streaming;
    });
    tool_runs(&wb, cx, "t0", "Read", json!({"file_path": "a.rs"}));
    tool_ran(&wb, cx, "t1", "Read", json!({"file_path": "b.rs"}));
    card_outside(&wb, cx, 1);
    let y = line_painted_at(&wb, cx);
    let row = drawn(cx, "tool-1-1-1".into()).expect("the row of b.rs");
    assert!(row.top() < y && y < row.bottom(), "{y:?} in {row:?}");
}

#[gpui::test]
fn a_chat_with_a_small_text_box_has_the_same_room_on_both_sides(cx: &mut TestAppContext) {
    let (_wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let chat = drawn(cx, "win-3".into()).expect("a chat that is not selected");
    let text = drawn(cx, "reply-3-0".into()).expect("its reply");
    let (left, right) = (text.left() - chat.left(), chat.right() - text.right());
    assert!((left - right).abs() < px(1.), "{left} left, {right} right");
}

#[gpui::test]
fn the_row_of_an_edit_hides_and_shows_its_card_in_the_demo(cx: &mut TestAppContext) {
    let (_wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    for shown in [true, false, true] {
        assert_eq!(drawn(cx, "win-7".into()).is_some(), shown, "the diff");
        click_on(cx, "tool-1-6-0");
        draw(cx);
    }
}
