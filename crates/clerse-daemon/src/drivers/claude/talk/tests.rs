use super::*;
use crate::drivers::event::{BackgroundLine, Woke};
use crate::drivers::harm::{harmed, harms};
use proptest::prelude::*;
use serde_json::{Value, json};

/// A chat whose turn is over, with the background tasks `tasks` still running (run ids `r-…`).
struct Chat {
    talk: Talk,
    now: Instant,
}

impl Chat {
    fn new(tasks: &[&str]) -> Self {
        let now = Instant::now();
        let mut chat = Self {
            talk: Talk::new(false, now),
            now,
        };
        chat.send("one");
        chat.says(init());
        for t in tasks {
            chat.says(
                json!({"type": "system", "subtype": "task_started", "task_id": t,
                "tool_use_id": "toolu_1", "is_backgrounded": true, "task_type": "local_bash",
                "description": "Wait"}),
            );
        }
        chat.says(result(None));
        chat.wrote();
        chat.told();
        chat
    }

    fn says(&mut self, line: Value) {
        self.talk.read(&line.to_string(), self.now);
    }

    fn send(&mut self, text: &str) {
        let content = lines::user_content(text, &[]);
        self.talk.send(lines::user_line(&content), self.now);
    }

    fn ends(&mut self, task: &str) {
        self.says(
            json!({"type": "system", "subtype": "task_notification", "task_id": task,
            "run_id": format!("r-{task}"), "status": "completed",
            "summary": "\"Wait\" completed (exit code 0)"}),
        );
    }

    /// What was written since, in short.
    fn wrote(&mut self) -> Vec<&'static str> {
        let short = |l: Line| {
            let v: Value = serde_json::from_str(l.as_str()).unwrap();
            if v["type"] == "user" {
                "user"
            } else if v["request"]["subtype"] == "interrupt" {
                "interrupt"
            } else if v["response"]["response"]["behavior"] == "deny" {
                "deny"
            } else {
                "other"
            }
        };
        self.talk.lines.drain(..).map(short).collect()
    }

    fn told(&mut self) -> Vec<DriverEvent> {
        self.talk.events.drain(..).collect()
    }

    fn wake(&mut self) -> bool {
        self.now = self.talk.wake_at().expect("it waits for something");
        self.talk.wake(self.now)
    }
}

fn init() -> Value {
    json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m"})
}

/// The CLI asks the model: there is something in the turn that has begun.
fn requesting() -> Value {
    json!({"type": "system", "subtype": "status", "status": "requesting"})
}

fn says(text: &str) -> Value {
    json!({"type": "assistant", "parent_tool_use_id": null,
        "message": {"content": [{"type": "text", "text": text}]}})
}

fn result(origin: Option<Value>) -> Value {
    let mut v = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "x", "session_id": "s", "total_cost_usd": 0.0});
    if let Some(origin) = origin {
        v["origin"] = origin;
    }
    v
}

/// The end of the turn the CLI starts for `task`.
fn own_result(task: &str) -> Value {
    result(Some(
        json!({"kind": "task-notification", "runId": format!("r-{task}")}),
    ))
}

