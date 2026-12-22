//! What one change from the daemon costs with many chats on the canvas.

use super::*;
use crate::derive::{WORK, Work};
use clerse_protocol::{NodeStatus, PermissionMode};

/// `chats` chats of three turns each, the last reply of the first one on its way.
fn many(chats: i64) -> Model {
    let mut nodes = vec![];
    for c in 0..chats {
        for i in 1..=6 {
            let id = c * 10 + i;
            let role = [Role::Assistant, Role::User][(i % 2) as usize];
            let mut n = node(id, (i > 1).then_some(id - 1), role);
            n.content.text = "Some words of a message.\n\n- and a list\n".repeat(20);
            nodes.push(n);
        }
    }
    nodes[5].status = NodeStatus::Streaming;
    let mut m = live_model();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

fn work(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) -> Work {
    WORK.take();
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    draw(cx);
    WORK.take()
}

#[gpui::test]
fn measured_changes(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let n = std::env::var("CLERSE_N").map_or(vec![1, 12, 250], |n| vec![n.parse().unwrap()]);
    for chats in n {
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(many(chats), w, cx));
        cx.run_until_parked();
        for _ in 0..3 {
            draw(cx);
        }
        let delta = |t: &str| Event::AssistantDelta {
            node_id: 6,
            text: t.into(),
            offset: None,
        };
        let mut next = node(7, Some(6), Role::User);
        next.content.text = "a new row".into();
        let mode = Event::ChatModeUpdated {
            node_id: 1,
            mode: PermissionMode::Bypass,
        };
        println!("{chats} delta {:?}", work(&wb, cx, delta("more words")));
        measured_event(&wb, cx, delta(" and more"));
        println!(
            "{chats} row {:?}",
            work(&wb, cx, Event::NodeCreated { node: next })
        );
        println!("{chats} mode {:?}", work(&wb, cx, mode));
        println!("{chats} idle {:?}", {
            WORK.take();
            draw(cx);
            WORK.take()
        });
    }
}

#[inline(never)]
fn measured_event(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    draw(cx);
}

/// As `crowd.sh`: twelve chats, eight replies on their way, each `CLERSE_LONG` bytes long by now.
#[gpui::test]
fn measured_crowd(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let long: usize = std::env::var("CLERSE_LONG").map_or(20_000, |n| n.parse().unwrap());
    let part = "The layout pass resolves each section frame before `painting` child tiles.\n\n- Keep \
                allocations out.\n- Derive scene diffs once.\n\n```rust\nfn a(b: f64) -> f64 {\n    b\n}\n```\n\n";
    let mut m = many(12);
    for c in 0..8 {
        let n = &mut m.nodes[c * 6 + 5];
        n.status = NodeStatus::Streaming;
        n.content.text = part.repeat(long / part.len());
    }
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    for _ in 0..3 {
        draw(cx);
    }
    WORK.take();
    measured_deltas(&wb, cx);
    println!("crowd {long} {:?}", WORK.take());
}

/// A piece of text for each of the eight, and one frame, without drawing what did not change.
#[inline(never)]
fn measured_deltas(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            for c in 0..8 {
                let (node_id, text) = (c * 10 + 6, "more words ".into());
                let ev = Event::AssistantDelta {
                    node_id,
                    text,
                    offset: None,
                };
                l.on_incoming(Incoming::msg(ServerMsg::event(ev)));
            }
        })
    });
    cx.run_until_parked();
}
