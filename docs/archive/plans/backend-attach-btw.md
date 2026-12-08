# Backend plan: attach, link viewer to chat, side question (btw), btw ticking the plan

Date: 2026-11-29 · Status: built on `v0.1` (run 6; see "Built" at the end) · Scope: `clerse-protocol`, `clerse-daemon` (UI only where it sets the contract).
Unblocks port-map-2 rows 10d, 11, 12 and the "btw ticking plan" item in its §6.

Everything here is hands-on work under CLAUDE.md (protocol, claude driver, permission posture): protocol type → test →
`docs/PROTOCOL.md` → owner review, one small commit each.

## 0. Ground truth

**Read in the code**
- `turn.send {node_id, prompt}` is the only way text reaches Claude. The driver writes one stdin line,
  `{"type":"user","message":{"role":"user","content":<string>}}` (`claude.rs` `Turn::run`, line 557).
- One `claude` process per turn; `App.busy` (one `AtomicBool`) rejects a second `turn.send` with `busy` (ADR 0001 #5).
- Every spawn uses `--permission-prompt-tool stdio --permission-mode manual` and, when resuming,
  `--resume <sid> --fork-session` (`claude.rs` `command`).
- `NodeContent` is stored whole in `nodes.content_json`; optional fields use `serde(default)`, so new optional
  fields need no SQL migration. There is one migration (`0001_init.sql`), applied by `PRAGMA user_version`.
- `App::emit` writes every event into the `events` table before fan-out.
- The plan card is derived in the UI from the chat's newest `TodoWrite` tool call (`clerse-ui/src/derive.rs` ~506, `plan_steps`).
- UI-only state already lives in `settings.set` scope `project:<id>` (ADR 0004 D6, `ui.fork_heads`).

**Checked on the installed CLI (2.1.332), without running a prompt**
- `claude --help` lists: `--tools`, `--disallowedTools`, `--permission-prompts <host|none>` ("none: anything that would
  prompt is denied automatically"), `--no-session-persistence` (print only), `--fork-session`, `--max-budget-usd`,
  `--strict-mcp-config`, `--replay-user-messages`. `--file` takes remote `file_id`s, so it is no use for local files.
- The binary's stdin parser only checks `message.role === "user"` on a `user` line (string search for
  "Expected message role"). `message.content` is not checked there, so an array of content blocks should pass through.
- The binary contains both `TodoWrite` and `TaskCreate`/`TaskUpdate`, and env switches `CLAUDE_CODE_ENABLE_TASKS` /
  `CLAUDE_CODE_ENABLE_TODO_TOOLS`.
- `fixtures/claude/resume.ndjson`: a `--resume --fork-session` turn read 42,417 cached input tokens and wrote 3,119.
  So a fork with the same model and flags mostly hits the prompt cache.
- `docs/PROGRESS.md` (spike 2026-11-26): `total_cost_usd` is cumulative and a resumed session inherits its source's total.

**Not verified (each needs a real recorded turn, see §5)**
- U1. The CLI accepts `image` content blocks on stream-json stdin. Expected shape, from the Agent SDK's documented
  streaming input: `{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}}`.
- U2. The CLI accepts `document` (PDF) blocks the same way.
- U3. `--no-session-persistence` works together with `--resume --fork-session`.
- U4. `--permission-prompts none` works without `--permission-prompt-tool`, and never sends `can_use_tool`.
- U5. Which of `--tools` / `--disallowedTools` keep the prompt cache of the resumed session.
- U6. Whether `-p` mode in 2.1.332 uses `TodoWrite` or the `Task*` tools, and whether it ever asks permission.
  No fixture contains either. The app's plan card already depends on this.
- U7. Resuming a session whose process is still running mid-turn. This plan avoids needing it.
- U8. Whether `--max-budget-usd` counts the inherited cumulative cost of a resumed session. This plan does not use it.

## 1. (a) Image / file attach

### User-visible behaviour
`+` > Upload a file / Add an image, paste an image into the text box, or drop files on the window. Each becomes a
chip above the text box (thumbnail for images, x to remove). On send the chips ride on the user bubble, and still do
after a restart. Claude sees images as images and text files as text. Too big or unsupported: the chip shows the
daemon's error and nothing is sent.

### Protocol (sketch)
One mechanism for (a) and (b): attachments ride on `turn.send`. The client reads the bytes itself. The daemon never
opens a user path.

```rust
pub type AttachmentId = i64;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind { Image, File, Diff, Note }

/// What a client sends. `data` is base64 (standard, padded) for `image`, UTF-8 text otherwise.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentInput {
    pub kind: AttachmentKind,
    pub name: String,                       // "shot.png", "src/store.rs", "Note: retry idea"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,         // required for image: image/png|jpeg|gif|webp
    pub data: String,
}

/// What the DAG records on the user node. Small: never the bytes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentRef {
    pub id: AttachmentId,
    pub kind: AttachmentKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    pub size: u64,                          // decoded bytes
}

// NodeContent gains (user nodes only):
#[serde(default, skip_serializing_if = "Vec::is_empty")]
pub attachments: Vec<AttachmentRef>,

// Call::TurnSend gains:
#[serde(default, skip_serializing_if = "Vec::is_empty")]
attachments: Vec<AttachmentInput>,

/// → `Attachment` (the ref's fields plus `data`, same encoding as the input). `not_found` if unknown.
#[serde(rename = "attachment.get")]
AttachmentGet { id: AttachmentId },
```

Old clients and old rows keep working: both new fields default to empty. No new events. `node_created` /
`node_updated` carry refs only.

### Daemon changes
- `claude.rs` `start_turn(app, node_id, prompt, attachments)`: validate before taking `busy` and before any DB write
  (same rule as today's "plan before touching the DB"). Then insert the attachment rows, put the refs on the user node
  (both the draft-fill path and the new-child path), and build the stdin content.
- New `fn user_content(prompt: &str, atts: &[AttachmentInput]) -> Value`: no attachments → the plain string, so
  today's stdin line stays byte-identical. Otherwise an array: image blocks first, then one text block per text
  attachment (`<attachment kind="file" name="src/store.rs">…</attachment>`), then the prompt text block.
- `Turn::run(cmd, bin, content: Value)` replaces `prompt: String`. Line 557 uses it as `content`.
- `plan_resume` replay path (session could not be resumed): add one line per earlier attachment,
  `[attached image: shot.png]`, to the replayed text. `ponytail:` names only, bytes are not replayed.
- `ipc.rs` `dispatch`: pass `attachments` through; new arm `Call::AttachmentGet`.
- Limits (proposed constants beside `MAX_PROMPT_CHARS`): at most 20 attachments; image ≤ 5 MB decoded; text ≤ 256 KB
  each; 20 MB total. Image `media_type` must be one of the four. Base64 check is one stdlib line (alphabet +
  length % 4). Anything else is `bad_request` naming the attachment.
- Compile-driven: `Call::TurnSend { node_id, prompt }` is built in about 15 places in `clerse-ui` and
  `clerse-tape/src/synth.rs`. Each gets `attachments: vec![]`. Mechanical.

### Storage / migration
Next migration file (`000N_attachments.sql`):

```sql
CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    kind       TEXT    NOT NULL,   -- image | file | diff | note
    name       TEXT    NOT NULL,
    media_type TEXT    NULL,
    size       INTEGER NOT NULL,
    data       TEXT    NOT NULL,   -- as received: base64 for images, text otherwise
    created_at INTEGER NOT NULL
);
```

Refs live in `nodes.content_json`, like `tools` do. Data is stored exactly as received, so the daemon needs no
base64 crate: it passes the same string to the CLI and back out of `attachment.get`. `ponytail:` base64 text is 33%
larger than a BLOB and there is no dedup or delete; switch to BLOB + sha256 if the DB size ever matters (`base64`
0.22.1 is already in `Cargo.lock` transitively). `store.rs` gets `insert_attachment` and `get_attachment`.

### CLI inputs relied on
- `message.content` as an array of `text` + `image` blocks on stdin: **U1, unverified**. Verify by recording `attach.ndjson`.
- Text files need no CLI feature: they are ordinary text blocks.
- PDFs (`document` blocks, U2): not in the first cut. Rejected as unsupported until recorded.
- SPEC §10.3 says "never send raw file contents as prompts; use @file references". The 256 KB cap is how this plan
  respects the reason behind it. `@path` expansion in `-p` stream-json mode is unverified and does not cover pasted
  images or files outside the project.

### Failure modes
- CLI or API rejects a block: the turn ends through the existing paths (`result` with `is_error`, or "exited without a
  result" plus stderr tail). The user node keeps its refs, same as any failed turn today.
- Blob leaks into the event log or `node.list`: prevented by design (refs only). Review hotspot.
- A 20 MB request line: `ipc.rs` reads lines unbounded today, and the same line goes to CLI stdin. Fine locally.
- Images stay in Claude's context on every later turn of that branch (normal Claude behaviour, costs tokens).
- After a failed resume the replay keeps only attachment names.

### Tests (fake-claude + fixtures)
- `clerse-protocol`: `turn.send` without `attachments` still parses; with attachments round-trips; an old
  `NodeContent` JSON without the field deserialises.
- `tests/daemon.rs`: send with one image + one text file → the stdin line in `FAKE_CLAUDE_LOG` has
  `content[0].type == "image"` and the prompt as the last text block; the user node has two refs; `attachment.get`
  returns the same data; restart keeps both. Without attachments the stdin `content` is still a string.
- Rejections: bad base64, unknown media type, over each limit → `bad_request`, no node created, `busy` not left set.
- Replay path: an earlier turn's attachment appears as a name line.
- New fixture `attach.ndjson`: one real haiku turn with a tiny PNG and a short text block. This settles U1.

### ADR / effort / open questions
- ADR: not required (no SPEC §4 decision changes). Recommended: one short ADR for "content blocks, data in SQLite as
  received, inline text cap versus SPEC §10.3", because storage format is awkward to change later.
- Effort: **M** (daemon + protocol). UI chips, paste and drop are separate UI work.
- Open: (1) Send an image with no text? Default: no, keep today's "prompt is empty" rule. (2) Are the limits right?
  (3) PDFs in the first cut? Default: no. (4) Keep attachment data forever? Default: yes, there is no `node.delete` either.

## 2. (b) Link viewer to chat

### User-visible behaviour
A Viewer tab (file, diff, note) can be linked to the chat. The composer shows a chip summing what is linked. On send,
the bubble lists the context ("src/store.rs · diff of ipc.rs · Note: retry idea") and the user's own message stays
exactly what they typed. Empty views send nothing.

### Protocol
No new messages. Uses (a): each linked tab is one `AttachmentInput` with `kind` `file` / `diff` / `note`, `data` =
the text at send time. The UI builds them; Viewer state is UI-owned.

### How the DAG records it
The user node's `content.attachments` holds the refs; `content.text` is only the typed prompt. The `attachments` rows
hold a snapshot of what Claude was shown. That keeps the SQLite DAG as the source of truth: the file on disk may
change later, the record does not.

### Daemon changes
None beyond (a). `user_content` already wraps text attachments in `<attachment kind=… name=…>` blocks.

### Storage
None beyond (a). Viewer tabs, notes and link state are UI state: `settings.set` scope `project:<id>`, key
`ui.viewers` (the ADR 0004 D6 pattern). `ponytail:` the whole value is rewritten on each edit; fine for notes. A
notes table can come when notes need search or history.

### CLI inputs relied on
Text content blocks only. Covered by the `attach.ndjson` recording.

### Failure modes
- A "live" link resends the whole file on every turn, and each copy stays in Claude's context. The UI should resend
  a tab only when its text changed since it was last sent (the UI keeps the last-sent text or a hash per tab).
- A big file hits the 256 KB cap: `bad_request` names it and the chip shows the error.
- Diffs are built from the tool call's `old_string` / `new_string` (port-map-2 row 5), not from the real file.

### Tests
Covered by (a)'s tests with `kind: "diff"` and `kind: "note"` cases. UI tests for chip → attachment mapping are UI work.

### ADR / effort / open questions
- ADR: no (covered by the (a) note). Effort: **S** for the backend once (a) exists. The Viewer itself is the large part.
- Open: (1) For files inside the project, send the text (snapshot, always seen) or only a reference line and let
  Claude `Read` it (cheaper, always fresh, not recorded)? Default: text, capped. (2) Resend rule: on change only?
  Default: yes. (3) Images in the Viewer use `kind: image` and need U1.

## 3. (c) Side question "btw"

### User-visible behaviour
A panel on the chat's left edge. The user asks; the answer streams in at once, also while the main turn is running.
Nothing is added to the chat and the main turn is not disturbed. Every answered btw is saved automatically; closing
the panel only hides it. One footer button, "Pin to viewer", makes an editable note tab from the answer.

### Design in three lines
A btw is a second, short-lived `claude -p` process that forks the chat's last finished session, cannot ask for
permission, and whose question and answer go into a new `asides` table, not into `nodes`. It never touches
`App.busy`. Pin to viewer is UI-only: it copies the saved answer into a note tab.

### Protocol (sketch)

```rust
pub type AsideId = i64;

/// A side question and its answer. Not a DAG node.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Aside {
    pub id: AsideId,
    pub project_id: ProjectId,
    /// The chat node it was asked from (context = that node's chain).
    pub node_id: Option<NodeId>,
    pub question: String,
    /// Streaming | Done | Error (Draft is never used).
    pub status: NodeStatus,
    /// Reused as is: `text` = the answer, plus `tools`, `cost_usd`, `model`, `error`.
    pub content: NodeContent,
    /// See (d): id of the chat's newest plan tool call when this was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_base: Option<String>,
    pub created_at: i64,
}

/// → `Aside` (status `streaming`). Never `busy` because of a running turn.
#[serde(rename = "aside.ask")]
AsideAsk { node_id: NodeId, prompt: String },
/// → `Aside[]`, newest first.
#[serde(rename = "aside.list")]
AsideList { project_id: ProjectId },
/// → `null`. Kills that aside's process; it ends `error` "cancelled".
#[serde(rename = "aside.cancel")]
AsideCancel { aside_id: AsideId },

// Events, delivered to the project's subscribers:
AsideDelta   { aside_id: AsideId, text: String },
AsideUpdated { aside: Aside },   // created, finished, failed
```

Port-map-2 called this `turn.aside`. `aside.*` keeps it apart from turns, which it is not.

### Daemon changes
- New `crates/clerse-daemon/src/aside.rs` (about 150 lines), reusing from `claude.rs`: `parse_line`, `scrub_env`,
  `KillGroup`, `AbortOnDrop`, `setting_str`, the stderr tail. Those become `pub(crate)`.
- `claude.rs`: a second builder `aside_command(bin, cwd, model, resume)` beside `command`. Proposed arguments:
  `-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages
  --permission-mode manual --permission-prompts none --no-session-persistence [--resume <sid> --fork-session]`
  plus the tool restriction chosen below. No `--permission-prompt-tool`. Same env scrub, own process group,
  `kill_on_drop`.
- Context: walk `store.ancestors(node_id)` + the node. Resume the last node that is an assistant, `Done`, with a
  session id. Nodes after it (the running turn's prompt and its text so far, which is saved per delta) go into the
  btw prompt as text. No such node: fresh session with the whole chain as text, same wording as `plan_resume`'s
  replay. Do this as a small helper next to `plan_resume`; do not change what main turns send.
- The stdin line: a short framing ("Side question from the user while the main chat continues. Answer briefly."),
  the text since the resume point, then the question. Framing goes in the user message, not `--append-system-prompt`,
  so the cached prefix stays the same.
- Runner: emit `AsideDelta` per text delta; on `result` set `content.text = result.text` (authoritative, so none of
  `Turn::handle`'s delta bookkeeping is needed), status, cost, model; save; emit `AsideUpdated`. Any `control_request`
  is answered at once: `can_use_tool` with a deny line, others with `permissions::unsupported_line`. Nothing reaches
  `permissions::on_request`, so no permission card can come from a btw.
- Limits: at most 2 asides running (else `busy`); wall-clock timeout 120 s, then kill and `error` "timed out".
  `App` gains `asides: Mutex<HashMap<AsideId, Arc<Notify>>>` for cancel. Tasks go through `App::spawn`, so shutdown
  kills them.
- `lib.rs` `open_store`: also call `fail_streaming_asides()` beside `fail_streaming_nodes()`.
- `ipc.rs` `dispatch`: three new arms.

### Tool restriction: decide by measurement
| Option | Flags | Guarantee | Cache | Verified |
|---|---|---|---|---|
| A | same tools, `--permission-prompts none` | anything that would prompt is denied; tools the user's own settings allow still run, in the same working tree as the main turn | likely kept (same prefix as `resume.ndjson`) | U4, U5 |
| B | A + `--disallowedTools "Bash Edit Write NotebookEdit Agent"` | no writes, no commands, no subagents | unknown | U5 |
| C | `--tools ""` (or only the plan tool, for (d)) | hard: the tools do not exist | likely lost: the tool list is at the start of the cached prefix, so the whole chat is re-read at full price | U5 |

Recommendation: record one haiku call per option against the same resumed session and compare
`usage.cache_read_input_tokens`. Take B if it keeps the cache and the denied tools are really gone, else C. Not A:
a side question should not be able to change files while the main turn runs. Add `--strict-mcp-config` if the spike
shows it does not hurt the cache (no MCP tools in a btw).

### Storage / migration
Next migration file (`000N_asides.sql`), same pattern as `nodes`:

```sql
CREATE TABLE asides (
    id           INTEGER PRIMARY KEY,
    project_id   INTEGER NOT NULL REFERENCES projects(id),
    node_id      INTEGER NULL REFERENCES nodes(id),
    status       TEXT    NOT NULL,          -- streaming | done | error
    question     TEXT    NOT NULL,
    content_json TEXT    NOT NULL,          -- NodeContent
    plan_base    TEXT    NULL,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
CREATE INDEX asides_by_project ON asides(project_id);
```

`store.rs`: `insert_aside`, `save_aside`, `list_asides`, `fail_streaming_asides`. Considered and rejected: a
"side" flag on `nodes` (SPEC §7.7 mentions it). Every reader of `node.list` (`preorder`, `ancestors`, `plan_resume`,
crash recovery, the UI's `derive`) would have to filter it out, and the requirement is "no DAG node".

### Cost
- With the cache kept, a btw costs about one cache read of the chat so far plus a short answer. `resume.ndjson` is
  the evidence: 42k tokens read from cache, 3k written, on a fork.
- A different, cheaper model for btw would miss the cache (it is per model) and pay full input price for the whole
  chat. Default: same model as the chat (`global/model`).
- `total_cost_usd` on a resumed session includes the source session's total. The stored `cost_usd` will be wrong in
  the same way node costs are today (PROGRESS P1 note). Fix both together; until then the UI should not show btw cost.
- `--no-session-persistence` keeps btw transcripts off disk (U3). If it does not combine with `--resume`, drop the
  flag and accept one transcript file per btw.

### Failure modes
- Resume fails (transcript deleted): `claude` exits without a result → aside `error` with the stderr tail. Then
  retry once with the text replay? Default: no, show the error; the user can ask again.
- The btw sees the running turn's text so far, not its tool output. `ponytail:` add tool names and truncated results
  from `content.tools` if answers turn out blind.
- Daemon restart mid-answer: `streaming` → `error` at startup, like nodes.
- Process hangs: 120 s timeout, process-group kill.
- Rate limit shared with the main turn: a btw can slow or fail the main turn's next API call. Not preventable here.
- Event log: one `events` row per delta (same as turns). `ponytail:` send aside deltas without persisting if it grows.
- ADR 0003 still applies: any same-user process can call `aside.ask` and spend quota. No worse than `turn.send`.

### Tests (fake-claude + fixtures)
`tests/daemon.rs` `Env::build` writes one wrapper script for every spawn. It needs a second fixture chosen by argv
(`case "$*" in *"--permission-prompts none"*) …`). This is a harness addition, no existing test changes.
- `aside_answers_while_a_turn_is_running`: main turn parked on a permission (the `deny` fixture), `aside.ask` →
  deltas → `aside_updated` Done; `turn.send` is still `busy`; `node.list` is unchanged; the main turn then finishes.
- `aside_argv_has_no_permission_bridge`: the log shows `--permission-prompts none`, `--fork-session`, the parent's
  session id, the tool restriction, and no `--permission-prompt-tool`.
- `aside_denies_any_control_request`: synthetic fixture with a `can_use_tool` → stdin gets a deny, no
  `control_request` event reaches clients.
- `aside_is_saved_and_survives_restart`, `restart_mid_aside_marks_it_error`, `aside_cancel_kills_only_the_aside`,
  `third_aside_is_busy`, `aside_from_a_new_chat_starts_fresh` (no `--resume` in argv).
- `clerse-protocol`: the three calls parse from hand-written JSON; both events round-trip.
- New fixture `aside.ndjson`: a real resumed, forked btw with the chosen flags (settles U3, U4, U5).

### ADR / effort / open questions
- ADR: **yes, required.** It relaxes ADR 0001 #5 (one `claude` at a time) and runs a process without the permission
  bridge, which SPEC §4.4 makes mandatory. The ADR must state that a btw can never be granted a permission: it is
  denied by the CLI and again by the daemon.
- Effort: **L** (spike + ADR + protocol + store + runner + harness), about five small commits.
- Open: (1) Tool restriction B or C, after the spike. (2) May a btw read project files (Read/Grep/Glob), or answer
  from the chat only? Default: chat only in the first cut. (3) Same model as the chat? Default: yes. (4) How many at
  once? Default: 2. (5) `aside.delete` and "branch from a btw" (POST-V0 radial history): not now. (6) Is a btw tied to
  the chat it was asked from, or project-wide? Default: tied (`node_id`), listed per project.

## 4. (d) btw ticking the plan

### Answer to "local or a turn?"
The UI can mark plan state locally with no turn. What Claude itself believes can only change through a turn in the
main chat. A btw cannot change it: it runs in a forked session that is thrown away, so a plan tool call made there
never reaches the main session. So the tick is a display overlay, and Claude's next own plan update replaces it.

### User-visible behaviour
Claude finished a step but did not update its list. The user says so in btw ("step 2 is done"), the plan card ticks
it. A btw never adds or removes steps. When Claude next updates its plan, Claude's list wins.

### Step 1: local ticks, UI only (no protocol, no daemon)
Clicking a step (or a key) toggles it. The UI stores `{ "<plan tool_use id>": { "<step index>": "completed" } }` in
`settings.set` scope `project:<id>`, key `ui.plan_overrides`, and applies it in `derive.rs` after `plan_steps`. Keyed
by the tool call id, so a newer plan call from Claude drops the override with no extra code. Effort **S**.

### Step 2: btw does the ticking (after (c))
- The aside is allowed exactly one tool, the plan tool (option C with `--tools "TodoWrite"`, or the tool left out of
  B's deny list). The framing adds: "If the user says plan steps are done, call the plan tool with the full list and
  only change statuses."
- `aside.rs` already records tool calls in `content.tools`. At ask time the daemon sets `plan_base` = id of the
  newest plan tool call in the chain.
- UI: if the newest Done aside with a plan call has `plan_base` equal to the chat's current plan call id, use its
  statuses for steps whose text matches. Unknown steps are ignored (that enforces "never adds rows"). No extra
  storage: the aside row is the override.
- No new protocol beyond (c). Effort **S** on top of (c).

### Telling Claude (optional)
On the next normal send the UI can add one `note` attachment from (b): "The user marked plan steps 1 and 2 as done."
It shows on the bubble like any linked context, and Claude can then fix its own list. Without it, Claude's next plan
update may undo the ticks.

### CLI inputs relied on
The plan tool's name and input shape (`todos: [{content, status}]`) and that it never asks permission: **U6,
unverified**. No fixture contains a plan call, and 2.1.332 ships both `TodoWrite` and `Task*`. Record `plan.ndjson`
(a main turn that writes and updates a plan) before building either step. If `-p` uses `Task*`, the app's existing
plan card needs the same fix.

### Failure modes
- Step text changed between the plan and the btw's copy: that step is not ticked. Safe.
- Claude re-issues its list without the tick: the overlay is dropped and the card shows Claude's state.
- The btw model edits step text or adds steps anyway: ignored by the match-by-text rule.

### Tests
- Step 1: `derive.rs` unit tests: override applied; dropped when a newer plan call exists; unknown index ignored.
- Step 2: daemon test with new fixture `aside_plan.ndjson` (a btw that calls the plan tool): the aside's
  `content.tools` holds the call and `plan_base` is the chain's newest plan call id. UI test for the merge rule.

### ADR / effort / open questions
- ADR: no (covered by the (c) ADR, which must name the one allowed tool).
- Open: (1) Is step 1 alone enough for now? (2) Should the "tell Claude" note be automatic or a chip the user can
  remove? Default: a removable chip. (3) May the user untick as well as tick? Default: yes, it is only an overlay.

## 5. Spike and fixtures to record (real CLI, haiku, needs the owner's OK for quota)

About 8 calls, roughly $0.05 by the earlier recordings' prices. Never in tests.

| # | Recording | Settles | Kept as fixture |
|---|---|---|---|
| 1 | one turn, stdin content = tiny PNG block + text block + prompt | U1 | `attach.ndjson` |
| 2 | main turn that writes a plan and updates it once | U6 | `plan.ndjson` |
| 3 | btw option A against the session from 2 | U3, U4, U5 | no |
| 4 | btw option B, same session | U5 | `aside.ndjson` if chosen |
| 5 | btw option C, same session | U5 | `aside.ndjson` if chosen |
| 6 | btw asked to tick a step (plan tool allowed) | U6 in a btw | `aside_plan.ndjson` |
| 7 | optional: PDF `document` block | U2 | later |

For 3 to 5 note `usage.cache_read_input_tokens`, `cache_creation_input_tokens`, wall time, and whether any
`control_request` appears. Fixtures are sanitized the same way as the existing six and never hand-edited.

## 6. Recommended order

1. **Spike (§5)**, one sitting. It decides the tool restriction and confirms the image block and the plan tool name.
2. **(d) step 1**, UI-only local ticks. No backend, useful at once, and independent of everything else.
3. **(a) attachments on `turn.send`**: protocol types + tests → store + migration → driver `user_content` →
   `attachment.get` → PROTOCOL.md. Four small commits.
4. **(b)** needs no further backend. It becomes UI work once the Viewer exists in the app.
5. **(c) btw**: ADR first, then protocol → store + migration → `aside.rs` runner → test-harness second fixture.
6. **(d) step 2**, on top of (c).

(a) before (c): it is smaller, has no safety question, and (b) and the "tell Claude" note in (d) both reuse it.

## 7. Summary table

| | Protocol | Migration | New CLI reliance | ADR | Effort |
|---|---|---|---|---|---|
| (a) attach | `turn.send.attachments`, `NodeContent.attachments`, `attachment.get` | `attachments` table | content-block array on stdin (U1) | recommended | M |
| (b) link viewer | none beyond (a) | none | none | no | S |
| (c) btw | `aside.ask/list/cancel`, `aside_delta`, `aside_updated` | `asides` table | `--permission-prompts none`, `--no-session-persistence`, `--tools` or `--disallowedTools` (U3–U5) | **required** | L |
| (d) plan ticks | none (step 1), none beyond (c) (step 2) | none | plan tool name and shape (U6) | no | S + S |

## 8. Built (run 6, branch `v0.1`)

| Item | Where | Notes |
|---|---|---|
| (a) attach on `turn.send`, `attachment.get`, limits | protocol, `claude.rs` (`check_attachments`, `user_content`), migration 0004, `PROTOCOL.md` | resend reuses the original's rows; replay lists names only |
| (b) link a Viewer to its chat | UI only: `attach::viewer_input`, attach menu "Link open viewers" | each pick resends the text; "only when changed" is not built |
| (c) btw | `aside.rs`, `claude::aside_command`, migration 0005, ADR 0007 | tool restriction B chosen without measuring (see U5 below); `aside.delete` added |
| (d) step 2, btw ticks the plan | `derive::plan_ticks` (display overlay), `aside::PLAN_HINT`, `plan_base` | step 1 (local ticks without a btw) is not built; synthetic test only (no `plan.ndjson`) |
| UI | composer chips, drop, ctrl-v image, attach menu rows, `b` / `D` / `B`, Reader btw items | |

Owner questions, the plan's recommended answers (all taken): (a) no image-only message; limits 20 / 5 MB / 256 KB / 20 MB; no
PDFs; data kept forever. (b) text snapshot, capped. (c) option B after the spike (spike not run: B is the default and marked
UNVERIFIED); chat context only; same model; 2 at once; tied to `node_id`, listed per project. (d) step 2 built, step 1 skipped.

### Lead: real runs (exact commands; never in tests)

Run in a scratch dir (not the repo) with the user's own login, model `haiku`, about $0.05 in all. Sanitize the way the
other fixtures are (paths, ids) and never hand-edit.

1. **`attach.ndjson` (settles U1: image blocks on stdin).** The base64 is a 1x1 PNG.
   ```
   printf '%s\n' '{"type":"user","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg=="}},{"type":"text","text":"<attachment kind=\"file\" name=\"note.txt\">\nhello world\n</attachment>"},{"type":"text","text":"What colour is the image (one word)? Then repeat the attachment text."}]}}' \
     | claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages \
         --permission-prompt-tool stdio --permission-mode manual --model haiku > attach.ndjson
   ```
   Expect a normal turn whose answer mentions the colour and "hello world". An API error about the block shape means U1 is
   false: then `claude::user_content` needs another shape.
2. **`plan.ndjson` (settles U6: plan tool name and permission).** Same flags, one prompt: `Use your task list tool to write a
   3-step plan for adding a README, then mark step 1 done and update the list. Do not run anything else.` Note the tool name
   (`TodoWrite` or `TaskCreate`/`TaskUpdate`) and whether any `control_request` appears.
3. **btw options (settles U3, U4, U5).** Take `session_id` (`SID`) of the main turn in 2 (or any finished haiku turn), then three
   forked runs, same question each, same `SID`:
   ```
   ASK='{"type":"user","message":{"role":"user","content":"[Side question] In one line, what was my first message?"}}'
   COMMON="-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-mode manual --permission-prompts none --no-session-persistence --model haiku --resume $SID --fork-session"
   echo "$ASK" | claude $COMMON > aside_A.ndjson                                              # A: nothing removed
   echo "$ASK" | claude $COMMON --disallowedTools Bash,Edit,Write,NotebookEdit,Agent > aside_B.ndjson   # B: what the daemon sends
   echo "$ASK" | claude $COMMON --tools "" > aside_C.ndjson                                  # C: no tools at all
   ```
   For each, read from the `result` line: `usage.cache_read_input_tokens`, `usage.cache_creation_input_tokens`, wall time, and
   whether any `control_request` line appears. If a flag combination is rejected, note the error text (U3/U4). Keep B as
   `aside.ndjson` if it keeps the cache; otherwise switch `ASIDE_DENIED_TOOLS` to C (`--tools TodoWrite`).
4. **`aside_plan.ndjson` (U6 in a btw).** After 2, with option B: ask `Step 1 of the plan is done. Update the plan.` and
   record; check that the plan tool ran without a permission prompt.
5. Optional, later: a PDF `document` block (U2).

When 1 and 3 are recorded, replace the synthetic fixtures in `tests/daemon.rs` (`todo_line` test) and the `resume`/`deny`
stand-ins used as btw fixtures with the recordings, and drop the UNVERIFIED marks in `PROTOCOL.md`, ADR 0007 and
`claude.rs`.

## Recorded 2026-11-30 (run 6, haiku, ~$0.03; findings in `target/run-notes/run6/recordings/ATTACH-BTW-FINDINGS.md`, now in the run-notes backup `~/Backups/clerse/run-notes-2026-12-07.tar.zst`)
- U1 true: an image block plus a text block on stdin work (`fixtures/claude/attach.ndjson`).
- U3, U4 true; U5: option A keeps the cache (read 25,244 / write 337), B and C lose it (read 0 / 649). Daemon switched to A.
- U6: **no task-list tool exists in a `-p` session** (no `TodoWrite`, and `TaskCreate/Update/List` found nothing via
  ToolSearch). Plan ticks by a btw through a tool are unverifiable and cannot work under these flags; step 4 of section 4
  is the display overlay only. Check whether the daemon's normal turn flags expose a plan tool before relying on one.
- Fixtures: `attach.ndjson` and `aside_A.ndjson` replace the stand-ins in the attachment and btw daemon tests. The
  synthetic plan-call test (`an_aside_records_its_plan_call...`) stays synthetic: nothing real can be recorded.
