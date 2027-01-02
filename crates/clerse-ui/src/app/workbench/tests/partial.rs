use super::*;
use crate::chat::live::answer_touches;
use crate::derive::{Scope, WORK, Work, assert_whole, derive_changed};
use clerse_model::test_support::shell;
use clerse_protocol::{
    Agent, AgentStatus, AllowRule, Aside, CanvasChats, ChatInbox, ChatMessage, ChatRemoteControl,
    ChatRepos, Compaction, EndReason, EventMsg, FolderAnswered, FolderChoice, MessageState, Node,
    NodeStatus, Pause, PermissionMode, PermissionOutcome, PlanTask, ProjectCopies, RemoteControl,
    ShellStatus, TaskStatus, ToolCall, ToolKind, Writer, WrittenBy,
};
use proptest::prelude::*;

pub(super) fn many(chats: i64) -> Model {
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

pub(super) fn work(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) -> Work {
    WORK.take();
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    draw(cx);
    WORK.take()
}

fn by_chat(chat: NodeId) -> WrittenBy {
    WrittenBy {
        writer: Writer::Chat,
        chat: Some(chat),
        reply: None,
    }
}

fn delta(node_id: i64, text: &str) -> Event {
    Event::AssistantDelta {
        node_id,
        text: text.into(),
        offset: None,
    }
}

#[gpui::test]
fn a_change_makes_the_rows_of_its_own_chat(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    for chats in [1, 12, 250] {
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(many(chats), w, cx));
        cx.run_until_parked();
        for _ in 0..3 {
            draw(cx);
        }
        let mut row = node(7, Some(6), Role::User);
        row.content.text = "a new row".into();
        let mode = Event::ChatModeUpdated {
            node_id: 1,
            mode: PermissionMode::Bypass,
            bypass_cli: None,
        };
        let changes = [
            (delta(6, "more words"), 6),
            (Event::NodeCreated { node: row }, 7),
            (mode, 7),
        ];
        for (ev, rows) in changes {
            let what = format!("{chats} chats, {ev:?}");
            let did = work(&wb, cx, ev);
            assert_eq!((did.derives, did.windows, did.rows), (1, 1, rows), "{what}");
        }
        draw(cx);
        assert_eq!(WORK.take().derives, 0, "nothing changed");
    }
}

#[gpui::test]
fn a_word_more_reads_its_own_reply(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    for turns in [2, 200] {
        let mut m = many(1);
        let last = turns * 2;
        let nodes: Vec<_> = (1..=last)
            .map(|id| {
                let role = [Role::Assistant, Role::User][(id % 2) as usize];
                let mut n = node(id, (id > 1).then_some(id - 1), role);
                n.content.text = "Some words of a message.\n".repeat(20);
                n
            })
            .collect();
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m.nodes[last as usize - 1].status = NodeStatus::Streaming;
        let said = m.nodes[last as usize - 1].content.text.len();
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.run_until_parked();
        for _ in 0..3 {
            draw(cx);
        }
        let fill = |tokens| Event::ContextFill {
            node_id: last,
            tokens,
        };
        let compaction = Event::Compaction {
            node_id: last,
            index: 0,
            compaction: Compaction {
                finished_at: Some(1),
                ..Default::default()
            },
        };
        let changes = [
            delta(last, "more"),
            fill(1000),
            delta(last, " words"),
            compaction,
            fill(500),
        ];
        for ev in changes {
            let what = format!("{turns} turns, {ev:?}");
            let did = work(&wb, cx, ev);
            assert_eq!((did.derives, did.windows), (1, 1), "{what}");
            assert!(did.read < said + 20, "{what}: {did:?}");
        }
    }
}

fn context_answered(l: &mut Live, node_id: NodeId, model: &str, max_tokens: u64, now: i64) {
    let call = Call::ContextUsage { node_id };
    let usage = json!({"node_id": node_id, "captured_at": now, "model": model,
        "total_tokens": 5000, "max_tokens": max_tokens});
    let next = l.model.on_response(&call, Ok(usage));
    assert!(next.is_empty());
    l.touch(answer_touches(&call).expect("of one chat"));
}

