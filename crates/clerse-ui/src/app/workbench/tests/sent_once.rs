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

fn asks_to_answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ask: &PermissionRequest) {
    let event = Event::ControlRequest(ask.clone());
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(grace);
    draw(cx);
}

fn reads_the_requests(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &mut Daemon,
    ask: &PermissionRequest,
) {
    let read = Call::EventsSubscribe { project_id: 1 };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.send_all(vec![read]))
    });
    let read = loop {
        let request = daemon.hears();
        if matches!(request.call, Call::EventsSubscribe { .. }) {
            break request.id;
        }
    };
    let waiting = clerse_protocol::Outcome::Result(json!([ask]));
    incoming(wb, cx, answer(read, false, waiting));
    draw(cx);
}

fn answers_on_the_way(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    wb.read_with(cx, |t, _| {
        let calls = t.live_ref().unwrap().unanswered();
        let is_answer = |call: &Call| matches!(call, Call::PermissionRespond { .. });
        calls.filter(|(_, call)| is_answer(call)).count()
    })
}

#[gpui::test]
fn who_types_a_no_has_taken_back_a_yes_that_was_lost(cx: &mut TestAppContext) {
    let ask = permission("r1", 1);
    let mut went = vec![];
    for (typed, in_the_hub, late) in [
        ("", false, false),
        ("because", false, false),
        ("because", false, true),
        ("because", true, false),
        ("because", true, true),
    ] {
        let case = format!("{typed:?}, in the Hub: {in_the_hub}, late: {late}");
        let (wb, cx) = app(cx, chat(NodeStatus::Streaming));
        let _first = Daemon::meets(&wb, cx, 3);
        asks_to_answer(&wb, cx, &ask);
        cx.simulate_keystrokes("y");
        assert_eq!(answers_on_the_way(&wb, cx), 1, "{case}");
        incoming(&wb, cx, Incoming::Closed("cut".into()));
        draw(cx);
        if in_the_hub {
            wb.update(cx, |t, _| {
                let m = &mut t.live_mut().unwrap().model;
                (m.view, m.menu.layer) = (View::Menu, crate::hub::live::Layer::Waiting);
                m.menu.request = Some("r1".into());
            });
            for key in "N b e c a u s e".split(' ') {
                wb.update_in(cx, |t, w, cx| t.model_key(key, false, w, cx));
            }
        } else {
            wb.update_in(cx, |t, w, cx| t.start_perm_reply(None, w, cx));
            cx.simulate_input(typed);
        }
        if late {
            wb.update_in(cx, |t, w, cx| t.on_late(w, cx));
            draw(cx);
        }
        let mut daemon = Daemon::meets(&wb, cx, 4);
        reads_the_requests(&wb, cx, &mut daemon, &ask);
        if answers_on_the_way(&wb, cx) > 0 {
            went.push(case);
            continue;
        }
        let (waits, field, hub) = wb.read_with(cx, |t, cx| {
            let m = &t.live_ref().unwrap().model;
            let field = t.perm_reply.as_ref();
            let field = field.map(|r| r.input.read(cx).content.to_string());
            (m.permissions.len(), field, m.menu.text.clone())
        });
        assert_eq!(waits, 1, "{case}");
        match (in_the_hub, late) {
            (false, false) => assert_eq!(field.as_deref(), Some(typed), "{case}"),
            (true, false) => assert_eq!(hub, typed, "{case}"),
            (_, true) => {}
        }
    }
    assert_eq!(went, [""; 0], "the yes went out");
}
