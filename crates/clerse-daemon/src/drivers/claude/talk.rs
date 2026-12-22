//! The order of things between us and one `claude`: what may be written when. Pure: the time is given,
//! the lines to write are left in [`Talk::lines`].
//!
//! A turn the CLI starts by itself is interrupted at once and ends within 0.1 s (recorded 2026-12-22,
//! CLI 2.1.355); all that runs in the background goes on. A message that comes while such a turn
//! runs, or is due, waits for its end.

use super::lines::{self, Line};
use super::parser::parse_line;
use super::translate::{OpenAsk, Out, Translator};
use crate::drivers::Stop;
use crate::drivers::event::{AskId, DriverEvent, End, TurnEnd};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

/// How long an interrupted turn may take to end: recorded 0.01 to 0.1 s, on a machine at rest.
pub(super) const STOP_LIMIT: Duration = Duration::from_secs(3);
/// How long after the end of a task, or of a turn, the CLI may take to start its own turn: recorded
/// 0.02 to 0.1 s.
const DUE_LIMIT: Duration = Duration::from_secs(1);

pub(super) struct Talk {
    translator: Translator,
    /// What was said and nobody has taken yet.
    pub events: VecDeque<DriverEvent>,
    /// To write now, in this order.
    pub lines: Vec<Line>,
    /// A message that waits for the end of a turn of the CLI's own.
    waiting: Option<Line>,
    /// When the CLI's own turn, interrupted, must have ended.
    own_ends_by: Option<Instant>,
    /// Something in the background, or a turn, last ended then.
    last_end: Instant,
    interrupts: u64,
}

impl Talk {
    pub(super) fn new(ask_context: bool, now: Instant) -> Self {
        Self {
            translator: Translator::new(ask_context),
            events: VecDeque::new(),
            lines: vec![],
            waiting: None,
            own_ends_by: None,
            last_end: now,
            interrupts: 0,
        }
    }

    /// The CLI printed `line`.
    pub(super) fn read(&mut self, line: &str, now: Instant) {
        let mut out = Out::default();
        for ev in parse_line(line) {
            self.translator.push(ev, &mut out);
        }
        let ends = |e: &DriverEvent| {
            matches!(
                e,
                DriverEvent::TurnEnd(_) | DriverEvent::OwnTurn { .. } | DriverEvent::Background(_)
            )
        };
        if out.events.iter().any(ends) {
            self.last_end = now;
        }
        self.events.append(&mut out.events);
        self.lines.append(&mut out.lines);
        if out.interrupt {
            self.interrupt_line();
            self.own_ends_by = Some(now + STOP_LIMIT);
        } else if !self.translator.own_turn() {
            self.own_ends_by = None;
        }
        self.send_waiting(now);
    }

    /// Starts a turn with `message`, now or as soon as the CLI is free for it.
    pub(super) fn send(&mut self, message: Line, now: Instant) {
        // Not a late answer about the turn before. What is of the background still has to be said: a
        // request nobody hears of is never answered.
        self.events.retain(|e| {
            matches!(
                e,
                DriverEvent::Limits(_)
                    | DriverEvent::Commands(_)
                    | DriverEvent::Background(_)
                    | DriverEvent::OwnTurn { .. }
                    | DriverEvent::YesNotSaid { .. }
                    | DriverEvent::Ask(_)
                    | DriverEvent::AskGone(_)
                    | DriverEvent::Agent(_)
                    | DriverEvent::Warning(_)
            )
        });
        self.waiting = Some(message);
        self.send_waiting(now);
    }

    fn send_waiting(&mut self, now: Instant) {
        let due = self.translator.own_turn_due() && now < self.last_end + DUE_LIMIT;
        if self.translator.own_turn() || due {
            return;
        }
        if let Some(message) = self.waiting.take() {
            self.translator.forget_due();
            self.translator.begin();
            self.lines.push(message);
        }
    }

    /// When [`Self::wake`] has something to do.
    pub(super) fn wake_at(&self) -> Option<Instant> {
        (self.own_ends_by).or_else(|| self.waiting.is_some().then(|| self.last_end + DUE_LIMIT))
    }

    /// It is [`Self::wake_at`]. False: the CLI does not end its own turn, and has to be killed; a
    /// message that waited was never sent.
    pub(super) fn wake(&mut self, now: Instant) -> bool {
        if self.own_ends_by.is_some_and(|by| by <= now) {
            self.own_ends_by = None;
            return false;
        }
        self.send_waiting(now);
        true
    }

    /// The process is over: the end of the turn whose message still waited.
    pub(super) fn never_sent(&mut self) -> Option<DriverEvent> {
        self.waiting.take().map(|_| unsent(End::SessionGone))
    }

    pub(super) fn interrupt(&mut self) -> Stop {
        if self.waiting.take().is_some() {
            // The CLI never heard of it.
            self.events.push_back(unsent(End::Interrupted));
        } else if self.translator.can_interrupt() {
            self.interrupt_line();
        } else {
            return Stop::MustKill;
        }
        Stop::Asked(STOP_LIMIT)
    }

    fn interrupt_line(&mut self) {
        self.interrupts += 1;
        self.lines.push(lines::interrupt_line(self.interrupts));
    }

    /// See [`Translator::close_ask`].
    pub(super) fn close_ask(&mut self, ask: AskId, yes: bool) -> Option<OpenAsk> {
        self.translator.close_ask(ask, yes)
    }
}

/// The end of a turn whose message was not sent.
fn unsent(end: End) -> DriverEvent {
    DriverEvent::TurnEnd(TurnEnd {
        end,
        text: String::new(),
        session_id: None,
        usage: serde_json::Value::Null,
        denied: 0,
        cost_turn: None,
        cost_session: None,
        context_follows: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::event::BackgroundLine;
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
        assert!(matches!(c.talk.interrupt(), Stop::Asked(_)));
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

    /// Recorded: its report is a turn whose origin names no run, then an empty one that does.
    #[test]
    fn both_turns_after_a_background_agent_are_held() {
        let mut c = Chat::new(&["a"]);
        c.ends("a");
        c.send("two");
        for origin in [
            json!({"kind": "peer", "from": "a", "handback": true}),
            json!({"kind": "task-notification", "runId": "r-a"}),
        ] {
            c.says(init());
            assert_eq!(c.wrote(), ["interrupt"]);
            c.says(result(Some(origin)));
        }
        assert_eq!(c.wrote(), ["user"]);
        assert_eq!(own_turns(&c.told()), 2);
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
                assert!(matches!(c.talk.interrupt(), Stop::Asked(_)));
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

    #[test]
    fn a_recorded_turn_of_the_clis_own_is_interrupted_and_the_next_message_answered() {
        let mut c = asked_once();
        for line in recorded("own_turn_interrupted") {
            let own = line["origin"].is_object();
            c.says(line);
            if own {
                assert_eq!(c.wrote(), ["interrupt"], "once, as it was recorded");
                assert_eq!(own_turns(&c.told()), 1);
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
}
