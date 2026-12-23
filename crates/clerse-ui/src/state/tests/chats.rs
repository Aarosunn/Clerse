use super::*;

#[test]
fn chips_ride_the_next_send_and_come_back_when_it_fails() {
    let mut m = model();
    m.upsert(node(5, Some(3), Role::Assistant));
    m.select(Some(2));
    m.attach(att("a.rs"));
    m.attach(att("b.rs"));
    m.remove_attachment(0);
    let calls = m.submit("hi");
    let [Call::TurnSend { attachments, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(attachments, &vec![att("b.rs")]);
    assert!(m.attachments.is_empty(), "taken by the send");
    // The daemon refused: prompt and chips go back for another try.
    m.on_send_failed(&calls[0]);
    let back = Message {
        text: "hi".into(),
        files: vec![att("b.rs")],
    };
    assert_eq!(m.returned, [(5, back)]);
}

#[test]
fn side_questions_arm_ask_list_delete_and_branch() {
    let mut m = model();
    m.select(Some(2));
    // Arming (attach menu); Enter asks about the selected message instead of sending a turn.
    m.arm_btw();
    assert!(m.btw_armed && m.mode == Mode::Insert);
    assert_eq!(
        m.submit("why?"),
        vec![Call::AsideAsk {
            node_id: 2,
            prompt: "why?".into()
        }]
    );
    assert!(!m.btw_armed && m.mode == Mode::Normal);
    // Esc disarms.
    m.arm_btw();
    press(&mut m, &["escape"]);
    assert!(!m.btw_armed);
    // The answer streams in by event and the list reply fills the history.
    m.apply(Event::AsideUpdated {
        aside: aside(5, Some(2), NodeStatus::Streaming),
    });
    m.apply(Event::AsideDelta {
        aside_id: 5,
        text: "ab".into(),
        offset: None,
    });
    m.apply(Event::AsideDelta {
        aside_id: 5,
        text: "c".into(),
        offset: None,
    });
    assert_eq!(m.asides[0].content.text, "abc");
    // Finishing shows the answer on the status line once.
    let mut done = aside(5, Some(2), NodeStatus::Done);
    done.content.text = "It is\nfour.".into();
    m.apply(Event::AsideUpdated { aside: done });
    assert_eq!(m.status, "btw: It is four.");
    m.on_response(
        &Call::AsideList { project_id: 1 },
        Ok(json!([
            aside(7, Some(2), NodeStatus::Done),
            aside(5, Some(2), NodeStatus::Done),
            aside(6, Some(3), NodeStatus::Done)
        ])),
    );
    // Delete (the history View's button; no key any more) is undoable.
    assert_eq!(m.delete_aside(7), vec![Call::AsideDelete { aside_id: 7 }]);
    m.on_response(&Call::AsideDelete { aside_id: 7 }, Ok(Value::Null));
    assert!(m.asides.iter().all(|a| a.id != 7));
    // Turn into branch resumes the btw's session on the daemon (aside.branch), no re-ask.
    assert_eq!(m.aside_branch(5), vec![Call::AsideBranch { aside_id: 5 }]);
    // Another project's asides never show.
    let mut other = aside(8, Some(2), NodeStatus::Done);
    other.project_id = 2;
    m.apply(Event::AsideUpdated { aside: other });
    assert!(m.asides.iter().all(|a| a.id != 8));
}

// ---------- Views, plans, branches, closed chats, btw ----------

fn view(id: clerse_protocol::ViewId) -> clerse_protocol::View {
    clerse_protocol::View {
        id,
        project_id: 1,
        node_id: Some(2),
        linked_id: None,
        state: clerse_protocol::ViewState::Open,
        item: clerse_protocol::ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "n".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
        },
        place: None,
        call: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn task(id: &str, status: clerse_protocol::TaskStatus) -> PlanTask {
    PlanTask {
        id: id.into(),
        subject: format!("step {id}"),
        description: String::new(),
        active_form: None,
        status,
    }
}

#[test]
fn views_and_the_canvas_layout_load_and_follow_events() {
    let mut m = model();
    assert_eq!(m.layout, None, "not loaded yet");
    m.on_response(&Call::ViewList { project_id: 1 }, Ok(json!([view(5)])));
    let layout = CanvasLayout {
        sections: vec![],
        camera: Some(clerse_protocol::Camera {
            x: 1.,
            y: 2.,
            zoom: 1.,
        }),
        windows: vec![],
    };
    m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(layout)));
    assert_eq!(m.layout, Some(layout));
    m.apply(Event::ViewUpdated { view: view(7) });
    let mut v5 = view(5);
    v5.state = clerse_protocol::ViewState::Minimised;
    m.apply(Event::ViewUpdated { view: v5.clone() });
    assert_eq!(m.views, vec![v5, view(7)]);
    m.apply(Event::ViewDeleted { view_id: 5 });
    assert_eq!(m.views, vec![view(7)]);
    // Another project's View is not ours.
    let mut other = view(9);
    other.project_id = 2;
    m.apply(Event::ViewUpdated { view: other });
    assert_eq!(m.views.len(), 1);
}

#[test]
fn node_deleted_drops_the_subtree_and_selection_moves_to_its_parent() {
    let mut m = model(); // 1 -> 2 -> {3, 4}
    m.select(Some(3));
    m.plans.insert(3, vec![]);
    m.apply(Event::NodeDeleted { node_id: 2 });
    assert_eq!(ids(&m), vec![1]);
    assert_eq!(m.selected, Some(1));
    assert!(m.plans.is_empty());
    // node.restore's answer brings them back (node_created events do the same).
    m.on_response(
        &Call::NodeRestore { node_id: 2 },
        Ok(json!([
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User)
        ])),
    );
    assert_eq!(ids(&m), vec![1, 2, 3]);
}

#[test]
fn plans_load_per_task_tip_and_follow_plan_updated() {
    use clerse_protocol::TaskStatus::*;
    let mut m = model(); // 1 -> 2 -> {3, 4}
    let mut nodes = m.nodes.clone();
    nodes.iter_mut().find(|n| n.id == 2).unwrap().content.tools = vec![ToolCall {
        name: "TaskCreate".into(),
        ..Default::default()
    }];
    nodes.push(node(5, None, Role::User)); // a chat with no Task tool: no plan.get
    let calls = m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert_eq!(
        calls,
        vec![Call::PlanGet { node_id: 3 }, Call::PlanGet { node_id: 4 }]
    );
    m.on_response(
        &Call::PlanGet { node_id: 3 },
        Ok(json!([task("1", InProgress)])),
    );
    m.on_response(&Call::PlanGet { node_id: 4 }, Ok(json!([])));
    assert_eq!(m.plan_at(3).unwrap()[0].status, InProgress);
    assert_eq!(m.plan_at(4), None, "an empty answer stores nothing");
    m.apply(Event::PlanUpdated {
        node_id: 2,
        tasks: vec![task("1", Completed)],
    });
    assert_eq!(
        m.plan_at(4).unwrap()[0].status,
        Completed,
        "nearest ancestor"
    );
    assert_eq!(m.plan_at(3).unwrap()[0].status, InProgress, "its own copy");
}