fn texts(events: &[DriverEvent]) -> Vec<&str> {
    (events.iter())
        .filter_map(|e| match e {
            DriverEvent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn own_turns(events: &[DriverEvent]) -> usize {
    let own = |e: &&DriverEvent| matches!(e, DriverEvent::OwnTurn { .. });
    events.iter().filter(own).count()
}

#[test]
fn the_clis_own_turn_is_interrupted_and_nothing_of_it_is_told() {
    let mut c = Chat::new(&["a"]);
    c.ends("a");
    assert!(c.wrote().is_empty(), "an end is no turn yet");
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(says("mine"));
    assert!(c.wrote().is_empty(), "once");
    c.says(own_result("a"));
    let told = c.told();
    assert!(texts(&told).is_empty());
    assert_eq!(own_turns(&told), 1);
    assert!(!told.iter().any(|e| matches!(e, DriverEvent::Opened { .. })));
    assert_eq!(c.talk.wake_at(), None, "nothing is left to wait for");
    c.send("two");
    assert_eq!(c.wrote(), ["user"], "at once");
}

#[test]
fn a_message_waits_until_both_ended_tasks_had_their_turn() {
    let mut c = Chat::new(&["a", "b"]);
    c.ends("a");
    c.ends("b");
    c.send("two");
    assert!(c.wrote().is_empty(), "the CLI's turn is due");
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(own_result("a"));
    assert!(c.wrote().is_empty(), "the second one is still due");
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(own_result("b"));
    assert_eq!(c.wrote(), ["user"]);
    c.told();
    c.says(init());
    c.says(says("yours"));
    assert_eq!(texts(&c.told()), ["yours"]);
    assert!(c.wrote().is_empty(), "this one is ours");
}

#[test]
fn a_turn_that_does_not_come_holds_a_message_for_a_second_only() {
    let mut c = Chat::new(&["a"]);
    c.ends("a");
    let ended = c.now;
    c.send("two");
    assert!(c.wake());
    assert_eq!(c.now - ended, DUE_LIMIT);
    assert_eq!(c.wrote(), ["user"]);
    // Not kept back as if it could be the CLI's.
    c.says(init());
    c.says(says("yours"));
    assert_eq!(texts(&c.told()), ["yours"]);
}

#[test]
fn an_own_turn_that_does_not_end_costs_the_process_and_says_the_message_was_not_sent() {
    let mut c = Chat::new(&["a"]);
    c.ends("a");
    c.says(init());
    let asked = c.now;
    c.send("two");
    assert!(!c.wake(), "it has to be killed");
    assert_eq!(c.now - asked, STOP_LIMIT);
    assert_eq!(c.wrote(), ["interrupt"], "the message was never written");
    let Some(DriverEvent::TurnEnd(end)) = c.talk.never_sent() else {
        panic!("a turn without an end");
    };
    assert_eq!(end.end, End::SessionGone, "so it is sent again elsewhere");
    assert_eq!(c.talk.never_sent(), None);
}

#[test]
fn a_stop_takes_a_waiting_message_back() {
    let mut c = Chat::new(&["a"]);
    c.ends("a");
    c.told();
    c.send("two");
    assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
    assert!(matches!(&c.told()[..],
        [.., DriverEvent::TurnEnd(t)] if t.end == End::Interrupted));
    c.says(init());
    c.says(own_result("a"));
    assert_eq!(c.wrote(), ["interrupt"], "that of the CLI's turn");
}

/// The task ends just as a message is written: which turn comes first is seen at its end only.
#[test]
fn a_turn_that_crossed_with_our_message_is_told_once_it_is_known_whose_it_is() {
    for own_first in [true, false] {
        let mut c = Chat::new(&["a"]);
        c.send("two");
        c.ends("a");
        c.told();
        if own_first {
            c.says(init());
            c.says(says("mine"));
            assert!(texts(&c.told()).is_empty());
            c.says(own_result("a"));
            let told = c.told();
            assert!(texts(&told).is_empty() && own_turns(&told) == 1);
        }
        c.says(init());
        c.says(says("yours"));
        c.says(result(None));
        let told = c.told();
        assert_eq!(texts(&told), ["yours"], "{own_first}");
        assert!(matches!(told.last(), Some(DriverEvent::TurnEnd(_))));
    }
}

/// A kill would end every other background shell with it.
#[test]
fn a_stop_while_nobody_knows_whose_turn_began_interrupts_and_does_not_kill() {
    for own_first in [true, false] {
        let mut c = Chat::new(&["a", "b"]);
        c.send("two");
        assert!(
            matches!(c.talk.interrupt(c.now), Stop::MustKill),
            "not begun"
        );
        c.ends("a");
        c.says(init());
        assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
        assert_eq!(c.wrote(), ["user", "interrupt"]);
        if own_first {
            c.says(own_result("a"));
            c.says(init());
            assert_eq!(
                c.wrote(),
                ["interrupt"],
                "the first one ended the CLI's turn"
            );
        }
        c.told();
        c.says(
            json!({"type": "result", "subtype": "error_during_execution",
            "is_error": true, "terminal_reason": "aborted_streaming", "session_id": "s"}),
        );
        let told = c.told();
        assert!(
            matches!(told.last(), Some(DriverEvent::TurnEnd(t)) if t.end == End::Interrupted),
            "{own_first}: {told:?}"
        );
    }
}

#[test]
fn what_ended_before_the_next_question_to_the_model_was_told_in_that_turn() {
    let mut c = Chat::new(&["a", "b"]);
    c.send("two");
    c.says(init());
    c.ends("a");
    c.says(json!({"type": "system", "subtype": "status", "status": "requesting"}));
    c.ends("b"); // while the last answer streams
    c.says(result(None));
    let told = |events: Vec<DriverEvent>| -> Vec<String> {
        let task = |e| match e {
            DriverEvent::Background(BackgroundLine::Told { task }) => Some(task),
            _ => None,
        };
        events.into_iter().filter_map(task).collect()
    };
    assert_eq!(told(c.told()), ["a"]);
    c.wrote();
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"], "the turn for b");
}

/// Recorded: its report is a turn whose origin names no run, then an empty one that does. A message
/// that comes meanwhile waits for both, and its reply starts with the report.
#[test]
fn a_message_waits_for_both_turns_after_a_background_agent() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.ends("a");
    c.send("two");
    reports(&mut c, "a");
    assert!(c.wrote().is_empty(), "the empty one is still due");
    empty_turn(&mut c, "a");
    assert_eq!(c.wrote(), ["user"]);
    c.says(init());
    c.says(says("yours"));
    c.says(result(None));
    let told = c.told();
    assert_eq!(texts(&told), ["report of a", "yours"]);
    assert_eq!(own_turns(&told), 2);
    assert_eq!(ends_of_turns(&told), [&End::Completed]);
}

/// The user is asked whenever an agent asks, and the answer still finds its request in the next
/// turn, or after it.
#[test]
fn what_a_background_agent_asks_is_asked_at_any_time() {
    let asks = |c: &mut Chat| {
        c.told();
        c.says(
            json!({"type": "control_request", "request_id": "q", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "agent_id": "a",
            "input": {"command": "ls"}}}),
        );
        match &c.told()[..] {
            [DriverEvent::Ask(ask)] => ask.id,
            other => panic!("{other:?}"),
        }
    };
    let mut c = Chat::new(&["a", "b"]);
    let idle = asks(&mut c);
    assert!(c.wrote().is_empty() && !c.talk.translator.own_turn());
    c.ends("b");
    c.says(init());
    let in_own_turn = asks(&mut c);
    c.says(own_result("b"));
    c.send("two");
    c.says(init());
    let in_turn = asks(&mut c);
    c.says(result(None));
    for ask in [idle, in_own_turn, in_turn] {
        let open = c.talk.close_ask(ask, false).expect("still open");
        assert_eq!(open.request_id, "q");
    }
}

/// It started in the foreground. In the CLI's schema; nobody has recorded it.
#[test]
fn a_task_that_is_moved_to_the_background_is_told_as_started_there_once() {
    for (kind, is_shell) in [("local_bash", true), ("local_agent", false)] {
        let mut c = Chat::new(&[]);
        c.send("two");
        c.says(init());
        c.says(
            json!({"type": "system", "subtype": "task_started", "task_id": "m",
            "tool_use_id": "toolu_2", "is_backgrounded": false, "task_type": kind,
            "description": "Build"}),
        );
        let started = |c: &mut Chat| -> Vec<_> {
            (c.told().into_iter())
                .filter_map(|e| match e {
                    DriverEvent::Background(BackgroundLine::Started { task, shell }) => {
                        Some((task, shell))
                    }
                    _ => None,
                })
                .collect()
        };
        assert!(started(&mut c).is_empty(), "the reply waits for it");
        let moved = json!({"type": "system", "subtype": "task_updated", "task_id": "m",
            "patch": {"is_backgrounded": true}});
        c.says(moved.clone());
        c.says(moved);
        let shell = is_shell.then(|| ("toolu_2".to_owned(), "Build".to_owned()));
        assert_eq!(started(&mut c), [("m".to_owned(), shell)]);
        assert_eq!(c.talk.agents_open(), !is_shell);
        c.says(result(None));
        c.told();
        c.ends("m");
        let ends = |e: &DriverEvent| matches!(e, DriverEvent::Background(BackgroundLine::Ended { task, .. }) if task == "m");
        assert_eq!(c.told().iter().filter(|e| ends(e)).count(), 1);
    }
}

/// The order is made up: each line is in the CLI's schema, the three together were not recorded.
#[test]
fn a_task_told_as_in_the_background_twice_over_is_started_once() {
    let mut c = Chat::new(&[]);
    c.send("two");
    c.says(init());
    for background in [false, true] {
        c.says(
            json!({"type": "system", "subtype": "task_started", "task_id": "m",
            "tool_use_id": "toolu_2", "is_backgrounded": background,
            "task_type": "local_bash", "description": "Build"}),
        );
    }
    c.says(
        json!({"type": "system", "subtype": "task_updated", "task_id": "m",
        "patch": {"is_backgrounded": true}}),
    );
    let starts =
        |e: &DriverEvent| matches!(e, DriverEvent::Background(BackgroundLine::Started { .. }));
    assert_eq!(c.told().iter().filter(|e| starts(e)).count(), 1);
}

/// The one in the background waits for it, and so works on (`TurnAgents::works_on`).
#[test]
fn what_an_agent_of_a_background_agent_asks_can_be_answered_after_the_turn() {
    let mut c = Chat::new(&["a"]);
    c.send("two");
    c.says(init());
    c.says(
        json!({"type": "system", "subtype": "task_started", "task_id": "inner",
        "tool_use_id": "toolu_2", "is_backgrounded": false, "task_type": "local_agent"}),
    );
    c.told();
    c.says(
        json!({"type": "control_request", "request_id": "q", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "agent_id": "inner",
        "input": {"command": "ls"}}}),
    );
    let [DriverEvent::Ask(ask)] = &c.told()[..] else {
        panic!("it asks");
    };
    c.says(result(None));
    assert!(c.talk.close_ask(ask.id, true).is_some());
}

