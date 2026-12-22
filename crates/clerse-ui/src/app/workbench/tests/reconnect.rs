//! The connection is lost and made again at once, as when the daemon lets go of an app that missed
//! events: everything is read again, and nothing on screen shows it.

use super::*;
use clerse_protocol::{Node, NodeStatus};

fn delta(offset: usize, text: &str) -> Incoming {
    Incoming::msg(ServerMsg::event(Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: Some(offset as u32),
    }))
}

fn on_model<R>(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Model) -> R,
) -> R {
    let mut out = None;
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            out = Some(f(&mut l.model));
            l.dirty = true;
        })
    });
    draw(cx);
    out.unwrap()
}

/// Reply 4 has text `text` now.
fn nodes(text: &str) -> Vec<Node> {
    let mut reply = node(4, Some(3), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    reply.content.text = text.into();
    vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        reply,
    ]
}

/// The daemon's answers up to the list of nodes, which has not come.
fn back(wb: &Entity<Workbench>, cx: &mut VisualTestContext, waiting: &[PermissionRequest]) {
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        ..Default::default()
    };
    on_model(wb, cx, |m| {
        assert!(m.on_connected().contains(&Call::ProjectList {}));
        let next = m.on_response(&Call::ProjectList {}, Ok(json!([p])));
        for call in [
            Call::EventsSubscribe { project_id: 1 },
            Call::NodeList { project_id: 1 },
        ] {
            assert!(next.contains(&call), "{next:?}");
        }
        m.on_response(&Call::EventsSubscribe { project_id: 1 }, Ok(json!(waiting)));
    });
}

fn listed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, nodes: &[Node]) {
    on_model(wb, cx, |m| {
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    });
}

fn reply_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    on_model(wb, cx, |m| {
        let i = m.index_of(4).unwrap();
        m.nodes[i].content.text.clone()
    })
}

#[gpui::test]
fn a_gap_in_the_middle_of_a_reply_ends_with_the_full_text(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    super::stream::start_turn(&wb, cx);
    let (first, missed) = ("a line\n\n".repeat(80), "missed\n\n");
    incoming(&wb, cx, delta(0, &first));
    draw(cx);
    advance_chats(cx, 3.);
    // Reading further up, a message held for the end of the reply, and one half typed.
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(-40.)));
        })
    });
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    draw(cx);
    let undo = Call::ViewRestore { view_id: 9 };
    on_model(&wb, cx, |m| {
        let delete = Call::ViewDelete { view_id: 9 };
        m.act("close", vec![undo.clone()], vec![delete.clone()]);
        m.on_response(&delete, Ok(json!(null)));
        m.status = "as it was".into();
    });
    camera_saved(&wb, cx);
    let looks = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        let typed = box_text(wb, cx);
        wb.read_with(cx, |t, cx| {
            let m = &t.live_ref().unwrap().model;
            let w = t.windows[&1].read(cx);
            let rects: Vec<_> = t.scene.windows.iter().map(|w| (w.id, w.rect)).collect();
            (
                (typed, t.queue.paragraphs(1), w.scroll.offset()),
                (m.status.clone(), m.is_away(), m.selected),
                (rects, t.camera.pan, t.camera.zoom),
            )
        })
    };
    let before = looks(&wb, cx);
    assert_eq!(before.0.0, "half typed");
    assert_eq!(before.0.1, ["held"]);
    assert_eq!(before.0.2.y, px(-40.));

    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    draw(cx);
    assert_eq!(looks(&wb, cx), before);
    back(&wb, cx, &[]);
    // A piece that does not follow on what is here: the list has what is between.
    let at = first.len() + missed.len();
    incoming(&wb, cx, delta(at, "later"));
    assert_eq!(reply_text(&wb, cx), first);
    assert_eq!(looks(&wb, cx), before);
    let whole = format!("{first}{missed}later");
    listed(&wb, cx, &nodes(&whole));
    incoming(&wb, cx, delta(whole.len(), ", the end"));
    let whole = whole + ", the end";
    assert_eq!(reply_text(&wb, cx), whole);
    draw(cx);
    assert_eq!(looks(&wb, cx), before);
    // The second has passed.
    on_model(&wb, cx, Model::on_late);
    assert_eq!(looks(&wb, cx), before);
    assert_eq!(sent(&wb, cx), [], "nothing went out for it");

    assert_eq!(on_model(&wb, cx, Model::undo), [undo]);
    let end = Event::Result {
        node_id: 4,
        text: whole.clone(),
        cost_usd: None,
        session_id: None,
        usage: json!(null),
        is_error: false,
        reason: None,
    };
    turn_ends(&wb, cx, end);
    assert_eq!(reply_text(&wb, cx), whole);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { node_id: 4, prompt, .. }] if prompt == "held"),
        "{calls:?}"
    );
    assert_eq!(box_text(&wb, cx), "half typed");
}

/// The end of the reply was among what was missed: what was held for it goes out all the same.
#[gpui::test]
fn a_reply_that_ended_in_the_gap_lets_the_held_message_go(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    super::stream::start_turn(&wb, cx);
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    sent(&wb, cx);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    back(&wb, cx, &[]);
    assert_eq!(sent(&wb, cx), []);
    let mut done = nodes("all of it");
    done[3].status = NodeStatus::Done;
    listed(&wb, cx, &done);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { node_id: 4, prompt, .. }] if prompt == "held"),
        "{calls:?}"
    );
}