/// `/clear` makes a chat of the branch: the plan it goes on with is above it no more. It is kept, at
/// every attempt at its first message, and asked for after a load.
#[test]
fn a_branch_cut_loose_by_clear_keeps_its_plan() {
    use clerse_protocol::TaskStatus::*;
    let mut m = model(); // 1 -> 2 -> {3, 4}
    m.plans.insert(2, vec![task("1", InProgress)]);
    let mut cut = m.nodes.iter().find(|n| n.id == 4).unwrap().clone();
    cut.parent_id = None;
    cut.content.detached_from = Some(1);
    m.apply(Event::NodeUpdated { node: cut });
    let mut retry = node(5, None, Role::User);
    retry.content.resend_of = Some(4);
    m.apply(Event::NodeCreated { node: retry });
    let mut afresh = node(6, Some(5), Role::User);
    afresh.content.session_epoch = 1;
    m.apply(Event::NodeCreated { node: afresh });
    let has = |m: &Model, id| m.plan_at(id).map(|p| p[0].status);
    assert_eq!([4, 5].map(|n| has(&m, n)), [Some(InProgress); 2]);
    assert_eq!(has(&m, 6), None, "after its own `/clear`");
    // The two are apart from now on.
    m.apply(Event::PlanUpdated {
        node_id: 2,
        tasks: vec![task("1", Completed)],
    });
    assert_eq!(has(&m, 4), Some(InProgress));

    let nodes = m.nodes.clone();
    let calls = m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert_eq!(calls, [Call::PlanGet { node_id: 4 }], "no Task tool in it");
}

/// C28: one chat closed from the canvas and from the Hub at once (two equal `chat.canvas`
/// calls in flight): the daemon's answers pair by request id, so the refused one leaves its own
/// surface's stack and the one that went through stays undoable.
#[test]
fn equal_calls_from_two_surfaces_settle_by_request_id() {
    let mut m = model();
    m.upsert(node(20, None, Role::User));
    let close = Call::ChatCanvas {
        node_id: 1,
        off_canvas: true,
    };
    assert_eq!(m.close_chat(1), std::slice::from_ref(&close));
    let t = m.batch_tokens(std::slice::from_ref(&close));
    m.on_sent(1, t[0]);
    m.view = View::Menu;
    assert_eq!(m.close_chat(1), std::slice::from_ref(&close));
    let t = m.batch_tokens(std::slice::from_ref(&close));
    m.on_sent(2, t[0]);
    m.on_answer(2, &close, Err(rpc(ErrorCode::Internal)));
    m.on_answer(1, &close, Ok(json!(null)));
    assert!(m.undo().is_empty(), "the Hub's close was refused");
    m.view = View::Canvas;
    assert_eq!(m.undo().len(), 1, "the canvas's close went through");
}

/// Branch 3 of the model was made just now: that is the newest undo step.
fn branch_3_made(m: &mut Model) {
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: Some(2),
        message_id: None,
        options: Default::default(),
    };
    let mut head = m.nodes.iter().find(|n| n.id == 3).unwrap().clone();
    head.content.branch_head = true;
    m.on_response(&made, Ok(json!(head)));
}

#[test]
fn deletes_and_close_are_undone_and_redone_with_their_calls() {
    let mut m = model();
    m.upsert(node(20, None, Role::User));
    branch_3_made(&mut m);
    assert_eq!(m.delete_aside(8), vec![Call::AsideDelete { aside_id: 8 }]);
    assert_eq!(
        m.close_chat(1),
        vec![Call::ChatCanvas {
            node_id: 1,
            off_canvas: true
        }]
    );
    assert_eq!(
        m.undo(),
        vec![Call::ChatCanvas {
            node_id: 1,
            off_canvas: false
        }]
    );
    assert_eq!(m.status, "undid close chat");
    assert_eq!(m.undo(), vec![Call::AsideRestore { aside_id: 8 }]);
    assert_eq!(m.redo(), vec![Call::AsideDelete { aside_id: 8 }]);
    // A refused delete is forgotten: the next undo skips it.
    m.on_response(
        &Call::AsideDelete { aside_id: 8 },
        Err(rpc(ErrorCode::NotFound)),
    );
    assert_eq!(m.undo(), vec![Call::NodeDelete { node_id: 3 }]);
    assert_eq!(m.undo(), vec![]);
    assert_eq!(m.status, "nothing to undo");
    // The Hub has its own stack.
    m.view = View::Menu;
    assert_eq!(m.redo(), vec![]);
    // Offline nothing is recorded.
    m.view = View::Canvas;
    m.on_disconnected("test");
    assert_eq!(m.delete_aside(5), vec![]);
}

#[test]
fn a_labelled_layout_save_is_undoable_and_shows_at_once() {
    let mut m = model();
    let at = |x: f64| CanvasLayout {
        sections: vec![],
        camera: None,
        windows: vec![clerse_protocol::WindowPlacement {
            kind: clerse_protocol::WindowKind::Chat,
            id: 1,
            x,
            y: 0.,
            w: 100.,
            h: 100.,
        }],
    };
    m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(at(0.))));
    let calls = m.set_layout(at(50.), Some("move chat"));
    assert_eq!(
        calls,
        vec![Call::CanvasSet {
            project_id: 1,
            layout: at(50.)
        }]
    );
    assert_eq!(m.layout, Some(at(50.)));
    m.set_layout(at(60.), None); // a plain save is not an undo step
    m.undo();
    assert_eq!(m.layout, Some(at(0.)), "the layout before the move");
    m.redo();
    assert_eq!(m.layout, Some(at(50.)));
}

/// Nothing goes over the stored canvas before the daemon has said what it is: not on a first
/// open, not after a reconnect, not from an answer that does not read.
#[test]
fn no_layout_is_saved_before_the_stored_one_is_in() {
    let get = Call::CanvasGet { project_id: 1 };
    let at = |x| CanvasLayout {
        camera: Some(clerse_protocol::Camera { x, y: 0., zoom: 1. }),
        ..Default::default()
    };
    let mut m = model();
    m.layout = None; // just opened
    assert_eq!(m.set_layout(at(1.), None), vec![]);
    assert_eq!(m.layout, None);
    m.on_response(&get, Ok(json!(at(2.))));
    assert!(m.layout_came);
    assert_eq!(m.set_layout(at(3.), None).len(), 1);

    m.on_disconnected("test");
    m.on_connected();
    assert_eq!(m.set_layout(at(4.), None), vec![], "asked, not answered");
    assert_eq!(m.layout, Some(at(3.)), "the known one shows meanwhile");
    // Another window moved it meanwhile.
    m.on_response(&get, Ok(json!(at(5.))));
    assert_eq!(m.layout, Some(at(5.)));
    assert_eq!(m.set_layout(at(6.), None).len(), 1);

    m.on_response(&get, Ok(json!({"sections": 7})));
    assert_eq!(
        m.set_layout(at(7.), None),
        vec![],
        "unreadable is not empty"
    );
}

