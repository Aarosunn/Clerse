//! Versions of a message, wired (M52, M20, M21, M22, M23): a branch tile folds onto its message's
//! switcher and back, a branch is pulled out by the counter, a message becomes a new branch with ctrl,
//! and a reply moves into a note View.
use super::*;
use clerse_protocol::{CanvasLayout, ViewKind, ViewState};

/// The head of a branch made at message 3.
fn branch_5(docked: bool) -> clerse_protocol::Node {
    let mut n = heads_branch(said(5, Some(2), Role::User, "Try a table keyed by tool"));
    n.content.branch_of = Some(3);
    n.content.docked = docked;
    n
}

/// Chat 1 -> 2 -> 3 -> 4 and a branch 5 -> 6 made at message 3 (a tile).
fn open_versions(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = vec![
        said(1, None, Role::User, "Make the timeout configurable"),
        said(2, Some(1), Role::Assistant, "A clamped field"),
        said(3, Some(2), Role::User, "Deny when the timer fires"),
        said(4, Some(3), Role::Assistant, "Done"),
        branch_5(false),
        said(6, Some(5), Role::Assistant, "Bash 30 s"),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(json!(CanvasLayout::default())),
    );
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        l.dirty = true;
    });
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    seen_from_300(&wb, cx);
    (wb, cx)
}

fn thread_wins(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        (t.scene.windows.iter())
            .filter(|w| w.kind == crate::canvas::scene::WinKind::Thread)
            .map(|w| w.id)
            .collect()
    })
}

/// The counter beside window 1's `item`th item: `n/N`.
fn pill_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, item: usize) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1)?;
        match &w.body {
            Body::Thread { items, .. } => match items.get(item) {
                Some(Item::User { attempts, .. }) => attempts.first().map(|a| a.label()),
                _ => None,
            },
            _ => None,
        }
    })
}

/// Where node `n` is drawn in window 1: its item.
fn item_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, n: NodeId) -> usize {
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        l.node_of_item
            .iter()
            .find(|(k, v)| k.0 == 1 && **v == n)
            .map(|(k, _)| k.1)
            .expect("drawn")
    })
}

/// The daemon's answer to a dock of branch 5.
fn docked(wb: &Entity<Workbench>, cx: &mut VisualTestContext, on: bool) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(
                &Call::BranchDock {
                    node_id: 5,
                    docked: on,
                },
                Ok(json!(branch_5(on))),
            );
            l.dirty = true;
        })
    });
    cx.run_until_parked();
}

fn dock_calls(calls: &[Call]) -> Vec<(i64, bool)> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::BranchDock { node_id, docked } => Some((*node_id, *docked)),
            _ => None,
        })
        .collect()
}

/// Press at `at`, move by `by` with the button held, release; `m` is held throughout.
fn drag(cx: &mut VisualTestContext, at: Point<Pixels>, by: Point<Pixels>, m: Modifiers) {
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + by, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at + by, MouseButton::Left, m);
    cx.run_until_parked();
}

/// M52: folding a branch tile docks it (`branch.dock`) and `u` opens it again; once docked it has
/// no tile and its message counts it.
#[gpui::test]
fn folding_a_branch_tile_docks_it_and_undo_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    assert_eq!(thread_wins(&wb, cx), [1, 5], "the branch is a tile");
    cx.update(|w, _| w.refresh());
    click_on(cx, "win-min-frame-5");
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, true)]);
    docked(&wb, cx, true);
    assert_eq!(thread_wins(&wb, cx), [1], "no tile once docked");
    let ask = item_of(&wb, cx, 3);
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!(dock_calls(&undo), [(5, false)], "u unfolds it");
    docked(&wb, cx, false);
    assert_eq!(thread_wins(&wb, cx), [1, 5], "unfolded: the tile is back");
}

