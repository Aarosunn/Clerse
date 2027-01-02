use crate::harness::*;
use crate::own_turns::{call, started};
use crate::sessions::{fake_pids, is_dead};
use crate::spawned::until;
use clerse_protocol::Event;
use serde_json::{Value, json};
use std::path::Path;

mod phone;

const LINK: &str = "https://claude.ai/code/session_6";

fn bridge(state: &str) -> Value {
    json!({"type": "system", "subtype": "bridge_state", "state": state})
}

fn yes(answer: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "response": answer}})
}

fn no(why: &str) -> Value {
    json!({"type": "control_response", "response": {"subtype": "error", "error": why}})
}

fn asked() -> Value {
    json!([yes(
        json!({"claude_code_version": "2.1.358", "remote_control_available": true})
    )])
}

fn works() -> Value {
    let given = yes(json!({"session_url": LINK, "bridge_epoch": 1}));
    let off = json!({"type": "control_response", "response": {"subtype": "success"}});
    json!({"initialize": asked(), "on": [bridge("ready"), given, bridge("connected")], "off": [off]})
}

fn connected() -> Value {
    json!({"state": "connected", "url": LINK})
}

fn told(event: &Event, head: i64, state: &str) -> Option<Value> {
    let event = serde_json::to_value(event).unwrap();
    let chat = &event["chat"];
    let now = &chat["remote_control"];
    (chat["node_id"] == head && now["state"] == state).then(|| now.clone())
}

struct Chat {
    env: Env,
    c: Client,
    project: i64,
    root: i64,
}

impl Chat {
    async fn with(lines: &[String], later: &[String], answers: &Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        std::fs::write(file("remote.json"), answers.to_string()).unwrap();
        std::fs::write(file("fixture.ndjson"), lines.join("\n")).unwrap();
        std::fs::write(file("later.ndjson"), later.join("\n")).unwrap();
        let extra = format!(
            "FAKE_CLAUDE_REMOTE='{}' FAKE_CLAUDE_LATER_FIXTURE='{}'",
            file("remote.json").display(),
            file("later.ndjson").display()
        );
        let fixture = file("fixture.ndjson");
        let env = Env::build(dir, fixture.to_str().unwrap(), &extra).await;
        let mut c = env.client().await;
        let (project, root) = c.setup(&env.proj()).await;
        Chat {
            env,
            c,
            project,
            root,
        }
    }

    async fn new(answers: &Value) -> Self {
        let lines = [init_line(), assistant_text_line("ok"), result_line("ok")];
        Self::with(&lines, &lines, answers).await
    }

    async fn connected() -> (Self, i64) {
        let mut chat = Self::new(&works()).await;
        let reply = chat.c.turn(chat.root, "hi").await;
        chat.switched(true).await;
        chat.hears("connected").await;
        (chat, reply)
    }

    async fn switched(&mut self, enabled: bool) -> Value {
        let params = json!({"node_id": self.root, "enabled": enabled});
        self.c.ask("chat.remote_control", params).await["remote_control"].clone()
    }

    async fn refused(&mut self) -> String {
        let on = json!({"node_id": self.root, "enabled": true});
        let refused = self.c.try_ask("chat.remote_control", on).await;
        refused.unwrap_err().1
    }

    async fn state_of(&mut self, node: i64) -> Value {
        let params = json!({"node_id": node});
        let chat = self.c.ask("chat.get_remote_control", params).await;
        chat["remote_control"].clone()
    }

    async fn hears(&mut self, state: &str) -> Value {
        let root = self.root;
        let event = self.c.wait_event(|e| told(e, root, state).is_some()).await;
        told(&event, root, state).unwrap()
    }

    async fn hears_and_is_asked(&mut self, state: &str) -> (Value, String) {
        let (root, mut heard, mut asked) = (self.root, None, None);
        while heard.is_none() || asked.is_none() {
            let is_one =
                |e: &Event| told(e, root, state).is_some() || matches!(e, Event::ControlRequest(_));
            match self.c.wait_event(is_one).await {
                Event::ControlRequest(ask) => asked = Some(ask.request_id),
                event => heard = told(&event, root, state),
            }
        }
        (heard.unwrap(), asked.unwrap())
    }

    async fn denies(&mut self, request_id: String) {
        let deny = json!({"request_id": request_id, "decision": "deny"});
        self.c.call("permission.respond", deny).await;
    }

    fn asked(&self) -> Vec<Value> {
        let log = self.env.log();
        let lines = log.lines().filter_map(|l| l.strip_prefix("stdin "));
        let lines = lines.map(|l| serde_json::from_str::<Value>(l).unwrap());
        lines
            .filter(|v| v["request"]["subtype"] == "remote_control")
            .map(|v| v["request"]["enabled"].clone())
            .collect()
    }

