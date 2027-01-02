use super::*;
use crate::events::Event;
use serde_json::json;

#[test]
fn project_files_request_and_response_round_trip() {
    let minimal: Request = serde_json::from_value(json!({
        "id": 1,
        "method": "project.files",
        "params": {"project_id": 7}
    }))
    .unwrap();
    assert_eq!(
        minimal.call,
        Call::ProjectFiles {
            project_id: 7,
            node_id: None,
            query: String::new(),
            limit: None,
        }
    );
    assert_eq!(
        serde_json::to_value(&minimal).unwrap(),
        json!({"id": 1, "method": "project.files", "params": {"project_id": 7}})
    );

    let full = Request {
        id: 2,
        call: Call::ProjectFiles {
            project_id: 7,
            node_id: Some(3),
            query: "input".into(),
            limit: Some(25),
        },
        once: None,
    };
    let encoded = encode(&full);
    assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), full);
    assert_eq!(
        serde_json::to_value(&full).unwrap(),
        json!({
            "id": 2,
            "method": "project.files",
            "params": {"project_id": 7, "node_id": 3, "query": "input", "limit": 25}
        })
    );

    let out = ProjectFiles {
        files: vec![
            "crates/clerse-ui/src/views/input.rs".into(),
            "api/src/main.rs".into(),
        ],
        paths: [(1, "/w/api/src/main.rs".to_string())].into(),
        truncated: true,
    };
    let v = serde_json::to_value(&out).unwrap();
    assert_eq!(
        v,
        json!({
            "files": [
                "crates/clerse-ui/src/views/input.rs",
                "api/src/main.rs"
            ],
            "paths": {"1": "/w/api/src/main.rs"},
            "truncated": true
        })
    );
    assert_eq!(serde_json::from_value::<ProjectFiles>(v).unwrap(), out);

    let bare: ProjectFiles = serde_json::from_value(json!({"files": ["a.rs"]})).unwrap();
    assert_eq!(
        bare,
        ProjectFiles {
            files: vec!["a.rs".into()],
            ..Default::default()
        }
    );
    assert_eq!(
        serde_json::to_value(bare).unwrap(),
        json!({"files": ["a.rs"], "truncated": false})
    );
}

#[test]
fn chat_mode_rpc_and_event_round_trip() {
    for (wire, mode) in [
        ("auto", PermissionMode::Auto),
        ("bypass", PermissionMode::Bypass),
    ] {
        let req: Request = serde_json::from_value(json!({
            "id": 10,
            "method": "chat.set_mode",
            "params": {"node_id": 42, "mode": wire}
        }))
        .unwrap();
        let set = |account_id| Call::ChatSetMode {
            node_id: 42,
            mode,
            account_id,
        };
        assert_eq!(req.call, set(None));
        let encoded = encode(&req);
        assert!(!encoded.contains("account_id"), "{encoded}");
        assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), req);
        let params = json!({"node_id": 42, "mode": wire, "account_id": 4});
        let call = json!({"method": "chat.set_mode", "params": params});
        assert_eq!(serde_json::from_value::<Call>(call).unwrap(), set(Some(4)));

        let ev = Event::ChatModeUpdated {
            node_id: 42,
            mode,
            bypass_cli: None,
        };
        let ev_val: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            ev_val,
            json!({"event": "chat_mode_updated", "node_id": 42, "mode": wire})
        );
        assert_eq!(serde_json::from_value::<Event>(ev_val).unwrap(), ev);
    }

    let get: Request = serde_json::from_value(json!({
        "id": 11,
        "method": "chat.get_mode",
        "params": {"node_id": 42}
    }))
    .unwrap();
    assert_eq!(get.call, Call::ChatGetMode { node_id: 42 });

    let resp = ChatMode {
        node_id: 42,
        mode: PermissionMode::Bypass,
        bypass_cli: None,
    };
    let v = serde_json::to_value(&resp).unwrap();
    assert_eq!(v, json!({"node_id": 42, "mode": "bypass"}));
    assert_eq!(serde_json::from_value::<ChatMode>(v).unwrap(), resp);

    for unknown in ["ask", "bypassPermissions"] {
        let said = json!({"node_id": 42, "mode": unknown});
        let read: ChatMode = serde_json::from_value(said).unwrap();
        assert_eq!(read.mode, PermissionMode::Auto);
        let said = json!({"event": "chat_mode_updated", "node_id": 42, "mode": unknown});
        let mode = PermissionMode::Auto;
        assert_eq!(
            serde_json::from_value::<Event>(said).unwrap(),
            Event::ChatModeUpdated {
                node_id: 42,
                mode,
                bypass_cli: None
            }
        );
    }
    for bad in ["ask", "plan", "bypassPermissions", "acceptEdits", "dontAsk"] {
        let err: Result<Request, _> = serde_json::from_value(json!({
            "id": 12,
            "method": "chat.set_mode",
            "params": {"node_id": 42, "mode": bad}
        }));
        assert!(err.is_err(), "{bad} must not parse");
    }
}