/// Two windows on one workspace: this one's change came after the other's. It is put on top of
/// that, with all that was on its way, and its undo step stays.
#[test]
fn a_change_refused_after_another_windows_goes_on_top_of_it() {
    let place = |id, x| clerse_protocol::WindowPlacement {
        kind: clerse_protocol::WindowKind::Chat,
        id,
        x,
        y: 0.,
        w: 100.,
        h: 100.,
    };
    let canvas = |windows: &[_], x| CanvasLayout {
        camera: Some(clerse_protocol::Camera { x, y: 0., zoom: 1. }),
        windows: windows.to_vec(),
        ..Default::default()
    };
    let get = Call::CanvasGet { project_id: 1 };
    let conflict = || Err(RpcError::new(ErrorCode::Conflict, ""));
    let mut m = model();
    m.on_response(&get, Ok(json!(canvas(&[place(1, 0.), place(2, 0.)], 0.))));
    let moved = m.set_layout(canvas(&[place(1, 50.), place(2, 0.)], 0.), Some("move"));
    let panned = m.set_layout(canvas(&[place(1, 50.), place(2, 0.)], 9.), None);
    let status = m.status.clone();
    assert_eq!(m.on_response(&moved[0], conflict()), vec![get.clone()]);
    assert_eq!(m.on_response(&panned[0], conflict()), vec![], "asked once");
    assert_eq!(m.status, status, "nothing to tell the user");

    // The other window moved 2 and added 3.
    let theirs = canvas(&[place(1, 0.), place(2, 70.), place(3, 0.)], 4.);
    let both = canvas(&[place(1, 50.), place(2, 70.), place(3, 0.)], 9.);
    let again = m.on_response(&get, Ok(json!(theirs)));
    let set = |layout: &CanvasLayout| Call::CanvasSet {
        project_id: 1,
        layout: layout.clone(),
    };
    assert_eq!(again, vec![set(&both)]);
    assert_eq!(m.layout, Some(both.clone()));
    assert!(m.layout_came);
    m.on_response(&again[0], Ok(json!(null)));
    let back = canvas(&[place(1, 0.), place(2, 70.), place(3, 0.)], 9.);
    assert_eq!(m.undo(), vec![set(&back)], "only this window's move");
    // Read again without a change of its own: what is there, and nothing to save.
    assert_eq!(m.on_response(&get, Ok(json!(theirs))), vec![]);
    assert_eq!(m.layout, Some(theirs));
}

/// What a window stores by itself (a tile opened) comes from its copy of the layout: when that is
/// old, the other window's arrangement stands. What its user did goes on top as before.
#[test]
fn a_window_nobody_touched_takes_nothing_back() {
    let section = |w: f64, chat_w: f64| {
        let home = crate::canvas::section::Home::new((860., 900.), false);
        clerse_protocol::SectionLayout {
            w,
            chat_w,
            ..home.layout(1, (0., 0.))
        }
    };
    let canvas = |s: &clerse_protocol::SectionLayout, x| CanvasLayout {
        camera: Some(clerse_protocol::Camera { x, y: 0., zoom: 1. }),
        sections: vec![s.clone()],
        ..Default::default()
    };
    let get = Call::CanvasGet { project_id: 1 };
    let conflict = || Err(RpcError::new(ErrorCode::Conflict, ""));
    let (stored, opened) = (section(800., 400.), section(900., 400.));
    let theirs = canvas(&section(900., 300.), 5.);

    let mut m = model();
    m.on_response(&get, Ok(json!(canvas(&stored, 0.))));
    let own = m.restore_sections(vec![opened.clone()]);
    assert_eq!(own.len(), 1);
    assert_eq!(m.on_response(&own[0], conflict()), vec![get.clone()]);
    assert_eq!(m.on_response(&get, Ok(json!(theirs))), vec![]);
    assert_eq!(m.layout, Some(theirs.clone()));

    // The user resized it as well, before or after.
    let resized = section(900., 500.);
    for user_first in [true, false] {
        let mut m = model();
        m.on_response(&get, Ok(json!(canvas(&stored, 0.))));
        let step = |m: &mut Model| m.arrange(&[], std::slice::from_ref(&resized), Some("resize"));
        let sent = if user_first {
            let sent = step(&mut m);
            m.restore_sections(vec![section(950., 500.)]);
            sent
        } else {
            let sent = m.restore_sections(vec![opened.clone()]);
            step(&mut m);
            sent
        };
        let own = m.layout.clone().unwrap().sections;
        m.on_response(&sent[0], conflict());
        let again = m.on_response(&get, Ok(json!(theirs)));
        let [Call::CanvasSet { layout, .. }] = &again[..] else {
            panic!("{again:?}")
        };
        assert_eq!(layout.sections, own);
        assert_eq!(layout.camera, theirs.camera, "nobody moved it here");
    }
}

#[test]
fn a_labelled_layout_save_offline_changes_nothing() {
    let mut m = model();
    let at = CanvasLayout::default();
    m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(at)));
    m.on_disconnected("test");
    let moved = CanvasLayout {
        windows: vec![clerse_protocol::WindowPlacement {
            kind: clerse_protocol::WindowKind::Chat,
            id: 1,
            x: 50.,
            y: 0.,
            w: 100.,
            h: 100.,
        }],
        ..at.clone()
    };
    assert_eq!(m.set_layout(moved, Some("move chat")), vec![]);
    assert_eq!((m.layout, m.status.as_str()), (Some(at), "not connected"));
}

#[test]
fn the_hub_loads_the_inbox_and_a_resolved_request_leaves_it() {
    let mut m = model();
    assert!(m.menu_refresh().contains(&Call::InboxList { since: 0 }));
    let req = permission("r1", "Bash", json!({"command": "ls"}));
    m.on_response(
        &Call::InboxList { since: 0 },
        Ok(json!({"pending": [req], "decided": []})),
    );
    assert_eq!(m.permissions.len(), 1);
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: "allowed".into(),
        tool_use_id: None,
        outcome: Some(PermissionOutcome::Allowed),
        resolved_at: Some(9),
        message: None,
    });
    assert!(m.permissions.is_empty());

    // review-p4: our own answer arrives before the broadcast event (the daemon writes the RPC
    // answer first); the request still leaves and the card's keys end.
    let mut m = model();
    m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
    let calls = m.key("y");
    m.on_response(&calls[0], Ok(json!({})));
    m.apply(Event::PermissionResolved {
        request_id: "r2".into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: "allowed".into(),
        tool_use_id: None,
        outcome: Some(PermissionOutcome::Allowed),
        resolved_at: Some(10),
        message: None,
    });
    assert!(m.permissions.is_empty());
    assert_eq!(m.mode, Mode::Normal);
}

