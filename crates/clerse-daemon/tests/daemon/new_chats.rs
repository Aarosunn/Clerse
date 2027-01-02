use crate::agents::{background_agent, in_background};
use crate::folder::{add_hook, say_about};
use crate::harness::*;
use crate::messages::{from_another_chat, heard, inbox, sent_as};
use crate::own_turns::{call as agent_call, started};
use crate::send_message::{Asked, TO, asks_of, call_of, two_chats};
use crate::spawned::{HOLD, Mcp, calls, chat, until};
use crate::turns::chat_and_branch;
use clerse_protocol::{
    Allow, ChatOpening, Event, Node, OpeningKind, OpeningOutcome, PermissionMode, Writer,
};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use tokio::time::timeout;

pub(crate) const NOT_BY_A_SUBAGENT: &str = "nothing will be opened, sent or started: only the chat \
                                            itself can do that, not an agent it started";
const OURS: &str = "a chat opens others only in a reply to the user's own words";

fn text(text: &str) -> Value {
    json!({"text": text})
}

fn nothing(kind: OpeningKind, why: &str) -> ChatOpening {
    let outcome = OpeningOutcome::Nothing { why: why.into() };
    let text = "t".into();
    ChatOpening {
        kind,
        text,
        outcome,
    }
}

fn starts(kind: OpeningKind, folder: Option<&Path>) -> ChatOpening {
    let outcome = OpeningOutcome::Starts {
        folder: folder.map(|path| path.to_str().unwrap().to_owned()),
        repos: vec![],
        account: "Claude".into(),
    };
    let text = "t".into();
    ChatOpening {
        kind,
        text,
        outcome,
    }
}

async fn mode_of(c: &mut Client, node: i64) -> Value {
    c.call("chat.get_mode", json!({"node_id": node})).await["mode"].clone()
}

async fn made_with(c: &mut Client, words: &str) -> Node {
    let sent = sent_as(c, words).await;
    assert_eq!(sent.content.permission_mode, Some(PermissionMode::Auto));
    sent
}

#[tokio::test]
async fn an_agent_opens_a_chat_in_a_folder_that_is_known() {
    let other = tempfile::tempdir().unwrap();
    let other = other.path().canonicalize().unwrap();
    let there = json!({"text": "look at it", "folder": other});
    let nowhere = json!({"text": "look", "folder": "/not/there"});
    let archived = json!({"text": "look", "folder": other.join("old")});
    std::fs::create_dir(other.join("old")).unwrap();
    let env = chat(
        &[
            init_line(),
            call_of("open_chat", "a", &there),
            call_of("open_chat", "b", &nowhere),
            call_of("open_chat", "c", &text("here")),
            call_of("open_chat", "d", &archived),
        ],
        HOLD,
    )
    .await;
    let mut c = env.client().await;
    let added = c.call("project.add", json!({"path": other})).await;
    let old = json!({"path": other.join("old")});
    let old = c.call("project.add", old).await["id"].clone();
    let archive = json!({"project_id": old, "state": "archived"});
    c.call("project.update", archive).await;
    let (project, root) = c.setup(&env.proj()).await;
    let with = json!({"node_id": root, "prompt": "go", "model": "opus", "effort": "low"});
    let reply = c.call("turn.send", with).await["assistant_node"]["id"].clone();
    for _ in 0..4 {
        c.wait_event(|e| matches!(e, Event::ToolUse { node_id, .. } if reply == *node_id))
            .await;
    }
    let mut mcp = Mcp::start(&env.argv(0)).await;
    for closed in [nowhere, archived] {
        let why = mcp.call("open_chat", closed).await.unwrap_err();
        assert!(why.contains("Clerse has no folder /"), "{why}");
    }
    let said = mcp.call("open_chat", text("here")).await.unwrap();
    let sent = made_with(&mut c, "here").await;
    assert_eq!((&said["chat"], sent.project_id), (&json!(sent.id), project));
    assert!(sent.is_chat());
    let picks = (
        sent.content.model.as_deref(),
        sent.content.effort.as_deref(),
    );
    assert_eq!(
        picks,
        (Some("opus"), Some("low")),
        "as the chat that opened it"
    );
    let by = sent.content.written_by.unwrap();
    assert_eq!((by.writer, by.chat), (Writer::Chat, Some(root)));
    assert_eq!(inbox(&mut c, root).await.in_row, 1);

    let said = mcp.call("open_chat", there.clone()).await.unwrap();
    until("both work", || spawns(&env) == 3).await;
    let nodes = c
        .call("node.list", json!({"project_id": added["id"]}))
        .await;
    assert_eq!(nodes[0]["id"], said["chat"]);
    let mut its = Mcp::start(&env.argv(2)).await;
    let why = its.call("open_chat", there).await.unwrap_err();
    assert!(why.starts_with(OURS), "no chain without the user: {why}");
}

