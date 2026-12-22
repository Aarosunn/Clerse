//! The Clerse client API — the one contract between the daemon and any UI client.
//!
//! Transport: a Unix socket carrying newline-delimited JSON (one message per line).
//!
//! - Client → daemon: [`Request`] `{"id": 1, "method": "project.list", "params": {}}`
//! - Daemon → client: [`Response`] `{"id": 1, "result": ...}` or `{"id": 1, "error": {...}}`,
//!   or an [`Event`] `{"event": "assistant_delta", ...}` (events never carry `id`).
//!
//! A future client (C++/Quickshell, web) speaks exactly this; see `docs/spec/PROTOCOL.md`.
//!
//! Modules (all re-exported flat, so paths stay `clerse_protocol::X`):
//! `records` = data types + `preorder`, `accounts` = accounts, models, limits, `messages` = requests/responses/envelope,
//! `events` = server-pushed events, `paths` = socket and data dirs, `edits` = which edits of a
//! reply one diff shows.

mod accounts;
mod edits;
mod events;
mod messages;
mod paths;
mod records;

pub use accounts::*;
pub use edits::*;
pub use events::*;
pub use messages::*;
pub use paths::*;
pub use records::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(v: Value) -> Request {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn an_unknown_state_or_author_reads_instead_of_failing() {
        // A newer daemon's value must not fail a whole list.
        let s: ItemState = serde_json::from_value(json!("pinned")).unwrap();
        assert_eq!(s, ItemState::Unknown);
        assert!(s.is_active(), "listed like active");
        let a: Author = serde_json::from_value(json!("robot")).unwrap();
        assert_eq!(a, Author::Unknown);
        let p: Project = serde_json::from_value(
            json!({"id": 1, "path": "/p", "name": "p", "created_at": 1, "state": "pinned"}),
        )
        .unwrap();
        assert_eq!(p.state, ItemState::Unknown);
    }

    #[test]
    fn a_stale_trashed_state_reads_as_archived() {
        // Trash went in migration 0017 (it became Archive). A tape, an old client or a daemon
        // that has not migrated yet can still say "trashed": it must land in Archive, not come
        // back as active (`Unknown` is listed like active).
        let s: ItemState = serde_json::from_value(json!("trashed")).unwrap();
        assert_eq!(s, ItemState::Archived);
        assert_eq!(serde_json::to_value(s).unwrap(), json!("archived"));
        let p: Project = serde_json::from_value(json!({"id": 1, "path": "/p", "name": "p",
            "created_at": 1, "state": "trashed", "starred": true, "trashed_at": 9}))
        .unwrap();
        assert_eq!(p.state, ItemState::Archived);
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            json!({"id": 1, "path": "/p", "name": "p", "created_at": 1, "state": "archived"})
        );
    }

    #[test]
    fn turn_cancel_with_and_without_a_node_round_trips() {
        let r = parse(json!({"id": 1, "method": "turn.cancel", "params": {"node_id": 7}}));
        assert!(matches!(r.call, Call::TurnCancel { node_id: Some(7) }));
        let r = parse(json!({"id": 2, "method": "turn.cancel", "params": {}}));
        assert!(matches!(r.call, Call::TurnCancel { node_id: None }));
    }

    #[test]
    fn requests_parse_from_hand_written_json() {
        // What a human types into socat must work, with or without empty params.
        let r = parse(json!({"id": 1, "method": "project.list", "params": {}}));
        assert_eq!(r.call, Call::ProjectList {});
        let r = parse(json!({"id": 2, "method": "branch.create", "params": {"project_id": 1}}));
        assert_eq!(
            r.call,
            Call::BranchCreate {
                project_id: 1,
                parent_id: None,
                message_id: None,
                options: TurnOptions::default(),
            }
        );
        let r = parse(json!({"id": 3, "method": "permission.respond",
            "params": {"request_id": "r", "decision": "allow_always"}}));
        assert!(matches!(
            r.call,
            Call::PermissionRespond {
                decision: Decision::AllowAlways,
                ..
            }
        ));
    }

    #[test]
    fn unknown_method_is_an_error() {
        let r: Result<Request, _> = serde_json::from_value(json!({"id": 1, "method": "nope"}));
        assert!(r.is_err());
    }

    #[test]
    fn request_round_trips() {
        let r = Request {
            id: 7,
            call: Call::TurnSend {
                node_id: 3,
                prompt: "hi".into(),
                options: TurnOptions::default(),
                attachments: vec![],
            },
        };
        let line = encode(&r);
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), r);
        assert!(line.contains(r#""method":"turn.send""#));
    }

    #[test]
    fn server_messages_are_told_apart() {
        let ok: ServerMsg = serde_json::from_str(r#"{"id":1,"result":[]}"#).unwrap();
        assert!(matches!(
            ok,
            ServerMsg::Response(Response {
                id: 1,
                outcome: Outcome::Result(_)
            })
        ));
        let err: ServerMsg =
            serde_json::from_str(r#"{"id":2,"error":{"code":"busy","message":"x"}}"#).unwrap();
        assert!(matches!(
            err,
            ServerMsg::Response(Response {
                outcome: Outcome::Error(_),
                ..
            })
        ));
        let ev: ServerMsg =
            serde_json::from_str(r#"{"event":"assistant_delta","node_id":4,"text":"hi"}"#).unwrap();
        assert_eq!(
            ev,
            ServerMsg::event(Event::AssistantDelta {
                node_id: 4,
                text: "hi".into(),
                offset: None, // an older daemon's, and the recorded tapes'
            })
        );
    }

    #[test]
    fn error_codes_are_typed_and_an_unknown_one_reads() {
        // The wire text is unchanged (snake_case strings); a client branches on the enum.
        let e: RpcError =
            serde_json::from_value(json!({"code": "not_found", "message": "no node 3"})).unwrap();
        assert_eq!(e, RpcError::new(ErrorCode::NotFound, "no node 3"));
        for (code, text) in [
            (ErrorCode::BadRequest, "bad_request"),
            (ErrorCode::NotFound, "not_found"),
            (ErrorCode::Busy, "busy"),
            (ErrorCode::Internal, "internal"),
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), json!(text));
        }
        // A code a newer daemon adds is a failure this build does not know, not a parse error
        // that would lose the whole response.
        let r: Response =
            serde_json::from_value(json!({"id": 4, "error": {"code": "someday", "message": "m"}}))
                .unwrap();
        assert_eq!(
            r.outcome,
            Outcome::Error(RpcError::new(ErrorCode::Unknown, "m"))
        );
    }

    #[test]
    fn control_request_event_is_flat() {
        let ev = Event::ControlRequest(PermissionRequest {
            driver: crate::Driver::Claude,
            request_id: "r1".into(),
            project_id: 1,
            node_id: 2,
            agent_id: Some(4),
            tool_name: "Write".into(),
            kind: ToolKind::Edit,
            allow: Allow::Always,
            input: json!({"file_path": "a"}),
            description: None,
            decision_reason: None,
            files: vec![],
            details: vec![],
            requested_at: None,
            deadline_ms: 5,
            tool_use_id: None,
            mode: PermissionMode::Auto,
        });
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "control_request");
        assert_eq!(v["tool_name"], "Write");
        assert_eq!(v["kind"], "edit");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    /// A request carries when it was asked, so a client draws its countdown over its own span
    /// (H6); a row stored before the field existed still reads, without it.
    #[test]
    fn a_permission_request_carries_when_it_was_asked() {
        let asked = PermissionRequest {
            driver: crate::Driver::Claude,
            request_id: "4:1".into(),
            project_id: 1,
            node_id: 4,
            agent_id: None,
            tool_name: "Bash".into(),
            kind: ToolKind::Command,
            allow: Allow::Always,
            input: json!({"command": "ls"}),
            tool_use_id: None,
            description: None,
            decision_reason: None,
            files: vec![],
            details: vec![],
            requested_at: Some(1_000),
            deadline_ms: 61_000,
            mode: PermissionMode::Auto,
        };
        let v = serde_json::to_value(&asked).unwrap();
        assert_eq!(v["requested_at"], 1_000);
        assert_eq!(v["mode"], "auto");
        assert_eq!(
            serde_json::from_value::<PermissionRequest>(v.clone()).unwrap(),
            asked
        );
        // Omitted when the input says it all, as with Claude.
        assert!(v.get("files").is_none() && v.get("details").is_none());
        let old: PermissionRequest = serde_json::from_value(json!({
            "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "Bash",
            "input": {}, "deadline_ms": 61_000
        }))
        .unwrap();
        assert_eq!(old.requested_at, None);
        assert_eq!(old.mode, PermissionMode::Auto);
        assert!(old.files.is_empty() && old.details.is_empty());
        let covers_more = PermissionRequest {
            files: vec![FilePatch {
                path: "a.rs".into(),
                change: FileChange::Added,
                hunks: vec![],
            }],
            details: vec!["moves a to b".into()],
            ..asked.clone()
        };
        let v = serde_json::to_value(&covers_more).unwrap();
        assert_eq!(v["files"], json!([{"path": "a.rs", "change": "added"}]));
        assert_eq!(v["details"], json!(["moves a to b"]));
        assert_eq!(
            serde_json::from_value::<PermissionRequest>(v).unwrap(),
            covers_more
        );
        let bypass = PermissionRequest {
            mode: PermissionMode::Bypass,
            ..asked.clone()
        };
        let mut v = serde_json::to_value(&bypass).unwrap();
        assert_eq!(v["mode"], "bypass");
        assert_eq!(
            serde_json::from_value::<PermissionRequest>(v.clone()).unwrap(),
            bypass
        );
        v["mode"] = json!("a_newer_mode");
        let newer: PermissionRequest = serde_json::from_value(v).unwrap();
        assert_eq!(newer.mode, PermissionMode::Auto);
        let unset = PermissionRequest {
            driver: crate::Driver::Claude,
            requested_at: None,
            ..asked
        };
        assert!(
            serde_json::to_value(&unset)
                .unwrap()
                .get("requested_at")
                .is_none()
        );
    }

    #[test]
    fn timing_fields_are_optional_and_omitted_when_unset() {
        // Rows and tapes written before the fields existed still parse...
        let old: NodeContent = serde_json::from_str(
            r#"{"text":"a","tools":[{"id":"t","name":"Bash","input":{},"is_error":false}]}"#,
        )
        .unwrap();
        assert_eq!(old.finished_at, None);
        assert_eq!(old.tools[0].started_at, None);
        // ...and unset times never appear on the wire.
        let v = serde_json::to_value(&old).unwrap();
        assert!(v.get("finished_at").is_none() && v["tools"][0].get("started_at").is_none());
        let t = ToolCall {
            started_at: Some(5),
            finished_at: Some(9),
            ..Default::default()
        };
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(
            (v["started_at"].as_i64(), v["finished_at"].as_i64()),
            (Some(5), Some(9))
        );
        let ev: Event = serde_json::from_str(
            r#"{"event":"tool_result","node_id":1,"tool_use_id":"t","content":"","is_error":false}"#,
        )
        .unwrap();
        assert!(matches!(
            ev,
            Event::ToolResult {
                finished_at: None,
                ..
            }
        ));
    }

    #[test]
    fn how_a_call_was_stopped_is_omitted_when_it_was_not() {
        let mut t: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
        assert!(serde_json::to_value(&t).unwrap().get("stopped").is_none());
        t.stopped = Some(ToolStop::BeforeRun);
        assert_eq!(serde_json::to_value(&t).unwrap()["stopped"], "before_run");
        // A value of a newer daemon: it may have run.
        let read = |v| serde_json::from_value::<ToolStop>(v).unwrap();
        assert_eq!(read("half_way".into()), ToolStop::DuringRun);
        assert_eq!(read("during_run".into()), ToolStop::DuringRun);
    }

    #[test]
    fn a_tool_calls_place_in_the_text_is_optional_and_omitted_when_unknown() {
        let old: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
        assert_eq!(old.text_offset, None);
        let v = serde_json::to_value(&old).unwrap();
        assert!(v.get("text_offset").is_none());
        let first = ToolCall {
            text_offset: Some(0),
            ..Default::default()
        };
        // 0 (before any text) is not "unknown": it stays on the wire.
        assert_eq!(serde_json::to_value(&first).unwrap()["text_offset"], 0);
        let ev: Event = serde_json::from_str(
            r#"{"event":"tool_use","node_id":1,"id":"t","name":"X","input":{}}"#,
        )
        .unwrap();
        assert!(matches!(
            ev,
            Event::ToolUse {
                text_offset: None,
                ..
            }
        ));
    }

    #[test]
    fn a_tool_says_what_it_does_and_which_files_it_changed() {
        let call = ToolCall {
            id: "t".into(),
            name: "apply_patch".into(),
            kind: ToolKind::Edit,
            files: vec![
                FilePatch {
                    path: "/p/new.rs".into(),
                    change: FileChange::Added,
                    hunks: vec![],
                },
                FilePatch {
                    path: "/p/a.rs".into(),
                    change: FileChange::Edited,
                    hunks: vec![PatchHunk {
                        old_start: 1,
                        new_start: 1,
                        lines: vec!["-a".into(), "+b".into()],
                    }],
                },
            ],
            ..Default::default()
        };
        let v = serde_json::to_value(&call).unwrap();
        assert_eq!(v["kind"], "edit");
        assert_eq!(
            v["files"],
            json!([{"path": "/p/new.rs", "change": "added"},
                   {"path": "/p/a.rs", "hunks": [
                       {"old_start": 1, "new_start": 1, "lines": ["-a", "+b"]}]}])
        );
        assert_eq!(serde_json::from_value::<ToolCall>(v).unwrap(), call);
        // A kind and a change this build does not know; an "other" tool says nothing.
        let newer: ToolCall = serde_json::from_value(json!({"id": "t", "name": "X", "input": {},
            "kind": "teleport", "files": [{"path": "a", "change": "moved"}]}))
        .unwrap();
        assert_eq!(newer.kind, ToolKind::Other);
        assert_eq!(newer.files[0].change, FileChange::Unknown);
        let v = serde_json::to_value(ToolCall::default()).unwrap();
        assert!(v.get("kind").is_none() && v.get("files").is_none());

        let ev = Event::ToolOutput {
            node_id: 1,
            id: "t".into(),
            text: "line\n".into(),
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            v,
            json!({"event": "tool_output", "node_id": 1, "id": "t", "text": "line\n"})
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    #[test]
    fn thinking_streams_by_stretch_and_is_kept_with_its_place() {
        let ev = Event::ThinkingDelta {
            node_id: 1,
            index: 0,
            text: "Let me".into(),
            offset: Some(0),
            started_at: Some(5),
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            v,
            json!({"event": "thinking_delta", "node_id": 1, "index": 0, "text": "Let me",
                   "offset": 0, "started_at": 5})
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        let content = NodeContent {
            thinking: vec![Thinking {
                text: "Let me".into(),
                text_offset: 3,
                tools_before: 1,
                started_at: 5,
                finished_at: None,
            }],
            ..Default::default()
        };
        let v = serde_json::to_value(&content).unwrap();
        assert_eq!(
            v["thinking"],
            json!([{"text": "Let me", "text_offset": 3, "tools_before": 1, "started_at": 5}])
        );
        assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), content);
        let none = serde_json::to_value(NodeContent::default()).unwrap();
        assert!(none.get("thinking").is_none());
    }

    #[test]
    fn end_reason_unknown_values_do_not_break_a_node() {
        let c: NodeContent = serde_json::from_str(r#"{"end":"some_future_reason"}"#).unwrap();
        assert_eq!(c.end, Some(EndReason::Unknown));
        let c: NodeContent =
            serde_json::from_str(r#"{"end":"rate_limited","api_status":429}"#).unwrap();
        assert_eq!(
            (c.end, c.api_status),
            (Some(EndReason::RateLimited), Some(429))
        );
        assert!(
            !serde_json::to_string(&NodeContent::default())
                .unwrap()
                .contains("end")
        );
        let ev: Event =
            serde_json::from_str(r#"{"event":"error","node_id":1,"message":"x"}"#).unwrap();
        assert!(matches!(ev, Event::Error { reason: None, .. }));
    }

    #[test]
    fn permission_fields_are_optional_and_unknown_outcomes_parse() {
        let t: ToolCall = serde_json::from_str(r#"{"id":"t","name":"X","input":{}}"#).unwrap();
        assert_eq!(t.permission, None);
        let t: ToolCall = serde_json::from_str(
            r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"timed_out","requested_at":1,"resolved_at":2}}"#,
        )
        .unwrap();
        assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::TimedOut);
        let deny = json!({"id": "t", "name": "X", "input": {}, "permission":
            {"outcome": "denied", "requested_at": 1, "resolved_at": 2, "message": "use rg"}});
        let t: ToolCall = serde_json::from_value(deny.clone()).unwrap();
        let p = t.permission.clone().unwrap();
        assert_eq!(
            (p.outcome, p.message.as_deref()),
            (PermissionOutcome::Denied, Some("use rg"))
        );
        assert_eq!(
            serde_json::to_value(&t).unwrap()["permission"],
            deny["permission"]
        );
        let t: ToolCall = serde_json::from_str(
            r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"deferred","requested_at":1}}"#,
        )
        .unwrap();
        assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::Deferred);
        let t: ToolCall = serde_json::from_str(
            r#"{"id":"t","name":"X","input":{},"permission":{"outcome":"later","requested_at":1}}"#,
        )
        .unwrap();
        assert_eq!(t.permission.unwrap().outcome, PermissionOutcome::Unknown);
        let ev: Event = serde_json::from_str(
            r#"{"event":"permission_resolved","request_id":"r","allowed":true,"reason":"x"}"#,
        )
        .unwrap();
        assert!(matches!(
            ev,
            Event::PermissionResolved {
                outcome: None,
                tool_use_id: None,
                ..
            }
        ));
    }

    #[test]
    fn turn_resend_parses_with_and_without_prompt() {
        let r = parse(json!({"id": 1, "method": "turn.resend", "params": {"node_id": 3}}));
        assert_eq!(
            r.call,
            Call::TurnResend {
                node_id: 3,
                prompt: None
            }
        );
        let r = parse(json!({"id": 2, "method": "turn.resend",
            "params": {"node_id": 3, "prompt": "again"}}));
        assert_eq!(
            r.call,
            Call::TurnResend {
                node_id: 3,
                prompt: Some("again".into())
            }
        );
        let line = encode(&Request {
            id: 3,
            call: Call::TurnResend {
                node_id: 3,
                prompt: None,
            },
        });
        assert!(!line.contains("prompt"), "{line}");
        let c: NodeContent = serde_json::from_str(r#"{"text":"x","resend_of":7}"#).unwrap();
        assert_eq!(c.resend_of, Some(7));
    }

    #[test]
    fn turn_send_options_are_flat_optional_and_closed() {
        // Without options (the old socat line) it still parses, with defaults.
        let r = parse(json!({"id": 1, "method": "turn.send",
            "params": {"node_id": 1, "prompt": "hi"}}));
        assert_eq!(
            r.call,
            Call::TurnSend {
                node_id: 1,
                prompt: "hi".into(),
                options: TurnOptions::default(),
                attachments: vec![],
            }
        );
        // With options they sit beside node_id/prompt and round-trip.
        let call = Call::TurnSend {
            node_id: 1,
            prompt: "hi".into(),
            options: TurnOptions {
                account_id: Some(2),
                model: Some("opus".into()),
                effort: Some("xhigh".into()),
            },
            attachments: vec![],
        };
        let req = Request { id: 4, call };
        let line = encode(&req);
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            v["params"],
            json!({"node_id": 1, "prompt": "hi", "account_id": 2, "model": "opus", "effort": "xhigh"})
        );
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), req);
        // The mode list is closed (ADR 0023): only our two names parse; raw CLI flags and banned
        // modes never do.
        for (mode, ok) in [
            ("auto", true),
            ("bypass", true),
            ("ask", false),
            ("plan", false),
            ("bypassPermissions", false),
            ("acceptEdits", false),
            ("dontAsk", false),
            ("manual", false),
        ] {
            let r: Result<PermissionMode, _> = serde_json::from_value(json!(mode));
            assert_eq!(r.is_ok(), ok, "{mode}");
        }
        assert_eq!(PermissionMode::default(), PermissionMode::Auto);
        let c: NodeContent = serde_json::from_str(r#"{"permission_mode":"newer"}"#).unwrap();
        assert_eq!(c.permission_mode, Some(PermissionMode::Auto));
        // Effort on a node row.
        let c: NodeContent = serde_json::from_str(r#"{"effort":"max"}"#).unwrap();
        assert_eq!(c.effort.as_deref(), Some("max"));
        let empty = serde_json::to_string(&NodeContent::default()).unwrap();
        assert!(
            !empty.contains("effort")
                && !empty.contains("resume_fallback")
                && !empty.contains("replayed")
                && !empty.contains("permission_mode")
        );
        let c: NodeContent = serde_json::from_str(r#"{"resume_fallback":true}"#).unwrap();
        assert!(c.resume_fallback);
        let c: NodeContent = serde_json::from_str(r#"{"replayed":{"left_out":3}}"#).unwrap();
        assert_eq!(c.replayed, Some(Replayed { left_out: 3 }));
    }

    #[test]
    fn attachments_ride_on_turn_send_and_refs_on_the_node() {
        // Without the field (an old client) it parses to empty and is not written back.
        let r =
            parse(json!({"id": 1, "method": "turn.send", "params": {"node_id": 1, "prompt": "x"}}));
        let Call::TurnSend { attachments, .. } = &r.call else {
            panic!()
        };
        assert!(attachments.is_empty());
        assert!(!encode(&r).contains("attachments"));
        // With attachments: flat beside the options, round-trips.
        let r = parse(
            json!({"id": 2, "method": "turn.send", "params": {"node_id": 1, "prompt": "x",
            "model": "haiku", "attachments": [
              {"kind": "image", "name": "a.png", "media_type": "image/png", "data": "AAAA"},
              {"kind": "note", "name": "Note: n", "data": "hello"}]}}),
        );
        let Call::TurnSend {
            attachments,
            options,
            ..
        } = &r.call
        else {
            panic!()
        };
        assert_eq!(
            (attachments.len(), attachments[1].media_type.clone()),
            (2, None)
        );
        assert_eq!(options.model.as_deref(), Some("haiku"));
        assert_eq!(serde_json::from_str::<Request>(&encode(&r)).unwrap(), r);
        assert!(serde_json::from_value::<Request>(json!({"id": 1, "method": "turn.send",
            "params": {"node_id": 1, "prompt": "x", "attachments": [{"kind": "video", "name": "n", "data": ""}]}})).is_err());
        let g = parse(json!({"id": 3, "method": "attachment.get", "params": {"id": 9}}));
        assert_eq!(g.call, Call::AttachmentGet { id: 9 });
        // An old node row has no `attachments`; refs round-trip and an empty list is not written.
        let c: NodeContent = serde_json::from_str(r#"{"text":"a"}"#).unwrap();
        assert!(c.attachments.is_empty());
        assert!(!serde_json::to_string(&c).unwrap().contains("attachments"));
        let a = Attachment {
            attachment: AttachmentRef {
                id: 1,
                kind: AttachmentKind::File,
                name: "f".into(),
                media_type: None,
                size: 3,
                view_id: None,
            },
            data: "abc".into(),
        };
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(
            v,
            json!({"id": 1, "kind": "file", "name": "f", "size": 3, "data": "abc"})
        );
        assert_eq!(serde_json::from_value::<Attachment>(v).unwrap(), a);
        let mut linked = a.attachment;
        linked.view_id = Some(4);
        let v = serde_json::to_value(&linked).unwrap();
        assert_eq!(v["view_id"], 4);
        assert_eq!(serde_json::from_value::<AttachmentRef>(v).unwrap(), linked);
    }

    #[test]
    fn aside_calls_and_events_round_trip() {
        for (v, want) in [
            (
                json!({"id": 1, "method": "aside.ask", "params": {"node_id": 3, "prompt": "why?"}}),
                Call::AsideAsk {
                    node_id: 3,
                    prompt: "why?".into(),
                },
            ),
            (
                json!({"id": 2, "method": "aside.list", "params": {"project_id": 1}}),
                Call::AsideList { project_id: 1 },
            ),
            (
                json!({"id": 3, "method": "aside.cancel", "params": {"aside_id": 4}}),
                Call::AsideCancel { aside_id: 4 },
            ),
            (
                json!({"id": 4, "method": "aside.delete", "params": {"aside_id": 4}}),
                Call::AsideDelete { aside_id: 4 },
            ),
            (
                json!({"id": 5, "method": "aside.branch", "params": {"aside_id": 4}}),
                Call::AsideBranch { aside_id: 4 },
            ),
            (
                json!({"id": 6, "method": "aside.restore", "params": {"aside_id": 4}}),
                Call::AsideRestore { aside_id: 4 },
            ),
        ] {
            assert_eq!(parse(v).call, want);
        }
        let aside = Aside {
            id: 4,
            project_id: 1,
            node_id: Some(3),
            question: "q".into(),
            status: NodeStatus::Done,
            content: NodeContent {
                text: "a".into(),
                ..Default::default()
            },
            created_at: 7,
            account_id: 1,
            branch_node_id: Some(9),
        };
        let v = serde_json::to_value(&aside).unwrap();
        assert_eq!(v["branch_node_id"], 9);
        assert_eq!(serde_json::from_value::<Aside>(v).unwrap(), aside);
        // Older daemons omit the link: no branch.
        let old: Aside = serde_json::from_value(json!({"id": 1, "project_id": 1,
            "question": "q", "status": "done", "content": {}, "created_at": 1}))
        .unwrap();
        assert_eq!(old.branch_node_id, None);
        for ev in [
            Event::AsideDelta {
                aside_id: 4,
                text: "x".into(),
                offset: Some(2),
            },
            Event::AsideUpdated { aside },
            Event::AsideDeleted { aside_id: 4 },
        ] {
            let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
            assert!(v["event"].as_str().unwrap().starts_with("aside_"));
            assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        }
    }

    #[test]
    fn view_calls_records_and_events_round_trip() {
        let item = ViewItem {
            kind: ViewKind::Note,
            title: "idea".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some("try x".into()),
            media_type: None,
            data: None,
        };
        for (v, want) in [
            (
                json!({"id": 1, "method": "view.list", "params": {"project_id": 1}}),
                Call::ViewList { project_id: 1 },
            ),
            (
                json!({"id": 2, "method": "view.create", "params": {"project_id": 1, "node_id": 3, "state": "open",
                    "item": {"kind": "note", "title": "idea", "text": "try x"}}}),
                Call::ViewCreate {
                    project_id: 1,
                    node_id: Some(3),
                    linked_id: None,
                    state: ViewState::Open,
                    item: item.clone(),
                },
            ),
            (
                json!({"id": 3, "method": "view.update", "params": {"view_id": 2,
                    "state": "minimised", "unlink": true}}),
                Call::ViewUpdate {
                    view_id: 2,
                    state: Some(ViewState::Minimised),
                    item: None,
                    linked_id: None,
                    unlink: true,
                    place: None,
                    tile: false,
                },
            ),
            (
                json!({"id": 6, "method": "view.update", "params": {"view_id": 2,
                    "place": {"x": 1.0, "y": 2.0, "w": 460.0, "h": 320.0}}}),
                Call::ViewUpdate {
                    view_id: 2,
                    state: None,
                    item: None,
                    linked_id: None,
                    unlink: false,
                    place: Some(ViewPlace {
                        x: 1.,
                        y: 2.,
                        w: 460.,
                        h: 320.,
                    }),
                    tile: false,
                },
            ),
            (
                json!({"id": 7, "method": "view.update", "params": {"view_id": 2, "tile": true}}),
                Call::ViewUpdate {
                    view_id: 2,
                    state: None,
                    item: None,
                    linked_id: None,
                    unlink: false,
                    place: None,
                    tile: true,
                },
            ),
            (
                json!({"id": 4, "method": "view.delete", "params": {"view_id": 2}}),
                Call::ViewDelete { view_id: 2 },
            ),
            (
                json!({"id": 5, "method": "view.restore", "params": {"view_id": 2}}),
                Call::ViewRestore { view_id: 2 },
            ),
        ] {
            let r = parse(v.clone());
            assert_eq!(r.call, want);
            assert_eq!(serde_json::to_value(&r).unwrap(), v);
        }
        let view = View {
            id: 2,
            project_id: 1,
            node_id: Some(3),
            linked_id: Some(1),
            state: ViewState::Hidden,
            item,
            place: None,
            call: None,
            created_at: 5,
            updated_at: 6,
        };
        let v = serde_json::to_value(&view).unwrap();
        assert!(v.get("call").is_none(), "{v}");
        assert_eq!(v["state"], "hidden");
        assert_eq!(serde_json::from_value::<View>(v).unwrap(), view);
        // A newer daemon's kind or state reads as Unknown instead of failing the list.
        let t: ViewItem =
            serde_json::from_value(json!({"kind": "terminal", "title": "t"})).unwrap();
        assert_eq!(t.kind, ViewKind::Unknown);
        let list: ViewKind = serde_json::from_value(json!("list")).unwrap();
        assert_eq!(list, ViewKind::List);
        let s: ViewState = serde_json::from_value(json!("docked")).unwrap();
        assert_eq!(s, ViewState::Unknown);
        for ev in [
            Event::ViewUpdated { view },
            Event::ViewDeleted { view_id: 2 },
        ] {
            let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
            assert!(v["event"].as_str().unwrap().starts_with("view_"));
            assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        }
    }

    #[test]
    fn a_section_layout_round_trips_as_documented() {
        let full = json!({
            "root": 1, "x": -4.0, "y": 8.5, "w": 1800.0, "h": 900.0, "chat_w": 777.0,
            "col": {"split": {"dir": "column", "share": 0.7,
                "a": {"leaf": "chat"}, "b": {"leaf": {"shells": 1}}}},
            "tree": {"split": {"dir": "row", "share": 0.6,
                "a": {"split": {"dir": "column", "share": 0.5,
                    "a": {"leaf": {"branch": 5}}, "b": {"leaf": {"agents": 5}}}},
                "b": {"leaf": {"views": 2}}}},
            "widths": [{"tile": "chat", "w": 777.0}, {"tile": {"branch": 5}, "w": 440.5}],
            "away": [{"tile": {"branch": 12}, "beside": [{"branch": 5}, {"views": 2}],
                "side": "left", "share": 0.25},
                {"tile": {"branch": 13}, "beside": [], "side": "right", "share": 0.5,
                "section": {"w": 1700.0, "chat_w": 860.0}}],
            "windows": [
                {"id": 1, "number": 1, "name": "Notes", "empty": false, "minimised": true, "used": 3,
                 "cards": [3, 4, 6],
                 "tree": {"split": {"dir": "row", "share": 0.5, "a": {"leaf": 3}, "b": {"leaf": 4}}},
                 "away": [{"tile": 6, "beside": [3], "side": "bottom", "share": 0.5}]},
                {"id": 2, "number": 2, "name": "", "empty": true, "minimised": false, "used": 4}],
            "stacks": [{"tabs": [1, 2], "shown": 2}],
        });
        let s: SectionLayout = serde_json::from_value(full.clone()).unwrap();
        assert_eq!(
            s.tree.as_ref().unwrap().leaves(),
            [
                &SectionTile::Branch(5),
                &SectionTile::Agents(5),
                &SectionTile::Views(2)
            ]
        );
        assert_eq!(s.tree.as_ref().unwrap().shares(), [0.5, 0.6]);
        assert_eq!(serde_json::to_value(&s).unwrap(), full);
        // The least a client sends: a chat alone in its section.
        let bare: SectionLayout = serde_json::from_value(
            json!({"root": 1, "x": 0, "y": 0, "w": 500, "h": 400, "chat_w": 472}),
        )
        .unwrap();
        assert_eq!(bare.col, TileTree::Leaf(SectionTile::Chat));
        assert!(bare.tree.is_none() && bare.away.is_empty() && bare.windows.is_empty());
    }

    #[test]
    fn canvas_get_set_and_layout_round_trip() {
        let r = parse(json!({"id": 1, "method": "canvas.get", "params": {"project_id": 2}}));
        assert_eq!(r.call, Call::CanvasGet { project_id: 2 });
        let layout = CanvasLayout {
            camera: Some(Camera {
                x: -10.0,
                y: 4.5,
                zoom: 1.25,
            }),
            windows: vec![WindowPlacement {
                kind: WindowKind::View,
                id: 7,
                x: 1.0,
                y: 2.0,
                w: 300.0,
                h: 200.0,
            }],
            sections: vec![],
        };
        let r = parse(
            json!({"id": 2, "method": "canvas.set", "params": {"project_id": 2,
            "layout": {"camera": {"x": -10.0, "y": 4.5, "zoom": 1.25},
                "windows": [{"kind": "view", "id": 7, "x": 1.0, "y": 2.0, "w": 300.0, "h": 200.0}]}}}),
        );
        assert_eq!(
            r.call,
            Call::CanvasSet {
                project_id: 2,
                layout: layout.clone()
            }
        );
        // Nothing saved yet reads as the empty layout; an unknown kind reads as `unknown`.
        assert_eq!(
            serde_json::from_value::<CanvasLayout>(json!({})).unwrap(),
            CanvasLayout::default()
        );
        let w: WindowPlacement = serde_json::from_value(
            json!({"kind": "terminal", "id": 1, "x": 0, "y": 0, "w": 1, "h": 1}),
        )
        .unwrap();
        assert_eq!(w.kind, WindowKind::Unknown);
        let v = serde_json::to_value(&layout).unwrap();
        assert_eq!(serde_json::from_value::<CanvasLayout>(v).unwrap(), layout);
    }

    #[test]
    fn inbox_list_and_its_result_round_trip() {
        let r = parse(json!({"id": 1, "method": "inbox.list", "params": {"since": 5}}));
        assert_eq!(r.call, Call::InboxList { since: 5 });
        let r = parse(json!({"id": 2, "method": "inbox.list", "params": {}}));
        assert_eq!(r.call, Call::InboxList { since: 0 });
        let req = PermissionRequest {
            driver: crate::Driver::Claude,
            request_id: "4:1".into(),
            project_id: 1,
            node_id: 4,
            agent_id: None,
            tool_name: "Write".into(),
            kind: ToolKind::Edit,
            allow: Allow::Always,
            input: json!({"file_path": "a"}),
            tool_use_id: None,
            description: None,
            decision_reason: None,
            files: vec![],
            details: vec![],
            requested_at: None,
            deadline_ms: 9,
            mode: PermissionMode::Auto,
        };
        let inbox = Inbox {
            pending: vec![req.clone()],
            decided: vec![DecidedPermission {
                request: req,
                outcome: PermissionOutcome::Denied,
                reason: "denied".into(),
                resolved_at: 8,
            }],
        };
        let v = serde_json::to_value(&inbox).unwrap();
        assert_eq!(v["decided"][0]["outcome"], "denied");
        assert_eq!(v["decided"][0]["request"]["tool_name"], "Write");
        assert_eq!(serde_json::from_value::<Inbox>(v).unwrap(), inbox);
    }

    #[test]
    fn node_delete_restore_and_node_deleted_round_trip() {
        let r = parse(json!({"id": 1, "method": "node.delete", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::NodeDelete { node_id: 5 });
        let r = parse(json!({"id": 2, "method": "node.restore", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::NodeRestore { node_id: 5 });
        let ev = Event::NodeDeleted { node_id: 5 };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v, json!({"event": "node_deleted", "node_id": 5}));
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    #[test]
    fn chat_canvas_round_trips_and_off_canvas_is_omitted_when_false() {
        let r = parse(json!({"id": 1, "method": "chat.canvas",
            "params": {"node_id": 3, "off_canvas": true}}));
        assert_eq!(
            r.call,
            Call::ChatCanvas {
                node_id: 3,
                off_canvas: true
            }
        );
        let c = NodeContent {
            off_canvas: true,
            ..Default::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["off_canvas"], true);
        assert_eq!(serde_json::from_value::<NodeContent>(v).unwrap(), c);
        let v = serde_json::to_value(NodeContent::default()).unwrap();
        assert!(v.get("off_canvas").is_none(), "{v}");
    }

    #[test]
    fn plan_call_event_and_task_round_trip() {
        let r = parse(json!({"id": 1, "method": "plan.get", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::PlanGet { node_id: 5 });
        let ev = Event::PlanUpdated {
            node_id: 5,
            tasks: vec![PlanTask {
                id: "1".into(),
                subject: "s".into(),
                description: String::new(),
                active_form: Some("Doing s".into()),
                status: TaskStatus::InProgress,
            }],
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "plan_updated");
        assert_eq!(v["tasks"][0]["status"], "in_progress");
        assert!(v["tasks"][0].get("description").is_none());
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        // A status a newer daemon adds is `unknown`, not a parse failure.
        let t: PlanTask =
            serde_json::from_str(r#"{"id":"2","subject":"x","status":"blocked"}"#).unwrap();
        assert_eq!(t.status, TaskStatus::Unknown);
    }

    #[test]
    fn context_usage_call_event_and_record_round_trip() {
        let r = parse(json!({"id": 1, "method": "context.usage", "params": {"node_id": 5}}));
        assert_eq!(r.call, Call::ContextUsage { node_id: 5 });
        let ev = Event::ContextUsage {
            node_id: 5,
            total_tokens: 42_000,
            max_tokens: 1_000_000,
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "context_usage");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);

        let u = ContextUsage {
            node_id: 5,
            captured_at: 9,
            model: "m".into(),
            total_tokens: 10,
            max_tokens: 100,
            auto_compact_threshold: None,
            categories: Some(vec![ContextCategory {
                id: Some("skills".into()),
                name: "Skills".into(),
                tokens: 4,
                kind: ContextKind::Used,
                items: vec![ContextItem {
                    name: "x".into(),
                    tokens: 4,
                }],
            }]),
        };
        let v = serde_json::to_value(&u).unwrap();
        assert!(v.get("auto_compact_threshold").is_none());
        assert_eq!(serde_json::from_value::<ContextUsage>(v).unwrap(), u);
        // A kind a newer CLI adds is `other`, not a parse failure.
        let c: ContextCategory =
            serde_json::from_str(r#"{"name":"n","tokens":1,"kind":"someday"}"#).unwrap();
        assert_eq!((c.kind, c.id, c.items.len()), (ContextKind::Other, None, 0));
    }

    /// `project_activity` names the workspace and when its oldest running turn started, or
    /// `null` once none runs (never omitted: `null` is the news).
    #[test]
    fn project_activity_round_trips_with_an_explicit_null() {
        for (running_since, wire) in [
            (
                Some(1_700),
                json!({"event": "project_activity", "project_id": 3, "running_since": 1_700}),
            ),
            (
                None,
                json!({"event": "project_activity", "project_id": 3, "running_since": null}),
            ),
        ] {
            let ev = Event::ProjectActivity {
                project_id: 3,
                running_since,
            };
            let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
            assert_eq!(v, wire);
            assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        }
    }

    #[test]
    fn chat_and_project_updates_round_trip_and_old_rows_read() {
        let r = parse(json!({"id": 1, "method": "chat.update",
            "params": {"node_id": 3, "title": "T", "tab_named": true, "by": "owner",
                "state": "archived"}}));
        assert_eq!(
            r.call,
            Call::ChatUpdate {
                node_id: 3,
                title: Some("T".into()),
                tab_named: Some(true),
                description: None,
                by: Author::Owner,
                collection: None,
                state: Some(ItemState::Archived),
            }
        );
        // An old client's `starred` (migration 0017) and free-text `collection` (0018) are ignored.
        let r = parse(json!({"id": 2, "method": "project.update",
            "params": {"project_id": 1, "starred": true, "collection": "Work", "collection_id": 3}}));
        assert_eq!(
            r.call,
            Call::ProjectUpdate {
                project_id: 1,
                collection_id: Some(3),
                state: None,
            }
        );
        // `project.list` takes no params; an old client's `include_trashed` is ignored, and the
        // call goes out as `{}`.
        let r = parse(json!({"id": 3, "method": "project.list",
            "params": {"include_trashed": true}}));
        assert_eq!(r.call, Call::ProjectList {});
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"id": 3, "method": "project.list", "params": {}})
        );
        // A project from an old daemon (four fields) reads as active, in the Inbox.
        let p: Project =
            serde_json::from_value(json!({"id": 1, "path": "/p", "name": "p", "created_at": 5}))
                .unwrap();
        assert_eq!((p.state, p.collection_id), (ItemState::Active, INBOX));
        assert_eq!(
            Project::default().collection_id,
            INBOX,
            "a default record is in the Inbox: collection 0 never exists"
        );
        // New fields are omitted while default, so old clients see the old shape.
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            json!({"id": 1, "path": "/p", "name": "p", "created_at": 5})
        );
        let ev = Event::ProjectUpdated {
            project: Project {
                collection_id: 3,
                state: ItemState::Archived,
                ..p.clone()
            },
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "project_updated");
        assert_eq!(v["project"]["collection_id"], 3);
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        // A restored workspace says when (H8a fix); absent on a record that never was.
        assert_eq!(p.restored_at, None);
        let restored = Project {
            restored_at: Some(9),
            ..p
        };
        let v = serde_json::to_value(&restored).unwrap();
        assert_eq!(v["restored_at"], 9);
        assert_eq!(serde_json::from_value::<Project>(v).unwrap(), restored);
    }

    /// H4a: the Hub moves and archives its marked canvases in one call. Each patch goes out as
    /// typed: only what it sets.
    #[test]
    fn project_update_many_round_trips_each_patch_as_typed() {
        let v = json!({"id": 4, "method": "project.update_many", "params": {"updates": [
            {"project_id": 1, "collection_id": 3},
            {"project_id": 2, "state": "archived"},
            {"project_id": 5, "collection_id": 1, "state": "active"},
        ]}});
        let r = parse(v.clone());
        let patch = |project_id, collection_id, state| ProjectPatch {
            project_id,
            collection_id,
            state,
        };
        assert_eq!(
            r.call,
            Call::ProjectUpdateMany {
                updates: vec![
                    patch(1, Some(3), None),
                    patch(2, None, Some(ItemState::Archived)),
                    patch(5, Some(INBOX), Some(ItemState::Active)),
                ],
            }
        );
        assert_eq!(serde_json::to_value(&r).unwrap(), v);
    }

    /// H8a: the Hub's New puts a new canvas in the viewed collection; without one (an old
    /// client, `ctrl-n`) the call keeps its old shape.
    #[test]
    fn project_add_takes_an_optional_collection() {
        for (v, collection_id) in [
            (
                json!({"id": 1, "method": "project.add", "params": {"path": "/p"}}),
                None,
            ),
            (
                json!({"id": 2, "method": "project.add",
                    "params": {"path": "/p", "collection_id": 3}}),
                Some(3),
            ),
        ] {
            let r = parse(v.clone());
            assert_eq!(
                r.call,
                Call::ProjectAdd {
                    path: "/p".into(),
                    collection_id
                }
            );
            assert_eq!(serde_json::to_value(&r).unwrap(), v, "goes out as typed");
        }
    }

    #[test]
    fn collection_calls_and_the_list_event_round_trip() {
        // What a human types into socat.
        let calls = [
            (
                json!({"method": "collection.list", "params": {}}),
                Call::CollectionList {},
            ),
            (
                json!({"method": "collection.add", "params": {"name": "Work"}}),
                Call::CollectionAdd {
                    name: "Work".into(),
                },
            ),
            (
                json!({"method": "collection.move", "params": {"collection_id": 2, "to": 1}}),
                Call::CollectionMove {
                    collection_id: 2,
                    to: 1,
                },
            ),
            (
                json!({"method": "collection.delete", "params": {"collection_id": 2}}),
                Call::CollectionDelete { collection_id: 2 },
            ),
            (
                json!({"method": "collection.restore",
                    "params": {"collection_id": 2, "project_ids": [3, 4]}}),
                Call::CollectionRestore {
                    collection_id: 2,
                    project_ids: vec![3, 4],
                },
            ),
            // `project_ids` may be left out (an empty collection comes back empty).
            (
                json!({"method": "collection.restore", "params": {"collection_id": 2}}),
                Call::CollectionRestore {
                    collection_id: 2,
                    project_ids: vec![],
                },
            ),
        ];
        for (i, (mut v, call)) in calls.into_iter().enumerate() {
            v["id"] = json!(i);
            let r = parse(v.clone());
            assert_eq!(r.call, call);
            assert_eq!(serde_json::to_value(&r).unwrap(), v, "goes out as typed");
        }
        let ev = Event::CollectionsUpdated {
            collections: vec![
                Collection {
                    id: INBOX,
                    name: "Inbox".into(),
                    position: 0,
                },
                Collection {
                    id: 7,
                    name: "Work".into(),
                    position: 1,
                },
            ],
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            v,
            json!({"event": "collections_updated", "collections": [
                {"id": 1, "name": "Inbox", "position": 0},
                {"id": 7, "name": "Work", "position": 1}]})
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        // The two refusals collections add to the error codes.
        assert_eq!(
            serde_json::to_value([ErrorCode::InboxLocked, ErrorCode::AlreadyExists]).unwrap(),
            json!(["inbox_locked", "already_exists"])
        );
    }

    #[test]
    fn folder_calls_the_record_and_the_event_round_trip() {
        let calls = [
            (
                json!({"id": 1, "method": "folder.get", "params": {"project_id": 2}}),
                Call::FolderGet {
                    project_id: 2,
                    driver: Driver::Claude,
                },
            ),
            (
                json!({"id": 1, "method": "folder.answer",
                    "params": {"project_id": 2, "claude": "no"}}),
                Call::FolderAnswer {
                    project_id: 2,
                    driver: Driver::Claude,
                    claude: FolderChoice::No,
                    seen: None,
                },
            ),
            (
                json!({"id": 1, "method": "folder.answer",
                    "params": {"project_id": 2, "driver": "antigravity", "claude": "yes"}}),
                Call::FolderAnswer {
                    project_id: 2,
                    driver: Driver::Antigravity,
                    claude: FolderChoice::Yes,
                    seen: None,
                },
            ),
            (
                json!({"id": 1, "method": "folder.list", "params": {}}),
                Call::FolderList {},
            ),
        ];
        for (v, call) in calls {
            let r = parse(v.clone());
            assert_eq!(r.call, call);
            assert_eq!(serde_json::to_value(&r).unwrap(), v);
        }
        let answer = json!({"id": 1, "method": "folder.answer",
            "params": {"project_id": 2, "claude": "yes", "seen": "ab"}});
        assert_eq!(serde_json::to_value(parse(answer.clone())).unwrap(), answer);
        let v = json!({"project_id": 2, "claude": "yes", "seen": "ab", "files": [".mcp.json"],
            "found": [{"kind": "server", "file": ".mcp.json", "name": "db", "text": "npx db"}],
            "problems": []});
        let record: FolderSettings = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(record.claude, Some(FolderChoice::Yes));
        assert_eq!(serde_json::to_value(&record).unwrap(), v);
        let newer = json!({"kind": "gadget", "file": "f", "name": "", "text": ""});
        let newer: FolderItem = serde_json::from_value(newer).unwrap();
        assert_eq!(newer.kind, FolderItemKind::Other);
        let ev = Event::FolderAnswered(FolderAnswered {
            project_id: 2,
            driver: Driver::Claude,
            claude: FolderChoice::No,
        });
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            v,
            json!({"event": "folder_answered", "project_id": 2, "claude": "no"})
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        assert_eq!(
            serde_json::to_value([ErrorCode::FolderQuestion, ErrorCode::Conflict]).unwrap(),
            json!(["folder_question", "conflict"])
        );
    }

    /// H7b: the always-allowed tools are listed, removed and put back by id; the list event
    /// carries every rule.
    #[test]
    fn allow_rule_calls_and_the_list_event_round_trip() {
        let calls = [
            (
                json!({"method": "allow_rule.list", "params": {}}),
                Call::AllowRuleList {},
            ),
            (
                json!({"method": "allow_rule.delete", "params": {"rule_id": 4}}),
                Call::AllowRuleDelete { rule_id: 4 },
            ),
            (
                json!({"method": "allow_rule.restore", "params": {"rule_id": 4}}),
                Call::AllowRuleRestore { rule_id: 4 },
            ),
        ];
        for (i, (mut v, call)) in calls.into_iter().enumerate() {
            v["id"] = json!(i);
            let r = parse(v.clone());
            assert_eq!(r.call, call);
            assert_eq!(serde_json::to_value(&r).unwrap(), v, "goes out as typed");
        }
        let ev = Event::AllowRulesUpdated {
            rules: vec![AllowRule {
                driver: crate::Driver::Claude,
                id: 4,
                project_id: 2,
                tool: "Bash".into(),
                kind: ToolKind::Command,
                created_at: 1_700,
            }],
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(
            v,
            json!({"event": "allow_rules_updated", "rules": [
                {"id": 4, "project_id": 2, "driver": "claude", "tool": "Bash",
                 "kind": "command", "created_at": 1_700}]})
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    /// H7d: `usage.cost` request defaults/round-trip, `TurnUsage` extraction/omission on
    /// `NodeContent`, and `CostReport` with and without tokens.
    #[test]
    fn usage_cost_and_turn_usage_round_trip() {
        let def = parse(json!({"id": 1, "method": "usage.cost", "params": {}}));
        assert_eq!(
            def.call,
            Call::UsageCost {
                days: 30,
                tz_offset_min: 0
            }
        );
        let req = Request {
            id: 2,
            call: Call::UsageCost {
                days: 14,
                tz_offset_min: -300,
            },
        };
        let v: Value = serde_json::from_str(&encode(&req)).unwrap();
        assert_eq!(
            v,
            json!({"id": 2, "method": "usage.cost", "params": {"days": 14, "tz_offset_min": -300}})
        );
        assert_eq!(parse(v), req);

        // TurnUsage parses CLI usage and skips all-zero / non-object payloads.
        assert_eq!(TurnUsage::from_cli_usage(&json!(null)), None);
        assert_eq!(
            TurnUsage::from_cli_usage(&json!({
                "input_tokens": 0,
                "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": 0,
                "output_tokens": 0
            })),
            None
        );
        let tu = TurnUsage::from_cli_usage(&json!({
            "input_tokens": 4,
            "cache_creation_input_tokens": 28_759,
            "cache_read_input_tokens": 52_299,
            "output_tokens": 198,
            "service_tier": "standard"
        }))
        .unwrap();
        assert_eq!(tu.total(), 81_260);
        // NodeContent omits `usage` when None and keeps it when Some.
        let bare = serde_json::to_value(NodeContent::default()).unwrap();
        assert!(bare.get("usage").is_none());
        let with = NodeContent {
            usage: Some(tu),
            ..Default::default()
        };
        assert_eq!(
            serde_json::from_value::<NodeContent>(serde_json::to_value(&with).unwrap()).unwrap(),
            with
        );

        let report = CostReport {
            total_usd: 12.5,
            turns_without_cost: 2,
            days: vec![CostDay {
                day: "2026-12-08".into(),
                usd: 12.5,
            }],
            tokens: Some(CostTokens {
                input_uncached: 1_000,
                input_cached: 9_000,
                output: 500,
                cache_saved_usd: Some(4.2),
            }),
            by_canvas: vec![CostCanvas {
                project_id: 1,
                name: "clerse".into(),
                chats: 2,
                branches: 3,
                usd: 12.5,
                tokens: Some(10_500),
            }],
            by_chat: vec![CostChat {
                root_node: 10,
                name: "Permission bridge".into(),
                project_id: 1,
                project_name: "clerse".into(),
                branches: 3,
                usd: 12.5,
                tokens: None,
            }],
            by_model: vec![CostModel {
                model: "claude-opus-5-5".into(),
                usd: 12.5,
                tokens: Some(10_500),
            }],
        };
        let rv = serde_json::to_value(&report).unwrap();
        assert!(rv["by_chat"][0].get("tokens").is_none());
        assert_eq!(serde_json::from_value::<CostReport>(rv).unwrap(), report);
    }

    #[test]
    fn chat_commands_call_event_and_record_round_trip() {
        let req = parse(json!({"id": 1, "method": "chat.commands", "params": {"node_id": 10}}));
        let own = Call::ChatCommands {
            node_id: 10,
            account_id: None,
        };
        assert_eq!(req.call, own);
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
        let params = json!({"node_id": 10, "account_id": 2});
        let req = parse(json!({"id": 1, "method": "chat.commands", "params": params}));
        let of_second = Call::ChatCommands {
            node_id: 10,
            account_id: Some(2),
        };
        assert_eq!(req.call, of_second);
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

        let bare = SlashCommand {
            name: "compact".into(),
            description: None,
            argument_hint: None,
            is_skill: false,
            terminal_only: false,
        };
        let bv = serde_json::to_value(&bare).unwrap();
        assert_eq!(bv, json!({"name": "compact"}));
        assert_eq!(serde_json::from_value::<SlashCommand>(bv).unwrap(), bare);

        let full = SlashCommand {
            name: "verify".into(),
            description: Some("Try your change and report if it works".into()),
            argument_hint: Some("[<target>]".into()),
            is_skill: true,
            terminal_only: false,
        };
        let term = SlashCommand {
            name: "doctor".into(),
            description: None,
            argument_hint: None,
            is_skill: false,
            terminal_only: true,
        };
        let ev = Event::ChatCommandsUpdated {
            node_id: 10,
            account_id: 2,
            commands: vec![bare, full, term],
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "chat_commands_updated");
        assert_eq!((&v["node_id"], &v["account_id"]), (&json!(10), &json!(2)));
        assert_eq!(v["commands"][1]["is_skill"], true);
        assert_eq!(v["commands"][2]["terminal_only"], true);
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    #[test]
    fn shell_calls_event_and_record_round_trip() {
        for (method, params, call) in [
            (
                "shell.list",
                json!({"node_id": 10}),
                Call::ShellList { node_id: 10 },
            ),
            ("shell.running", json!({}), Call::ShellRunning {}),
            (
                "shell.output",
                json!({"shell_id": 3, "from": 7}),
                Call::ShellOutput {
                    shell_id: 3,
                    from: 7,
                },
            ),
            (
                "shell.stop",
                json!({"shell_id": 3}),
                Call::ShellStop { shell_id: 3 },
            ),
            (
                "shell.tell",
                json!({"shell_id": 3}),
                Call::ShellTell { shell_id: 3 },
            ),
        ] {
            let req = parse(json!({"id": 1, "method": method, "params": params}));
            assert_eq!(req.call, call);
            assert_eq!(serde_json::to_value(&req).unwrap()["params"], params);
        }
        let running = Shell {
            id: 5,
            project_id: 1,
            chat_id: 10,
            parent_node_id: 11,
            tool_call_id: "toolu_1".into(),
            command: "npm run dev".into(),
            title: String::new(),
            status: ShellStatus::Running,
            exit_code: None,
            started_at: 1000,
            ended_at: None,
            waited: false,
            told: false,
        };
        let v = serde_json::to_value(&running).unwrap();
        assert_eq!(
            v,
            json!({"id": 5, "project_id": 1, "chat_id": 10, "parent_node_id": 11,
                   "tool_call_id": "toolu_1", "command": "npm run dev", "status": "running",
                   "started_at": 1000})
        );
        assert_eq!(serde_json::from_value::<Shell>(v).unwrap(), running);
        let ev = Event::ShellUpdated {
            shell: Shell {
                title: "Start the site".into(),
                status: ShellStatus::Failed,
                exit_code: Some(1),
                ended_at: Some(9000),
                waited: true,
                told: true,
                ..running
            },
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "shell_updated");
        assert_eq!(
            (&v["shell"]["status"], &v["shell"]["told"]),
            (&json!("failed"), &json!(true))
        );
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
        let status: ShellStatus = serde_json::from_value(json!("paused")).unwrap();
        assert_eq!(status, ShellStatus::Unknown);
    }

    /// What a client may offer never reads as more than was said.
    #[test]
    fn an_unknown_or_missing_allow_reads_as_no() {
        let read = |v: Value| serde_json::from_value::<Allow>(v).unwrap();
        for a in [Allow::No, Allow::Once, Allow::Always] {
            assert_eq!(read(serde_json::to_value(a).unwrap()), a);
        }
        assert_eq!(serde_json::to_value(Allow::No).unwrap(), "no");
        assert_eq!(read(json!("for_an_hour")), Allow::No);
        let missing: PermissionRequest = serde_json::from_value(json!({
            "request_id": "4:1", "project_id": 1, "node_id": 4, "tool_name": "Bash",
            "input": {}, "deadline_ms": 61_000
        }))
        .unwrap();
        assert_eq!(missing.allow, Allow::No);
        use Decision::{Allow as Yes, AllowAlways, Defer, Deny};
        let offers = |a: Allow| [Yes, AllowAlways, Deny, Defer].map(|d| a.takes(d));
        assert_eq!(offers(Allow::No), [false, false, true, true]);
        assert_eq!(offers(Allow::Once), [true, false, true, true]);
        assert_eq!(offers(Allow::Always), [true; 4]);
    }

    /// One value of a newer daemon must not cost a client the whole `node.list`.
    #[test]
    fn a_node_with_values_this_build_does_not_know_still_reads() {
        let n: Node = serde_json::from_value(json!({
            "id": 1, "project_id": 1, "parent_id": null, "role": "tool", "status": "paused",
            "content": {"text": "x", "attachments": [{"id": 1, "kind": "audio", "name": "a", "size": 1}]},
            "account_id": 1, "claude_session_id": null, "x": 0.0, "y": 0.0, "created_at": 1
        }))
        .unwrap();
        assert_eq!((n.role, n.status), (Role::Unknown, NodeStatus::Unknown));
        assert_eq!(n.content.attachments[0].kind, AttachmentKind::Unknown);
    }

    #[test]
    fn daemon_version_and_stop_round_trip() {
        let req = parse(json!({"id": 1, "method": "daemon.version", "params": {}}));
        assert_eq!(req.call, Call::DaemonVersion {});
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
        for (params, force) in [(json!({}), false), (json!({"force": true}), true)] {
            let req = parse(json!({"id": 2, "method": "daemon.stop", "params": params}));
            assert_eq!(req.call, Call::DaemonStop { force });
            assert_eq!(serde_json::to_value(&req).unwrap()["params"], params);
        }
        // A newer daemon may say more.
        let v = json!({"version": "0.3.0", "protocol": 3, "since": "later"});
        let v: DaemonVersion = serde_json::from_value(v).unwrap();
        assert_eq!((v.version.as_str(), v.protocol), ("0.3.0", 3));
        assert!(!v.work.any());
        // What runs stands beside the version.
        let v = json!({"version": "0.2.0", "protocol": 2,
            "turns": 1, "asides": 0, "descriptions": 0, "shells": 0, "agents": 2});
        let read: DaemonVersion = serde_json::from_value(v.clone()).unwrap();
        assert_eq!((read.work.turns, read.work.agents), (1, 2));
        assert!(read.work.any());
        assert_eq!(serde_json::to_value(&read).unwrap(), v);
        assert!(!read.replaced, "an older one does not say");
        let v = json!({"version": "0.2.0", "protocol": 2, "put_aside": "/data/canvas.db.old", "replaced": true,
            "turns": 0, "asides": 0, "descriptions": 0, "shells": 0, "agents": 0});
        let read: DaemonVersion = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(read.put_aside.as_deref(), Some("/data/canvas.db.old"));
        assert!(read.replaced);
        assert_eq!(serde_json::to_value(read).unwrap(), v);
    }

    #[test]
    fn agent_call_event_and_record_round_trip() {
        let req = parse(json!({"id": 1, "method": "agent.list", "params": {"node_id": 10}}));
        assert_eq!(req.call, Call::AgentList { node_id: 10 });
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);
        let req = parse(json!({"id": 2, "method": "agent.nodes", "params": {"agent_id": 3}}));
        assert_eq!(req.call, Call::AgentNodes { agent_id: 3 });
        assert_eq!(serde_json::from_str::<Request>(&encode(&req)).unwrap(), req);

        let running = Agent {
            id: 3,
            project_id: 1,
            chat_id: 10,
            parent_node_id: 11,
            parent_agent_id: None,
            tool_call_id: "toolu_1".into(),
            child_node_id: None,
            description: "Read files".into(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at: 1000,
            ended_at: None,
        };
        let rv = serde_json::to_value(&running).unwrap();
        assert_eq!(
            rv,
            json!({"id": 3, "project_id": 1, "chat_id": 10, "parent_node_id": 11,
                   "tool_call_id": "toolu_1", "description": "Read files", "status": "running",
                   "tool_call_count": 0, "started_at": 1000})
        );
        assert_eq!(serde_json::from_value::<Agent>(rv).unwrap(), running);
        let status = |s: &str| serde_json::from_value::<AgentStatus>(json!(s)).unwrap();
        assert_eq!(status("stopped"), AgentStatus::Stopped);
        assert_eq!(status("paused"), AgentStatus::Unknown);
        let stuck = Agent {
            stuck: Some("asked twice, no answer".into()),
            asks_folder: true,
            ..running.clone()
        };
        let v = serde_json::to_value(&stuck).unwrap();
        assert_eq!(v["stuck"], "asked twice, no answer");
        assert_eq!(serde_json::from_value::<Agent>(v).unwrap(), stuck);

        let ev = Event::AgentUpdated {
            agent: Agent {
                parent_agent_id: Some(2),
                child_node_id: Some(40),
                answer: Some("Two files, no notes".into()),
                agent_type: Some("general-purpose".into()),
                model: Some("claude-haiku-5-5".into()),
                account_id: Some(2),
                effort: Some("low".into()),
                status: AgentStatus::Done,
                tool_call_count: 2,
                recent_tools: vec!["Read a.txt".into(), "Glob *".into()],
                steps: vec![PlanTask {
                    id: "1".into(),
                    subject: "read files".into(),
                    description: String::new(),
                    active_form: None,
                    status: TaskStatus::Completed,
                }],
                ended_at: Some(9000),
                ..running
            },
        };
        let v: Value = serde_json::from_str(&encode(&ev)).unwrap();
        assert_eq!(v["event"], "agent_updated");
        assert_eq!(v["agent"]["child_node_id"], 40);
        assert_eq!(v["agent"]["parent_agent_id"], 2);
        assert_eq!(v["agent"]["answer"], "Two files, no notes");
        assert_eq!(v["agent"]["status"], "done");
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), ev);
    }

    #[test]
    fn chat_describe_request_and_response_round_trip() {
        let req = parse(json!({
            "id": 42,
            "method": "chat.describe",
            "params": {"node_id": 7}
        }));
        assert_eq!(
            req,
            Request {
                id: 42,
                call: Call::ChatDescribe { node_id: 7 },
            }
        );
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"id": 42, "method": "chat.describe", "params": {"node_id": 7}})
        );

        let out = ChatDescribed {
            description: "Debugging the Unix socket reconnect loop.".into(),
        };
        let v = serde_json::to_value(&out).unwrap();
        assert_eq!(
            v,
            json!({"description": "Debugging the Unix socket reconnect loop."})
        );
        assert_eq!(serde_json::from_value::<ChatDescribed>(v).unwrap(), out);
    }
}