#[test]
fn node_content_epoch_fields_default_and_round_trip() {
    let req: Request = serde_json::from_value(json!({
        "id": 20,
        "method": "chat.clear",
        "params": {"node_id": 42}
    }))
    .unwrap();
    assert_eq!(req.call, Call::ChatClear { node_id: 42 });
    let encoded = encode(&req);
    assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), req);

    let resp = ChatCleared {
        node_id: 42,
        session_epoch: 2,
    };
    let rv = serde_json::to_value(&resp).unwrap();
    assert_eq!(rv, json!({"node_id": 42, "session_epoch": 2}));
    assert_eq!(serde_json::from_value::<ChatCleared>(rv).unwrap(), resp);

    let ev = Event::ChatCleared {
        node_id: 42,
        session_epoch: 2,
    };
    let ev_val: Value = serde_json::from_str(&encode(&ev)).unwrap();
    assert_eq!(
        ev_val,
        json!({"event": "chat_cleared", "node_id": 42, "session_epoch": 2})
    );
    assert_eq!(serde_json::from_value::<Event>(ev_val).unwrap(), ev);

    let empty = crate::NodeContent::default();
    let ev_empty = serde_json::to_value(&empty).unwrap();
    assert!(ev_empty.get("session_epoch").is_none());
    assert!(ev_empty.get("window_session_epoch").is_none());

    let old: crate::NodeContent = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
    assert_eq!(old.session_epoch, 0);
    assert_eq!(old.window_session_epoch, None);
    assert_eq!(old.detached_from, None);
    assert!(ev_empty.get("detached_from").is_none());

    let cleared = crate::NodeContent {
        text: "hi".into(),
        session_epoch: 1,
        window_session_epoch: Some(2),
        detached_from: Some(7),
        ..Default::default()
    };
    let cv = serde_json::to_value(&cleared).unwrap();
    assert_eq!(cv["session_epoch"], 1);
    assert_eq!(cv["window_session_epoch"], 2);
    assert_eq!(cv["detached_from"], 7);
    assert_eq!(
        serde_json::from_value::<crate::NodeContent>(cv).unwrap(),
        cleared
    );
}

