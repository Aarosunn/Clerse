//! Synthetic long-stream tape: a tree of finished threads plus one long streaming turn on the
//! main chain. Built from the protocol types, deterministic (seeded PRNG), no I/O.

use crate::{Dir, Entry, Tape};
use clerse_protocol::{
    Call, Event, Node, NodeContent, NodeId, NodeStatus, Outcome, Project, Request, Response, Role,
    ToolCall, ToolKind, TurnStarted,
};
use serde::Serialize;
use serde_json::{Value, json};

const T0_MS: i64 = 1_795_797_000_000;
const PATH: &str = "/home/user/code/demo";
const MODEL: &str = "claude-haiku-5-5";

const SENTENCES: &[&str] = &[
    "The daemon holds a pending permission request in memory and denies it automatically once `deadline_ms` passes.",
    "If the client disconnects while a prompt is open, the request stays pending so another client can answer it.",
    "After a daemon restart every node still marked `streaming` is flipped to `error`, because the child process is gone.",
    "Our SQLite database is the source of truth; the JSONL transcripts that `claude` writes are only a resume cache.",
    "Each branch resumes from the `claude_session_id` of its parent assistant node, so siblings never share state.",
    "Forking a conversation is cheap: it inserts one draft user node and leaves the existing rows untouched.",
    "The socket lives under `$XDG_RUNTIME_DIR`, which keeps it private to the current user without extra checks.",
    "A stale socket file left by a crashed daemon is detected by trying to connect before unlinking it.",
    "Events are written to every subscribed connection in the order the driver produced them.",
    "A slow client must not block the driver, so each subscriber gets a bounded queue and is dropped when it overflows.",
    "The stream-json parser ignores message types it does not recognise instead of failing the turn.",
    "Tool results are truncated before they are stored, which keeps `node.list` small enough to send in one line.",
    "Only one turn runs per chat, so a second `turn.send` into it gets a `busy` error rather than a queue slot.",
    "Cancelling a turn kills the whole process group, otherwise a hung `bash` tool would hold the slot forever.",
    "Timestamps are unix milliseconds in UTC and ids are SQLite integers, so ordering by id is ordering by creation.",
    "The tree layout is computed by the client from `preorder`, which sorts siblings by id.",
    "Writing the node row and its parent link happens in a single transaction, so a crash never leaves an orphan.",
    "WAL mode lets the UI read `node.list` while the driver is appending the next assistant update.",
    "A permission prompt for `Edit` shows the `file_path` and a diff of `old_string` against `new_string`.",
    "Choosing allow-always only lasts until the daemon restarts, which is deliberate: trust should not silently persist.",
    "The environment passed to `claude` is scrubbed of API keys so the user's own login is always the one in use.",
    "We never read credential files; the official binary handles authentication and we only see its output.",
    "A tape recorded from a real session replays the exact line sequence, which makes UI regressions easy to reproduce.",
    "When a turn ends, the final `node_updated` carries the full text, so a client that missed deltas still converges.",
    "Deltas are appended to the node text in memory and flushed to SQLite only at the end of the turn.",
    "If `claude` exits without a result message, the daemon records the stderr tail in `content.error`.",
    "Resuming a session that the CLI has already garbage-collected fails fast, and the node is marked as an error.",
    "A branch from an old node starts a fresh `--resume` from that node's session, not from the latest one.",
    "The permission bridge is an MCP tool that the CLI calls, and the daemon answers it only after a human decision.",
    "Request ids are chosen by the client and echoed back, so responses can interleave with events safely.",
    "Unknown methods produce a `bad_request` error with the method name in the message.",
    "The client keeps a map from node id to node and re-sorts with `preorder` after every `node_created`.",
    "Long turns produce hundreds of small deltas, so the UI should coalesce them per frame rather than per message.",
    "Shaping text once per delta is quadratic for a long message, which is the first thing to measure.",
    "Markdown inside a node is rendered lazily; collapsed nodes only show the first line and the tool badges.",
    "A thread is the path from a root to a leaf, and the canvas draws each thread as one lane.",
    "Migrations are numbered SQL files applied in order, and the schema version lives in `PRAGMA user_version`.",
    "Cost is recorded per assistant node, so the total for a thread is a sum over its ancestors.",
    "The fake CLI replays a fixture with configurable delays, which keeps development independent of quota.",
    "Backpressure on the socket is handled by the kernel buffer; we only watch for write errors and drop the subscriber.",
    "Project paths are stored as given but compared after canonicalisation, so a symlink does not create a duplicate project.",
];

const PROMPTS: &[&str] = &[
    "How should the daemon treat permission requests when a client goes away?",
    "What happens to a streaming node if the daemon restarts?",
    "Explain how branching reuses the Claude session of the parent node.",
    "Why is SQLite the source of truth instead of the transcripts?",
    "Walk me through the socket lifecycle on startup.",
    "Can we keep long tool output out of `node.list`?",
    "How do we measure the cost of a thread?",
    "What breaks if two clients subscribe to the same project?",
];