#[tokio::test]
async fn a_chat_an_agent_opens_waits_for_the_answer_about_its_folder_and_then_goes_by_itself() {
    let other = tempfile::tempdir().unwrap();
    let other = other.path().canonicalize().unwrap();
    add_hook(&other);
    let there = json!({"text": "look at it", "folder": other});
    let env = chat(&[init_line(), call_of("open_chat", "a", &there)], HOLD).await;
    let mut c = env.client().await;
    let added = c.call("project.add", json!({"path": other})).await["id"].clone();
    let (project, root) = c.setup(&env.proj()).await;
    calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let opened = mcp.call("open_chat", there).await.unwrap()["chat"].clone();
    let opened = opened.as_i64().unwrap();

    let later = c
        .call("branch.create", json!({"project_id": project}))
        .await;
    let later = later["id"].as_i64().unwrap();
    assert!(later > opened, "the daemon looks at the older chat first");
    c.ask(
        "message.post",
        json!({"node_id": later, "text": "after it"}),
    )
    .await;
    sent_as(&mut c, "after it").await;
    let waits = inbox(&mut c, opened).await;
    let asked = clerse_protocol::FolderAsked {
        driver: clerse_protocol::Driver::Claude,
        path: other.to_str().unwrap().to_owned(),
    };
    assert_eq!(waits.asks_about, Some(asked), "the app can ask by itself");
    let waiting: Vec<_> = waits.waiting.iter().map(|m| m.text.as_str()).collect();
    assert_eq!((waits.paused, waits.error), (None, None), "no reply failed");
    assert_eq!(waiting, ["look at it"]);

    say_about(&mut c, json!({"project_id": added}), "yes").await;
    heard(&mut c, |i| i.node_id == opened && i.waiting.is_empty()).await;
    let nodes = c.call("node.list", json!({"project_id": added})).await;
    assert_eq!(nodes[0]["content"]["text"], "look at it");
}

#[tokio::test]
async fn a_deleted_branch_asks_about_its_folder_no_more_until_it_is_back() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (_, _, branch) = chat_and_branch(&env, &mut c).await;
    add_hook(&env.proj());
    from_another_chat(&env, branch, "look at it");
    let its = json!({"node_id": branch});
    c.ask("message.go_on", its.clone()).await;
    heard(&mut c, |i| i.node_id == branch && i.asks_about.is_some()).await;
    c.ask("node.delete", its.clone()).await;
    heard(&mut c, |i| i.node_id == branch && i.asks_about.is_none()).await;
    c.ask("node.restore", its).await;
    heard(&mut c, |i| i.node_id == branch && i.asks_about.is_some()).await;
}

#[tokio::test]
async fn what_an_agent_opens_counts_and_what_is_refused_leaves_no_chat() {
    let long = text(&"x".repeat(20_001));
    let tries = [("a", text("one")), ("b", long), ("c", text("two"))];
    let mut lines = vec![init_line()];
    lines.extend(
        tries
            .iter()
            .map(|(id, with)| call_of("open_chat", id, with)),
    );
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    setting(&mut c, "agent_messages_in_row", json!(1)).await;
    calls(&mut c, root, "go", tries.len()).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let [(_, one), (_, long), (_, two)] = tries;
    let why = mcp.call("open_chat", long).await.unwrap_err();
    assert!(why.contains("20000 characters"), "{why}");
    mcp.call("open_chat", one).await.unwrap();
    let why = mcp.call("open_chat", two).await.unwrap_err();
    assert!(why.contains("1 messages in a row"), "{why}");
    let nodes = c.call("node.list", json!({"project_id": project})).await;
    let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap();
    assert_eq!(nodes.iter().filter(|n| n.is_chat()).count(), 2);
}

