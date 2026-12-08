# Backend plan: retry / edit-and-resend, tool and turn timing, typed turn ends

Status: built (ADR 0005); archived 2026-12-07. Written 2026-11-29 as a proposal.
Read against commit `bc51b1a`. Every protocol change below follows the CLAUDE.md path:
protocol type → test → `docs/PROTOCOL.md` → owner review. All three parts touch hands-on areas
(protocol, claude driver, permission bridge), so each step is one small commit that waits for review.

## Summary

| Part | Proposal in one line | SQL migration | ADR | Effort |
|---|---|---|---|---|
| (a) retry / edit | One new op `turn.resend {node_id, prompt?}`. It always makes a **new sibling turn**; it never rewrites a sent node. Retry = same text, edit = new text. | none | yes, ADR 0005 | M, about 1 day |
| (b) timing | Daemon clock. `finished_at` on the reply node, `started_at` / `finished_at` on each `ToolCall`. All inside `content_json`. | optional backfill | no | S, about half a day |
| (c) typed ends | `content.end` (enum) replaces the `"cancelled"` text match. `ToolCall.permission` (outcome + times) replaces the `"denied"` text match and the tool-name-plus-input guess. | same file as (b) | no | M, about 1 day |

Decisions I need from you are collected in "Owner questions" at the end of each part. The two that
change the shape of the work: sibling vs replace for retry (a, Q1), and JSON field vs SQL column for
the new node fields (b, Q1).

## What the code and the fixtures say today

Verified by reading the files named. "Unverified" items are listed again at the end.

| Fact | Where |
|---|---|
| A turn is a user node plus one assistant child. `turn.send` accepts a draft user node (fills it) or an assistant node (adds a user child). A sent user node is `bad_request`. | `claude.rs:351-386`, `PROTOCOL.md:42` |
| Resume rule: if the new user node's parent is an assistant node that is `done` and has a session id, spawn with `--resume SID --fork-session`. No assistant ancestor: fresh. Otherwise fresh, with the ancestor chain replayed as text. | `plan_resume`, `claude.rs:467-498` |
| `--fork-session` is always added, so a resume copies the parent's transcript into a new session and never appends to the parent's. Two branches from one parent both resume the parent's id. | `claude.rs:57-60`, ADR 0001 #2, test `branches_resume_parent_session_with_fork` (`tests/daemon.rs:355`) |
| Continuing from a failed reply already works: the history is replayed as text, with no `--resume`. | test `spawn_failure_errors_node_and_next_turn_replays_history` (`tests/daemon.rs:666`) |
| A turn ends in one of seven ways, and six of them are only free text in `content.error`: `"cancelled"` (`claude.rs:603`), `"failed to start …"` (`:519`), `"claude exited without a result …"` (`:609`), `"turn task failed: …"` (`:443`), `"daemon restarted mid-turn"` (`store.rs:168`), the CLI's own result text when `is_error` (`:717-723`). The seventh is success. | as listed |
| A denied tool is an ordinary `tool_result` with `is_error: true` and the text the daemon itself sent: `"User denied in Clerse"` (`permissions.rs:198`) or `"Timed out waiting for approval in Clerse"` (`:137`). | `fixtures/claude/deny.ndjson` |
| `PermissionResolved.reason` is free text: "denied", "timed out", "turn cancelled", "turn ended", "allowed always", "X is always allowed for this project". | `permissions.rs:101,144,157-162`, `claude.rs:584-588` |
| The only timestamps stored are `nodes.created_at`, `nodes.updated_at` (not in the protocol) and `events.created_at` (not in the protocol). All from the daemon clock, `store::now_ms`. | `0001_init.sql`, `store.rs:21` |
| stream-json carries an ISO `timestamp` on `assistant` and `user` lines only. Not on `stream_event`, `control_request`, `system` or `result`. | all six fixtures |
| The `result` line has `subtype`, `is_error`, `api_error_status`, `terminal_reason`, `stop_reason`, `duration_ms`, `duration_api_ms`, `permission_denials[{tool_name, tool_use_id, tool_input}]`. The daemon reads only `result`, `is_error`, `session_id`, `total_cost_usd`, `usage`. | fixtures; `claude.rs:243-249` |
| `control_request.request.tool_use_id` is present. The daemon drops it. | `deny.ndjson`, `ask.ndjson`; `claude.rs:228-238` |
| The `user` line of a denied tool has `tool_result_meta[{id, non_execution_kind: "permission-rule", permission_decision: {decision: "reject", source: "user_reject"}}]`. The daemon drops it. | `deny.ndjson` |
| **No fixture has an error result.** Every `result` line is `subtype: "success"`, `api_error_status: null`, `terminal_reason: "completed"`. | all six fixtures |