/// A branch made at the chat's newest reply is that reply's only child: it is a window of its own
/// all the same, and the chat's next turn is the main line.
#[test]
fn a_branch_is_a_window_even_as_an_only_child() {
    let mut m = model();
    m.upsert(node(5, Some(4), Role::Assistant));
    m.upsert(heads_branch(node(6, Some(5), Role::User)));
    m.upsert(node(7, Some(6), Role::Assistant));
    let heads: Vec<_> = crate::derive::threads(&m.nodes)
        .iter()
        .map(|t| t.head)
        .collect();
    assert!(heads.contains(&6), "{heads:?}");
    // The next prompt from reply 5 is the main line, not a branch.
    m.upsert(node(8, Some(5), Role::User));
    let threads = crate::derive::threads(&m.nodes);
    let has = |t: &crate::derive::Thread, id| t.nodes.iter().any(|&i| m.nodes[i].id == id);
    let main = threads.iter().find(|t| has(t, 5)).unwrap();
    assert!(has(main, 8) && !has(main, 6));
}

/// A branch made at a chat's first message has no parent, like the chat: it is a branch of it in
/// everything that asks, and so is a retry of its first message. `/clear` makes it a chat.
#[test]
fn a_branch_at_the_first_message_is_no_second_chat() {
    let mut m = model();
    let mut head = heads_branch(node(5, None, Role::User));
    head.content.branch_of = Some(1);
    head.content.replaced = true;
    let mut retry = node(7, None, Role::User);
    retry.content.resend_of = Some(5);
    for n in [
        head.clone(),
        node(6, Some(5), Role::Assistant),
        retry,
        node(8, Some(7), Role::Assistant),
    ] {
        m.upsert(n);
    }
    let roots = |m: &Model| m.chat_roots().iter().map(|n| n.id).collect::<Vec<_>>();
    assert_eq!((roots(&m), m.open_root_chat_count()), (vec![1], 1));
    assert_eq!([6, 7, 8].map(|n| m.root_of(n)), [Some(1); 3]);
    assert_eq!(m.chat_newest(1), Some(8));
    let threads = crate::derive::threads(&m.nodes);
    let of: Vec<_> = threads.iter().map(|t| (t.head, t.from)).collect();
    assert!(
        of.contains(&(1, None)) && of.contains(&(5, Some(1))),
        "{of:?}"
    );

    let mut detached = head.clone();
    detached.content.detached_from = Some(1);
    m.upsert(detached);
    assert_eq!(roots(&m), [1, 5]);
    assert_eq!(m.root_of(8), Some(5));
    m.upsert(head);

    // Deleted (each attempt is named), it leaves the selection on the message it stood beside.
    m.select(Some(8));
    m.apply(Event::NodeDeleted { node_id: 5 });
    m.apply(Event::NodeDeleted { node_id: 7 });
    assert_eq!(m.selected, Some(1));
    assert!(m.nodes.iter().all(|n| n.id < 5));
}

/// Probe 2026-12-11 (b): an unsent draft child that is no branch must not be the chat's next message. A message sent after it continues the main chat,
/// and the draft still draws, as a window of its own.
#[test]
fn an_unsent_draft_does_not_take_the_main_chats_next_slot() {
    let draft = |id, parent| Node {
        status: NodeStatus::Draft,
        ..node(id, Some(parent), Role::User)
    };
    let mut nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        draft(3, 2),
    ];
    let chain = |nodes: &[Node], head: NodeId| -> Vec<NodeId> {
        let threads = crate::derive::threads(nodes);
        let t = threads.iter().find(|t| t.head == head).expect("thread");
        t.nodes.iter().map(|&i| nodes[i].id).collect()
    };
    // Alone, the draft still ends the chat (nothing else to continue with).
    assert_eq!(chain(&nodes, 1), vec![1, 2, 3]);
    // The first message sent after it continues the main chat; the draft gets its own window.
    nodes.extend([
        node(4, Some(2), Role::User),
        node(5, Some(4), Role::Assistant),
    ]);
    assert_eq!(chain(&nodes, 1), vec![1, 2, 4, 5]);
    assert_eq!(chain(&nodes, 3), vec![3]);
    // A later sibling of a sent message is still a branch, as before.
    nodes.push(node(6, Some(2), Role::User));
    assert_eq!(chain(&nodes, 1), vec![1, 2, 4, 5]);
    assert_eq!(chain(&nodes, 6), vec![6]);
}

/// Only the user's own branch actions make a branch: with an older message selected, the text goes
/// to the end of the line that message is in, never to it.
#[test]
fn a_send_goes_to_the_windows_tip() {
    let mut m = model();
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        node(4, Some(3), Role::Assistant),
        heads_branch(node(5, Some(2), Role::User)),
        node(6, Some(5), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    for (selected, goes_to) in [(1, 4), (2, 4), (3, 4), (4, 4), (5, 6), (6, 6)] {
        m.select(Some(selected));
        let calls = m.submit("next");
        assert!(
            matches!(calls[..], [Call::TurnSend { node_id, .. }] if node_id == goes_to),
            "from {selected}: {calls:?}"
        );
    }
}

#[test]
fn a_btw_turns_into_a_branch_once_then_jumps_to_it() {
    let mut m = model();
    m.asides = vec![aside(7, Some(2), NodeStatus::Done)];
    assert_eq!(m.aside_branch(7), vec![Call::AsideBranch { aside_id: 7 }]);
    let mut a = aside(7, Some(2), NodeStatus::Done);
    a.branch_node_id = Some(4);
    m.on_response(&Call::AsideBranch { aside_id: 7 }, Ok(json!(a)));
    assert_eq!(m.selected, Some(4));
    m.select(Some(1));
    assert_eq!(m.aside_branch(7), vec![], "no second branch");
    assert_eq!(m.selected, Some(4));
    // A restored btw comes back into the list.
    m.asides.clear();
    m.on_response(&Call::AsideRestore { aside_id: 7 }, Ok(json!(a)));
    assert_eq!(m.asides.len(), 1);
}

#[test]
fn closed_chats_leave_the_canvas_list() {
    let mut m = model();
    m.upsert(node(5, None, Role::User));
    assert_eq!(m.chat_roots().len(), 2);
    let mut root = node(1, None, Role::User);
    root.content.off_canvas = true;
    m.on_response(
        &Call::ChatCanvas {
            node_id: 1,
            off_canvas: true,
        },
        Ok(json!(root)),
    );
    let roots: Vec<_> = m.chat_roots().iter().map(|n| n.id).collect();
    assert_eq!(roots, vec![5]);
    assert!(m.is_off_canvas(4) && !m.is_off_canvas(5));
}

/// Opening from the Hub never restores (menu.js: an archived canvas comes back only by a send
/// in it, H5): no `project.update` or `chat.update` goes out; a closed chat still reopens.
#[test]
fn opening_an_archived_workspace_or_chat_from_the_hub_does_not_restore_it() {
    use clerse_protocol::ItemState;
    let mut m = model();
    let mut root = node(1, None, Role::User);
    root.content.off_canvas = true;
    root.content.state = ItemState::Archived;
    m.upsert(root);
    let calls = m.perform(Action::Open {
        project: 1,
        node: Some(2),
    });
    assert_eq!(
        calls,
        vec![Call::ChatCanvas {
            node_id: 1,
            off_canvas: false,
        }]
    );
    let mut p = m.projects[0].clone();
    p.state = ItemState::Archived;
    m.apply(Event::ProjectUpdated { project: p });
    let calls = m.perform(Action::Open {
        project: 1,
        node: None,
    });
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::ProjectUpdate { .. } | Call::ChatUpdate { .. })),
        "{calls:?}"
    );
}