#[tokio::test]
async fn what_an_agent_opens_needs_room_on_the_canvas_as_what_the_user_opens() {
    let calls_of = ["one", "two"].map(|words| call_of("open_chat", words, &text(words)));
    let lines = [&[init_line()][..], &calls_of].concat();
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let idle = json!({"project_id": project});
    let idle = c.call("branch.create", idle).await["id"].clone();
    setting(&mut c, "max_canvas_chats", json!(2)).await;
    calls(&mut c, root, "go", 2).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let opened = mcp.call("open_chat", text("one")).await.unwrap()["chat"].clone();
    until("both work", || spawns(&env) == 2).await;
    let why = mcp.call("open_chat", text("two")).await.unwrap_err();
    assert!(why.contains("the canvas is full: 2 work"), "{why}");
    let on = c.call("canvas.chats", json!({"project_id": project})).await;
    let on: Vec<_> = (on["chats"].as_array().unwrap().iter())
        .map(|chat| &chat["chat_id"])
        .collect();
    assert!(on.len() == 2 && on.contains(&&opened) && !on.contains(&&idle));
    let nodes = c.call("node.list", json!({"project_id": project})).await;
    let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap();
    assert_eq!(nodes.iter().filter(|n| n.is_chat()).count(), 3);
}

#[tokio::test]
async fn a_branch_knows_what_was_said_before_and_never_takes_bypass() {
    let env = chat(&[init_line(), result_line("the plan")], HOLD).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let first = c.turn(root, "make a plan").await;
    let lines = [init_line(), call_of("branch_chat", "b", &text("try it"))];
    std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
    let with = json!({"node_id": first, "prompt": "and now", "model": "opus"});
    let reply = c.call("turn.send", with).await["assistant_node"]["id"].clone();
    c.wait_event(|e| matches!(e, Event::ToolUse { node_id, .. } if reply == *node_id))
        .await;
    let mut mcp = Mcp::start(&env.argv(1)).await;
    let said = mcp.call("branch_chat", text("try it")).await.unwrap();
    let sent = made_with(&mut c, "try it").await;
    assert_eq!(
        (&said["chat"], sent.parent_id),
        (&json!(sent.id), Some(first))
    );
    assert!(sent.content.branch_head);
    assert_eq!(mode_of(&mut c, root).await, "bypass");
    assert_eq!(
        mode_of(&mut c, sent.id).await,
        "auto",
        "also for the user's words"
    );
}

#[tokio::test]
async fn where_nothing_was_said_before_there_is_no_branch() {
    let lines = [init_line(), call_of("branch_chat", "b", &text("try it"))];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    let (project, root) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, root, "go", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let why = mcp.call("branch_chat", text("try it")).await.unwrap_err();
    assert!(why.contains("open a chat instead"), "{why}");
    let nodes = c.call("node.list", json!({"project_id": project})).await;
    assert_eq!(nodes.as_array().unwrap().len(), 2, "no empty chat is left");

    c.call("turn.cancel", json!({"node_id": root})).await;
    c.finished(reply).await;
    c.call("chat.clear", json!({"node_id": root})).await;
    let cleared = json!({"node_id": reply, "prompt": "anew", "model": "opus"});
    let reply = c.call("turn.send", cleared).await["assistant_node"]["id"].clone();
    c.wait_event(|e| matches!(e, Event::ToolUse { node_id, .. } if reply == *node_id))
        .await;
    let mut mcp = Mcp::start(&env.argv(1)).await;
    let why = mcp.call("branch_chat", text("try it")).await.unwrap_err();
    assert!(why.contains("open a chat instead"), "cleared: {why}");
}