/// It asks, takes that back, and goes on, just before the next message is written: nobody has read
/// it yet.
#[test]
fn what_an_agent_said_before_the_next_message_is_told_after_it() {
    let mut c = Chat::new(&["a"]);
    for id in ["q1", "q2"] {
        c.says(
            json!({"type": "control_request", "request_id": id, "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "agent_id": "a",
            "input": {"command": "ls"}}}),
        );
    }
    c.says(json!({"type": "control_cancel_request", "request_id": "q1"}));
    c.says(
        json!({"type": "assistant", "parent_tool_use_id": "toolu_1", "message": {"content": [
        {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": "ls"}}]}}),
    );
    c.send("two");
    assert_eq!(c.wrote(), ["user"]);
    let told = c.told();
    let [
        DriverEvent::Ask(first),
        DriverEvent::Ask(open),
        DriverEvent::AskGone(gone),
        DriverEvent::Agent(_),
    ] = &told[..]
    else {
        panic!("{told:?}");
    };
    assert_eq!(*gone, first.id);
    assert!(
        c.talk.close_ask(open.id, false).is_some(),
        "it can be answered"
    );
}

/// The lines of the recording `name`.
fn recorded(name: &str) -> Vec<Value> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude");
    let text = std::fs::read_to_string(format!("{dir}/{name}.ndjson")).unwrap();
    (text.lines())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// A new process with its first message.
fn asked_once() -> Chat {
    let now = Instant::now();
    let mut chat = Chat {
        talk: Talk::new(false, now),
        now,
    };
    chat.send("one");
    assert_eq!(chat.wrote(), ["user"]);
    chat
}

/// Stopped while a call of the reply waits for an answer, or one of an agent in the background
/// (which ends with it): the CLI takes the request back, and a yes is not said, also one that
/// crosses with that. The process takes the next message.
#[test]
fn a_stop_takes_back_what_is_asked() {
    for (name, by_agent) in [("interrupt_ask", false), ("interrupt_agent_ask", true)] {
        for crossing in [false, true] {
            let mut c = asked_once();
            let mut lines = recorded(name).into_iter();
            let ask = loop {
                c.says(lines.next().expect("it asks"));
                let asks = |e| match e {
                    DriverEvent::Ask(ask) => Some(ask.id),
                    _ => None,
                };
                if let Some(ask) = c.told().into_iter().find_map(asks) {
                    break ask;
                }
            };
            if by_agent {
                c.send("two");
                c.says(lines.next().unwrap()); // its init
                c.told();
                assert_eq!(c.wrote(), ["user"]);
            }
            assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
            assert_eq!(c.wrote(), ["interrupt"]);
            if crossing {
                assert!(c.talk.close_ask(ask, true).is_some());
            }
            for line in lines.by_ref() {
                let over = line["type"] == "result";
                c.says(line);
                if over {
                    break;
                }
            }
            assert!(c.talk.close_ask(ask, true).is_none());
            let told = c.told();
            let of_ask = told.iter().filter(|e| match e {
                DriverEvent::AskGone(of) => *of == ask && !crossing,
                DriverEvent::YesNotSaid { ask: of, .. } => *of == ask && crossing,
                _ => false,
            });
            assert_eq!(of_ask.count(), 1, "{name}: {told:?}");
            let Some(DriverEvent::TurnEnd(end)) = told.last() else {
                panic!("{name}: {told:?}");
            };
            assert_eq!(end.end, End::Interrupted);
            let ends = |e: &&DriverEvent| {
                matches!(e, DriverEvent::Background(BackgroundLine::Ended { .. }))
            };
            assert_eq!(told.iter().filter(ends).count(), usize::from(by_agent));
            c.send("go on");
            assert_eq!(
                c.wrote(),
                ["user"],
                "{name}: no turn of the CLI's own is due"
            );
        }
    }
}

fn started(task: &str) -> Value {
    json!({"type": "system", "subtype": "task_started", "task_id": task,
        "tool_use_id": format!("toolu_{task}"), "is_backgrounded": true,
        "task_type": "local_agent", "description": format!("Agent {task}")})
}

fn woken(events: &[DriverEvent]) -> Vec<&Woke> {
    (events.iter())
        .filter_map(|e| match e {
            DriverEvent::Woken(by) => Some(by),
            _ => None,
        })
        .collect()
}

fn ends_of_turns(events: &[DriverEvent]) -> Vec<&End> {
    (events.iter())
        .filter_map(|e| match e {
            DriverEvent::TurnEnd(t) => Some(&t.end),
            _ => None,
        })
        .collect()
}

/// The recording had an interrupt there, which ended the two other agents.
#[test]
fn a_recorded_turn_of_the_clis_own_is_told_while_agents_work() {
    let mut c = asked_once();
    for line in recorded("interrupt_agents") {
        let begins = line["status"] == "requesting";
        c.says(line);
        assert!(c.wrote().is_empty(), "never an interrupt of ours");
        let told = c.told();
        if begins && let [Woke::Task { shell, title, .. }] = woken(&told)[..] {
            assert_eq!((*shell, title.as_str()), (false, "Sleep 15 seconds"));
            return;
        }
    }
    panic!("the CLI starts a turn");
}

#[test]
fn a_turn_of_the_clis_own_is_a_whole_turn_while_an_agent_works_and_for_the_last_one() {
    let mut c = Chat::new(&["shell"]);
    c.says(started("a"));
    c.ends("shell");
    c.says(init());
    assert!(c.wrote().is_empty());
    c.says(says("mine"));
    c.says(
        json!({"type": "control_request", "request_id": "r", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"}}}),
    );
    c.says(own_result("shell"));
    let told = c.told();
    let title = "Wait".to_owned();
    let by = Woke::Task {
        shell: true,
        title,
        failed: false,
    };
    assert_eq!(woken(&told), [&by]);
    assert_eq!(texts(&told), ["mine"]);
    assert!(told.iter().any(|e| matches!(e, DriverEvent::Ask(_))));
    assert_eq!(ends_of_turns(&told), [&End::Completed]);
    assert_eq!(own_turns(&told), 0);
    assert_eq!(c.talk.wake_at(), None);

    // Recorded so when the agent does not hand over: one turn, whose origin names its run.
    c.ends("a");
    c.says(init());
    c.says(says("its answer"));
    c.says(own_result("a"));
    assert!(c.wrote().is_empty());
    let told = c.told();
    assert_eq!(woken(&told), [&by_agent("a", false)]);
    assert_eq!(texts(&told), ["its answer"]);
    assert_eq!(ends_of_turns(&told), [&End::Completed]);
    assert_eq!((c.talk.wake_at(), c.talk.agents_open()), (None, false));
}

fn by_agent(task: &str, failed: bool) -> Woke {
    Woke::Task {
        shell: false,
        title: format!("Agent {task}"),
        failed,
    }
}

/// The turn with the report of `task`, as recorded with CLI 2.1.356.
fn reports(c: &mut Chat, task: &str) {
    c.says(init());
    c.says(requesting());
    c.says(says(&format!("report of {task}")));
    c.says(handed_over(task));
}

fn handed_over(task: &str) -> Value {
    result(Some(
        json!({"kind": "peer", "from": task, "handback": true}),
    ))
}

/// The one that follows it.
fn empty_turn(c: &mut Chat, task: &str) {
    c.says(init());
    let mut end = own_result(task);
    end["result"] = "".into();
    end["num_turns"] = 0.into();
    end["model_usage_since_last_result"] = json!({});
    c.says(end);
}

/// Who asks for an agent gets its answer. The empty turn is none.
#[test]
fn the_last_agents_report_is_a_reply_and_the_empty_turn_after_it_is_not() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.ends("a");
    assert!(c.talk.agents_open(), "its process is still needed");
    c.told();
    reports(&mut c, "a");
    let told = c.told();
    assert_eq!(woken(&told), [&by_agent("a", false)]);
    assert_eq!(texts(&told), ["report of a"]);
    assert_eq!(ends_of_turns(&told), [&End::Completed]);
    empty_turn(&mut c, "a");
    let told = c.told();
    assert!(
        matches!(told[..], [DriverEvent::OwnTurn { .. }]),
        "{told:?}"
    );
    assert!(c.wrote().is_empty(), "nothing was interrupted");
    assert_eq!((c.talk.wake_at(), c.talk.agents_open()), (None, false));
    c.send("two");
    assert_eq!(c.wrote(), ["user"]);
}

/// Its `result` has what the other agent has spent meanwhile: a cost, and still nothing to read.
#[test]
fn an_empty_turn_with_a_cost_is_no_reply() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.says(started("b"));
    c.ends("a");
    reports(&mut c, "a");
    c.told();
    c.says(init());
    let mut end = own_result("a");
    end["result"] = "".into();
    end["model_usage_since_last_result"] = json!({"m": {"costUSD": 0.004}});
    c.says(end);
    let told = c.told();
    let [DriverEvent::OwnTurn { cost: Some(cost) }] = told[..] else {
        panic!("{told:?}")
    };
    assert!(cost > 0.0);
    assert!(c.wrote().is_empty() && c.talk.agents_open());
}

#[test]
fn two_agents_have_a_reply_each_in_whatever_order_their_turns_come() {
    // One after the other (recorded); both at once, by task and by kind; one turn for both reports.
    for (order, replies) in [("aAbB", 2), ("abAB", 2), ("aABb", 2), ("aAB", 1)] {
        for together in [false, true] {
            let mut c = Chat::new(&[]);
            c.says(started("a"));
            c.says(started("b"));
            c.ends("a");
            if together {
                c.ends("b");
            }
            for turn in order.chars() {
                if turn == 'b' && !together {
                    c.ends("b");
                }
                let task = turn.to_lowercase().to_string();
                match turn.is_lowercase() {
                    true => reports(&mut c, &task),
                    false => empty_turn(&mut c, &task),
                }
            }
            let told = c.told();
            assert_eq!(woken(&told).len(), replies, "{order} {together}");
            assert_eq!(ends_of_turns(&told).len(), replies);
            assert!(c.wrote().is_empty());
        }
    }
}

/// The turn for a shell stays interrupted, but never while the report may be what begins.
#[test]
fn an_agent_and_a_shell_that_end_together() {
    let mut c = Chat::new(&["shell"]);
    c.says(started("a"));
    c.ends("a");
    c.ends("shell");
    reports(&mut c, "a");
    empty_turn(&mut c, "a");
    assert!(c.wrote().is_empty());
    let told = c.told();
    assert_eq!(woken(&told), [&by_agent("a", false)]);
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(own_result("shell"));
    assert!(woken(&c.told()).is_empty());

    // The shell first: nobody can tell its turn from the agent's before its end.
    let mut c = Chat::new(&["shell"]);
    c.says(started("a"));
    c.ends("shell");
    c.ends("a");
    c.says(init());
    c.says(says("the shell"));
    c.says(own_result("shell"));
    reports(&mut c, "a");
    empty_turn(&mut c, "a");
    assert!(c.wrote().is_empty());
    let told = c.told();
    assert_eq!(texts(&told), ["the shell", "report of a"]);
    assert_eq!(woken(&told)[1], &by_agent("a", false));

    // The shell while the empty one is still due.
    let mut c = Chat::new(&["shell"]);
    c.says(started("a"));
    c.ends("a");
    reports(&mut c, "a");
    c.ends("shell");
    c.told();
    empty_turn(&mut c, "a");
    c.says(init());
    c.says(requesting());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(own_result("shell"));
    assert!(woken(&c.told()).is_empty());
}

/// It ends every agent, and nothing may wake Claude after it: not a report that was due already, nor one
/// that crosses with the Stop.
#[test]
fn after_a_stop_no_report_is_told() {
    for crosses in [false, true] {
        let mut c = Chat::new(&[]);
        c.says(started("a"));
        c.says(started("b"));
        c.ends("a");
        if !crosses {
            c.ends("b");
        }
        c.says(init());
        c.says(says("report"));
        assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
        assert_eq!(c.wrote(), ["interrupt"]);
        if crosses {
            c.ends("b");
        }
        let mut end = handed_over("a");
        end["is_error"] = true.into();
        end["terminal_reason"] = "aborted_streaming".into();
        c.says(end);
        assert_eq!(ends_of_turns(&c.told()), [&End::Interrupted]);
        assert!(!c.talk.agents_open(), "nothing is waited for");
        empty_turn(&mut c, "a");
        assert!(c.wrote().is_empty());
        c.says(init());
        c.says(requesting());
        assert_eq!(c.wrote(), ["interrupt"], "that of b");
        c.says(handed_over("b"));
        empty_turn(&mut c, "b");
        let told = c.told();
        assert!(woken(&told).is_empty() && ends_of_turns(&told).is_empty());
        // The next message starts afresh.
        c.send("two");
        c.wrote();
        c.says(init());
        c.says(started("c"));
        c.says(result(None));
        c.ends("c");
        c.told();
        reports(&mut c, "c");
        assert_eq!(woken(&c.told()), [&by_agent("c", false)]);
    }
}

#[test]
fn a_stopped_agent_wakes_nobody_and_a_failed_one_does() {
    for status in ["stopped", "failed"] {
        let mut c = Chat::new(&[]);
        c.says(started("a"));
        c.says(
            json!({"type": "system", "subtype": "task_notification", "task_id": "a",
            "run_id": "r-a", "status": status, "summary": "x"}),
        );
        assert_eq!(c.talk.agents_open(), status == "failed");
        c.says(init());
        c.says(says("hm"));
        c.says(own_result("a"));
        let told = c.told();
        if status == "failed" {
            assert_eq!(woken(&told), [&by_agent("a", true)]);
            assert!(c.wrote().is_empty());
        } else {
            assert!(woken(&told).is_empty());
            assert_eq!(c.wrote(), ["interrupt"], "nobody knows why it began");
        }
    }
}

/// The message was written before the agent ended.
#[test]
fn a_report_that_crosses_with_a_message_is_the_start_of_its_reply() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.send("two");
    c.ends("a");
    reports(&mut c, "a");
    c.told();
    empty_turn(&mut c, "a");
    assert!(ends_of_turns(&c.told()).is_empty());
    c.says(init());
    c.says(says("yours"));
    assert_eq!(texts(&c.told()), ["yours"], "at once");
    c.says(result(None));
    assert_eq!(ends_of_turns(&c.told()), [&End::Completed]);
    assert_eq!(c.wrote(), ["user"]);

    // Ours comes before the empty one: it still streams.
    c.send("three");
    c.says(started("b"));
    c.ends("b");
    reports(&mut c, "b");
    c.told();
    c.says(init());
    c.says(requesting());
    c.says(says("yours"));
    assert_eq!(texts(&c.told()), ["yours"]);
}

/// The model was asked something after the agent's end, and so has its report: no turn follows (recorded
/// 2026-12-22, CLI 2.1.356). One that does is for something else, and is interrupted.
#[test]
fn an_agent_that_ends_in_a_turn_of_ours() {
    for next in ["report", "empty", "shell"] {
        let mut c = Chat::new(&["shell"]);
        c.says(started("a"));
        c.send("two");
        c.says(init());
        c.ends("a");
        c.says(requesting());
        if next == "shell" {
            c.ends("shell");
        }
        c.says(result(None));
        c.told();
        c.wrote();
        match next {
            "report" => reports(&mut c, "a"),
            "empty" => empty_turn(&mut c, "a"),
            _ => {
                c.says(init());
                c.says(requesting());
            }
        }
        assert!(woken(&c.told()).is_empty(), "{next}");
        assert_eq!(c.wrote(), ["interrupt"], "{next}");
    }
}

/// Nobody has recorded what the CLI does with the report then: its process stays the second in which it
/// can come.
#[test]
fn the_report_is_due_again_when_the_reply_that_had_it_fails() {
    for fails in [false, true] {
        let mut c = Chat::new(&[]);
        c.send("two");
        c.says(init());
        c.says(started("a"));
        c.ends("a");
        c.says(requesting());
        let mut end = result(None);
        end["is_error"] = fails.into();
        c.says(end);
        c.told();
        let due = (c.talk.agents_open(), c.talk.report_due());
        assert_eq!(due, (fails, fails));
        if fails {
            reports(&mut c, "a");
            assert_eq!(woken(&c.told()).len(), 1);
            assert_eq!(c.wrote(), ["user"], "nothing was interrupted");
        }
    }
}

#[test]
fn an_own_turn_that_only_fails_is_told() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.ends("a");
    c.says(init());
    let mut end = handed_over("a");
    end["is_error"] = true.into();
    end["result"] = "API Error: 529".into();
    c.says(end);
    let told = c.told();
    assert_eq!(woken(&told).len(), 1);
    assert!(matches!(ends_of_turns(&told)[..], [End::Failed { .. }]));
}

/// Else the process would be kept for it for good.
#[test]
fn a_report_that_does_not_come_is_waited_for_a_second_only() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.ends("a");
    c.told();
    let ended = c.now;
    assert!(c.wake());
    assert_eq!(c.now - ended, DUE_LIMIT);
    assert!(!c.talk.agents_open());
    assert_eq!(own_turns(&c.told()), 1, "whoever holds the process looks");
    assert_eq!(c.talk.wake_at(), None);
    reports(&mut c, "a");
    assert_eq!(woken(&c.told()).len(), 1, "late is better than never");
}

/// Its kind is not known, and only the CLI's list had it.
#[test]
fn the_end_of_an_unknown_kind_of_task_counts_as_an_agents() {
    let mut c = Chat::new(&[]);
    c.says(
        json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [
        {"task_id": "x", "task_type": "new"}]}),
    );
    c.ends("x");
    c.says(init());
    c.says(says("x is over"));
    c.says(own_result("x"));
    assert_eq!(woken(&c.told()), [&Woke::Unknown]);
    assert!(c.wrote().is_empty());
}