/// UX page `closeChat`, `reopenChat`: the chat before it, never a branch of that chat; the first
/// one's place is taken by the next. What `u` brings back is selected, and `ctrl-r` gives it away
/// again.
#[test]
fn closing_a_chat_selects_the_one_before_it_and_undo_the_one_that_came_back() {
    let mut m = model();
    // Chat 1 ends at 4; its branch 3 has the newest message, 40. Then chats 20 and 30.
    branch_3_made(&mut m);
    m.upsert(node(40, Some(3), Role::Assistant));
    for (root, reply) in [(20, 21), (30, 31)] {
        m.upsert(node(root, None, Role::User));
        m.upsert(node(reply, Some(root), Role::Assistant));
    }
    let off = |m: &mut Model, id: NodeId, off: bool| {
        let mut root = node(id, None, Role::User);
        root.content.off_canvas = off;
        m.apply(Event::NodeUpdated { node: root });
    };
    m.select(Some(21));
    m.close_chat(20);
    assert_eq!(
        (m.selected, m.left),
        (Some(4), Some(20)),
        "chat 1's own end"
    );
    off(&mut m, 20, true);
    m.undo();
    assert_eq!(m.selected, Some(21));
    off(&mut m, 20, false);
    m.redo();
    assert_eq!(m.selected, Some(4));
    off(&mut m, 20, true);
    // The first one closes: the next one on the canvas.
    m.close_chat(1);
    assert_eq!(m.selected, Some(31));
    // One that is not selected closes: nothing moves.
    off(&mut m, 20, false);
    m.left = None;
    m.close_chat(20);
    assert_eq!((m.selected, m.left), (Some(31), None));
}

/// The chat with root 1 answered as closed (`chat.canvas {off_canvas: true}`).
fn close_chat_1(m: &mut Model) {
    let mut root = node(1, None, Role::User);
    root.content.off_canvas = true;
    m.on_response(
        &Call::ChatCanvas {
            node_id: 1,
            off_canvas: true,
        },
        Ok(json!(root)),
    );
}

#[test]
fn a_prompt_never_goes_into_a_closed_chat() {
    let mut m = model();
    m.select(Some(2));
    close_chat_1(&mut m);
    // The canvas shows the empty "New chat" window: the prompt makes a new chat.
    assert_eq!(
        m.submit("hi"),
        vec![Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: None,
            options: Default::default(),
        }]
    );
    m.select(Some(2));
    assert_eq!(
        press(&mut m, &["b"]),
        vec![Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: None,
            options: Default::default(),
        }],
        "b does not branch inside the closed chat"
    );
}

/// Hard rule (review-p4 high 1): a request can only be answered by a key while its card is
/// drawn. One from a closed chat (or for a node not loaded) waits in the Hub inbox; no
/// canvas key may answer it, `a` (Views panel) and `y` least of all.
#[test]
fn a_request_from_a_closed_chat_is_never_answered_by_canvas_keys() {
    let keys = ["y", "a", "n", "d", "enter", "escape", "1", "j", "y"];
    let answers = |calls: &[Call]| {
        calls
            .iter()
            .any(|c| matches!(c, Call::PermissionRespond { .. }))
    };
    let mut m = model();
    close_chat_1(&mut m);
    m.apply(Event::ControlRequest(permission("r1", "Write", json!({}))));
    assert_eq!(m.permissions.len(), 1, "kept for the inbox");
    assert_eq!(m.front_request(), None, "no card on the canvas");
    assert_ne!(m.mode, Mode::Modal);
    for k in keys {
        assert!(!answers(&m.key(k)), "{k} answered an unseen request");
    }
    // Reopening the chat draws its card: now the keys answer it.
    let root = node(1, None, Role::User);
    m.on_response(
        &Call::ChatCanvas {
            node_id: 1,
            off_canvas: false,
        },
        Ok(json!(root)),
    );
    assert_eq!(m.front_request(), Some("r1"));
    assert_eq!(m.mode, Mode::Modal);
    assert_eq!(m.selected, Some(2), "its thread is brought on screen");
    let calls = m.key("y");
    assert!(answers(&calls), "{calls:?}");

    // A request for a node this client has not loaded: no card, no answer either.
    let mut m = model();
    let mut r = permission("r2", "Write", json!({}));
    r.node_id = 99;
    m.apply(Event::ControlRequest(r));
    assert_eq!(m.front_request(), None);
    for k in keys {
        assert!(!answers(&m.key(k)), "{k} answered a request with no card");
    }
}

/// review-p4 lows: `E` and ctrl-c act on the live selection only (a closed chat's
/// description or turn is not changed from the "New chat" window).
#[test]
fn e_and_ctrl_c_ignore_a_selection_left_in_a_closed_chat() {
    let mut m = model();
    m.select(Some(2));
    close_chat_1(&mut m);
    m.key("E");
    assert!(m.desc_armed.is_none() && m.mode == Mode::Normal);
    assert!(m.key("ctrl-c").is_empty());
}

/// review-p4 low: Esc on a request card that came up over an armed edit disarms it, so a
/// later prompt is not saved as the description.
#[test]
fn escape_on_a_request_card_disarms_an_armed_description() {
    let mut m = model();
    m.select(Some(2));
    m.key("E");
    assert!(m.desc_armed.is_some());
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.mode, Mode::Modal);
    m.key("escape");
    assert!(m.desc_armed.is_none() && m.resend.is_none());
}

/// review-p4 low: an answer for another workspace (switched during the round trip) is not
/// put into this one.
#[test]
fn answers_for_another_workspace_are_not_upserted() {
    let mut m = model();
    let mut n = node(9, Some(2), Role::User);
    n.project_id = 7;
    let made = Call::BranchCreate {
        project_id: 7,
        parent_id: Some(2),
        message_id: None,
        options: Default::default(),
    };
    m.on_response(&made, Ok(json!(n)));
    assert!(m.index_of(9).is_none());
    assert_eq!(m.selected, Some(4));
    let mut a = node(11, Some(10), Role::Assistant);
    a.project_id = 7;
    let mut u = node(10, Some(2), Role::User);
    u.project_id = 7;
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "x".into(),
        options: Default::default(),
        attachments: vec![],
    };
    m.on_response(&send, Ok(json!({"user_node": u, "assistant_node": a})));
    assert!(m.index_of(10).is_none() && m.index_of(11).is_none());
}

#[test]
fn j_k_and_g_skip_closed_chats() {
    let mut m = model();
    m.upsert(node(5, None, Role::User));
    m.upsert(node(6, Some(5), Role::Assistant));
    close_chat_1(&mut m);
    m.select(Some(6));
    for keys in [&["G"][..], &["k"], &["k", "k", "k"], &["g", "g"], &["j"]] {
        press(&mut m, keys);
        assert!(
            !m.is_off_canvas(m.selected.unwrap()),
            "{keys:?} -> {:?}",
            m.selected
        );
    }
}