What the UI fakes today (`crates/clerse-ui`):

| Fake | Where | Why it exists |
|---|---|---|
| Turn duration clocked by the UI between the events it happened to see | `Live::apply_event` (`views/live.rs:208-231`), `UiState::turn_ms` (`derive.rs:38`) | no `finished_at` |
| Tool duration clocked the same way; a tool whose reply showed an approval card gets no time at all | `Live::tool_started` (`views/live.rs:63,189-207`), `UiState::tool_ms` (`derive.rs:36`) | no tool times, no link from request to tool |
| "Stopped" = `content.error == "cancelled"` | `was_cancelled` (`derive.rs:713`), `state.rs:856` | no typed end reason |
| "rejected" = `is_error` and the result text contains "denied" | `derive.rs:902` | no typed permission outcome |
| "Waiting" = a pending request with the same tool name and equal input | `derive.rs:881-883`, `ToolState::Waiting` (`:913`) | `PermissionRequest` has no `tool_use_id` |
| Retry / edit | not in the app at all (preview only; `port-map-2.md` §3.4, §5) | no op, semantics undecided |

All UI-clocked times are lost on restart and are missing for any turn the UI did not watch.

---

## (a) Retry a failed turn, and edit-and-resend a user message

### Behaviour

Both are the same operation on the DAG: **ask a sent user message again as a new sibling turn**.

    before                      after turn.resend {node_id: U}
    A (assistant, done)         A
    └ U  "fix the test"         ├ U  "fix the test"
      └ R (error)               │ └ R (error)            kept, untouched
                                └ U2 "fix the test"      content.resend_of = U
                                  └ R2 (streaming)

- Retry: `prompt` omitted, U2 gets U's text. Edit: `prompt` given, U2 gets the new text.
- U2's parent is U's parent. If U is a root, U2 is a new root.
- Nothing about U or R changes. The failed reply, its partial text and its tool calls stay in the DAG.
- Works on any sent user node, failed or not. So "regenerate" is the same op and needs no extra rule.

Why sibling and not replace:

1. SPEC §4.2: the DAG is append-only rows with a `parent_id`. A fork is "a new row".
2. A failed or stopped turn may already have run tools that changed files (branches share the working
   directory, SPEC §4.3). Deleting the record of what ran is the wrong failure mode.
3. Nothing is gained on the CLI side. See the next section.

Note what already works with no backend change: retry of a non-root turn is exactly
`turn.send {node_id: <U's parent>, prompt: <U's text>}`, and edit is the same call with new text.
The new op adds three things a client cannot do alone: the `resend_of` link (so every client can tell
"second attempt" from "deliberate fork" and put the new attempt in the old one's place), one atomic
call for roots (today: `branch.create` then `turn.send`, which leaves a stray draft if the send is
`busy`), and one validated code path.

### How resume and the transcript cache behave

- U2's parent is the assistant node A. `plan_resume` runs unchanged: A is `done` with a session id, so
  the CLI is spawned with `--resume <A's id> --fork-session` and U2's text as the prompt. The CLI copies
  A's transcript into a new session; R2 stores the new session id. A's transcript is not touched, so any
  number of retries and edits can start from it.
- R's own session (the failed attempt) is never resumed by anyone: `plan_resume` only resumes `done`
  nodes. Its JSONL file is left behind in Claude's folder. We do not clean it up (it is Claude's file,
  and CLAUDE.md calls it a disposable cache).