#[test]
fn reply_update_and_node_content_display_fields_round_trip() {
    let req: Request = serde_json::from_value(json!({
        "id": 30,
        "method": "reply.update",
        "params": {"node_id": 7, "hidden": true, "display_text": "edited"}
    }))
    .unwrap();
    assert_eq!(
        req.call,
        Call::ReplyUpdate {
            node_id: 7,
            hidden: Some(true),
            display_text: Some("edited".into()),
        }
    );
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

    let minimal: Request = serde_json::from_value(json!({
        "id": 31,
        "method": "reply.update",
        "params": {"node_id": 7, "hidden": false}
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_value(&minimal).unwrap(),
        json!({"id": 31, "method": "reply.update", "params": {"node_id": 7, "hidden": false}})
    );

    let old: crate::NodeContent = serde_json::from_str(r#"{"text":"original"}"#).unwrap();
    assert!(!old.hidden);
    assert_eq!(old.display_text, None);
    let v_old = serde_json::to_value(&old).unwrap();
    assert!(v_old.get("hidden").is_none());
    assert!(v_old.get("display_text").is_none());

    let edited = crate::NodeContent {
        text: "original".into(),
        hidden: true,
        display_text: Some("shortened".into()),
        ..Default::default()
    };
    let v = serde_json::to_value(&edited).unwrap();
    assert_eq!(v["hidden"], true);
    assert_eq!(v["display_text"], "shortened");
    assert_eq!(
        serde_json::from_value::<crate::NodeContent>(v).unwrap(),
        edited
    );
}

#[test]
fn branch_dock_and_node_content_docked_round_trip() {
    let req: Request = serde_json::from_value(json!({
        "id": 32,
        "method": "branch.dock",
        "params": {"node_id": 12, "docked": true}
    }))
    .unwrap();
    assert_eq!(
        req.call,
        Call::BranchDock {
            node_id: 12,
            docked: true,
        }
    );
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

    let old: crate::NodeContent = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
    assert!(!old.docked);
    assert!(serde_json::to_value(&old).unwrap().get("docked").is_none());

    let docked = crate::NodeContent {
        text: "hi".into(),
        docked: true,
        ..Default::default()
    };
    let v = serde_json::to_value(&docked).unwrap();
    assert_eq!(v["docked"], true);
    assert_eq!(
        serde_json::from_value::<crate::NodeContent>(v).unwrap(),
        docked
    );
}

#[test]
fn turn_restore_and_a_branch_beside_a_message_round_trip() {
    let req: Request = serde_json::from_value(json!({
        "id": 33,
        "method": "turn.restore",
        "params": {"node_id": 15}
    }))
    .unwrap();
    assert_eq!(req.call, Call::TurnRestore { node_id: 15 });
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
    let req: Request = serde_json::from_value(json!({
        "id": 34,
        "method": "branch.create",
        "params": {"project_id": 1, "message_id": 15, "account_id": 2, "model": "opus",
            "effort": "high"}
    }))
    .unwrap();
    assert_eq!(
        req.call,
        Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: Some(15),
            options: crate::TurnOptions {
                account_id: Some(2),
                model: Some("opus".into()),
                effort: Some("high".into()),
            },
            repos: None,
        }
    );
    assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
}

const RUN: &str = "c41a000000000000000000000000009e";
const UPLOAD: &str = "0123456789abcdef0123456789abcdef";

fn reads_and_writes<T: serde::de::DeserializeOwned + Serialize>(wire: &Value) -> T {
    let read: T = serde_json::from_value(wire.clone()).unwrap_or_else(|e| panic!("{wire}: {e}"));
    assert_eq!(&serde_json::to_value(&read).unwrap(), wire);
    read
}

#[test]
fn the_examples_for_another_machine_in_protocol_md_are_what_is_sent() {
    let doc = include_str!("../../../../docs/spec/PROTOCOL.md");
    let (_, rest) = doc.split_once("\n### Another machine\n").unwrap();
    let section = rest.split("\n## ").next().unwrap();
    let lines = section.lines().filter_map(|l| l.strip_prefix("    "));
    let (mut asked, mut shown) = (None, std::collections::BTreeSet::new());
    for line in lines {
        let wire: Value = serde_json::from_str(line).unwrap();
        if wire.get("event").is_some() {
            assert_eq!(reads_and_writes::<EventMsg>(&wire).n, Some(88121));
        } else if wire.get("method").is_some() {
            let request: Request = reads_and_writes(&wire);
            shown.insert(wire["method"].as_str().unwrap().to_owned());
            asked = Some(request);
        } else {
            let (answer, asked) = (reads_and_writes::<Response>(&wire), asked.take().unwrap());
            assert_eq!((answer.id, answer.again), (asked.id, asked.id == 53));
            let Outcome::Result(result) = answer.outcome else {
                continue;
            };
            match asked.call {
                Call::DaemonVersion { .. } => {
                    let version: crate::DaemonVersion = reads_and_writes(&result);
                    let all = [Can::Numbers, Can::Once, Can::Files, Can::Terminals];
                    assert_eq!(version.can, all);
                }
                Call::EventsResume { .. } => drop(reads_and_writes::<crate::Resumed>(&result)),
                Call::PictureRead { .. } => drop(reads_and_writes::<crate::Piece>(&result)),
                Call::DirList { .. } => drop(reads_and_writes::<crate::Dir>(&result)),
                Call::FileRead { unless, .. } => {
                    let read: crate::FileRead = reads_and_writes(&result);
                    let is_same = read == crate::FileRead::Same { same: true };
                    assert_eq!(is_same, unless.is_some(), "{result}");
                }
                Call::FileSave { .. } => drop(reads_and_writes::<crate::FileSaved>(&result)),
                Call::UploadBegin { .. } | Call::UploadPiece { .. } => {
                    reads_and_writes::<crate::Uploaded>(&result);
                }
                _ => assert_eq!(result, Value::Null),
            }
        }
    }
    let new = "daemon.version dir.list events.resume file.read file.save picture.read upload.begin \
               upload.drop upload.piece";
    for method in new.split_whitespace() {
        assert!(
            shown.contains(method),
            "PROTOCOL.md has no example of {method}"
        );
    }
}

#[test]
fn a_request_names_what_the_daemon_has_to_be_able_to_do() {
    let place = json!({"run": RUN, "n": 1});
    let file = json!({"kind": "file", "name": "a", "data": "", "upload": UPLOAD});
    let plain = json!({"kind": "file", "name": "a", "data": "x"});
    let picture = json!({"kind": "image", "title": "p", "data_bytes": 7});
    let (numbers, files) = (vec![Can::Numbers], vec![Can::Files]);
    let needs = [
        ("events.resume", json!({}), numbers.clone()),
        (
            "picture.read",
            json!({"view_id": 1, "from": 0, "most": 1}),
            files.clone(),
        ),
        ("dir.list", json!({}), files.clone()),
        (
            "file.read",
            json!({"project_id": 1, "path": "a", "from": 0, "most": 1}),
            files.clone(),
        ),
        (
            "file.save",
            json!({"project_id": 1, "path": "a", "upload": UPLOAD, "mark": "m"}),
            files.clone(),
        ),
        (
            "upload.begin",
            json!({"upload": UPLOAD, "bytes": 1}),
            files.clone(),
        ),
        (
            "upload.piece",
            json!({"upload": UPLOAD, "from": 0, "data": ""}),
            files.clone(),
        ),
        ("upload.drop", json!({"upload": UPLOAD}), files.clone()),
        ("canvas.set", json!({"project_id": 1, "layout": {}}), vec![]),
        (
            "canvas.set",
            json!({"project_id": 1, "layout": {}, "seen": place}),
            numbers.clone(),
        ),
        ("view.update", json!({"view_id": 1, "seen": place}), numbers),
        (
            "view.update",
            json!({"view_id": 1, "item": picture, "seen": place}),
            vec![Can::Numbers, Can::Files],
        ),
        (
            "view.create",
            json!({"project_id": 1, "item": picture}),
            files.clone(),
        ),
        (
            "turn.send",
            json!({"node_id": 1, "prompt": "a", "attachments": [plain]}),
            vec![],
        ),
        (
            "turn.send",
            json!({"node_id": 1, "prompt": "a", "attachments": [plain, file]}),
            files.clone(),
        ),
        (
            "message.post",
            json!({"node_id": 1, "text": "a", "attachments": [file]}),
            files.clone(),
        ),
        (
            "inbox.save",
            json!({"node_id": 1, "text": "a", "attachments": [file]}),
            files.clone(),
        ),
        (
            "inbox.update",
            json!({"saved_prompt_id": 1, "version": 1, "attachments": [file]}),
            files,
        ),
        (
            "daemon.version",
            json!({"client": UPLOAD, "lean": true}),
            vec![],
        ),
    ];
    for (method, params, mut needs) in needs {
        let mut wire = json!({"id": 1, "method": method, "params": params});
        let request: Request = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(request.needs(), needs, "{wire}");
        wire["once"] = json!({"since": place});
        let request: Request = serde_json::from_value(wire.clone()).unwrap();
        if !IGNORE_ONCE.contains(&method) {
            needs.push(Can::Once);
        }
        assert_eq!(request.needs(), needs, "{wire}");
    }
}

#[test]
fn what_an_older_side_sends_reads_and_writes_as_before() {
    for wire in [
        json!({"id": 1, "method": "daemon.version", "params": {"key": "k", "tells_user": true}}),
        json!({"id": 1, "method": "canvas.set", "params": {"project_id": 1, "layout": {}}}),
        json!({"id": 1, "method": "view.update", "params": {"view_id": 1,
            "item": {"kind": "image", "title": "p", "media_type": "image/png", "data": "aGk="}}}),
        json!({"id": 1, "method": "inbox.save", "params": {"node_id": 1, "text": "a",
            "attachments": [{"kind": "file", "name": "a", "data": "x"}]}}),
    ] {
        assert_eq!(reads_and_writes::<Request>(&wire).needs(), []);
    }
    reads_and_writes::<Response>(&json!({"id": 1, "result": null}));
    reads_and_writes::<Response>(&json!({"id": 1, "error": {"code": "busy", "message": "x"}}));
    reads_and_writes::<EventMsg>(&json!({"event": "node_deleted", "node_id": 1}));
    let version = json!({"version": "0.2.2", "protocol": 5, "started_at": 1, "turns": 0,
        "asides": 0, "descriptions": 0, "shells": 0, "agents": 0, "pid": 7});
    assert_eq!(reads_and_writes::<crate::DaemonVersion>(&version).can, []);
}

#[test]
fn an_older_client_skips_what_is_new_and_a_newer_word_is_unknown() {
    #[derive(Deserialize)]
    struct OldEvent {
        from_agent: Option<AgentId>,
        #[serde(flatten)]
        event: Event,
    }
    #[derive(Deserialize)]
    struct OldResponse {
        id: u64,
        #[serde(flatten)]
        outcome: Outcome,
    }
    let event = json!({"event": "node_deleted", "n": 88121, "from_agent": 3, "node_id": 1});
    let old: OldEvent = serde_json::from_value(event).unwrap();
    assert_eq!(old.from_agent, Some(3));
    assert_eq!(old.event, Event::NodeDeleted { node_id: 1 });
    let again = json!({"id": 9, "again": true, "result": [1]});
    let old: OldResponse = serde_json::from_value(again.clone()).unwrap();
    assert_eq!((old.id, old.outcome), (9, Outcome::Result(json!([1]))));
    let told: ServerMsg = serde_json::from_value(again).unwrap();
    assert!(matches!(
        told,
        ServerMsg::Response(Response { again: true, .. })
    ));

    let words: Vec<Can> = serde_json::from_value(json!(["teleport", "files"])).unwrap();
    assert_eq!(words, [Can::Unknown, Can::Files]);
    let common: crate::CatchUp = serde_json::from_value(json!("later")).unwrap();
    assert_eq!(common, crate::CatchUp::Unknown);
}

#[test]
fn an_id_that_is_not_32_lowercase_hex_digits_is_refused() {
    let read = |id: &str| serde_json::from_value::<UploadId>(json!(id));
    assert_eq!(json!(read(UPLOAD).unwrap()), json!(UPLOAD));
    for id in [
        "",
        &UPLOAD[1..],
        &format!("{UPLOAD}0"),
        &UPLOAD.to_uppercase(),
        &UPLOAD.replace('0', "g"),
        &"é".repeat(16),
    ] {
        assert!(read(id).is_err(), "{id}");
    }
    let bad = json!({"id": 1, "method": "daemon.version", "params": {"client": "me"}});
    assert!(serde_json::from_value::<Request>(bad).is_err());
}

const IGNORE_ONCE: [&str; 60] = [
    "project.list",
    "collection.list",
    "node.list",
    "chat.nodes",
    "aside.list",
    "canvas.get",
    "canvas.chats",
    "repo.list",
    "view.list",
    "attachment.get",
    "context.usage",
    "plan.get",
    "inbox.list",
    "inbox.list_saved",
    "message.inbox",
    "message.waiting",
    "message.sent",
    "schedule.list",
    "allow_rule.list",
    "folder.get",
    "folder.list",
    "settings.get",
    "account.list",
    "usage.limits",
    "usage.cost",
    "agent.list",
    "agent.nodes",
    "agent.waiting",
    "shell.list",
    "shell.running",
    "shell.output",
    "terminal.list",
    "terminal.read",
    "tool.output",
    "chat.get_mode",
    "chat.get_remote_control",
    "project.files",
    "copy.list",
    "copy.diff",
    "session.list",
    "session.line",
    "session.elsewhere",
    "wipe.list",
    "picture.read",
    "dir.list",
    "file.read",
    "daemon.version",
    "daemon.stop",
    "events.subscribe",
    "events.resume",
    "upload.begin",
    "upload.piece",
    "upload.drop",
    "terminal.write",
    "terminal.resize",
    "canvas.show",
    "account.models",
    "chat.commands",
    "context.refresh",
    "usage.refresh",
];

#[test]
fn once_counts_for_every_method_but_the_ones_remote_md_leaves_out() {
    let params = r#"{"project_id": 1, "node_id": 1, "account_id": 1, "agent_id": 1,
        "shell_id": 1, "view_id": 1, "id": 1, "tool_use_id": "t", "scope": "global", "key": "k",
        "collection_id": 1, "aside_id": 1, "message_id": 1, "saved_prompt_id": 1,
        "schedule_id": 1, "rule_id": 1, "wipe_id": 1, "version": 1, "updates": [], "by": "owner",
        "name": "n", "to": 1, "text": "t", "prompt": "p", "path": "a", "docked": true,
        "off_canvas": true, "pinned": true, "on": true, "enabled": true, "mode": "auto",
        "layout": {}, "item": {"kind": "note", "title": "t"}, "when": {"kind": "once", "at": 1},
        "request_id": "r", "decision": "deny", "answer": "no", "value": 1, "driver": "claude",
        "head": "h", "session_id": "s", "from": 0, "most": 1, "upload": "0123456789abcdef0123456789abcdef", "bytes": 1,
        "data": "", "mark": "m", "terminal_id": 1, "shell": "0f1e", "cols": 80, "rows": 24}"#;
    let params: Value = serde_json::from_str(params).unwrap();
    let unknown = json!({"id": 1, "method": "nope", "params": {}});
    let all = serde_json::from_value::<Request>(unknown)
        .unwrap_err()
        .to_string();
    let all: Vec<&str> = all.split('`').skip(3).step_by(2).collect();
    assert!(
        all.contains(&"project.list") && all.contains(&"upload.drop"),
        "{all:?}"
    );
    for method in all.iter().chain(&IGNORE_ONCE) {
        let mut params = params.clone();
        if method.starts_with("daemon.") {
            params = json!({});
        }
        if *method == "terminal.write" {
            params["answer"] = json!(false);
        }
        let once = json!({"since": {"run": RUN, "n": 1}});
        let wire = json!({"id": 1, "method": method, "params": params, "once": once});
        let request: Request = serde_json::from_value(wire)
            .unwrap_or_else(|e| panic!("give this test what {method} needs: {e}"));
        let counts = request.needs().contains(&Can::Once);
        assert_eq!(counts, !IGNORE_ONCE.contains(method), "{method}");
    }
}