#[tokio::test]
async fn the_card_says_where_a_chat_opens_and_on_which_account() {
    let nowhere = json!({"text": "t", "folder": "/not/there"});
    let unknown = "Clerse has no folder /not/there: only the user can add one";
    let cases = [
        ("open_chat", text("t")),
        ("branch_chat", text("t")),
        ("open_chat", nowhere),
    ];
    for (tool, input) in cases {
        let lines = [
            init_line(),
            call_of(tool, "t1", &input),
            asks_of(tool, "t1", &input),
        ];
        let env = chat(&[init_line(), result_line("done")], HOLD).await;
        let mut c = env.client().await;
        let (_, root) = c.setup(&env.proj()).await;
        let first = c.turn(root, "first").await;
        std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
        let with = json!({"node_id": first, "prompt": "go", "model": "opus"});
        c.call("turn.send", with).await;
        let ask = c.control_request().await;
        assert_eq!(ask.allow, Allow::Once, "each is asked for");
        let folder = env.proj().canonicalize().unwrap();
        let opens = match (tool, input.get("folder")) {
            ("branch_chat", _) => starts(OpeningKind::Branch, None),
            (_, Some(_)) => nothing(OpeningKind::New, unknown),
            (_, None) => starts(OpeningKind::New, Some(&folder)),
        };
        assert_eq!(ask.opens, Some(opens), "{tool}");
        assert_eq!(ask.details, [""; 0], "{tool}");
    }
}

#[tokio::test]
async fn the_card_says_that_nothing_will_open() {
    let nobody = async |_: &Env, _: &mut Client| {};
    let first = Asked::new("branch_chat", text("t"), true, nobody).await;
    let why = "nothing was said here before this message: open a chat instead";
    assert_eq!(first.opens, Some(nothing(OpeningKind::Branch, why)));
    assert_eq!(first.card, [""; 0]);

    let input = text("t");
    let asks = asks_of("open_chat", "t1", &input);
    let lines = [init_line(), call_of("open_chat", "t1", &input), asks];
    let env = chat(&lines, HOLD).await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    from_another_chat(&env, root, "open one");
    c.ask("message.go_on", json!({"node_id": root})).await;
    let card = c.control_request().await;
    let why = format!("{OURS}, and this is none. Say what you wanted to open");
    assert_eq!(card.opens, Some(nothing(OpeningKind::New, &why)));
    assert_eq!(card.details, [""; 0]);
}

#[tokio::test]
async fn a_card_that_says_no_does_not_refuse_what_may_open_by_then() {
    let in_row = "INSERT OR REPLACE INTO inboxes (window_head, in_row) VALUES (1, 10)";
    let change = async |env: &Env, _: &mut Client| env.db().run(in_row);
    let mut asked = Asked::new("open_chat", text("t"), true, change).await;
    let opens = asked.opens.take().unwrap();
    let says_no = |why: &str| why.starts_with("10 messages in a row");
    assert!(
        matches!(&opens.outcome, OpeningOutcome::Nothing { why } if says_no(why)),
        "{opens:?}"
    );
    asked.env.db().run("UPDATE inboxes SET in_row = 0");
    assert_eq!(asked.yes().await.unwrap()["state"], "waiting");
}

#[tokio::test]
async fn the_card_names_the_settings_the_new_chat_waits_for() {
    let says = "this folder has its own Claude settings: you are asked about them before the \
                agent runs";
    let other = tempfile::tempdir().unwrap();
    let there = other.path().canonicalize().unwrap();
    std::fs::write(there.join(".mcp.json"), "{}").unwrap();
    let add = async |_: &Env, c: &mut Client| {
        c.call("project.add", json!({"path": there})).await;
    };
    let input = json!({"text": "t", "folder": there});
    let open = Asked::new("open_chat", input, true, add).await;
    assert_eq!(open.card, [says]);
    assert_eq!(open.opens, Some(starts(OpeningKind::New, Some(&there))));

    let settings_come = async |env: &Env, _: &mut Client| {
        std::fs::write(env.proj().join(".mcp.json"), "{}").unwrap();
    };
    let branch = Asked::new("branch_chat", text("t"), false, settings_come).await;
    assert_eq!(branch.card, [says]);
    assert_eq!(branch.opens, Some(starts(OpeningKind::Branch, None)));

    let no_folder_yet = async |env: &Env, _: &mut Client| {
        std::fs::write(env.proj().join(".mcp.json"), "{}").unwrap();
        env.db()
            .run("DELETE FROM chat_repos; UPDATE projects SET home = NULL, rules_go = 'repo'");
    };
    let blank = Asked::new("open_chat", text("t"), true, no_folder_yet).await;
    assert_eq!(blank.card, [""; 0]);
    assert_eq!(blank.opens, Some(starts(OpeningKind::New, None)));
    let home: Option<String> = blank.env.db().value("SELECT home FROM projects", []);
    assert_eq!(home, None, "the card makes no folder");
}