/// Only the list says that there is one, and of a kind nobody knows.
#[test]
fn a_turn_is_not_interrupted_when_the_cli_only_lists_an_agent() {
    let mut c = Chat::new(&["shell"]);
    c.says(
        json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [
        {"task_id": "shell", "task_type": "local_bash"}, {"task_id": "x", "task_type": "new"}]}),
    );
    c.ends("shell");
    c.says(init());
    assert!(c.wrote().is_empty());
}

/// The CLI's turn is the start of the reply to a message that waits for its end.
#[test]
fn a_message_sent_in_a_told_turn_waits_for_its_end_and_has_all_of_it() {
    for read_first in [false, true] {
        let mut c = Chat::new(&["shell"]);
        c.says(started("a"));
        c.ends("shell");
        c.says(init());
        if read_first {
            c.told();
        }
        c.send("two");
        assert_eq!(c.talk.wake_at(), None, "only its end is waited for");
        c.says(says("mine"));
        assert!(c.wrote().is_empty());
        c.says(own_result("shell"));
        assert_eq!(c.wrote(), ["user"]);
        c.says(init());
        c.says(says("yours"));
        c.says(result(None));
        let told = c.told();
        assert_eq!(texts(&told), ["mine", "yours"]);
        assert_eq!(own_turns(&told), 1);
        assert_eq!(ends_of_turns(&told), [&End::Completed]);
    }
}