- If A is itself `error` (the user continued from a failed reply), the existing replay-as-text path is used.
- If U is a root, the turn starts fresh.
- `--resume-session-at` is not needed while every turn is its own process: each assistant node's
  session ends exactly at that node. It becomes necessary when persistent sessions land
  (`PROGRESS.md` "P1"): one session then holds several turns, and a resend of turn k must cut at the
  last message of turn k-1. That plan already stores `last_message_uuid`; nothing here blocks it.

### Protocol

```rust
// Call
/// → [`TurnStarted`]. Asks the sent user message `node_id` again as a new sibling turn: a new user
/// node under the same parent (or a new root), with `content.resend_of = node_id` and the text
/// `prompt` (default: the original text). The original turn is not changed.
#[serde(rename = "turn.resend")]
TurnResend {
    node_id: NodeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
},

// NodeContent
/// User node only: the user node this one re-asks (retry or edit).
#[serde(default, skip_serializing_if = "Option::is_none")]
pub resend_of: Option<NodeId>,
```

Errors: `not_found` (no such node), `bad_request` (assistant node, draft, empty prompt), `busy`.
Events are the ones `turn.send` already emits (`node_created` twice, then the stream).

### Daemon changes

- `claude.rs`: `start_turn` (`:312-429`) does validation, node creation and spawn in one function.
  Split the node creation so three callers share the rest: fill a draft, add a user child under an
  assistant node (both exist), and add a root user node (new). Add
  `pub fn resend_turn(app, node_id, prompt: Option<String>)`: load U, reject non-user and draft, then
  take the "child under U's parent" or the "new root" path with `resend_of = Some(U.id)`.
  The `busy` flag must still be taken before any read or write, as now (`:325-336`).
- `ipc.rs` `dispatch` (`:181`): one arm, `Call::TurnResend { .. } => to_value(claude::resend_turn(..)?)`.
- `store.rs`: nothing. `resend_of` travels inside `content_json`.

### Migration

None. Old rows deserialize with `resend_of: None`.

### Failure modes

| Case | What happens | Note |
|---|---|---|
| A turn is running | `busy`, nothing created | same as `turn.send` |
| Parent's transcript is gone (Claude's own cleanup, or the user cleared `~/.claude`) | `--resume` fails, the CLI exits without a `result`, the node ends `error`. **Every retry then fails the same way**, because the parent is still `done` with a session id. | Exists today for any continue; retry makes it visible. Proposed fix, separate commit: if `--resume` was passed and the process exits before `system:init`, run once more without `--resume`, using the replay text. Exact CLI behaviour on a missing session is **unverified**. |
| Tools run again on retry | every approval goes through the bridge again; "allow always" still applies | expected |
| Cost shown on R2 | includes the parent session's total | known v0 bug (`PROGRESS.md:52-54`); retries make it show more often. Not fixed here. |
| Each retry of a long chat copies the whole parent transcript on disk | Claude-side duplication (SPEC §4.2 measures it) | accepted; the DAG itself stays small |
| Client lays out U2 as a branch | the UI's chain rule follows the lowest-id child (SPEC §7.7), so without reading `resend_of` the retry appears in the BRANCHES column | UI work, after this lands |

### Tests (fake-claude; no new fixture needed)

In `crates/clerse-daemon/tests/daemon.rs`, using `Env::new("allow")` and the `fake.log` argv / stdin checks
that `branches_resume_parent_session_with_fork` already uses:

1. `resend_makes_a_sibling_and_resumes_the_parent_session`: two turns, resend the second user node.
   New user node has the same parent, same text, `content.resend_of` set. Last argv has
   `--resume <parent sid> --fork-session`. The original two nodes are byte-equal before and after.
2. `resend_with_a_prompt_uses_the_new_text`: last stdin line carries the edited text.
3. `resend_of_a_root_starts_a_new_root`: `parent_id` is null, argv has no `--resume`.
4. `resend_after_a_failed_turn`: fail a turn with the bogus `claude_bin` setting (pattern at `:666`),
   restore it, resend, the sibling ends `done`.
5. `resend_rejects_assistant_draft_unknown_and_busy`.

In `clerse-protocol`: `turn.resend` parses from hand-written JSON with and without `prompt`.

### ADR