#[test]
fn opening_a_closed_chat_from_the_hub_puts_it_back_on_the_canvas() {
    let mut m = model();
    close_chat_1(&mut m);
    m.view = View::Menu;
    let calls = m.perform(Action::Open {
        project: 1,
        node: Some(2),
    });
    assert_eq!(
        calls,
        vec![Call::ChatCanvas {
            node_id: 1,
            off_canvas: false
        }]
    );
    assert_eq!(m.selected, Some(2));
    // Opened in another workspace: the call goes out once its nodes are loaded.
    let mut m = model();
    m.select_after_load = Some(2);
    let mut root = node(1, None, Role::User);
    root.content.off_canvas = true;
    let nodes = vec![root, node(2, Some(1), Role::Assistant)];
    let calls = m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert!(calls.contains(&Call::ChatCanvas {
        node_id: 1,
        off_canvas: false
    }));
}

#[test]
fn a_deleted_btw_branch_is_made_again_not_jumped_to() {
    let mut m = model();
    let mut a = aside(7, Some(2), NodeStatus::Done);
    a.branch_node_id = Some(99); // deleted: not in the loaded nodes
    m.asides = vec![a];
    assert_eq!(m.aside_branch(7), vec![Call::AsideBranch { aside_id: 7 }]);
}

#[test]
fn u_and_ctrl_r_undo_and_redo_and_a_toggles_the_collection() {
    let mut m = model();
    branch_3_made(&mut m);
    assert_eq!(
        press(&mut m, &["escape", "u"]),
        vec![Call::NodeDelete { node_id: 3 }]
    );
    assert_eq!(
        press(&mut m, &["ctrl-r"]),
        vec![Call::NodeRestore { node_id: 3 }]
    );
    press(&mut m, &["a"]);
    assert!(m.views_open());
    press(&mut m, &["a"]);
    assert!(!m.views_open());
    // The old keys do nothing now.
    for k in ["f", "D", "B"] {
        assert!(m.key(k).is_empty(), "{k}");
    }
    assert!(!m.btw_armed && m.mode == Mode::Normal);
}

#[test]
fn the_btw_panel_and_the_views_list_take_turns_and_the_panel_has_two_modes() {
    let mut m = model();
    assert_eq!(m.btw_mode(), None);
    // The clock does nothing while the panel is shut.
    m.toggle_btw_history();
    assert_eq!(m.left_popup, None);

    m.open_btw(BtwMode::Ask);
    assert_eq!(m.btw_mode(), Some(BtwMode::Ask));
    m.toggle_btw_history();
    assert_eq!(m.btw_mode(), Some(BtwMode::History { open: None }));
    m.toggle_btw_history();
    assert_eq!(
        m.btw_mode(),
        Some(BtwMode::Ask),
        "the clock again: back to the box"
    );

    // One left popup at a time, both ways.
    m.toggle_collection();
    assert!(m.views_open() && m.btw_mode().is_none());
    m.open_btw(BtwMode::Ask);
    assert!(!m.views_open() && m.btw_mode().is_some());
    m.close_left_popup();
    assert_eq!(m.left_popup, None);
}

#[test]
fn one_btw_row_is_open_at_a_time_and_a_click_on_it_again_closes_it() {
    let mut m = model();
    // Rows only open in the history list.
    m.open_btw(BtwMode::Ask);
    m.expand_btw(7);
    assert_eq!(m.btw_mode(), Some(BtwMode::Ask));

    m.open_btw(BtwMode::History { open: None });
    m.expand_btw(7);
    assert_eq!(m.btw_mode(), Some(BtwMode::History { open: Some(7) }));
    m.expand_btw(8);
    assert_eq!(m.btw_mode(), Some(BtwMode::History { open: Some(8) }));
    m.expand_btw(8);
    assert_eq!(m.btw_mode(), Some(BtwMode::History { open: None }));
}

// ---------- permission mode (ADR 0023, C23u) ----------

#[test]
fn a_windows_mode_is_what_the_daemon_stored_not_what_was_asked() {
    use clerse_protocol::{ChatMode, PermissionMode as P};
    let mut m = model();
    assert_eq!(m.permission_mode(2), P::Auto, "auto until the daemon says");
    // Read once per window; asking never changes what shows.
    assert_eq!(m.mode_request(2), Some(Call::ChatGetMode { node_id: 2 }));
    assert_eq!(m.mode_request(2), None);
    m.on_response(
        &Call::ChatGetMode { node_id: 2 },
        Ok(json!(ChatMode {
            node_id: 2,
            mode: P::Bypass,
            bypass_cli: None
        })),
    );
    assert_eq!(m.permission_mode(2), P::Bypass);
    // A set that is only asked for shows nothing; its answer and the event do.
    let set = Call::ChatSetMode {
        node_id: 2,
        mode: P::Auto,
        account_id: None,
    };
    assert_eq!(m.permission_mode(2), P::Bypass, "no optimistic state");
    m.apply(Event::ChatModeUpdated {
        node_id: 2,
        mode: P::Auto,
        bypass_cli: None,
    });
    assert_eq!(m.permission_mode(2), P::Auto);
    m.on_response(
        &set,
        Ok(json!(ChatMode {
            node_id: 2,
            mode: P::Auto,
            bypass_cli: None
        })),
    );
    assert_eq!(m.permission_mode(2), P::Auto);
    // A refused set leaves it (and tells the owner).
    m.on_response(
        &set,
        Err(clerse_protocol::RpcError {
            code: ErrorCode::BadRequest,
            message: "no".into(),
        }),
    );
    assert_eq!(m.permission_mode(2), P::Auto);
    // Another window is its own.
    m.apply(Event::ChatModeUpdated {
        node_id: 9,
        mode: P::Bypass,
        bypass_cli: None,
    });
    assert_eq!(
        (m.permission_mode(2), m.permission_mode(9)),
        (P::Auto, P::Bypass)
    );
}

#[test]
fn another_project_makes_every_window_read_its_mode_again_on_return() {
    // Mode events only come for the subscribed project: one set meanwhile is only seen by a read.
    let mut m = model();
    m.projects.push(project(7, "b"));
    let nodes = m.nodes.clone();
    assert!(m.mode_request(2).is_some());
    m.open_project(7);
    m.open_project(1);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert!(m.mode_request(2).is_some(), "read again on return");
}

#[test]
fn a_lost_socket_makes_every_window_read_its_mode_again() {
    let mut m = model();
    assert!(m.mode_request(2).is_some());
    m.on_disconnected("gone");
    assert_eq!(m.mode_request(2), None, "not while disconnected");
    connect_again(&mut m);
    assert!(m.mode_request(2).is_some(), "read again on the new socket");
}

// ---------- slash commands (C20b) ----------