/// The whole turn came before anybody read it.
#[test]
fn a_told_turn_that_is_over_does_not_end_the_message_sent_after_it() {
    let mut c = Chat::new(&["shell"]);
    c.says(started("a"));
    c.ends("shell");
    c.says(init());
    c.says(says("mine"));
    c.says(own_result("shell"));
    c.send("two");
    assert_eq!(c.wrote(), ["user"]);
    let told = c.told();
    assert_eq!((texts(&told), own_turns(&told)), (vec!["mine"], 1));
    assert!(ends_of_turns(&told).is_empty());
}

#[test]
fn a_stop_ends_a_told_turn_and_the_message_that_waits_for_it() {
    for waits in [false, true] {
        let mut c = Chat::new(&["shell"]);
        c.says(started("a"));
        c.ends("shell");
        c.says(init());
        c.says(requesting());
        if waits {
            c.send("two");
        }
        assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
        assert_eq!(c.wrote(), ["interrupt"]);
        assert!(ends_of_turns(&c.told()).is_empty(), "the CLI still talks");
        let mut end = own_result("shell");
        end["is_error"] = true.into();
        end["terminal_reason"] = "aborted_streaming".into();
        c.says(end);
        let told = c.told();
        assert_eq!(ends_of_turns(&told), [&End::Interrupted]);
        assert_eq!(own_turns(&told), usize::from(waits));
        assert!(c.wrote().is_empty(), "the message is not sent");
        c.send("three");
        assert_eq!(c.wrote(), ["user"]);
    }
}