/// The branch shown in place is live: its messages have their actions, what is typed goes to its
/// end, and each line keeps its own unsent text. Flipping is the UI's own: no call.
#[gpui::test]
fn a_docked_branch_shown_in_place_takes_what_is_typed(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let ask = item_of(&wb, cx, 3);
    wb.update(cx, |t, cx| {
        t.click_window(1, Some(0), cx);
        t.input.update(cx, |i, _| i.fill("half a thought".into()));
    });
    draw(cx);
    sent(&wb, cx);
    let boxed = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
    };
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some("2/2".into()));
    assert!(sent(&wb, cx).is_empty(), "a flip is the UI's own");
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone()),
        "the branch \u{201c}Try a table keyed by tool\u{201d}: what you type goes to it"
    );
    assert_eq!(boxed(cx), "", "the branch has a box of its own");
    // Also from a message of the chat above it.
    wb.update(cx, |t, cx| t.click_window(1, Some(0), cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("more".into(), w, cx));
    let calls = sent(&wb, cx);
    assert!(
        matches!(calls[..], [Call::TurnSend { node_id: 6, .. }]),
        "{calls:?}"
    );
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, _| i.fill("for the branch".into()));
        t.retry_message(1, ask, cx);
    });
    assert_eq!(
        sent(&wb, cx),
        [Call::TurnResend {
            node_id: 5,
            prompt: None,
            options: Default::default(),
        }]
    );
    // Back: the chat's own line, with what was in its box.
    click_on(cx, sel(format!("att-1-{ask}-prev")));
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    assert_eq!(boxed(cx), "half a thought");
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(boxed(cx), "for the branch");
}

/// Going to a message behind a counter (undo, a jump) flips to it; a selection that a flip put
/// behind one stays with what is shown.
#[gpui::test]
fn going_to_a_message_behind_a_counter_flips_to_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let ask = item_of(&wb, cx, 3);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    draw(cx);
    let go = |cx: &mut VisualTestContext, n: NodeId| {
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(n));
            l.dirty = true;
            cx.notify();
        });
        pill_at(&wb, cx, ask)
    };
    assert_eq!(go(cx, 6), Some("2/2".into()));
    assert_eq!(go(cx, 4), Some("1/2".into()));
    click_on(cx, sel(format!("att-1-{ask}-next")));
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!(selected, Some(6));
}

/// A branch whose turn runs, and one whose message was replaced, keep their window.
#[gpui::test]
fn minimise_is_refused_while_it_answers_and_without_its_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let refused = |cx: &mut VisualTestContext| {
        assert!(wb.update(cx, |t, cx| t.fold_branch(5, cx)));
        assert!(dock_calls(&sent(&wb, cx)).is_empty());
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    let mut reply = said(6, Some(5), Role::Assistant, "Ba");
    reply.status = clerse_protocol::NodeStatus::Streaming;
    let update = |cx: &mut VisualTestContext, node| {
        let ev = ServerMsg::event(Event::NodeUpdated { node });
        incoming(&wb, cx, Incoming::msg(ev));
        draw(cx);
    };
    update(cx, reply.clone());
    assert_eq!(refused(cx), "minimise the branch once this answer finishes");
    reply.status = clerse_protocol::NodeStatus::Done;
    update(cx, reply);
    // A retry of message 1 took message 3 with it.
    let mut first = said(1, None, Role::User, "Make the timeout configurable");
    first.content.replaced = true;
    update(cx, first);
    let mut again = said(20, None, Role::User, "Make the timeout configurable");
    again.content.resend_of = Some(1);
    update(cx, again);
    assert_eq!(
        refused(cx),
        "the message Try a table keyed by tool forks was replaced, so there is nowhere to minimise it to"
    );
}

/// Message 3 shows branch 5, docked on it, in its place: the item it stands at.
fn docked_in_place(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    docked(wb, cx, true);
    let ask = item_of(wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(wb, cx, ask), Some("2/2".into()));
    sent(wb, cx);
    land_rows(wb, cx);
    ask
}

/// Just under the chat's section (window px): near it, so what is dropped there lands under the
/// chat.
fn under_chat(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Point<Pixels> {
    let chat = rect_of(wb, cx, 1);
    wb.read_with(cx, |t, _| {
        let c = t.camera;
        let (x, y) = (chat.x + chat.w / 2., chat.y + chat.h + 60.);
        point(px(c.pan.x + x * c.zoom), px(c.pan.y + y * c.zoom))
    })
}

#[gpui::test]
fn a_flip_waits_for_the_running_answer(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    let mut running = said(4, Some(3), Role::Assistant, "Do");
    running.status = clerse_protocol::NodeStatus::Streaming;
    let ev = ServerMsg::event(Event::NodeUpdated { node: running });
    incoming(&wb, cx, Incoming::msg(ev));
    draw(cx);
    let ask = item_of(&wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some("1/2".into()));
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone()),
        crate::derive::FLIP_REFUSED
    );
}