#[test]
fn a_chats_slash_commands_are_read_once_by_its_root_and_kept_fresh_by_events() {
    let cmd = |name: &str| clerse_protocol::SlashCommand {
        name: name.into(),
        description: None,
        argument_hint: None,
        is_skill: false,
        terminal_only: false,
    };
    let mut m = model();
    assert!(
        m.slash_commands(3, 1).is_empty(),
        "nothing before the daemon says"
    );
    // Asked by the chat's root, from any window in it, once for each account.
    let ask = |account| Call::ChatCommands {
        node_id: 1,
        account_id: Some(account),
    };
    assert_eq!(m.commands_request(3, 1), Some(ask(1)));
    assert_eq!(m.commands_request(2, 1), None);
    m.on_response(&ask(1), Ok(json!([cmd("simplify")])));
    assert_eq!(m.slash_commands(4, 1), &[cmd("simplify")]);
    m.apply(Event::ChatCommandsUpdated {
        node_id: 1,
        account_id: 1,
        commands: vec![cmd("verify")],
    });
    assert_eq!(m.slash_commands(1, 1), &[cmd("verify")]);
    // What another account has there is its own.
    assert!(m.slash_commands(1, 2).is_empty());
    assert_eq!(m.commands_request(1, 2), Some(ask(2)));
    m.apply(Event::ChatCommandsUpdated {
        node_id: 1,
        account_id: 2,
        commands: vec![cmd("work")],
    });
    assert_eq!(m.slash_commands(1, 2), &[cmd("work")]);
    assert_eq!(m.slash_commands(1, 1), &[cmd("verify")]);
    // A lost socket: the stored list shows until the new socket's read answers.
    m.on_disconnected("gone");
    assert_eq!(m.commands_request(3, 1), None, "not while disconnected");
    connect_again(&mut m);
    assert_eq!(m.slash_commands(2, 1), &[cmd("verify")]);
    assert_eq!(m.commands_request(3, 1), Some(ask(1)));
    assert_eq!(
        m.commands_request(99, 1),
        None,
        "an unknown node has no chat"
    );
}

// ---------- @file completion (C22u) ----------

#[test]
fn project_files_are_asked_for_the_current_project_and_the_answer_is_taken_once_with_its_letters() {
    let mut m = model();
    let ask = m.files_request("cr").expect("a project is open");
    assert_eq!(
        ask,
        Call::ProjectFiles {
            project_id: 1,
            query: "cr".into(),
            limit: Some(50)
        }
    );
    assert_eq!(m.take_files_answer(), None);
    m.on_response(
        &ask,
        Ok(json!({"files": ["crates/a.rs", "docs/cr.md"], "truncated": true})),
    );
    assert_eq!(
        m.take_files_answer(),
        Some(("cr".into(), vec!["crates/a.rs".into(), "docs/cr.md".into()]))
    );
    assert_eq!(m.take_files_answer(), None, "once");
    // An answer for another project (the canvas moved on meanwhile) is ignored.
    let other = Call::ProjectFiles {
        project_id: 9,
        query: "x".into(),
        limit: None,
    };
    m.on_response(&other, Ok(json!({"files": ["x"]})));
    assert_eq!(m.take_files_answer(), None);
    assert_eq!(Model::new("/w").files_request("a"), None, "no project yet");
}

#[test]
fn a_stale_project_files_answer_never_replaces_the_latest_querys() {
    // R-B4: `project.files` answers run in parallel; "c" may answer after "cr" in the same
    // batch. Only the latest letters asked for keep an answer.
    let mut m = model();
    let c = m.files_request("c").unwrap();
    let cr = m.files_request("cr").unwrap();
    m.on_response(&cr, Ok(json!({"files": ["crates/a.rs"]})));
    m.on_response(&c, Ok(json!({"files": ["Cargo.toml"]})));
    assert_eq!(
        m.take_files_answer(),
        Some(("cr".into(), vec!["crates/a.rs".into()]))
    );
}

// ---------- undo edges (F2a) ----------

/// R-A8: hiding children is a step the UI alone does: offline it is undone and redone like
/// online. An entry with daemon calls is still refused offline.
#[test]
fn hiding_children_offline_is_undone_and_redone() {
    let mut m = model();
    m.upsert(node(20, None, Role::User));
    let close = Call::ChatCanvas {
        node_id: 1,
        off_canvas: true,
    };
    m.close_chat(1);
    let t = m.batch_tokens(std::slice::from_ref(&close));
    m.on_sent(1, t[0]);
    m.on_answer(1, &close, Ok(json!(null)));
    let kids = crate::undo::Local::Kids {
        win: 1,
        ids: vec![3],
        hide: true,
    };
    m.on_disconnected("gone");
    m.act_local("hide all children", kids.clone());
    assert_eq!(m.undo(), vec![]);
    assert_eq!(m.status, "undid hide all children");
    assert_eq!(m.redo(), vec![]);
    assert_eq!(m.status, "redid hide all children");
    assert_eq!(m.local_steps, vec![kids.reversed(), kids]);
    m.undo();
    assert_eq!(m.undo(), vec![]);
    assert_eq!(m.status, "not connected", "closing a chat needs the daemon");
    m.on_connected();
    assert_eq!(m.undo().len(), 1, "the close is still there to undo");
}

/// A name is the daemon's, and so is whether the tab shows it: undo puts both back in one call.
/// Offline none of it happens, and a refused one is no undo step.
#[test]
fn a_chat_is_named_and_unnamed_only_with_the_daemon() {
    let mut m = model();
    let name = |t: &str, tab_named| Call::ChatUpdate {
        node_id: 1,
        title: Some(t.into()),
        tab_named,
        description: None,
        by: clerse_protocol::Author::Owner,
        collection: None,
        state: None,
    };
    let i = m.index_of(1).unwrap();
    m.nodes[i].content.title = Some("Auto".into());
    let named = m.name_thread("rename", 1, "A".into(), Some(true));
    assert_eq!(named, [name("A", Some(true))]);
    m.on_response(&named[0], Ok(json!(null)));
    m.on_disconnected("gone");
    assert_eq!(m.name_thread("rename", 1, "B".into(), Some(true)), vec![]);
    assert_eq!(m.undo(), vec![]);
    m.on_connected();
    let undo = m.undo();
    assert_eq!(undo, [name("Auto", Some(false))]);
    m.on_response(&undo[0], Ok(json!(null)));
    let redo = m.redo();
    assert_eq!(redo, [name("A", Some(true))]);
    m.on_response(&redo[0], Ok(json!(null)));
    // Named elsewhere, the tab stays as it is.
    let named = m.name_thread("rename", 1, "C".into(), None);
    assert_eq!(named, [name("C", None)]);
    let no = RpcError {
        code: ErrorCode::Internal,
        message: "no".into(),
    };
    m.on_response(&named[0], Err(no));
    assert_eq!(
        m.undo(),
        [name("Auto", Some(false))],
        "the refused one is gone"
    );
}