/// As recorded with CLI 2.1.356: an interrupt between turns ends the agents without a turn. What comes
/// after it wakes nobody until the next message.
#[test]
fn a_stop_between_turns_ends_the_agents_and_what_they_had_to_report() {
    let killed = |task: &str| {
        json!({"type": "system", "subtype": "task_notification", "task_id": task,
            "status": "stopped", "summary": "x"})
    };
    let mut c = Chat::new(&["shell"]);
    assert!(matches!(c.talk.interrupt(c.now), Stop::MustKill), "a shell");
    for task in ["a", "b", "c"] {
        c.says(started(task));
    }
    c.ends("a"); // its report is due
    c.told();
    assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(killed("b"));
    assert!(c.talk.agents_open(), "until the CLI says that all are over");
    c.says(killed("c"));
    assert!(!c.talk.agents_open());
    for task in ["a", "shell"] {
        if task == "shell" {
            c.ends(task);
        }
        c.says(init());
        c.says(requesting());
        assert_eq!(c.wrote(), ["interrupt"], "{task}");
        c.says(own_result(task));
        let told = c.told();
        assert!(woken(&told).is_empty() && ends_of_turns(&told).is_empty());
    }
    c.send("two");
    assert_eq!(c.wrote(), ["user"]);
    c.says(init());
    c.says(started("d"));
    c.says(result(None));
    c.ends("d");
    c.says(init());
    c.says(requesting());
    assert_eq!(woken(&c.told()).len(), 1, "told again");
}