/// M21: the counter pulled out 5 px or more opens the docked branch it shows as a tile; over its
/// own window, far from the section or with Esc it does nothing.
#[gpui::test]
fn dragging_the_counter_out_opens_the_docked_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let count = sel(format!("att-1-{ask}-count"));
    let at = {
        draw(cx);
        cx.debug_bounds(count).expect("the counter").center()
    };
    let to = under_chat(&wb, cx);
    // Dropped back on its own window, or far from the section: nothing changed.
    for by in [point(px(10.), px(0.)), point(px(900.), px(300.))] {
        drag(cx, at, by, Modifiers::default());
        let s = sent(&wb, cx);
        assert!(s.is_empty(), "{by:?}: {s:?}");
    }
    // Esc while pulling: nothing changed, and the release that follows is a plain release.
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    assert!(wb.read_with(cx, |t, _| t.in_hand()));
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(sent(&wb, cx).is_empty(), "Esc cancels");
    // A click on the counter is not a drag.
    click(cx, at);
    assert!(sent(&wb, cx).is_empty());
    // Out of the window, by the section: the branch shown is a tile again.
    drag(cx, at, to - at, Modifiers::default());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
}

/// On the chat's own line the counter gives the first branch, and what is in the hand is that
/// branch, not the chat.
#[gpui::test]
fn on_the_own_line_the_counter_gives_the_first_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let what = crate::canvas::carrying::Pulled {
        win: 1,
        item: ask,
        what: crate::canvas::carrying::Pull::Undock { head: 5 },
    };
    let mini = wb.read_with(cx, |t, _| t.pulled_window(&what, (400., 300.)).unwrap());
    assert_eq!(mini.win.title, "Try a table keyed by tool");
    let Body::Thread { items, .. } = &mini.win.body else {
        panic!("a branch")
    };
    let Item::User { blocks, .. } = &items[0] else {
        panic!("its first message: {items:?}")
    };
    let text = crate::markdown::parse("Try a table keyed by tool", false);
    assert_eq!(*blocks, crate::canvas::scene::Blocks::from(text));
    let count = sel(format!("att-1-{ask}-count"));
    let at = cx.debug_bounds(count).expect("the counter").center();
    let by = under_chat(&wb, cx) - at;
    drag(cx, at, by, Modifiers::default());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
}

/// How often the canvas is stored.
fn saved(calls: &[Call]) -> usize {
    let set = |c: &&Call| matches!(c, Call::CanvasSet { .. });
    calls.iter().filter(set).count()
}

/// The branches asked for: at which message.
fn made_at(calls: &[Call]) -> Vec<NodeId> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::BranchCreate { message_id, .. } => *message_id,
            _ => None,
        })
        .collect()
}

/// On the bubble of message `item`, at the row's right end: the counter stands left of it.
fn on_bubble(cx: &mut VisualTestContext, item: usize) -> Point<Pixels> {
    draw(cx);
    let row = cx.debug_bounds(sel(format!("msg-1-{item}"))).unwrap();
    point(row.right() - px(20.), row.center().y)
}

/// M22: ctrl-drag of your message makes a new branch at it, also where its counter shows one.
#[gpui::test]
fn ctrl_dragging_a_message_of_a_branch_in_place_makes_a_new_branch_there(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let row = on_bubble(cx, ask);
    let out = under_chat(&wb, cx) - row;
    // Without ctrl the drag does nothing.
    drag(cx, row, out, Modifiers::default());
    assert!(sent(&wb, cx).is_empty());
    drag(cx, row, out, Modifiers::control());
    let calls = sent(&wb, cx);
    assert_eq!((made_at(&calls), dock_calls(&calls)), (vec![5], vec![]));
}

/// What is pulled out grows out of its message, also in a chat that a pan only moved.
#[gpui::test]
fn a_press_knows_where_a_pan_left_the_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let before = wb
        .update(cx, |t, cx| t.message_rect(1, ask, cx))
        .expect("the message is drawn");
    let views = cx.update(|w, _| w.draw_counters().views);
    wb.update(cx, |t, cx| {
        t.camera.pan.x += 40.;
        t.camera.pan.y -= 24.;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|w, _| w.draw_counters().views), views);
    let row = cx.debug_bounds(sel(format!("msg-1-{ask}"))).unwrap();
    let on_it = point(row.right() - px(20.), row.center().y);
    cx.simulate_mouse_move(on_it, None, Modifiers::control());
    cx.simulate_mouse_down(on_it, MouseButton::Left, Modifiers::control());
    // What the press wrote down: after it the camera goes to the chat it selected.
    let from = wb
        .read_with(cx, |t, _| t.pulled_from())
        .expect("it is held");
    let off = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        off(from.x, before.x) && off(from.y, before.y),
        "{before:?} {from:?}"
    );
    cx.simulate_mouse_up(on_it, MouseButton::Left, Modifiers::control());
}