/// The undo of a rename gives an automatic title back as one, so that the daemon may still better it.
#[test]
fn an_automatic_title_is_automatic_again_after_an_undo() {
    use clerse_protocol::Author::{Agent, Owner};
    let mut m = model();
    let name = |t: &str, tab_named, by| Call::ChatUpdate {
        node_id: 1,
        title: Some(t.into()),
        tab_named,
        description: None,
        by,
        collection: None,
        state: None,
    };
    let i = m.index_of(1).unwrap();
    m.nodes[i].content.title = Some("Auto".into());
    m.nodes[i].content.title_by = Some(Agent);
    m.name_thread("rename", 1, "A".into(), Some(true));
    // An agent may not write over the owner's title, nor say what the tab shows.
    let back = [name("", Some(false), Owner), name("Auto", None, Agent)];
    assert_eq!(m.undo(), back);
    for c in &back {
        m.on_response(c, Ok(json!(null)));
    }
    assert_eq!(m.redo(), [name("A", Some(true), Owner)]);
}

/// R-A9: `u` on a canvas move before the reopened workspace's layout has loaded changes
/// nothing (nothing could be sent); once it loads, the move is undone.
#[test]
fn a_move_waits_for_the_layout_before_it_is_undone() {
    let mut m = model();
    let get = Call::CanvasGet { project_id: 1 };
    m.on_response(&get, Ok(json!(CanvasLayout::default())));
    let moved = CanvasLayout {
        sections: vec![],
        camera: None,
        windows: vec![clerse_protocol::WindowPlacement {
            kind: clerse_protocol::WindowKind::Chat,
            id: 1,
            x: 70.,
            y: -20.,
            w: 0.,
            h: 0.,
        }],
    };
    m.set_layout(moved.clone(), Some("move chat"));
    m.layout = None; // the workspace reopened: `canvas.get` not answered yet
    assert_eq!(m.undo(), vec![]);
    assert_ne!(m.status, "undid move chat");
    m.on_response(&get, Ok(json!(moved)));
    assert_eq!(m.undo().len(), 1);
    assert_eq!(m.status, "undid move chat");
}

#[test]
fn close_chat_requires_two_open_chats_and_u_reopens() {
    let mut m = model();
    // Only 1 root chat (id 1): close is refused.
    assert!(m.close_chat(1).is_empty());
    // Add a second root chat (id 20): close succeeds and `u` reopens it.
    m.upsert(node(20, None, Role::User));
    assert_eq!(
        m.close_chat(1),
        vec![Call::ChatCanvas {
            node_id: 1,
            off_canvas: true
        }]
    );
    assert_eq!(
        m.undo(),
        vec![Call::ChatCanvas {
            node_id: 1,
            off_canvas: false
        }]
    );
}

#[test]
fn reply_hide_and_display_edit_call_daemon_and_undo() {
    let mut m = model();
    assert_eq!(
        m.set_reply_hidden(2, true),
        vec![Call::ReplyUpdate {
            node_id: 2,
            hidden: Some(true),
            display_text: None,
        }]
    );
    assert_eq!(
        m.undo(),
        vec![Call::ReplyUpdate {
            node_id: 2,
            hidden: Some(false),
            display_text: None,
        }]
    );
    assert_eq!(
        m.edit_reply_display(2, None, "clean summary".into()),
        vec![Call::ReplyUpdate {
            node_id: 2,
            hidden: None,
            display_text: Some("clean summary".into()),
        }]
    );
    assert_eq!(
        m.undo(),
        vec![Call::ReplyUpdate {
            node_id: 2,
            hidden: None,
            display_text: Some(String::new()),
        }]
    );
}

/// Project 1 with two chats, rooted at nodes 1 and 10, and an empty saved layout.
fn two_chats() -> Model {
    let mut m = model();
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(10, None, Role::User),
        node(11, Some(10), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.layout = Some(CanvasLayout {
        camera: None,
        windows: vec![],
        sections: vec![],
    });
    m
}

#[test]
fn only_the_other_chats_windows_recede_to_clay() {
    let mut m = two_chats();
    m.select(Some(11));
    let d = crate::derive::derive(&m, &Default::default(), 0);
    let clay: Vec<_> = d.scene.windows.iter().map(|w| (w.id, w.clay)).collect();
    assert_eq!(clay, [(1, true), (10, false)]);
}

/// C11: a canvas undo or redo whose target is gone says so by name and drops the step.
#[test]
fn a_canvas_step_whose_target_is_gone_says_so() {
    let mut m = two_chats();
    let call = Call::ChatCanvas {
        node_id: 1,
        off_canvas: false,
    };
    m.act("close chat a", vec![call.clone()], vec![call.clone()]);
    m.undo();
    m.on_response(&call, Err(RpcError::new(ErrorCode::NotFound, "no node 1")));
    assert_eq!(m.status, "cannot undo \"close chat a\": it is gone");
    m.undo();
    assert_eq!(m.status, "nothing to undo");
}

/// The way up is looked for from each message backwards first; the order the nodes are in must not
/// matter (a retried first message can stand before the one it asks again).
#[test]
fn a_messages_chat_is_found_in_any_order() {
    let mut retry = node(9, None, Role::User);
    retry.content.resend_of = Some(1);
    let mut nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        retry,
        node(10, Some(9), Role::Assistant),
        node(20, Some(19), Role::User), // its parent is not loaded
    ];
    let mut m = Model::new("/w");
    for _ in 0..2 {
        m.nodes = nodes.clone(); // the places kept from the order before count no more
        for id in [1, 2, 3, 9, 10] {
            assert_eq!(m.root_of(id), Some(1), "message {id}");
        }
        assert_eq!(m.root_of(20), None);
        assert_eq!(m.root_of(99), None);
        nodes.reverse();
    }
}

/// A reply sends many versions of itself: each takes its place, and the order holds, also once a
/// message moved under another one.
#[test]
fn a_new_version_of_a_message_keeps_the_order() {
    let mut m = two_chats();
    let order = |m: &Model| m.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
    let before = order(&m);
    let last = m.nodes.len() - 1;
    let mut new = m.nodes[last].clone();
    new.content.text = "a new version".into();
    m.apply(Event::NodeUpdated { node: new.clone() });
    assert_eq!(order(&m), before);
    assert_eq!(m.nodes[last].content.text, "a new version");
    new.parent_id = Some(m.nodes[0].id);
    m.apply(Event::NodeUpdated { node: new.clone() });
    let at = m.index_of(new.id).unwrap();
    assert_eq!(m.nodes[at].parent_id, new.parent_id);
    let sorted: Vec<_> = (clerse_protocol::preorder(&m.nodes).iter())
        .map(|&(i, _)| i)
        .collect();
    assert_eq!(sorted, (0..m.nodes.len()).collect::<Vec<_>>());
}

/// A deleted branch that comes back can part a window: the message after it went on in the window of
/// the chat, and is one of its own now. What the app knew of the windows is asked again.
#[test]
fn the_modes_are_read_again_when_a_branch_comes_back() {
    let mut m = model();
    m.apply(Event::NodeDeleted { node_id: 3 });
    assert!(m.mode_request(4).is_some());
    m.apply(Event::NodeCreated {
        node: node(5, Some(4), Role::Assistant),
    });
    assert_eq!(m.mode_request(4), None, "a new message parts nothing");
    m.apply(Event::NodeCreated {
        node: node(3, Some(2), Role::User),
    });
    assert!(m.mode_request(4).is_some());
}