fn made(l: &mut Live, now: i64) -> usize {
    let scope = l.take_change().expect("something changed");
    WORK.take();
    let d = derive_changed(&l.model, &l.ui, now, &scope);
    let made = WORK.take().windows;
    assert_whole(&d, &l.model, &l.ui, now);
    made
}

#[test]
fn the_size_another_chat_was_told_is_seen() {
    let mut l = Live::new("/w");
    l.model = many(12);
    let content = &mut l.model.nodes[5].content;
    (content.model, content.context_tokens) = (Some("opus".into()), Some(1000));
    l.dirty = true;
    assert_eq!(made(&mut l, 0), 12);
    for (now, (chat, size), windows) in [
        (1, (1, 1_000_000), 12),
        (2, (2, 1_000_000), 1),
        (3, (1, 1_000_000), 1),
        (4, (3, 500_000), 12),
        (5, (3, 500_000), 1),
    ] {
        context_answered(&mut l, chat * 10 + 6, "opus", size, now);
        assert_eq!(made(&mut l, now), windows, "answer {now}");
    }
}

#[test]
fn the_result_of_a_call_is_seen_in_the_chat_its_view_is_linked_to() {
    let mut l = Live::new("/w");
    l.model = many(12);
    let call = |id: &str| Event::ToolUse {
        node_id: 6,
        id: id.into(),
        name: "Bash".into(),
        kind: ToolKind::Command,
        input: json!({"command": "cargo test"}),
        started_at: Some(0),
        text_offset: None,
    };
    let result = |id: &str, content: &str| Event::ToolResult {
        node_id: 6,
        tool_use_id: id.into(),
        content: content.into(),
        has_more: false,
        is_error: false,
        stopped: None,
        finished_at: Some(0),
        files: vec![],
    };
    l.model.apply(call("t1"));
    l.model.apply(call("t2"));
    l.model.apply(linked_view(1, (6, "t1"), 11));
    l.dirty = true;
    assert_eq!(made(&mut l, 0), 12);
    let mut whole = l.model.nodes[5].clone();
    whole.content.tools[0].result = Some("cut".into());
    for (ev, windows) in [
        (delta(6, "a word"), 1),
        (result("t2", "of no View"), 1),
        (result("t1", "3 passed in 0.1s"), 2),
        (Event::NodeUpdated { node: whole }, 2),
    ] {
        let what = format!("{ev:?}");
        l.on_incoming_at(Incoming::msg(ServerMsg::event(ev)), 0);
        assert_eq!(made(&mut l, 0), windows, "{what}");
    }
}

fn linked_view(id: i64, (node_id, tool): (NodeId, &str), chat: NodeId) -> Event {
    let view = json!({"event": "view_updated", "view": {
        "id": id, "project_id": 1, "node_id": node_id, "state": "open", "linked_id": chat,
        "item": {"kind": "output", "title": "o", "node_id": node_id, "tool_use_id": tool},
        "created_at": 0, "updated_at": 0}});
    serde_json::from_value(view).unwrap()
}

const CHATS: i64 = 4;
const AGENT: i64 = 10;
const INNER: i64 = 900;
const KINDS: usize = 41;
const HEIR: i64 = 9_999;