Yes: **ADR 0005, "retry and edit are sibling turns; a sent node is never rewritten"**. It is a DAG
rule that is hard to reverse once data exists, and `port-map.md` §7 #9 lists it as undecided. If you
choose replace-in-place instead, the ADR is mandatory for a different reason: it changes SPEC §4.2.

### Effort

M. Daemon about 60 lines plus about 120 lines of tests, protocol about 15 lines, PROTOCOL.md, ADR.
The `start_turn` split is the only part that needs careful review.

### Owner questions

1. Sibling (recommended) or replace in place? A middle option, replace only when the failed reply is
   completely empty, saves clutter but adds a second rule; I would not start with it.
2. Is the `resend_of` link wanted in the DAG, or should the UI keep it in settings like
   `ui.fork_heads` (ADR 0004 D6)? The second needs no daemon change at all, but other clients cannot see it.
3. Retry for a failed turn only, or also "regenerate" a good reply? The op allows both; the UI decides where to show it.
4. Should the resume-miss fallback (first row of the failure table) be part of this work?

---

## (b) Tool timing and turn `finished_at`

### Behaviour

- Each assistant node records when its turn ended, whatever the reason.
  Turn duration = `finished_at - created_at`. The assistant node is created when the turn starts
  (`claude.rs:387-396`), so no separate start field or duration field is needed.
- Each tool call records when its `tool_use` arrived and when its `tool_result` arrived.
- A tool that had to wait for approval also records when it was asked and when it was answered
  (part (c), `ToolCall.permission`). Run time = `finished_at - (permission.resolved_at or started_at)`.
  This replaces the current rule "a tool that waited gets no time".
- Times are in the live events too, so a running tool can show elapsed time and a finished one shows
  its time at once, not only at turn end.

### Time source: daemon clock

| | stream-json times | daemon clock (`store::now_ms`) |
|---|---|---|
| Available on | `assistant` and `user` lines only; `result` has only durations | every line the daemon handles |
| Same clock as `created_at` | no | yes |
| Covers cancel, crash, spawn failure, restart | no (no line is written) | yes |
| Under fake-claude replay | fixed dates from the recording day | real, so tests can assert order and bounds |
| Error | none | pipe delay, well under 10 ms |

Recommendation: daemon clock for everything stored. The CLI's `duration_api_ms` is a different,
useful number (model time without tool and approval time); see question 3.

`now_ms` is wall-clock time and can step backwards. Write `finished_at = max(now, started_at)`
so a client never sees a negative duration.

### Protocol

```rust
// NodeContent (assistant nodes)
/// Unix ms: when the turn left `streaming`. `None` for nodes that never ran, are running,
/// or ended before this field existed and could not be backfilled.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub finished_at: Option<i64>,

// ToolCall
/// Unix ms: when the daemon saw the tool_use / the tool_result.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub started_at: Option<i64>,
#[serde(default, skip_serializing_if = "Option::is_none")]
pub finished_at: Option<i64>,

// Event::ToolUse    gains  #[serde(default)] started_at: Option<i64>
// Event::ToolResult gains  #[serde(default)] finished_at: Option<i64>
```

`Event::Result` and `Event::Error` need no time field: the `node_updated` that always follows them
carries `content.finished_at`, and PROTOCOL.md step 11 already calls that node authoritative.

All fields are optional with a default, so old tapes (`fixtures/tapes/`) and old rows still parse.

### Daemon changes

- `claude.rs`, `Turn::handle`: `ToolUse` arm (`:648-667`) sets `started_at`; `ToolResult` arm
  (`:668-690`) sets `finished_at`; `Result` arm (`:705-746`) sets `content.finished_at` before `save`.
- `claude.rs`, `Turn::fail` (`:762-779`) and `supervise` (`:433-457`): set `content.finished_at`.
- `store.rs`, `fail_streaming_nodes` (`:159-172`): leave `finished_at` empty. The end time is unknown.
- `ToolCall` has 13 literal construction sites in 6 files and no `Default`. Derive `Default` on it and
  the rest is a compile-driven edit (loop work, not design).

### Migration

Storage needs no schema change: both structs live in `nodes.content_json`.