fn by_the_subagent(line: &str, agent: &str) -> String {
    let mut line: Value = serde_json::from_str(line).unwrap();
    if line["type"] == "control_request" {
        line["request"]["agent_id"] = json!(agent);
    } else {
        line["parent_tool_use_id"] = json!("starts-it");
    }
    line.to_string()
}

#[tokio::test]
async fn the_card_says_that_a_subagents_call_does_nothing() {
    let says = NOT_BY_A_SUBAGENT;
    let goes = "it goes to the chat \u{201c}The plan\u{201d}, whose agent answers it";
    let cases = [
        ("open_chat", text("t"), Allow::Once),
        (
            "send_message",
            json!({"to": TO, "text": "t"}),
            Allow::Always,
        ),
        ("branch_chat", text("t"), Allow::Once),
        (
            "spawn_agent",
            json!({"name": "n", "task": "t"}),
            Allow::Once,
        ),
    ];
    for (tool, input, allow) in cases.clone() {
        let helps = json!({"description": "d", "prompt": "p"});
        let its = [call_of(tool, "its", &input), asks_of(tool, "its", &input)];
        let [its_call, its_ask] = its.map(|line| by_the_subagent(&line, "its-agent"));
        let lines = [
            init_line(),
            call_of(tool, "own", &input),
            asks_of(tool, "own", &input),
            agent_call("starts-it", "Agent", helps),
            started("its-agent", "starts-it", "local_agent"),
            its_call,
            its_ask,
        ];
        let (env, mut c, from) = two_chats(&lines).await;
        c.start(from, "go").await.unwrap();

        let own = c.control_request().await;
        let folder = env.proj().canonicalize().unwrap();
        match tool {
            "open_chat" => {
                let opens = Some(starts(OpeningKind::New, Some(&folder)));
                assert_eq!((own.opens, own.details), (opens, vec![]));
            }
            "send_message" => {
                assert_eq!((own.opens, own.details), (None, vec![goes.to_owned()]));
            }
            _ => assert!(!own.details.iter().any(|line| line == says), "{tool}"),
        }
        let no = json!({"request_id": own.request_id, "decision": "deny"});
        c.call("permission.respond", no).await;

        let card = c.control_request().await;
        let is = (card.details, card.opens, card.allow);
        assert_eq!(is, (vec![says.to_owned()], None, allow), "{tool}");
        let yes = json!({"request_id": card.request_id, "decision": "allow"});
        c.call("permission.respond", yes).await;
        let mut mcp = Mcp::start(&env.argv(0)).await;
        let mut made = std::pin::pin!(mcp.call(tool, input));
        let early = timeout(Duration::from_secs(1), &mut made).await;
        assert!(early.is_err(), "it is no call of the chat: {early:?}");
        c.call("turn.cancel", json!({"node_id": from})).await;
        let why = made.await.unwrap_err();
        assert!(why.contains("no running reply of this chat made"), "{why}");
    }

    let late = cases.clone().map(|(tool, input, _)| {
        let ask = asks_of(tool, tool, &input);
        by_the_subagent(&ask, &background_agent())
    });
    let (env, mut c, _) = in_background(&late).await;
    for (tool, ..) in &cases {
        let card = c.control_request().await;
        let is = (card.tool_name, card.details, card.opens, card.allow);
        let tool = format!("mcp__clerse__{tool}");
        let expected = (tool, vec![says.to_owned()], None, Allow::Always);
        assert_eq!(is, expected, "after the reply");
        let yes = json!({"request_id": card.request_id, "decision": "allow"});
        c.call("permission.respond", yes).await;
    }
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let why = mcp.call("open_chat", text("t")).await.unwrap_err();
    assert!(why.contains("no running reply of this chat made"), "{why}");
}