fn chats() -> Live {
    let mut nodes = vec![];
    for c in 0..CHATS {
        let at = |i: i64| c * 100 + i;
        let mut add = |i: i64, up: i64, role, f: &dyn Fn(&mut Node)| {
            let mut n = node(at(i), (up > 0).then_some(at(up)), role);
            n.content.text = format!("Words of {i}\n\n- one\n- two\n");
            n.account_id = 1 + c % 2;
            n.created_at = i * 1000;
            f(&mut n);
            nodes.push(n);
        };
        add(1, 0, Role::User, &|n| {
            n.content.off_canvas = c == 2;
            if c == 3 {
                n.content.detached_from = Some(5);
                n.content.branch_head = true;
            }
        });
        add(2, 1, Role::Assistant, &|_| {});
        add(3, 2, Role::User, &|_| {});
        add(4, 3, Role::Assistant, &|n| {
            if c < 2 {
                n.status = NodeStatus::Streaming;
            }
            if c == 0 {
                n.content.tools.push(ToolCall {
                    id: "t0".into(),
                    ..Default::default()
                });
            }
        });
        add(5, 2, Role::User, &|n| n.content.branch_head = true);
        add(6, 5, Role::Assistant, &|n| {
            if c == 0 {
                n.content.model = Some("claude-opus-4".into());
                n.content.context_tokens = Some(1000);
            }
        });
        add(7, 2, Role::User, &|n| {
            n.content.branch_head = true;
            n.content.branch_of = Some(at(3));
            n.content.docked = true;
        });
        add(8, 7, Role::Assistant, &|_| {});
        add(9, 2, Role::User, &|n| {
            n.content.resend_of = Some(at(3));
            n.content.replaced = true;
        });
    }
    let mut l = Live::new("/w");
    l.model = live_model();
    let m = &mut l.model;
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.agent_chat_open(AGENT);
    m.apply(linked_view(1, (4, "t0"), 101));
    m.hear_running(0);
    l
}