Optional `migrations/0002_turn_end.sql`, shared with (c), backfills old turns. `updated_at` of a
finished assistant node is the time of its last write, which is the result or the failure
(`save_node` has three callers: `claude.rs:366` user draft, `:446` supervise, `:782` the turn itself;
plus restart recovery at `store.rs:169`, excluded below).

```sql
UPDATE nodes SET content_json = json_set(content_json, '$.finished_at', updated_at)
WHERE role = 'assistant' AND status IN ('done', 'error')
  AND coalesce(json_extract(content_json, '$.error'), '') != 'daemon restarted mid-turn';
```

Tool times of old turns are not backfilled. The data exists (`events.created_at` on every `tool_use`
and `tool_result` row), but the SQL to fold it into a JSON array is not worth it.

`PROGRESS.md:41` earmarks "migration 0002" for persistent sessions. Whichever lands second becomes 0003.

### Failure modes

- Clock steps: clamped as above.
- A tool with no result (cancelled or crashed turn): `finished_at` stays empty. The UI already has a state for it.
- A client on another machine would compare its own clock with these times. Not a v0 case; note it in PROTOCOL.md.
- `json_set` needs SQLite's JSON functions. rusqlite 0.43 with `bundled` should have them (**unverified**;
  the migration test below proves it).

### Tests

- `turn_streams_deltas_and_persists_done_node` (`tests/daemon.rs:298`), extended: the Bash tool of the
  `allow` fixture has `started_at <= finished_at`; the node has `created_at <= finished_at <= now`;
  the `tool_use` / `tool_result` events carry the same values as the stored node.
- Cancel, crash and spawn-failure tests (`:914`, `:890`, `:666`): `finished_at` is set.
- Restart test (`:415`): `finished_at` is empty.
- `store.rs`: build a version-1 database by hand (run `0001_init.sql`, insert rows, set `user_version = 1`),
  open it, check the backfill and that a second open changes nothing.
- `clerse-protocol`: a `Node` JSON without the new fields parses; a node with no times serializes without them.

### ADR

No. Additive, and no SPEC §4 decision changes. One line under "Protocol additions" in `docs/HUMAN.md`.

### Effort

S. About 25 lines in the daemon, 15 in the protocol, the migration and its test, plus the literal-site sweep.

### Owner questions

1. `finished_at` inside `content_json` (recommended: no schema change, no change to `Node`, which has
   21 literal sites) or a real `nodes.finished_at` column next to `created_at` (indexable, but a
   schema change and a wider diff)? SQL can read the JSON field either way.
2. Is the backfill wanted, or may old turns simply show no time?
3. Also store the CLI's `duration_api_ms` (as `content.api_ms`)? POST-V0 "Subagent progress" says
   "keep timestamps and counts so the data exists". One field, no behaviour.

---

## (c) Typed turn-end reasons and typed tool permission outcomes

Two separate things replace two separate string matches. They can ship separately (c1, c2).

### (c1) Why the turn ended

#### Behaviour

`NodeStatus` stays as it is (`done` / `error`). A new field says why:

| `content.end` | Set when | `status` |
|---|---|---|
| `completed` | `result` with `is_error: false` | done |
| `cancelled` | `turn.cancel` | error |
| `overloaded` | error result, `api_error_status` 529 | error |
| `rate_limited` | error result, `api_error_status` 429 | error |
| `auth` | error result, `api_error_status` 401 or 403 | error |
| `api_error` | error result, any other `api_error_status` | error |
| `cli_error` | error result with no API status (for example max turns) | error |
| `spawn_failed` | the `claude` binary did not start | error |
| `crashed` | the process exited without a `result` | error |
| `daemon_restarted` | found `streaming` at startup | error |
| `internal` | the turn task panicked | error |
| `unknown` | never written; what an older client reads for a value it does not know | - |

`content.error` keeps its human-readable text for display. Clients stop comparing it.

#### Protocol