/// It lands on a turn that has just begun: that one must end too.
#[test]
fn a_stop_between_turns_ends_the_one_that_has_begun() {
    let mut c = Chat::new(&[]);
    c.says(started("a"));
    c.ends("a");
    c.says(init());
    assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
    assert_eq!(c.wrote(), ["interrupt"]);
    assert!(!c.wake(), "it does not end: killed");
}

/// The message was written as the turn began: the Stop hits that one, and then the message's.
#[test]
fn a_stop_that_a_turn_of_the_clis_own_took_is_written_again() {
    let mut c = Chat::new(&["shell"]);
    c.says(started("a"));
    c.send("two");
    c.ends("shell");
    c.says(init());
    assert_eq!(c.wrote(), ["user"]);
    assert!(matches!(c.talk.interrupt(c.now), Stop::Asked(_)));
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(own_result("shell"));
    assert!(c.wrote().is_empty(), "ours has not begun");
    c.says(init());
    assert_eq!(c.wrote(), ["interrupt"]);
    c.says(says("more"));
    assert!(c.wrote().is_empty(), "once");
}

/// The recording had an interrupt of the prober's there; ours would not come.
#[test]
fn a_recorded_turn_for_the_last_agent_is_told_and_the_next_message_answered() {
    let mut c = asked_once();
    for line in recorded("own_turn_interrupted") {
        let own = line["origin"].is_object();
        c.says(line);
        if own {
            assert!(c.wrote().is_empty(), "never an interrupt of ours");
            let told = c.told();
            assert!(matches!(
                woken(&told)[..],
                [Woke::Task { shell: false, .. }]
            ));
            assert_eq!(ends_of_turns(&told), [&End::Completed, &End::Interrupted]);
            c.send("what did it say?");
            assert_eq!(c.wrote(), ["user"], "at once");
        }
    }
    let told = c.told();
    assert_eq!(texts(&told).concat(), "The agent answered **42**.");
    assert_eq!(own_turns(&told), 0);
}