    fn answers(&self, answers: &Value) {
        std::fs::write(self.env.dir.path().join("remote.json"), answers.to_string()).unwrap();
    }
}

async fn dies(env: &Env) {
    let pid = fake_pids(env)[0];
    until("the chat's process ends", || is_dead(pid)).await;
}

fn holds(folder: &Path, word: &str) -> Vec<String> {
    let mut found = vec![];
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(holds(&path, word));
        } else if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            if bytes.windows(word.len()).any(|w| w == word.as_bytes()) {
                found.push(path.file_name().unwrap().to_str().unwrap().to_owned());
            }
        }
    }
    found
}

#[tokio::test]
async fn remote_control_goes_on_with_its_link_and_off_again() {
    let mut chat = Chat::new(&works()).await;
    let root = chat.root;
    assert_eq!(chat.state_of(root).await, json!({"state": "off"}));
    let on = json!({"node_id": root, "enabled": true});
    let early = chat.c.try_ask("chat.remote_control", on).await.unwrap_err();
    assert!(early.1.starts_with("Send a message first"), "{early:?}");

    let reply = chat.c.turn(root, "hi").await;
    assert_eq!(chat.asked(), [] as [Value; 0], "nobody has asked for it");
    assert_eq!(chat.switched(true).await, json!({"state": "connecting"}));
    assert_eq!(chat.hears("connected").await, connected());
    assert_eq!(chat.state_of(reply).await, connected());

    let next = chat.c.turn(reply, "and now?").await;
    assert_eq!(
        chat.state_of(next).await,
        connected(),
        "a message changes nothing"
    );
    assert_eq!(spawns(&chat.env), 1);

    assert_eq!(chat.switched(false).await, json!({"state": "off"}));
    chat.hears("off").await;
    assert_eq!(chat.state_of(root).await, json!({"state": "off"}));
    assert_eq!(chat.asked(), [json!(true), json!(false)]);
    chat.c.turn(next, "still there?").await;
    assert_eq!(spawns(&chat.env), 1, "the chat goes on in its process");
}

#[tokio::test]
async fn remote_control_is_switched_while_a_reply_runs() {
    let lines = [
        init_line(),
        tool_use_line("t1"),
        ask_line("t1"),
        result_line("ok"),
    ];
    let mut chat = Chat::with(&lines, &lines, &works()).await;
    let root = chat.root;
    chat.c.start(root, "hi").await.unwrap();
    let ask = chat.c.control_request().await;
    chat.switched(true).await;
    assert_eq!(chat.hears("connected").await, connected());
    assert_eq!(chat.switched(false).await, json!({"state": "off"}));
    chat.denies(ask.request_id).await;
    chat.c.parked().await;
}

#[tokio::test]
async fn a_process_that_ends_loses_remote_control_for_good_and_a_new_one_starts_without() {
    let (mut chat, reply) = Chat::connected().await;
    send_signal(fake_pids(&chat.env)[0] as i32, 9);
    let lost = chat.hears("lost").await;
    assert_eq!(lost["for_good"], true, "{lost}");
    assert_eq!(chat.state_of(reply).await, lost);

    let next = chat.c.turn(reply, "go on").await;
    assert_eq!(
        chat.asked(),
        [json!(true)],
        "it does not come back by itself"
    );
    assert_eq!(chat.state_of(next).await, lost);
    chat.switched(true).await;
    assert_eq!(chat.hears("connected").await, connected());

    chat.env.restart().await;
    chat.c = chat.env.client().await;
    assert_eq!(chat.state_of(next).await, json!({"state": "off"}));
}

#[tokio::test]
async fn a_lost_connection_says_what_the_cli_says_until_it_is_back() {
    let line = |state: &str, detail: &str| {
        let mut said = bridge(state);
        said["detail"] = detail.into();
        said.to_string()
    };
    let first = [init_line(), assistant_text_line("ok"), result_line("ok")];
    let later = [
        init_line(),
        line("reconnecting", "The network is gone"),
        ask_line("t1"),
        bridge("connected").to_string(),
        ask_line("t2"),
        line("failed", "Signed out"),
        result_line("ok"),
    ];
    let mut chat = Chat::with(&first, &later, &works()).await;
    let reply = chat.c.turn(chat.root, "hi").await;
    chat.switched(true).await;
    chat.hears("connected").await;
    chat.c.start(reply, "go on").await.unwrap();
    let (away, ask) = chat.hears_and_is_asked("lost").await;
    let why = "The network is gone";
    let lost = json!({"state": "lost", "reason": why, "for_good": false});
    assert_eq!(away, lost);
    chat.denies(ask).await;
    let (back, ask) = chat.hears_and_is_asked("connected").await;
    assert_eq!(back, connected());
    chat.denies(ask).await;
    let lost = json!({"state": "lost", "reason": "Signed out", "for_good": true});
    assert_eq!(chat.hears("lost").await, lost);
}