fn event(l: &Live, kind: usize, (c, i, k): (i64, i64, i64), now: i64, new: i64) -> Event {
    let (id, node_id) = (c * 100 + i, c * 100 + i);
    let reply = [4, 104, INNER, id][k as usize % 4];
    let words = ["and ", "more\n\n", "- text\n", "```\n"][k as usize % 4].to_string();
    let call = format!("t{}", k % 3);
    let known = || {
        let there = l.model.nodes.iter().find(|n| n.id == id).cloned();
        there.unwrap_or_else(|| (chats().model.nodes.into_iter().find(|n| n.id == id)).unwrap())
    };
    let asks = |agent: bool| PermissionRequest {
        node_id: if agent { INNER } else { reply },
        agent_id: agent.then_some(AGENT),
        tool_use_id: Some(call.clone()),
        deadline_ms: Some(now + 90_500),
        counts_from: None,
        ..permission(&format!("r{}", k % 3), 1)
    };
    let waits = |id| ChatMessage {
        id,
        node_id: c * 100 + 1,
        by: by_chat((c + id) % CHATS * 100 + 1),
        state: MessageState::Waiting,
        text: format!("Part {i}"),
        attachments: vec![],
        goes_along: false,
        created_at: now,
        sent_as: None,
        schedule_id: None,
    };
    let from_json = |v: serde_json::Value| serde_json::from_value::<Event>(v).unwrap();
    match kind {
        0 => {
            let mut n = match k {
                0 => node(new, None, Role::User),
                1 => heads_branch(node(new, Some(id), Role::User)),
                2 | 3 => node(new, Some(id), Role::User),
                4 => node(INNER, None, Role::Assistant),
                _ => node(new, Some(id), Role::Assistant),
            };
            n.content.agent_id = (k == 4).then_some(AGENT);
            n.content.text = words;
            n.content.written_by = (k == 3).then(|| by_chat((c + 1) % CHATS * 100 + 1));
            n.account_id = 1 + k % 3;
            n.created_at = now - k * 700;
            if n.role == Role::Assistant && k < 7 {
                n.status = NodeStatus::Streaming;
            }
            Event::NodeCreated { node: n }
        }
        1 => {
            let mut n = known();
            let c = &mut n.content;
            match k {
                0 => n.status = NodeStatus::Done,
                1 => {
                    n.status = NodeStatus::Error;
                    c.end = Some(EndReason::Cancelled);
                }
                2 => n.account_id = 3 - n.account_id.min(2),
                3 => c.model = Some(format!("claude-opus-{i}")),
                4 => c.title = Some(format!("Title {i}")),
                5 => c.off_canvas = !c.off_canvas && n.parent_id.is_none(),
                6 => c.docked = !c.docked && c.branch_of.is_some(),
                7 if i == 3 || i == 9 => c.replaced = !c.replaced,
                7 => c.hidden = !c.hidden,
                8 => c.display_text = Some("said otherwise".into()),
                _ => c.description = Some(format!("About {i}")),
            }
            Event::NodeUpdated { node: n }
        }
        2 => Event::NodeDeleted { node_id },
        3 => delta(reply, &words),
        4 => Event::ThinkingDelta {
            node_id: reply,
            index: (k % 2) as u32,
            text: words,
            offset: None,
            started_at: Some(now),
        },
        5 => Event::ToolUse {
            node_id: reply,
            id: call,
            name: ["Bash", "Read", "Agent"][k as usize % 3].into(),
            kind: [ToolKind::Command, ToolKind::Read, ToolKind::Agent][k as usize % 3],
            input: json!({"command": "cargo test", "file_path": "/w/a.rs"}),
            started_at: Some(now - 500 * k),
            text_offset: None,
        },
        6 => Event::ToolResult {
            node_id: reply,
            tool_use_id: call,
            content: "3 passed in 0.1s".into(),
            has_more: false,
            is_error: k > 5,
            stopped: None,
            finished_at: Some(now),
            files: vec![],
        },
        7 => Event::ToolOutput {
            node_id: reply,
            id: call,
            text: words,
        },
        8 => Event::ControlRequest(asks(k > 6)),
        9 => Event::PermissionResolved {
            request_id: format!("r{}", k % 3),
            node_id: None,
            agent_id: None,
            allowed: k > 4,
            reason: String::new(),
            tool_use_id: Some(call),
            outcome: Some(PermissionOutcome::Allowed),
            resolved_at: Some(now),
            message: None,
        },
        10 => Event::Result {
            node_id: reply,
            text: words,
            cost_usd: Some(0.1),
            usage: json!({"input_tokens": 1000 * k}),
            is_error: k > 6,
            reason: None,
        },
        11 => Event::AsideDelta {
            aside_id: 1,
            text: words,
            offset: None,
        },
        12 => Event::AsideUpdated {
            aside: Aside {
                id: 1,
                project_id: 1,
                node_id: Some(id),
                question: words,
                account_id: 1,
                status: NodeStatus::Streaming,
                content: Default::default(),
                created_at: now,
                branch_node_id: None,
                view_id: None,
            },
        },
        13 => Event::ProjectUpdated {
            project: Project {
                name: words,
                ..l.model.projects[0].clone()
            },
        },
        14 => Event::CollectionsUpdated {
            collections: vec![],
        },
        15 => Event::ProjectActivity {
            project_id: 1,
            running_since: (k > 4).then_some(now),
        },
        16 => Event::AllowRulesUpdated {
            rules: Vec::<AllowRule>::new(),
        },
        17 => Event::FolderAnswered(FolderAnswered {
            project_id: 1,
            path: None,
            driver: clerse_protocol::Driver::Claude,
            answer: FolderChoice::No,
        }),
        18 => {
            let mut accounts = fixtures::accounts();
            accounts[k as usize % 2].name = format!("Account {k}");
            Event::AccountsUpdated { accounts }
        }
        19 => from_json(json!({"event": "usage_updated", "usage":
            {"account_id": 1, "windows": [], "received_at": now}})),
        20 => Event::AsideDeleted { aside_id: 1 },
        21 => Event::ContextUsage {
            node_id,
            total_tokens: 10,
            max_tokens: 100,
        },
        22 => Event::PlanUpdated {
            node_id: reply,
            tasks: vec![PlanTask {
                id: "1".into(),
                subject: words,
                description: String::new(),
                active_form: None,
                status: [TaskStatus::Pending, TaskStatus::Completed][k as usize % 2],
            }],
        },
        23 if k % 2 == 0 => linked_view(1 + k % 3, (reply, &call), (c + 1) % CHATS * 100 + 1),
        23 => from_json(json!({"event": "view_updated", "view": {
            "id": 1 + k % 3, "project_id": 1, "node_id": id, "state": "open",
            "linked_id": (k > 4).then_some(id),
            "item": {"kind": "note", "title": "n", "text": words},
            "created_at": 0, "updated_at": 0}})),
        24 => Event::ViewDeleted { view_id: 1 + k % 3 },
        25 => Event::ChatCommandsUpdated {
            node_id: c * 100 + 1,
            account_id: 1,
            commands: vec![],
        },
        26 => Event::ChatModeUpdated {
            node_id: c * 100 + [1, 5][k as usize % 2],
            mode: [PermissionMode::Bypass, PermissionMode::Auto][k as usize / 2 % 2],
            bypass_cli: None,
        },
        27 => Event::ChatCleared {
            node_id: c * 100 + [1, 5][k as usize % 2],
            session_epoch: 1,
        },
        28 => {
            let mut a = side::agent(AGENT + c % 2, c % 2 * 100 + 4, &words);
            a.chat_id = c % 2 * 100 + 1;
            a.tool_call_id = call;
            a.asks_folder = k == 9;
            (a.account_id, a.quiet_since) = (Some(k), (k % 2 == 1).then_some(now));
            a.started_at = now - k * 20_000;
            if k > 6 {
                (a.status, a.ended_at) = (AgentStatus::Done, Some(now));
            }
            Event::AgentUpdated { agent: a }
        }
        29 => {
            let mut s = shell(
                1 + 2 * c + k % 2,
                [ShellStatus::Running, ShellStatus::Done][k as usize / 5],
            );
            let from = if k == 3 { INNER } else { id };
            (s.chat_id, s.parent_node_id, s.tool_call_id) = (c * 100 + 1, from, call);
            s.quiet_since = (k % 2 == 1).then_some(now);
            Event::ShellUpdated { shell: s }
        }
        30 => Event::ContextFill {
            node_id: reply,
            tokens: 1000 * (1 + k as u64),
        },
        31 => Event::Compaction {
            node_id: reply,
            index: k as u32 % 2,
            compaction: Compaction {
                started_at: now,
                finished_at: (k > 3).then_some(now),
                failed: k == 9,
                before_tokens: Some(9000),
                after_tokens: (k > 5).then_some(2000),
                ..Default::default()
            },
        },
        38 => Event::CopiesUpdated(ProjectCopies {
            project_id: 1,
            read_at: now,
            copies: vec![],
        }),
        37 => Event::SchedulesUpdated { schedules: vec![] },
        36 => Event::ChatWiped {
            wipe_id: 1,
            project_id: 1,
            node_id: c * 100 + 1,
            heir_id: HEIR,
            undone: k % 2 == 0,
            chats: vec![HEIR],
            canvases: vec![1],
        },
        39 => Event::ChatRemoteControlUpdated {
            chat: ChatRemoteControl {
                node_id: c * 100 + 1,
                remote_control: match k % 2 {
                    0 => RemoteControl::Off,
                    _ => RemoteControl::Connecting,
                },
            },
        },
        35 => Event::ChatReposUpdated {
            chat: ChatRepos {
                chat_id: c * 100 + 1,
                repos: vec![],
            },
        },
        34 => Event::ChatInboxUpdated {
            inbox: ChatInbox {
                node_id: c * 100 + 1,
                project_id: 1,
                receives: k % 2 == 0,
                paused: (k > 6).then_some(Pause::Row),
                error: None,
                asks_about: None,
                in_row: k as u32,
                waiting: (0..k % 4).map(waits).collect(),
            },
        },
        33 => Event::CanvasChatsUpdated {
            canvas: CanvasChats {
                project_id: 1,
                chats: vec![],
            },
        },
        32 => Event::SavedPromptsUpdated {
            project_id: 1,
            node_id: c * 100 + 1,
            prompts: vec![],
        },
        _ => Event::Error {
            node_id: (k > 2).then_some(reply),
            message: words,
            reason: (k > 6).then_some(EndReason::Cancelled),
        },
    }
}