/// xorshift64*: small, fixed, seeded; enough for picking sentences.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn sentence(&mut self) -> &'static str {
        SENTENCES[self.below(SENTENCES.len())]
    }
    fn prompt(&mut self) -> &'static str {
        PROMPTS[self.below(PROMPTS.len())]
    }
    fn paragraph(&mut self) -> String {
        let n = 2 + self.below(3);
        (0..n)
            .map(|_| self.sentence())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

struct Builder {
    entries: Vec<Entry>,
    t: u64,
    next_req: u64,
}

impl Builder {
    fn push<T: Serialize>(&mut self, dir: Dir, msg: &T) {
        let msg = serde_json::to_value(msg).expect("protocol types serialize");
        self.entries.push(Entry {
            t: self.t,
            dir,
            msg,
        });
    }

    /// Request then its response 2 ms later; returns the request id.
    fn call(&mut self, call: Call, result: Value) {
        self.next_req += 1;
        let id = self.next_req;
        self.push(Dir::ClientToDaemon, &Request { id, call });
        self.t += 2;
        let res = Response {
            id,
            outcome: Outcome::Result(result),
        };
        self.push(Dir::DaemonToClient, &res);
    }

    fn event(&mut self, ev: Event) {
        self.push(Dir::DaemonToClient, &ev);
    }
}

fn node(id: NodeId, parent: Option<NodeId>, role: Role, text: &str, tools: Vec<ToolCall>) -> Node {
    let assistant = role == Role::Assistant;
    Node {
        id,
        project_id: 1,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.to_owned(),
            tools,
            cost_usd: assistant.then_some((40 + id) as f64 / 10_000.0),
            model: assistant.then(|| MODEL.to_owned()),
            error: None,
            finished_at: None,
            ..Default::default()
        },
        account_id: 1,
        claude_session_id: assistant.then(|| format!("synth-session-{id}")),
        x: 0.0,
        y: 0.0,
        created_at: T0_MS + id * 1000,
    }
}

fn edit_tool(id: NodeId) -> ToolCall {
    ToolCall {
        id: format!("toolu_synth_{id:04}"),
        name: "Edit".into(),
        kind: ToolKind::Edit,
        input: json!({
            "file_path": "/home/user/code/demo/src/permissions.rs",
            "old_string": "const TIMEOUT_SECS: u64 = 30;",
            "new_string": "const TIMEOUT_SECS: u64 = 60;",
        }),
        result: Some("The file /home/user/code/demo/src/permissions.rs has been updated.".into()),
        is_error: false,
        ..Default::default()
    }
}

fn bash_tool(id: NodeId) -> ToolCall {
    ToolCall {
        id: format!("toolu_synth_{id:04}"),
        name: "Bash".into(),
        kind: ToolKind::Command,
        input: json!({"command": "cargo test -p clerse-daemon permissions"}),
        result: Some("running 6 tests\ntest result: ok. 6 passed; 0 failed".into()),
        is_error: false,
        ..Default::default()
    }
}

/// Nodes of `T` finished threads, in id order. Main chain: 4 turns (ids 1..=8); each of the
/// `T-1` branches forks from a main-chain assistant node (round robin) and has 1-2 turns.
fn tree(rng: &mut Rng, threads: usize) -> Vec<Node> {
    let mut nodes = vec![];
    let mut parent = None;
    for turn in 0..4 {
        let u = nodes.len() as NodeId + 1;
        nodes.push(node(u, parent, Role::User, rng.prompt(), vec![]));
        let a = u + 1;
        let tools = match turn {
            1 => vec![bash_tool(a)],
            2 => vec![edit_tool(a)],
            _ => vec![],
        };
        nodes.push(node(a, Some(u), Role::Assistant, &rng.paragraph(), tools));
        parent = Some(a);
    }
    for b in 0..threads.saturating_sub(1) {
        let mut parent = Some(2 + 2 * (b % 4) as NodeId);
        for turn in 0..1 + rng.below(2) {
            let u = nodes.len() as NodeId + 1;
            nodes.push(node(u, parent, Role::User, rng.prompt(), vec![]));
            let a = u + 1;
            let tools = match (b + turn) % 3 {
                0 => vec![edit_tool(a)],
                1 => vec![bash_tool(a)],
                _ => vec![],
            };
            nodes.push(node(a, Some(u), Role::Assistant, &rng.paragraph(), tools));
            parent = Some(a);
        }
    }
    nodes
}

/// Words of the streamed text, each with its separator: a space, or a paragraph break after
/// a sentence now and then.
fn stream_words(rng: &mut Rng, words: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut sep = String::new();
    while out.len() < words {
        for w in rng.sentence().split(' ') {
            out.push(format!("{sep}{w}"));
            sep = " ".into();
        }
        sep = match rng.below(4) {
            0 => "\n\n".into(),
            1 => "\n- ".into(),
            _ => " ".into(),
        };
    }
    out
}