#[tokio::test]
async fn a_cli_that_says_no_or_does_not_know_the_switch_fails_with_its_version() {
    let mut refuses = works();
    refuses["on"] = json!([no("Remote control is not allowed here")]);
    let unknown = json!({"initialize": asked()});
    let mut unavailable = works();
    unavailable["initialize"] = json!([yes(
        json!({"claude_code_version": "2.1.358", "remote_control_available": false})
    )]);
    for (answers, why) in [
        (refuses, "Remote control is not allowed here"),
        (unknown, "Unsupported control request subtype"),
        (unavailable, "not available"),
    ] {
        let mut chat = Chat::new(&answers).await;
        let reply = chat.c.turn(chat.root, "hi").await;
        chat.switched(true).await;
        let failed = chat.hears("failed").await;
        let reason = failed["reason"].as_str().unwrap();
        assert!(
            reason.contains("Claude Code 2.1.358") && reason.contains(why),
            "{reason}"
        );
        chat.c.turn(reply, "go on").await;
        assert_eq!(spawns(&chat.env), 1, "the chat goes on as before");
    }
}

#[tokio::test]
async fn the_link_is_in_no_table_and_no_file_also_when_the_cli_says_it_as_it_dies() {
    let (mut chat, reply) = Chat::connected().await;
    let mut dies = works();
    dies["off"] = json!([{"exit": format!("remote session {LINK} is over")}]);
    chat.answers(&dies);
    let next = chat.c.turn(reply, "go on").await;
    let lines = [init_line(), ask_line("t1"), result_line("ok")];
    std::fs::write(chat.env.dir.path().join("later.ndjson"), lines.join("\n")).unwrap();
    assert_eq!(chat.switched(false).await, json!({"state": "off"}));
    chat.c.turn(next, "again").await;
    let mut found = holds(chat.env.dir.path(), "session_6");
    found.sort();
    assert_eq!(found, ["remote.json"]);
}

#[tokio::test]
async fn an_error_of_a_reply_does_not_show_the_link() {
    let lines = [init_line(), ask_line("t1"), result_line("ok")];
    let mut chat = Chat::with(&lines, &lines, &works()).await;
    let started = chat.c.start(chat.root, "hi").await.unwrap();
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    chat.c.control_request().await;
    chat.switched(true).await;
    chat.hears("connected").await;
    let mut dies = works();
    dies["off"] = json!([{"exit": format!("remote session {LINK} is over")}]);
    chat.answers(&dies);
    chat.switched(false).await;
    chat.c.finished(reply).await;
    let nodes = chat.c.nodes(chat.project).await;
    let error = nodes.iter().find(|n| n.id == reply).unwrap();
    let error = error.content.error.clone().unwrap();
    assert!(error.contains("remote session [link] is over"), "{error}");
    assert_eq!(holds(chat.env.dir.path(), "session_6"), ["remote.json"]);
}

#[tokio::test]
async fn a_new_branch_and_a_side_question_are_off_and_leave_the_chat_connected() {
    let (mut chat, reply) = Chat::connected().await;
    let ask = json!({"node_id": reply, "prompt": "why?"});
    let aside = chat.c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    chat.c.aside_done(aside).await;

    let at = json!({"project_id": chat.project, "parent_id": reply});
    let branch = chat.c.call("branch.create", at).await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(chat.state_of(branch).await, json!({"state": "off"}));
    let there = chat.c.turn(branch, "another way").await;
    assert_eq!(chat.state_of(there).await, json!({"state": "off"}));
    assert_eq!(chat.state_of(reply).await, connected());
    assert_eq!(chat.asked(), [json!(true)]);
    chat.c.turn(reply, "go on").await;
    assert_eq!(chat.state_of(reply).await, connected());
}

#[tokio::test]
async fn a_message_sent_again_leaves_no_older_process_connected() {
    for is_first in [true, false] {
        let (mut chat, reply) = Chat::connected().await;
        let mut again = chat.root;
        if !is_first {
            chat.c.turn(reply, "and now?").await;
            let nodes = chat.c.nodes(chat.project).await;
            let asked = nodes.iter().find(|n| n.parent_id == Some(reply)).unwrap();
            again = asked.id;
        }
        let params = json!({"node_id": again, "prompt": "in other words"});
        let started = chat.c.call("turn.resend", params).await;
        let newest = started["assistant_node"]["id"].as_i64().unwrap();
        chat.c.finished(newest).await;
        let state = chat.state_of(newest).await;
        assert_eq!(state["state"], "lost", "first: {is_first}, {state}");
        assert_eq!(state["for_good"], true);
        until("the older process hears off", || {
            chat.asked() == [json!(true), json!(false)]
        })
        .await;
    }
}