/// The Branch button plus a place, in one undo step; also while the chat answers. Over its own
/// window nothing happens.
#[gpui::test]
fn ctrl_dragging_a_message_out_makes_a_branch_where_it_is_dropped(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let mut running = said(4, Some(3), Role::Assistant, "Do");
    running.status = clerse_protocol::NodeStatus::Streaming;
    let ev = ServerMsg::event(Event::NodeUpdated { node: running });
    incoming(&wb, cx, Incoming::msg(ev));
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    let row = on_bubble(cx, ask);
    drag(cx, row, point(px(-30.), px(0.)), Modifiers::control());
    assert!(sent(&wb, cx).is_empty(), "over its own window");
    // The press selected the chat, and the camera went to it: room under the section again.
    wb.update(cx, |t, _| t.camera.pan.y = -150.);
    land_rows(&wb, cx);
    let row = on_bubble(cx, ask);
    let out = under_chat(&wb, cx) - row;
    drag(cx, row, out, Modifiers::control());
    let calls = sent(&wb, cx);
    assert_eq!(made_at(&calls), [3]);
    let create = calls
        .iter()
        .find(|c| matches!(c, Call::BranchCreate { .. }));
    // The keys are the new branch's from the drop on.
    cx.simulate_input("!");
    let mut head = heads_branch(said(9, Some(2), Role::User, ""));
    head.status = clerse_protocol::NodeStatus::Draft;
    head.content.branch_of = Some(3);
    // The event comes before the answer.
    let ev = ServerMsg::event(Event::NodeCreated { node: head.clone() });
    incoming(&wb, cx, Incoming::msg(ev));
    draw(cx);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.on_response(create.unwrap(), Ok(json!(head)));
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert_eq!(saved(&sent(&wb, cx)), 1, "its place is stored");
    let (chat, new) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 9));
    assert!(new.y > chat.y && new.x < chat.x + chat.w, "under the chat");
    assert_eq!(
        wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string()),
        "Deny when the timer fires!"
    );
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(undo.contains(&Call::NodeDelete { node_id: 9 }), "{undo:?}");
    assert_eq!(saved(&undo), 1, "one step");
}

/// M23: ctrl-drag of a reply makes a note View of it and hides the reply: two calls, and one
/// undo step that takes both back once the View's id is known.
#[gpui::test]
fn ctrl_dragging_a_reply_makes_a_note_view_and_hides_it_in_one_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let reply = item_of(&wb, cx, 4);
    draw(cx);
    let row = cx
        .debug_bounds(sel(format!("reply-1-{reply}")))
        .unwrap()
        .center();
    drag(cx, row, point(px(700.), px(300.)), Modifiers::control());
    let calls = sent(&wb, cx);
    let Some(create) = calls
        .iter()
        .find(|c| matches!(c, Call::ViewCreate { .. }))
        .cloned()
    else {
        panic!("a note View is made: {calls:?}")
    };
    let Call::ViewCreate {
        item,
        node_id,
        linked_id,
        ..
    } = &create
    else {
        unreachable!()
    };
    assert_eq!(
        (item.kind, item.text.as_deref()),
        (ViewKind::Note, Some("Done"))
    );
    assert_eq!((*node_id, *linked_id), (Some(4), None));
    assert!(calls.contains(&Call::ReplyUpdate {
        node_id: 4,
        hidden: Some(true),
        display_text: None
    }));
    assert_eq!(calls.len(), 2, "two calls");
    // The daemon answers with the View; `u` then takes both back in one step.
    let view = clerse_protocol::View {
        id: 9,
        project_id: 1,
        node_id: Some(4),
        linked_id: None,
        state: ViewState::Open,
        item: item.clone(),
        place: None,
        call: None,
        created_at: 0,
        updated_at: 0,
    };
    let undo = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_response(&create, Ok(json!(view)));
        m.undo()
    });
    assert_eq!(
        undo,
        vec![
            Call::ReplyUpdate {
                node_id: 4,
                hidden: Some(false),
                display_text: None
            },
            Call::ViewDelete { view_id: 9 }
        ]
    );
}