fn deltas(rng: &mut Rng, n: usize) -> Vec<String> {
    let mut words = stream_words(rng, n * 12).into_iter();
    let mut first = true;
    (0..n)
        .map(|_| {
            let take = 3 + rng.below(10);
            let mut s: String = words.by_ref().take(take).collect();
            if first {
                s = s.trim_start().to_owned();
                first = false;
            }
            s
        })
        .collect()
}

/// A plausible session: project.add, events.subscribe, node.list, then one `turn.send` on the
/// last main-chain assistant node that streams `n_deltas` deltas `gap_ms` apart.
pub fn synth(n_deltas: usize, threads: usize, gap_ms: u64) -> Tape {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let nodes = tree(&mut rng, threads.max(1));
    let parent_id: NodeId = 8;
    let (user_id, asst_id) = (nodes.len() as NodeId + 1, nodes.len() as NodeId + 2);
    let prompt = "Walk me through what happens to a pending permission when the daemon restarts.";

    let mut b = Builder {
        entries: vec![],
        t: 0,
        next_req: 0,
    };
    let project = Project {
        id: 1,
        path: PATH.into(),
        name: "demo".into(),
        created_at: T0_MS,
        ..Default::default()
    };
    b.call(
        Call::ProjectAdd {
            path: PATH.into(),
            collection_id: None,
        },
        serde_json::to_value(&project).unwrap(),
    );
    b.t += 1;
    b.call(Call::EventsSubscribe { project_id: 1 }, json!([]));
    b.t += 1;
    b.call(
        Call::NodeList { project_id: 1 },
        serde_json::to_value(&nodes).unwrap(),
    );
    b.t += 2;

    let created = T0_MS + 100_000;
    let mut user = node(user_id, Some(parent_id), Role::User, prompt, vec![]);
    user.created_at = created;
    let mut asst = node(asst_id, Some(user_id), Role::Assistant, "", vec![]);
    asst.status = NodeStatus::Streaming;
    asst.created_at = created + 5;
    asst.content = NodeContent::default();
    asst.claude_session_id = None;
    let started = TurnStarted {
        user_node: user.clone(),
        assistant_node: asst.clone(),
    };
    b.call(
        Call::TurnSend {
            node_id: parent_id,
            prompt: prompt.into(),
            options: Default::default(),
            attachments: vec![],
        },
        serde_json::to_value(&started).unwrap(),
    );
    b.t += 5;
    b.event(Event::NodeCreated { node: user });
    b.event(Event::NodeCreated { node: asst.clone() });

    let parts = deltas(&mut rng, n_deltas);
    let tool = bash_tool(asst_id);
    let tool_id = format!("toolu_synth_{:04}_live", asst_id);
    let mut tool = ToolCall {
        id: tool_id.clone(),
        ..tool
    };
    for (i, text) in parts.iter().enumerate() {
        b.t += gap_ms;
        if i == n_deltas / 2 {
            tool.text_offset = Some(parts[..i].iter().map(String::len).sum::<usize>() as u32);
            b.event(Event::ToolUse {
                node_id: asst_id,
                id: tool_id.clone(),
                name: tool.name.clone(),
                kind: tool.kind,
                input: tool.input.clone(),
                started_at: None,
                text_offset: tool.text_offset,
            });
            b.t += gap_ms * 4;
            b.event(Event::ToolResult {
                node_id: asst_id,
                tool_use_id: tool_id.clone(),
                content: tool.result.clone().unwrap_or_default(),
                is_error: false,
                stopped: None,
                files: vec![],
                finished_at: None,
            });
            b.t += gap_ms;
        }
        b.event(Event::AssistantDelta {
            node_id: asst_id,
            text: text.clone(),
            offset: None,
        });
    }

    let full: String = parts.concat();
    let session = format!("synth-session-{asst_id}");
    let cost = 0.0123;
    b.t += gap_ms;
    b.event(Event::Result {
        node_id: asst_id,
        text: full.clone(),
        cost_usd: Some(cost),
        session_id: Some(session.clone()),
        usage: json!({
            "input_tokens": 4,
            "output_tokens": full.split_whitespace().count() * 13 / 10,
            "cache_read_input_tokens": 55010,
            "cache_creation_input_tokens": 3506,
        }),
        is_error: false,
        reason: None,
    });
    tool.id = tool_id;
    asst.status = NodeStatus::Done;
    asst.claude_session_id = Some(session);
    asst.content = NodeContent {
        text: full,
        tools: vec![tool],
        cost_usd: Some(cost),
        model: Some(MODEL.into()),
        error: None,
        finished_at: None,
        ..Default::default()
    };
    b.t += 3;
    b.event(Event::NodeUpdated { node: asst });
    Tape { entries: b.entries }
}