#[tokio::test]
async fn wipe_clear_and_delete_switch_it_off_first() {
    for (method, more) in [
        ("chat.wipe", json!({})),
        ("chat.wipe", json!({"now": true})),
        ("chat.clear", json!({})),
        ("node.delete", json!({})),
    ] {
        let (mut chat, reply) = Chat::connected().await;
        let mut params = more.clone();
        params["node_id"] = reply.into();
        chat.c.ask(method, params).await;
        assert_eq!(chat.asked(), [json!(true), json!(false)], "{method} {more}");
        dies(&chat.env).await;
    }
}

#[tokio::test]
async fn what_is_sent_right_after_clear_waits_for_it_and_starts_fresh() {
    let (mut chat, reply) = Chat::connected().await;
    let calls = [
        ("chat.clear", json!({"node_id": reply})),
        ("turn.send", json!({"node_id": reply, "prompt": "anew"})),
    ];
    let said = chat.c.burst(&calls).await;
    assert_eq!(said[0]["session_epoch"], 1);
    assert_eq!(
        said[1]["assistant_node"]["content"]["session_epoch"], 1,
        "{}",
        said[1]
    );
    let fresh = said[1]["assistant_node"]["id"].as_i64().unwrap();
    chat.c.finished(fresh).await;
    assert_eq!(spawns(&chat.env), 2);
    assert!(!chat.env.argv(1).contains("--resume"));
    assert_eq!(chat.state_of(fresh).await, json!({"state": "off"}));
}

#[tokio::test]
async fn a_cli_that_does_not_switch_off_is_ended_before_the_chat_is_wiped() {
    let mut silent = works();
    silent["off"] = json!([]);
    let (mut chat, reply) = Chat::connected().await;
    chat.answers(&silent);
    let off = json!({"node_id": reply, "enabled": false});
    let wipe = json!({"node_id": reply});
    let unheard = chat.c.try_ask("chat.remote_control", off).await;
    assert_eq!(unheard.unwrap_err().1, "Claude Code did not answer.");
    assert_eq!(
        chat.state_of(reply).await,
        connected(),
        "it may still be on"
    );
    chat.c.ask("chat.wipe", wipe).await;
    dies(&chat.env).await;
}

#[tokio::test]
async fn another_mode_ends_the_process_and_remote_control_with_it() {
    let (mut chat, reply) = Chat::connected().await;
    let plan = json!({"node_id": reply, "mode": "bypass"});
    chat.c.call("chat.set_mode", plan).await;
    assert_eq!(chat.hears("lost").await["for_good"], true);
    dies(&chat.env).await;
}

const NO_PROCESS: &str = "Send a message first: Claude Code is not running in this chat.";
const OLD_MODE: &str = "Claude Code still runs in the old permission mode. Remote control works \
                        after your next message.";

#[tokio::test]
async fn a_mode_changed_during_a_reply_is_the_reason_until_the_next_message() {
    let lines = [init_line(), ask_line("t1"), result_line("ok")];
    let mut chat = Chat::with(&lines, &lines, &works()).await;
    let root = chat.root;
    assert_eq!(chat.refused().await, NO_PROCESS);

    let started = chat.c.start(root, "hi").await.unwrap();
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let ask = chat.c.control_request().await;
    let bypass = json!({"node_id": root, "mode": "bypass"});
    chat.c.call("chat.set_mode", bypass).await;
    assert_eq!(chat.refused().await, OLD_MODE);
    assert_eq!(chat.state_of(root).await, json!({"state": "off"}));
    chat.denies(ask.request_id).await;
    chat.c.finished(reply).await;

    chat.c.start(reply, "and now?").await.unwrap();
    chat.c.control_request().await;
    assert_eq!(chat.asked(), [] as [Value; 0], "nothing refused was asked");
    assert_eq!(chat.switched(true).await, json!({"state": "connecting"}));
    assert_eq!(chat.hears("connected").await, connected());
}

#[tokio::test]
async fn a_mode_changed_while_only_an_agent_works_is_the_reason_too() {
    let lines = [
        init_line(),
        call(
            "toolu_a1",
            "Agent",
            json!({"description": "Job a1", "prompt": "work"}),
        ),
        started("a1", "toolu_a1", "local_agent"),
        tool_result_line("toolu_a1"),
        result_line("ok"),
    ];
    let mut chat = Chat::with(&lines, &lines, &works()).await;
    chat.c.turn(chat.root, "hi").await;
    let bypass = json!({"node_id": chat.root, "mode": "bypass"});
    chat.c.call("chat.set_mode", bypass).await;
    assert!(!is_dead(fake_pids(&chat.env)[0]), "its agent still works");
    assert_eq!(chat.refused().await, OLD_MODE);
    assert_eq!(chat.asked(), [] as [Value; 0]);
}