/// A docked branch's counter dropped under the chat opens it there: one undo step takes the
/// place and the window back.
#[gpui::test]
fn a_counter_dropped_in_the_section_opens_its_branch_there_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    let count = cx
        .debug_bounds(sel(format!("att-1-{ask}-count")))
        .expect("the counter")
        .center();
    let to = under_chat(&wb, cx);
    drag(cx, count, to - count, Modifiers::default());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
    docked(&wb, cx, false);
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 5));
    assert!(branch.x == chat.x && branch.y > chat.y, "{branch:?}");
    assert_eq!(saved(&sent(&wb, cx)), 1);
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!((dock_calls(&undo), saved(&undo)), (vec![(5, true)], 1));
    // It was shown in place, so it is again.
    docked(&wb, cx, true);
    assert_eq!(pill_at(&wb, cx, ask), Some("2/2".into()));
}

/// A new branch in the hand is what lands: the low tab "Branch" in colour, the text box at the
/// foot with the message in it.
#[gpui::test]
fn a_new_branch_in_the_hand_looks_as_it_lands(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let what = crate::canvas::carrying::Pulled {
        win: 1,
        item: item_of(&wb, cx, 3),
        what: crate::canvas::carrying::Pull::Branch {
            message: 3,
            text: "Try a table ".into(),
            options: Default::default(),
        },
    };
    let mini = wb.read_with(cx, |t, _| t.pulled_window(&what, (400., 300.)).unwrap());
    assert!(mini.tile && mini.selected && !mini.named);
    assert_eq!(mini.draft, Some("Try a table".into()));
    assert!(mini.branch_from.is_some(), "the arrow of a branch");
}

/// The page: `.wmin { pointer-events: none }`. A message in the hand is over the chat it is to be
/// dropped in: the wheel scrolls that chat.
#[gpui::test]
fn the_wheel_goes_through_a_pulled_message_to_the_chat_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let long = said(4, Some(3), Role::Assistant, &"a line\n\n".repeat(300));
    let ev = ServerMsg::event(Event::NodeUpdated { node: long });
    incoming(&wb, cx, Incoming::msg(ev));
    land_rows(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(0.)));
        })
    });
    let row = on_bubble(cx, ask);
    let (ctrl, left) = (Modifiers::control(), Some(MouseButton::Left));
    cx.simulate_mouse_move(row, None, ctrl);
    cx.simulate_mouse_down(row, MouseButton::Left, ctrl);
    let to = row + point(px(-30.), px(30.));
    cx.simulate_mouse_move(to, left, ctrl);
    super::sections::settle(&wb, cx);
    let state = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            assert!(t.in_hand());
            (t.windows[&1].read(cx).scroll.offset().y, t.camera.pan)
        })
    };
    let hand = cx.debug_bounds("in-hand").expect("the miniature");
    assert!(hand.contains(&to), "it is under the pointer");
    let before = state(cx);
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: to,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
        modifiers: Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    cx.run_until_parked();
    let after = state(cx);
    assert_eq!(after.0, before.0 - px(60.));
    assert_eq!(after.1, before.1, "the canvas stands still");
}

/// O4: a branch goes out of sight while one of its messages is edited: the user is told, and the
/// changed text is in its editor again when the branch is back. Unchanged, it is only closed.
#[gpui::test]
fn a_changed_message_that_goes_out_of_sight_comes_back_changed(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let edited = |cx: &mut VisualTestContext| {
        draw(cx);
        draw(cx);
        wb.read_with(cx, |t, cx| {
            (t.msg_edit.as_ref()).map(|e| e.editor.read(cx).text().to_string())
        })
    };
    let status = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
    };
    for typed in ["", " and by hour"] {
        let (win, item) = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            *l.node_of_item.iter().find(|(_, n)| **n == 5).unwrap().0
        });
        wb.update_in(cx, |t, w, cx| t.start_msg_edit(win, item, w, cx));
        cx.simulate_input(typed);
        docked(&wb, cx, true);
        assert_eq!(edited(cx), None);
        assert_eq!(status(cx).contains("is kept"), !typed.is_empty());
        docked(&wb, cx, false);
        let back = (!typed.is_empty()).then(|| format!("Try a table keyed by tool{typed}"));
        assert_eq!(edited(cx), back);
    }
}