#[test]
fn the_random_events_are_of_every_kind() {
    let l = chats();
    let all = (0..KINDS).map(|kind| std::mem::discriminant(&event(&l, kind, (0, 1, 0), 0, 1000)));
    assert_eq!(all.collect::<std::collections::HashSet<_>>().len(), KINDS);
}

#[test]
fn what_an_agent_does_touches_its_chat() {
    let mut l = chats();
    let m = &mut l.model;
    m.apply(Event::AgentUpdated {
        agent: Agent {
            reply_node_id: Some(INNER),
            ..side::agent(AGENT, 4, "Reader")
        },
    });
    let asks = PermissionRequest {
        node_id: INNER,
        agent_id: Some(AGENT),
        ..permission("r", 1)
    };
    let asked = Event::ControlRequest(asks);
    let touches = Some(vec![1, 4, INNER]);
    assert_eq!(m.touches(&asked.clone().into()), touches);
    m.apply(asked);
    let answered = Event::PermissionResolved {
        request_id: "r".into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: String::new(),
        tool_use_id: None,
        outcome: None,
        resolved_at: None,
        message: None,
    };
    assert_eq!(m.touches(&answered.into()), touches);
    let word = |from_agent| EventMsg {
        from_agent: Some(from_agent),
        event: delta(INNER, "word"),
        n: None,
    };
    assert_eq!(m.touches(&word(AGENT)), Some(vec![1, 4]), "it is heard");
    assert_eq!(
        m.touches(&word(AGENT + 1)),
        Some(vec![]),
        "of no known chat"
    );
    let shell = clerse_protocol::Shell {
        parent_node_id: INNER,
        ..shell(1, ShellStatus::Done)
    };
    let started = as_the_daemon_sends(Event::ShellUpdated { shell });
    assert_eq!(m.touches(&started), Some(vec![1, 4, 1]));
}

