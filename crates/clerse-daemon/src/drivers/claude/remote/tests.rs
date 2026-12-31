use super::super::parser::parse_line;
use super::*;
use serde_json::{Value, json};

const LINK: &str = "https://claude.ai/code/session_6";
const ASKED: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"clerse-remote-1","response":{"claude_code_version":"2.1.358","remote_control_available":true}}}"#;
const READY: &str = r#"{"type":"system","subtype":"bridge_state","state":"ready"}"#;
const GIVEN: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"clerse-remote-2","response":{"session_url":"https://claude.ai/code/session_6","connect_url":"https://claude.ai/code?environment=","environment_id":"","bridge_epoch":1,"bridge_session_id":"cse_7","keeps_session_on_exit":false}}}"#;
const CONNECTED: &str =
    r#"{"type":"system","subtype":"bridge_state","state":"connected","bridge_epoch":1}"#;
const OFF: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"clerse-remote-3"}}"#;

struct Chat {
    remote: Remote,
    talk: RemoteTalk,
    now: Instant,
    out: Vec<Line>,
}

type Answer = oneshot::Receiver<Result<(), String>>;

impl Chat {
    fn new() -> Self {
        let remote = Remote::new().0;
        Self {
            talk: RemoteTalk::new(remote.clone()),
            remote,
            now: Instant::now(),
            out: vec![],
        }
    }

    fn connected() -> Self {
        let mut chat = Self::new();
        chat.on();
        for line in [ASKED, READY, GIVEN, CONNECTED] {
            chat.says(line);
        }
        assert_eq!(chat.state(), connected());
        chat.sent();
        chat
    }

    fn on(&mut self) {
        self.talk.switch(Switch::On, self.now, &mut self.out);
    }

    fn off(&mut self) -> Answer {
        let (done, answer) = oneshot::channel();
        let off = Switch::Off(done);
        self.talk.switch(off, self.now, &mut self.out);
        answer
    }

    fn says(&mut self, line: &str) {
        for event in parse_line(line) {
            self.talk.read(&event, self.now, &mut self.out);
        }
    }

    fn sent(&mut self) -> Vec<Value> {
        let lines = std::mem::take(&mut self.out).into_iter();
        let lines = lines.map(|l| serde_json::from_str::<Value>(l.as_str()).unwrap());
        lines.map(|mut l| l["request"].take()).collect()
    }

    fn state(&self) -> RemoteControl {
        self.remote.changes().borrow().clone()
    }

    fn failure(&self) -> String {
        match self.state() {
            RemoteControl::Failed { reason } => reason,
            other => panic!("{other:?}"),
        }
    }
}

fn connected() -> RemoteControl {
    RemoteControl::Connected { url: LINK.into() }
}

fn switch(enabled: bool) -> Value {
    json!({"subtype": "remote_control", "enabled": enabled})
}

fn refused(id: u64, why: &str) -> String {
    json!({"type": "control_response", "response": {"subtype": "error",
        "request_id": format!("clerse-remote-{id}"), "error": why}})
    .to_string()
}

fn bridge(state: &str) -> String {
    json!({"type": "system", "subtype": "bridge_state", "state": state}).to_string()
}

#[test]
fn it_is_connected_once_the_link_is_given_and_the_cli_says_connected_in_either_order() {
    for lines in [[READY, GIVEN, CONNECTED], [READY, CONNECTED, GIVEN]] {
        let mut chat = Chat::new();
        chat.on();
        assert_eq!(chat.sent(), [json!({"subtype": "initialize"})]);
        chat.says(ASKED);
        assert_eq!(chat.sent(), [switch(true)]);
        for line in lines {
            assert_eq!(chat.state(), RemoteControl::Connecting, "before {line}");
            chat.says(line);
        }
        assert_eq!(chat.state(), connected());
        assert_eq!(chat.talk.wake_at(), None);
    }
}

#[test]
fn off_is_told_once_the_cli_has_answered() {
    let mut chat = Chat::connected();
    let mut answer = chat.off();
    assert_eq!(chat.sent(), [switch(false)]);
    assert_eq!(chat.state(), connected());
    assert!(answer.try_recv().is_err());
    chat.says(OFF);
    assert_eq!(answer.try_recv(), Ok(Ok(())));
    assert_eq!(chat.state(), RemoteControl::Off);
}

#[test]
fn an_off_the_cli_refuses_says_why_without_the_link_and_changes_nothing() {
    let mut chat = Chat::connected();
    let mut answer = chat.off();
    chat.says(&refused(3, &format!("cannot leave {LINK} now")));
    let why = "cannot leave [link] now".to_owned();
    assert_eq!(answer.try_recv(), Ok(Err(why)));
    assert_eq!(chat.state(), connected());
}