```rust
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Completed, Cancelled, Overloaded, RateLimited, Auth, ApiError, CliError,
    SpawnFailed, Crashed, DaemonRestarted, Internal,
    /// Trap: without this, adding a reason later makes an older client fail to parse the whole Node.
    #[serde(other)]
    Unknown,
}

// NodeContent
#[serde(default, skip_serializing_if = "Option::is_none")]
pub end: Option<EndReason>,
/// HTTP status the CLI reported for a failed API call, for example 529.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub api_status: Option<u16>,

// Event::Result and Event::Error each gain
#[serde(default, skip_serializing_if = "Option::is_none")]
reason: Option<EndReason>,
```

PROTOCOL.md: the `turn.cancel` row changes from `content.error = "cancelled"` to
`content.end = "cancelled"` (the text stays, undocumented as a contract).

#### Daemon changes

- `claude.rs`, `CliEvent::Result` and `parse_line` (`:143-149`, `:243-249`): also read `subtype` and
  `api_error_status` (as a number; anything else is `None`).
- `claude.rs`, new pure function `fn classify(is_error, api_status) -> EndReason`, used in the
  `Result` arm (`:705-746`). Pure, so it is unit-tested without a process.
- `claude.rs`, `Turn::fail(msg)` (`:762`) becomes `fail(reason, msg)`. Three callers: spawn failure
  (`:519`), cancelled (`:603`), exited without result (`:609`). `supervise` (`:443`) sets `internal`.
- `store.rs`, `fail_streaming_nodes` (`:166-170`): set `daemon_restarted`.

#### Migration

Same file as (b). This is the one place a string match is right: it converts old text once.

```sql
UPDATE nodes SET content_json = json_set(content_json, '$.end', CASE
    WHEN status = 'done' THEN 'completed'
    WHEN json_extract(content_json, '$.error') = 'cancelled' THEN 'cancelled'
    WHEN json_extract(content_json, '$.error') = 'daemon restarted mid-turn' THEN 'daemon_restarted'
    WHEN json_extract(content_json, '$.error') LIKE 'failed to start %' THEN 'spawn_failed'
    WHEN json_extract(content_json, '$.error') LIKE 'claude exited without a result%' THEN 'crashed'
    WHEN json_extract(content_json, '$.error') LIKE 'turn task failed%' THEN 'internal'
    ELSE 'cli_error' END)
WHERE role = 'assistant' AND status IN ('done', 'error');
```

Without it, turns stopped before the upgrade would show as failed once the UI drops its text match.

#### Failure modes

- **The error shapes are unverified.** No fixture has `is_error: true`. If `api_error_status` is not a
  number, or an overload arrives some other way, the turn is classed `cli_error` and the text is still
  shown. Degraded, not broken.
- The CLI retries overloads itself before giving up (**unverified** how long, and whether it writes a
  `system` line while doing so). During that time the node is just `streaming`. A live "retrying"
  state is out of scope.
- A subscription usage limit may not carry a 429 (**unverified**). It would be `cli_error` with the CLI's text.

#### Tests

- Unit, `claude.rs`: a table test for `classify`; `parse_line` on a result line with
  `api_error_status: 529` and with a non-number.
- `tests/daemon.rs`, `Env::synthetic` (`:38`, lines written by the test, which is not hand-editing a
  fixture): an error result with status 529 → node `error`, `end = overloaded`, `api_status = 529`,
  `result` event has `reason`.
- Existing tests gain one assertion each: cancel (`:914`) `cancelled`; crash (`:890`) `crashed`;
  spawn failure (`:666`) `spawn_failed`; restart (`:415`) `daemon_restarted`; a normal turn (`:298`) `completed`.
- Migration test from (b) also checks the `end` backfill.
- New recorded fixture, to verify the shape with the real CLI: `fixtures/claude/api_error.ndjson`,
  one turn with an invalid `--model`. It should cost nothing. Whether that produces a `result` line
  or a bare exit is **unverified**; either answer is worth knowing. A real 529 cannot be recorded on demand.

### (c2) What happened to a tool's permission

#### Behaviour

The daemon already knows the answer to every request it bridged. It writes that on the tool call.

