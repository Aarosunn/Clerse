use super::held::done_at;
use super::unsent::{app, chat, finds, left, select};
use super::*;
use crate::app::client::pair_with;
use clerse_protocol::{DaemonVersion, NodeStatus, PROTOCOL, Request, TurnStarted};
use futures::channel::mpsc::UnboundedReceiver;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;

struct Daemon {
    read: BufReader<UnixStream>,
    _said: UnboundedReceiver<Incoming>,
}

impl Daemon {
    fn meets(wb: &Entity<Workbench>, cx: &mut VisualTestContext, n: u64) -> Daemon {
        let at = json!({"run": "0".repeat(32), "n": n});
        let version = json!({"version": "1", "protocol": PROTOCOL, "can": ["once"], "at": at});
        let version: DaemonVersion = serde_json::from_value(version).unwrap();
        let ((conn, said), stream) = pair_with(&version);
        let patience = std::time::Duration::from_secs(30);
        stream.set_read_timeout(Some(patience)).unwrap();
        wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| l.connected(conn)));
        draw(cx);
        Daemon {
            read: BufReader::new(stream),
            _said: said,
        }
    }

    fn hears(&mut self) -> Request {
        let mut line = String::new();
        self.read.read_line(&mut line).expect("a request in time");
        serde_json::from_str(&line).unwrap()
    }

    fn hears_a_message(&mut self) -> Request {
        loop {
            let request = self.hears();
            if matches!(request.call, Call::TurnSend { .. }) {
                return request;
            }
        }
    }
}

fn answer(id: u64, again: bool, outcome: clerse_protocol::Outcome) -> Incoming {
    Incoming::msg(ServerMsg::Response(clerse_protocol::Response {
        id,
        outcome,
        again,
    }))
}

fn started(text: &str) -> clerse_protocol::Outcome {
    let turn = TurnStarted {
        user_node: said(4, Some(2), Role::User, text),
        assistant_node: said(5, Some(4), Role::Assistant, "done"),
    };
    clerse_protocol::Outcome::Result(json!(turn))
}

fn prompts(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| {
        let nodes = t.live_ref().unwrap().model.nodes.iter();
        let users = nodes.filter(|n| n.role == Role::User && n.status != NodeStatus::Draft);
        users.map(|n| n.content.text.clone()).collect()
    })
}

#[gpui::test]
fn a_message_from_the_queue_goes_out_once_over_a_cut(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Streaming));
    let mut daemon = Daemon::meets(&wb, cx, 3);
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    assert_eq!(wb.read_with(cx, |t, _| t.queue.paragraphs(1)), ["held"]);
    turn_ends(&wb, cx, done_at(2));
    let first = daemon.hears_a_message();
    assert!(first.once.is_some());

    incoming(&wb, cx, Incoming::Closed("cut".into()));
    draw(cx);
    assert_eq!(box_text(&wb, cx), "");
    let mut daemon = Daemon::meets(&wb, cx, 9);
    assert_eq!(daemon.hears(), first, "before anything new");
    incoming(&wb, cx, answer(first.id, true, started("held")));
    draw(cx);
    assert_eq!(prompts(&wb, cx), ["a question", "held"]);
    assert_eq!(box_text(&wb, cx), "");
    assert!(wb.read_with(cx, |t, _| t.queue.paragraphs(1).is_empty()));
}

#[gpui::test]
fn a_message_without_an_answer_outlives_the_app_and_is_only_asked_about(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let mut daemon = Daemon::meets(&wb, cx, 3);
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    let first = daemon.hears_a_message();
    let on_the_line = left(&wb, cx);
    incoming(&wb, cx, Incoming::Closed("cut".into()));
    draw(cx);
    let kept = left(&wb, cx);
    assert_eq!(kept, on_the_line, "also while there is no connection");
    assert_eq!(json!(kept)[0]["what"]["since"]["n"], 3);

    for arrived in [true, false] {
        let (wb, cx) = app(cx, chat(NodeStatus::Done));
        let mut daemon = Daemon::meets(&wb, cx, 9);
        select(&wb, cx, 2);
        finds(&wb, cx, kept.clone());
        let asked = daemon.hears_a_message();
        let once = first.once.clone().unwrap();
        let once = Some(clerse_protocol::Once { drop: true, ..once });
        let only_asked = Request {
            once,
            ..first.clone()
        };
        assert_eq!(asked, only_asked);
        assert_eq!(left(&wb, cx), kept, "another end of the app loses nothing");
        let dropped = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Dropped, "no");
        let outcome = match arrived {
            true => started("go on"),
            false => clerse_protocol::Outcome::Error(dropped),
        };
        incoming(&wb, cx, answer(first.id, arrived, outcome));
        draw(cx);
        let (there, back) = match arrived {
            true => (vec!["a question", "go on"], ""),
            false => (vec!["a question"], "go on"),
        };
        assert_eq!(prompts(&wb, cx), there);
        assert_eq!(box_text(&wb, cx), back);
    }
}