#[test]
fn the_model_another_chat_was_answered_by_is_seen() {
    let mut l = chats();
    let now = 1_000_000;
    derive_changed(&l.model, &l.ui, now, &Scope::All);
    let mut said = vec![];
    for model in ["claude-opus-1", "claude-opus-2"] {
        let reply = l.model.nodes.iter().find(|n| n.id == 304).cloned();
        let mut node = reply.expect("the newest reply of chat 101's account");
        node.content.model = Some(model.into());
        l.take_change();
        l.on_incoming_at(
            Incoming::msg(ServerMsg::event(Event::NodeUpdated { node })),
            now,
        );
        let scope = l.take_change().unwrap();
        assert_ne!(scope, Scope::All, "one chat changed");
        let d = derive_changed(&l.model, &l.ui, now, &scope);
        assert_whole(&d, &l.model, &l.ui, now);
        let win = d.scene.windows.into_iter().find(|w| w.id == 101).unwrap();
        let Body::Thread {
            composer: Composer::Full { model, .. },
            ..
        } = win.body
        else {
            panic!("a chat has its text box");
        };
        said.push(model);
    }
    assert_ne!(said[0], said[1]);
}

#[test]
fn a_chat_closed_and_opened_again_goes_and_comes_back() {
    let mut l = chats();
    let now = 1_000_000;
    derive_changed(&l.model, &l.ui, now, &Scope::All);
    for closed in [true, false] {
        let mut node = l.model.nodes.iter().find(|n| n.id == 101).cloned().unwrap();
        node.content.off_canvas = closed;
        l.take_change();
        l.on_incoming_at(
            Incoming::msg(ServerMsg::event(Event::NodeUpdated { node })),
            now,
        );
        let scope = l.take_change().unwrap();
        let d = derive_changed(&l.model, &l.ui, now, &scope);
        assert_whole(&d, &l.model, &l.ui, now);
        assert_eq!(d.scene.windows.iter().any(|w| w.id == 101), !closed);
    }
}

type Step = (usize, (i64, i64, i64), i64);

fn as_the_daemon_sends(event: Event) -> EventMsg {
    let v = serde_json::to_value(&event).unwrap();
    let about = [
        &v["node_id"],
        &v["node"]["id"],
        &v["shell"]["parent_node_id"],
    ];
    let about = about.into_iter().find_map(serde_json::Value::as_i64);
    let asks = matches!(event, Event::ControlRequest(_));
    let from_agent = (about == Some(INNER) && !asks).then_some(AGENT);
    EventMsg {
        from_agent,
        event,
        n: None,
    }
}