| `permission.outcome` | Set when |
|---|---|
| `pending` | the CLI asked, nobody has answered |
| `allowed` | `allow`, `allow_always`, or auto-allowed from "allow always" memory |
| `denied` | `deny`, or `defer` (v0 treats it as deny) |
| `timed_out` | the deadline denied it |
| `cancelled` | the turn ended or was stopped first |

A tool that never asked (covered by the user's own Claude allow rules) has `permission: None`.

#### Protocol

```rust
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOutcome { Pending, Allowed, Denied, TimedOut, Cancelled, #[serde(other)] Unknown }

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ToolPermission {
    pub outcome: PermissionOutcome,
    /// Unix ms.
    pub requested_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<i64>,
}

// ToolCall gains            permission: Option<ToolPermission>          (default, omitted when None)
// PermissionRequest gains   tool_use_id: Option<String>                 (default, omitted when None)
// Event::PermissionResolved gains, all defaulted:
//     tool_use_id: Option<String>, outcome: Option<PermissionOutcome>, resolved_at: Option<i64>
```

`PermissionResolved.allowed` and `.reason` stay; `reason` becomes display text only.

#### Daemon changes (permission bridge: hands-on)

The turn task owns the in-memory node and writes all of `content_json` on every save
(`Turn::save`, `claude.rs:781`). So `permissions.rs` must not write the node itself: the turn's next
save would overwrite it. The answer has to come back to the turn.

- `claude.rs`: `AskLine` and `parse_line` (`:153-160`, `:228-238`) keep `request.tool_use_id`.
- `claude.rs`, `CanUseTool` arm (`:691-701`): find the tool by id, set `permission = pending`, save.
- `permissions.rs`: `Pending` (`:29-34`) already holds the turn's stdin sender "so whoever resolves it
  needs no other handle". Add a second sender next to it, to the turn, carrying
  `(tool_use_id, outcome, resolved_at)`. `resolve` (`:174-213`) and the auto-allow branch of
  `on_request` (`:94-105`) send on it and put the same three values on `PermissionResolved`.
  `resolve` takes the outcome as an enum, not the `reason: &str` it takes now.
- `claude.rs`, `Turn::run` reader loop (`:564-582`): a third `select!` arm receives it, updates the tool, saves.
- Turn end (`:583-589`) and `fail_streaming_nodes`: any tool still `pending` becomes `cancelled`.
- No change to what is allowed or denied, and no new way to answer a request. The bridge only reports more.

#### Migration

None. Old tool calls have `permission: None`; an old denied tool shows as a plain failed tool.

#### Failure modes

- The `control_request` has no `tool_use_id`, or names a tool the node does not have (a subagent's tool:
  `parse_line` drops subagent `assistant` lines, `claude.rs:171-173`, but their requests still arrive).
  Then nothing is annotated and the request works as today.
- The answer arrives after the reader loop ended. The turn-end sweep has already marked it `cancelled`;
  the late message is dropped with the channel.
- A deny made by the user's own Claude deny rules never reaches the bridge, so `permission` is `None`
  and the tool is a plain failed tool. The CLI's `tool_result_meta.permission_decision` could cover
  this later. Its shape for that case is **unverified**; not in this plan.

#### Tests

All in `tests/daemon.rs`, existing fixtures:

- `deny_ends_turn_gracefully` (`:435`): the Write tool ends `denied` with `resolved_at >= requested_at`;
  the `control_request` and `permission_resolved` events carry the tool's id.
- `unanswered_request_is_denied_after_timeout` (`:516`): `timed_out`.
- `allow_always_auto_allows_next_request` (`:548`): the second call is `allowed` and was never `pending` in any event.
- `ask_user_question_answers_pass_through` (`:486`): `allowed`.
- `cancel_during_pending_permission_then_new_turn_works` (`:914`): `cancelled`.
- `text_is_saved_at_block_end_while_a_permission_is_pending` (`:829`): `node.list` mid-wait shows `pending`.
- A synthetic request with no `tool_use_id`: the turn still completes.

### ADR (c)

No: no SPEC §4 decision changes and approvals behave the same. Because c2 touches the permission
bridge, it gets its own commit and review.

### Effort (c)

c1: S, about half a day including the migration. c2: M, about half a day to a day; the channel in
`permissions.rs` and the third `select!` arm are the review hotspots.

### Owner questions (c)

1. Keep `status: error` for a stopped turn and add `end: cancelled` (recommended, additive), or add a
   real `NodeStatus::Cancelled`? The second reads better but changes every status match in the UI and the stored text values.
2. Is the reason list right for what the UI wants to show? In particular: are `overloaded`,
   `rate_limited` and `auth` worth separate values, or is `api_error` plus `api_status` enough?
3. May I spend one near-free real turn to record `api_error.ndjson` (and try a resume of a made-up
   session id for (a))? Both should fail before any model call, but I have not proven that.

---

## Recommended order

Each step is one commit: protocol type → test → PROTOCOL.md → your review.

0. **Spike** (needs question (c) 3): record an error result and a missing-session resume from the real
   CLI. Settles most "unverified" items before any type is fixed.
1. **(c1) + node `finished_at`**: `EndReason`, `content.end`, `content.api_status`,
   `content.finished_at`, `reason` on the two events, migration 0002 with both backfills. Smallest
   step, removes three string matches.
2. **(b) tool times**: `ToolCall.started_at` / `finished_at`, event fields, `Default` on `ToolCall`.
3. **(c2) tool permission**: `tool_use_id` on the request, `ToolCall.permission`, typed
   `PermissionResolved`. After step 2 because it completes the tool run-time rule.
4. **ADR 0005, then (a) `turn.resend`**. Last because it needs your decision, and because the UI's
   retry button wants `content.end` from step 1 to know when to appear.
5. Optional, separate: resume-miss fallback.

Steps 1 to 3 are independent of the decision in (a) and can start now. After step 3, re-record the
tapes `deny`, `fork` and `stream-allow` in `fixtures/tapes/` (they replay a denied Write and carry
none of the new fields) and regenerate `long-stream`.

## UI fakes that can be deleted afterwards

| After step | Delete | Use instead |
|---|---|---|
| 1 | `was_cancelled` text match (`derive.rs:713`) and `message == "cancelled"` (`state.rs:856`) | `content.end == cancelled`, `Event::Error.reason` |
| 1 | `UiState::turn_ms` (`derive.rs:38`) and the turn half of `Live::apply_event` (`views/live.rs:181-187`, `:208-231`) | `content.finished_at - created_at`. Keep only the "just ended" linger, which is UI state. |
| 1 | `"turn failed: <first line>"` as the only failure detail (`state.rs:836-843`) | `reason` picks the wording; the text stays as detail |
| 2 | `Live::tool_started` and `UiState::tool_ms` (`views/live.rs:63,189-207`, `derive.rs:36`) | `ToolCall.started_at` / `finished_at` |
| 3 | "a tool of a reply that asked gets no time" (`views/live.rs:194-198`) | run time from `permission.resolved_at` |
| 3 | "rejected" = result text contains "denied" (`derive.rs:902`) | `permission.outcome` is `denied` or `timed_out` |
| 3 | `waits` = same tool name and equal input (`derive.rs:881-883`) | `permission.outcome == pending`, or `PermissionRequest.tool_use_id` |
| 3 | status line built from `PermissionResolved.reason` text (`state.rs:811-816`) | `outcome` |
| 4 | nothing to delete; unblocks the Retry row and edit (`port-map-2.md` #3b, `port-map.md` §7 #9) | `turn.resend`, `content.resend_of` |

`ToolState::Stopped` (`derive.rs:915`: no result and the turn is over) is a real derivation and stays.

## Unverified, in one place

- What the CLI's `result` line looks like on an API error: the type of `api_error_status`, the
  `subtype` and `terminal_reason` values, whether a 529 produces a `result` at all.
- How the CLI behaves while it retries an overload, and how a subscription usage limit is reported.
- What `claude -p --resume <id>` does when the session's transcript is missing (exit code, stderr, any stdout).
- Whether and when Claude deletes old transcripts on its own.
- `tool_result_meta` for a deny that comes from the user's own Claude rules.
- That the SQLite bundled with rusqlite 0.43 has `json_set` / `json_extract` (the migration test settles it).
- Line numbers are from `bc51b1a` and will drift.