#[test]
fn on_right_after_off_is_carried_out_after_it() {
    let mut chat = Chat::connected();
    let _answer = chat.off();
    chat.on();
    assert_eq!(chat.sent(), [switch(false)]);
    chat.says(OFF);
    assert_eq!(chat.sent(), [json!({"subtype": "initialize"})]);
    assert_eq!(chat.state(), RemoteControl::Connecting);

    let mut chat = Chat::connected();
    let _first = chat.off();
    chat.on();
    let _last = chat.off();
    chat.says(OFF);
    assert_eq!(chat.state(), RemoteControl::Off, "the last word was off");
}

#[test]
fn off_before_the_switch_was_sent_needs_no_answer() {
    let mut chat = Chat::new();
    chat.on();
    let mut answer = chat.off();
    assert_eq!(answer.try_recv(), Ok(Ok(())));
    chat.says(ASKED);
    assert_eq!(chat.sent(), [json!({"subtype": "initialize"})]);
    assert_eq!(chat.state(), RemoteControl::Off);
}

#[test]
fn a_cli_without_an_answer_fails_after_its_time_and_a_late_yes_is_switched_off() {
    let mut chat = Chat::new();
    chat.on();
    let by = chat.talk.wake_at().unwrap();
    assert_eq!(by, chat.now + ON_WITHIN);
    chat.says(ASKED);
    assert_eq!(chat.talk.wake_at(), Some(by), "one limit for both answers");
    chat.sent();
    chat.talk.wake(by - Duration::from_millis(1), &mut chat.out);
    assert_eq!(chat.state(), RemoteControl::Connecting);
    chat.talk.wake(by, &mut chat.out);
    let why = chat.failure();
    assert!(
        why.contains("Claude Code 2.1.358") && why.contains("30 seconds"),
        "{why}"
    );
    assert_eq!(chat.sent(), [switch(false)]);
    for line in [GIVEN, CONNECTED, CONNECTED] {
        chat.says(line);
    }
    assert_eq!(chat.failure(), why);
    assert!(chat.sent().is_empty(), "off was told");
}

#[test]
fn connected_unasked_is_switched_off_once() {
    let mut chat = Chat::new();
    for line in [CONNECTED, CONNECTED] {
        chat.says(line);
    }
    assert_eq!(chat.sent(), [switch(false)]);
    assert_eq!(chat.state(), RemoteControl::Off);
}

#[test]
fn an_error_an_unknown_switch_and_an_answer_without_a_link_fail_with_the_version() {
    let no_link = GIVEN.replace("https://claude.ai/code/session_6", "");
    for (answer, why) in [
        (refused(2, "not allowed here"), "not allowed here"),
        (
            refused(2, "Unsupported control request subtype: remote_control"),
            "Unsupported control request subtype",
        ),
        (no_link, "no link"),
        (bridge("failed"), "failed"),
    ] {
        let mut chat = Chat::new();
        chat.on();
        chat.says(ASKED);
        chat.says(&answer);
        let said = chat.failure();
        assert!(
            said.contains("Claude Code 2.1.358") && said.contains(why),
            "{said}"
        );
    }
}

#[test]
fn the_version_is_known_from_init_when_the_cli_refuses_to_say_it() {
    let mut chat = Chat::new();
    let init = json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m",
        "claude_code_version": "2.0.1"});
    chat.says(&init.to_string());
    chat.on();
    chat.says(&refused(
        1,
        "Unsupported control request subtype: initialize",
    ));
    assert_eq!(chat.sent()[1], switch(true), "it is tried all the same");
    chat.says(&refused(
        2,
        "Unsupported control request subtype: remote_control",
    ));
    let why = chat.failure();
    assert!(why.contains("Claude Code 2.0.1"), "{why}");
}

#[test]
fn a_state_nobody_knows_is_a_loss_that_may_pass_and_failed_is_one_for_good() {
    let mut chat = Chat::connected();
    chat.says(&bridge("reconnecting"));
    let lost = chat.state();
    assert!(lost.is_on(), "{lost:?}");
    let RemoteControl::Lost { reason, .. } = lost else {
        panic!("{lost:?}");
    };
    assert!(reason.contains("reconnecting"), "{reason}");
    chat.says(CONNECTED);
    assert_eq!(chat.state(), connected());
    chat.says(&bridge("failed"));
    let lost = chat.state();
    assert!(
        matches!(lost, RemoteControl::Lost { for_good: true, .. }),
        "{lost:?}"
    );
    chat.on();
    assert_eq!(chat.sent(), [json!({"subtype": "initialize"})]);
}

#[test]
fn words_that_hold_the_link_are_hidden_once_it_was_asked_for() {
    let words = format!("see {LINK}\nor session_6, not code");
    assert_eq!(Chat::new().talk.without_link(&words), words);
    let chat = Chat::connected();
    assert_eq!(
        chat.talk.without_link(&words),
        "see [link]\nor [link] not code"
    );
}
