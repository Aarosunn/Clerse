//! Versions of a message, wired (M52, M20, M21, M22, M23): a branch tile folds onto its message's
//! switcher and back, a version is pulled out by its counter or with ctrl, and a reply moves into
//! a note View.
use super::*;
use clerse_protocol::{CanvasLayout, ViewKind, ViewState};

fn said(id: NodeId, parent: Option<NodeId>, role: Role, text: &str) -> clerse_protocol::Node {
    let mut n = node(id, parent, role);
    n.content.text = text.into();
    n
}

/// Chat 1 -> 2 -> 3 -> 4 and a branch 5 -> 6 forking reply 2 (a tile).
fn open_versions(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = vec![
        said(1, None, Role::User, "Make the timeout configurable"),
        said(2, Some(1), Role::Assistant, "A clamped field"),
        said(3, Some(2), Role::User, "Deny when the timer fires"),
        said(4, Some(3), Role::Assistant, "Done"),
        said(5, Some(2), Role::User, "Try a table keyed by tool"),
        said(6, Some(5), Role::Assistant, "Bash 30 s"),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.fork_heads.insert(5);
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
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 1.;
        t.camera.pan = point(-300., 0.);
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn sel(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn thread_wins(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        (t.scene.windows.iter())
            .filter(|w| w.kind == crate::canvas::scene::WinKind::Thread)
            .map(|w| w.id)
            .collect()
    })
}

/// The pill under window 1's `item`th item: `n/N` and whether it is a docked branch.
fn pill_at(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    item: usize,
) -> Option<(String, bool)> {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1)?;
        match &w.body {
            Body::Thread { items, .. } => match items.get(item) {
                Some(Item::User { attempts, .. }) => {
                    attempts.as_ref().map(|a| (a.label(), a.branch))
                }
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
            let mut head = said(5, Some(2), Role::User, "Try a table keyed by tool");
            head.content.docked = on;
            l.model.on_response(
                &Call::BranchDock {
                    node_id: 5,
                    docked: on,
                },
                Ok(json!(head)),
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
    assert_eq!(pill_at(&wb, cx, ask), Some(("1/2".into(), false)));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!(dock_calls(&undo), [(5, false)], "u unfolds it");
    docked(&wb, cx, false);
    assert_eq!(thread_wins(&wb, cx), [1, 5], "unfolded: the tile is back");
}

/// M20: the switcher flips to the docked branch, which shows in place with a branch icon; its
/// icon opens the tile again. Flipping is the UI's own: no call.
#[gpui::test]
fn a_docked_branch_shows_on_the_switcher_and_its_icon_opens_the_tile(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    docked(&wb, cx, true);
    sent(&wb, cx);
    let ask = item_of(&wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some(("2/2".into(), true)));
    assert!(sent(&wb, cx).is_empty(), "a flip is the UI's own");
    click_on(cx, sel(format!("att-1-{ask}-open")));
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
}

/// Message 3 shows branch 5, docked on it, in its place: the item it stands at.
fn docked_in_place(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    docked(wb, cx, true);
    let ask = item_of(wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(wb, cx, ask), Some(("2/2".into(), true)));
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
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let ask = item_of(&wb, cx, 3);
    click_on(cx, sel(format!("att-1-{ask}-next")));
    assert_eq!(pill_at(&wb, cx, ask), Some(("1/2".into(), false)));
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
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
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

/// M22: ctrl-drag of your message pulls the version it shows out the same way.
#[gpui::test]
fn ctrl_dragging_your_message_opens_the_docked_branch_it_shows(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = docked_in_place(&wb, cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let row = cx.debug_bounds(sel(format!("msg-1-{ask}"))).unwrap();
    // On the bubble, at the row's right end: the switcher stands in the middle, left of it.
    let row = point(row.right() - px(20.), row.center().y);
    let out = under_chat(&wb, cx) - row;
    // Without ctrl the drag does nothing.
    drag(cx, row, out, Modifiers::default());
    assert!(sent(&wb, cx).is_empty());
    drag(cx, row, out, Modifiers::control());
    assert_eq!(dock_calls(&sent(&wb, cx)), [(5, false)]);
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

#[gpui::test]
fn ctrl_dragging_the_only_version_leaves_it_in_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let ask = item_of(&wb, cx, 3);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let row = cx
        .debug_bounds(sel(format!("msg-1-{ask}")))
        .unwrap()
        .center();
    drag(cx, row, point(px(700.), px(300.)), Modifiers::control());
    assert!(sent(&wb, cx).is_empty());
    assert!(wb.read_with(cx, |t, _| {
        t.live_ref().unwrap().model.status.contains("own version")
    }));
}

/// M23: ctrl-drag of a reply makes a note View of it and hides the reply: two calls, and one
/// undo step that takes both back once the View's id is known.
#[gpui::test]
fn ctrl_dragging_a_reply_makes_a_note_view_and_hides_it_in_one_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_versions(cx);
    let reply = item_of(&wb, cx, 4);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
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
    drop_counter(cx, true);
}

/// The same for a branch made outside this app, which is in no list of fork heads.
#[gpui::test]
fn a_counter_of_a_branch_made_elsewhere_lands_where_it_is_dropped(cx: &mut TestAppContext) {
    drop_counter(cx, false);
}

fn drop_counter(cx: &mut TestAppContext, own: bool) {
    let (wb, cx) = open_versions(cx);
    if !own {
        wb.update(cx, |t, _| t.live_mut().unwrap().model.fork_heads.clear());
    }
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
    let saved = |calls: &[Call]| -> usize {
        (calls.iter())
            .filter(|c| matches!(c, Call::CanvasSet { .. }))
            .count()
    };
    assert_eq!(saved(&sent(&wb, cx)), 1);
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!((dock_calls(&undo), saved(&undo)), (vec![(5, true)], 1));
}