fn comes(l: &mut Live, ev: Event, now: i64) {
    let msg = as_the_daemon_sends(ev);
    let heard = |l: &Live| -> HashMap<NodeId, Option<i64>> {
        let nodes = l.model.nodes.iter();
        nodes.map(|n| (n.id, l.model.heard_at(n.id))).collect()
    };
    let (touches, before, what) = (l.model.touches(&msg), heard(l), format!("{msg:?}"));
    l.on_incoming_at(Incoming::msg(ServerMsg::event(msg)), now);
    let Some(touches) = touches else { return };
    for (id, at) in heard(l) {
        let same = before.get(&id).copied().flatten() == at;
        assert!(
            same || touches.contains(&id),
            "heard in {id}, touches {touches:?}: {what}"
        );
    }
}

fn play(steps: Vec<Step>) {
    let mut l = chats();
    let mut now = 1_000_000;
    l.take_change();
    let d = derive_changed(&l.model, &l.ui, now, &Scope::All);
    (l.win_of_node, l.daemon_window) = (d.win_of_node, d.daemon_window);
    for (new, (kind, what, later)) in (1000..).zip(steps) {
        now += later;
        let (c, i, k) = what;
        match kind {
            kind if kind < KINDS => {
                let ev = event(&l, kind, what, now, new);
                comes(&mut l, ev, now);
            }
            KINDS => {
                let ev = event(&l, 3, what, now, new);
                comes(&mut l, ev, now);
            }
            n if n == KINDS + 1 => {
                l.model.select(Some(c * 100 + i));
                l.model.mode =
                    [crate::state::Mode::Normal, crate::state::Mode::Insert][k as usize % 2];
                l.dirty = true;
            }
            n if n == KINDS + 2 => {
                l.ui.dock_pick.insert(c * 100 + 3, c * 100 + 7);
                l.ui.context_open = Some((c * 100 + 1) as WinId);
                l.dirty = true;
            }
            n if n == KINDS + 3 => {
                let model =
                    ["claude-opus-4".into(), format!("claude-opus-{i}")][k as usize % 2].clone();
                let size = [200_000, 1_000_000][k as usize / 2 % 2];
                context_answered(&mut l, c * 100 + i, &model, size, now);
            }
            _ => l.touch([]),
        }
        let Some(scope) = l.take_change() else {
            continue;
        };
        let d = derive_changed(&l.model, &l.ui, now, &scope);
        assert_whole(&d, &l.model, &l.ui, now);
        (l.win_of_node, l.daemon_window) = (d.win_of_node, d.daemon_window);
    }
}

#[test]
fn an_agent_is_heard_in_a_chat_whose_first_message_is_gone() {
    let deleted = (2, (1, 1, 0), 833);
    let new_chat = |later| (0, (0, 1, 0), later);
    let comes_back = (1, (1, 4, 2), 6_625);
    let of_the_agent = (28, (1, 1, 0), 0);
    let quiet = new_chat(323_643);
    play(vec![
        deleted,
        new_chat(285),
        new_chat(13_614),
        comes_back,
        quiet,
        of_the_agent,
    ]);
}

#[test]
fn an_agents_request_touches_the_replies_above_it() {
    let mut l = chats();
    let mut under = side::agent(AGENT + 1, INNER, "Under");
    under.parent_agent_id = Some(AGENT);
    for agent in [side::agent(AGENT, 4, "Outer"), under] {
        l.model.apply(Event::AgentUpdated { agent });
    }
    let asks = PermissionRequest {
        node_id: INNER + 1,
        agent_id: Some(AGENT + 1),
        ..permission("r", 1)
    };
    let touches = l.model.touches(&Event::ControlRequest(asks).into());
    assert_eq!(touches, Some(vec![1, INNER, 4, INNER + 1]));
}

proptest! {
    #[test]
    fn kept_windows_are_what_a_whole_derive_makes(
        steps in proptest::collection::vec(
            (0..KINDS + 7, (0..CHATS, 1..10i64, 0..10i64),
             prop_oneof![0..1500i64, 0..70_000i64, 0..400_000i64, 0..9_000_000i64]),
            1..40,
        ),
    ) {
        play(steps);
    }
}