/// The message was written just before the CLI said that the shell has ended.
#[test]
fn a_recorded_message_that_crosses_with_the_clis_own_turn_gets_its_own_answer() {
    let mut c = asked_once();
    for line in recorded("own_turn_first") {
        if line["subtype"] == "task_updated" {
            c.told();
            c.send("Say hi.");
            assert_eq!(c.wrote(), ["user"]);
        }
        c.says(line);
    }
    let told = c.told();
    assert_eq!(texts(&told).concat(), "Hi.");
    assert_eq!(own_turns(&told), 1);
    let ends = |e: &&DriverEvent| matches!(e, DriverEvent::TurnEnd(_));
    assert_eq!(told.iter().filter(ends).count(), 1);
    assert!(c.wrote().is_empty(), "nothing to interrupt");
}

#[test]
fn a_stopped_task_gives_no_turn_to_wait_for() {
    let mut c = Chat::new(&["a"]);
    c.says(
        json!({"type": "system", "subtype": "task_notification", "task_id": "a",
        "status": "stopped", "summary": "stopped"}),
    );
    c.send("two");
    assert_eq!(c.wrote(), ["user"]);
}

const RECORDED: &[&str] = &[
    "agent_background",
    "allow",
    "ask",
    "deny",
    "mode_plan",
    "subagent_forwarded",
    "tasks_chat",
];

proptest! {
    /// Whatever happens to the lines of a turn before its `result`: nothing panics, and the turn ends.
    #[test]
    fn a_damaged_turn_still_ends(name in proptest::sample::select(RECORDED), harms in harms()) {
        let path = format!("{}/../../dev/fixtures/claude/{name}.ndjson", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(path).unwrap();
        let is_end = |l: &&str| {
            serde_json::from_str::<Value>(l).is_ok_and(|v| v["type"] == "result")
        };
        let end = text.lines().find(is_end).unwrap();
        let lines: Vec<String> =
            text.lines().take_while(|l| !is_end(l)).map(str::to_owned).collect();
        let lines = harmed(lines, &harms);
        let now = Instant::now();
        let mut talk = Talk::new(true, now);
        talk.send(lines::user_line(&json!("go")), now);
        for line in &lines {
            talk.read(line, now);
        }
        talk.read(end, now);
        let ends = |e: &DriverEvent| matches!(e, DriverEvent::TurnEnd(_));
        prop_assert!(talk.events.iter().any(ends));
    }
}
