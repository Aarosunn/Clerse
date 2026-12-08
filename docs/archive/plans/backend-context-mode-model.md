# Backend plan: context breakdown, permission mode, model + effort per turn

Date: 2026-11-29 · Status: built (ADR 0006); archived 2026-12-07 · Repo at `bc51b1a` · CLI checked: `claude` 2.1.332

Covers port-map-2 rows 13, 21, 22 and its §5 ("blocked on protocol"), port-map §7 (#13 effort column, #17 mode pill).
All three touch the protocol and the claude driver, so each is hands-on work (CLAUDE.md): type → test → PROTOCOL.md → owner review.

## How to read the evidence tags

| Tag | Meaning |
|---|---|
| **[code]** | Read in this repo; file and function named. |
| **[fixture]** | Seen in `fixtures/claude/*.ndjson` (real 2.1.332 captures). |
| **[help]** | Printed by `claude --help` (2.1.332) during this planning run. |
| **[schema]** | Schema text embedded in the installed CLI binary, found by a read-only byte search of `~/.local/share/claude/versions/2.1.332`. No process was started and no credential file was read. It shows what the CLI *declares*, not that `-p` mode behaves that way. |
| **[UNVERIFIED]** | A guess. Must be checked before code depends on it; each one has a check listed. |

No real prompt was run for this plan.

## Summary

| | Feature | Recommendation | ADR | Effort (backend) |
|---|---|---|---|---|
| c | Model + effort per turn | Do first. Two optional fields on `turn.send`, two CLI flags, both in `--help`. | Note in ADR 0005 (changes ADR 0004 D9) | S |
| a | Context breakdown | Ask the turn's own process for `get_context_usage {detail:"summary"}` right after `result`, store the answer per assistant node, serve it with `context.usage`. | Not required; record as a backend change in ADR 0005 | M |
| b | Permission mode pill | Ship `ask` and `plan` only. Drop `bypass`. Rename the pill's "auto" to "ask". | **Yes, ADR 0005** (replaces ADR 0004 B1's "always manual") | M |

Two existing bugs found on the way (details in §A.9 and §C.6):
- The context bar over-counts on any turn with a tool call, and uses a fixed 200k window.
- `global/model` reaches the CLI's argv with no validation.

---

## C. Model and effort per turn (do first)

### C.1 Behaviour
- The picker's model and effort level travel with the turn. Today the picker only edits the `global/model` setting (ADR 0004 D9), and effort is sent nowhere (port-map-2 row 22, E9).
- Precedence for the model: `turn.send.model` → `global/model` setting → the CLI's own default. Effort: `turn.send.effort` → nothing passed (the CLI and the user's own settings decide).
- The choice is stored on the turn's **user** node. A thread's picker shows the nearest ancestor user node's choice, so "per thread" needs no daemon state: the UI resends the choice each turn.
- The assistant node keeps recording the model the CLI actually reported (`system/init`), as today.

### C.2 Protocol (sketch)
```rust
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Effort { Low, Medium, High, Xhigh, Max }   // exactly the CLI's words

/// What the user chose for one turn. All optional: an old client sends none.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct TurnOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,     // part B; same struct, lands with B
}

#[serde(rename = "turn.send")]
TurnSend { node_id: NodeId, prompt: String, #[serde(flatten)] options: TurnOptions },
```
Wire: `{"id":4,"method":"turn.send","params":{"node_id":1,"prompt":"hi","model":"opus","effort":"high"}}`.
The line without the new fields stays valid (socat lines in PROTOCOL.md keep working).

`NodeContent` gains `effort` and `permission_mode` (optional, omitted when empty). `NodeContent.model` already exists; its meaning becomes: user node = model asked for, assistant node = model the CLI reported.

Trap: `#[serde(flatten)]` inside a variant of an adjacently tagged enum (`tag = "method", content = "params"`) is expected to work **[UNVERIFIED until it compiles and round-trips]**. If it misbehaves, inline the three fields in `TurnSend`; nothing else changes.

### C.3 Daemon changes
| File | Change |
|---|---|
| `clerse-protocol/src/lib.rs` | `Effort`, `TurnOptions`, `TurnSend.options`, two `NodeContent` fields, tests. |
| `clerse-daemon/src/ipc.rs` `dispatch` (line 245) | Pass `options` to `claude::start_turn`. |
| `clerse-daemon/src/claude.rs` `start_turn` (312) | Validate the model (C.6). Model = `options.model` or `setting_str(app, "model")` (line 404, unchanged fallback). Write the three choices into the user node's content in both branches (draft filled / new user child). |
| `clerse-daemon/src/claude.rs` `command` (36) | Take `effort: Option<Effort>`; add `--effort <level>` when set. `--model` already exists. |

### C.4 Storage
No SQL migration. `nodes.content_json` is a JSON blob and the new fields have serde defaults, so old rows load unchanged.

### C.5 CLI inputs relied on
| Input | Evidence |
|---|---|
| `--model <model>`: "Model for the current session. Use an alias … or a model's full name." | **[help]**, already used **[code]** `command` |
| `--effort <level>`: "Effort level for the current session (low, medium, high, xhigh, max)" | **[help]** |
| `system/init.model` reports the model in use | **[fixture]** all six; parsed by `parse_line` |
| No thinking-budget flag exists; effort is the only knob | **[help]** (no such flag listed). A `set_max_thinking_tokens` control request exists **[schema]**; not needed. |
| `--model` on `--resume … --fork-session` switches the model for that turn | **[UNVERIFIED]**. Check: the resumed turn's `init.model`. |
| `--effort` is honoured on a resumed session | **[UNVERIFIED]** and not observable today: fixture `init` lines keep only `cwd, model, session_id`. Check: record one turn keeping all `init` keys and look for an effort field. |
| Every model accepts every effort level | **[UNVERIFIED]**. Unknown whether the CLI rejects or clamps (for example `max` on haiku). |

### C.6 Failure modes
- **Bad model or unsupported effort**: the CLI exits early or returns an error result. Both paths exist: `Turn::run` reports "claude exited without a result (…) stderr: …" and the node ends `error`. Nothing new needed.
- **Model string as an argument** (trust boundary: the socket is the whole API). The model is its own argv element, so there is no shell injection. A value starting with `-` is probably taken as the value of `--model` rather than as a flag **[UNVERIFIED]**. Validate anyway in one shared function: 1–100 characters, no whitespace or control characters, must not start with `-`; else `bad_request`.
- **Existing gap, same root cause**: `global/model` from `settings.set` goes to argv unchecked today (`setting_str` → `command`). Run the same check on it.
- **Switching model mid-thread** throws away the prompt cache for that turn: slower and dearer first reply. Not an error; worth a hint in the picker.
- **Requested vs actual differ** (alias resolves, or the CLI falls back): both are stored (user node vs assistant node), so the UI can show it.

### C.7 Tests (fake-claude; no fixture needed, flags are argv only)
- Protocol: `turn.send` without options parses; with `model` + `effort` round-trips; `"effort":"ultra"` is a parse error.
- `claude.rs` unit, next to `command_scrubs_credentials_and_forks_on_resume`: `--effort high` and `--model opus` present when set, absent when not; the model check rejects `""`, `"-p"`, `"a b"`, 200 characters.
- `tests/daemon.rs`, using `env.log()` (fake-claude logs its argv):
  - a second turn's argv line holds `--resume <sid> --fork-session`, `--model`, and `--effort` together;
  - the turn field beats `global/model`; with no field the setting is used;
  - the user node keeps the choices across `env.restart()`;
  - model `"-p"` → `bad_request`, and no node is left `streaming`.
- Real semantics (model really switches on resume, effort accepted): one owner-run smoke, two haiku-priced turns. Until then the two rows above stay **[UNVERIFIED]**.

### C.8 ADR, effort, owner questions
- ADR: not a SPEC §4 change. It does change ADR 0004 D9 ("the model picker edits `global/model`"), so note it in ADR 0005.
- Effort: **S**.
- Questions:
  1. Keep `global/model` as the default for new threads, with the turn field on top? (Recommended: yes.)
  2. A fork inherits the parent thread's model and effort? (Recommended: yes; it falls out of "nearest ancestor user node".)
  3. Is a global default effort wanted? (Recommended: no, until missed.)
  4. Model list in the picker: fixed aliases in the UI now. The CLI has a `list_models` control request **[schema]**; skip until the fixed list annoys.

---

## A. Context breakdown panel

### A.1 Behaviour
- When a turn's `result` arrives, the daemon asks that same `claude` process for its context usage, stores the answer against the assistant node, and tells clients.
- The panel shows the snapshot of the thread's last finished assistant node: "as of the end of the last turn". A child turn forks that session, so this is the context the next turn starts from.
- No snapshot (turn failed or cancelled, CLI did not answer, node older than this feature): `context.usage` returns `null` and the panel falls back to the header-only view (port-map-2 row 13, "UI*").
- No extra process, no extra prompt, no token-count calls (see `detail` below).

### A.2 Data flow
```
claude stdout: {"type":"result",…}
  → Turn::handle marks the node done, frees the turn slot, emits `result` (as today)
  → Turn::run writes to stdin:
      {"type":"control_request","request_id":"clerse-ctx-<node id>",
       "request":{"subtype":"get_context_usage","detail":"summary"}}
  → reader keeps reading stdout for at most 3 s
claude stdout: {"type":"control_response","response":{"request_id":"clerse-ctx-<node id>","subtype":"success","response":{…}}}
  → store raw answer for the node → emit `context_usage` event → close stdin (process exits as today)
```
`detail` must be sent explicitly. The CLI's default is `full`, which "counts each category with the token-count API" (network calls). `summary` "answers from the last response's usage and local estimates without the per-category token-count calls" **[schema]**.

### A.3 Protocol (sketch)
```rust
/// → `ContextUsage`, or `null` when the node has no snapshot.
#[serde(rename = "context.usage")]
ContextUsage { node_id: NodeId },

// Event, to the node's project subscribers. Small on purpose: every event is also a DB row.
ContextUsage { node_id: NodeId, total_tokens: u64, max_tokens: u64 },

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextUsage {
    pub node_id: NodeId,              // the assistant node whose turn end this describes
    pub captured_at: i64,             // unix ms
    pub model: String,
    pub total_tokens: u64,
    pub max_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_threshold: Option<u64>,
    pub categories: Vec<ContextCategory>,   // CLI order; the UI sorts
}
pub struct ContextCategory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,           // CLI row id, passed through ("memory_files", "skills", …)
    pub name: String,                 // CLI's English label, display only
    pub tokens: u64,
    pub kind: ContextKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ContextItem>,      // the chevron rows
}
#[serde(rename_all = "snake_case")]
pub enum ContextKind { Used, Free, Buffer, Deferred, #[serde(other)] Other }
pub struct ContextItem { pub name: String, pub tokens: u64 }
```
The daemon normalises the CLI answer into this, so a client never depends on CLI field names. The preview's rows map directly: "Free" = `kind: free`, "Reserved for auto-compact" = `kind: buffer`.

### A.4 Daemon changes
| File | Change |
|---|---|
| `claude.rs` `parse_line` (163) | New arm for `"control_response"` → `CliEvent::ControlResponse { request_id, response: Option<Value> }` (`None` for `subtype: "error"`). Today that line type is ignored. |
| `claude.rs` `Turn::run` reader loop (561–591) | On `finished`: do not `break` at once. Send the request on `tx`, set a 3 s deadline, keep the `select!` going with a `sleep_until(deadline)` arm. Break on the matching response or the deadline. `tx` must stay alive until then, or stdin closes and the CLI may drop the request (binary text: "get_context_usage still pending at teardown" **[schema]**). |
| `claude.rs` (pure fn, by `tool_result_text`) | `context_usage(raw: &Value, node_id, captured_at) -> Option<ContextUsage>`. Defensive: a missing field skips that row, an unknown `kind` → `Other`, never an error. Attaches item lists by row `id`: `memory_files` ← `memoryFiles[]`, `skills` ← `skills.skillFrontmatter[]`, `custom_agents` ← `agents[]`, `mcp_tools` ← `mcpTools[]`, `system_tools` ← `systemTools[]`, messages ← `messageBreakdown`. |
| `ipc.rs` `dispatch` | `Call::ContextUsage` → load raw → normalise → `to_value`. Unknown node → `not_found`. |
| `bin/clerse-fake-claude.rs` (the `result` branch, 82–85) | While draining stdin after `result`: a `control_request` line gets a `control_response`. Body = the file named by `FAKE_CLAUDE_CONTEXT` (success) or, when unset, `subtype: "error"`. So existing tests get an instant answer and no added wait. |

Ordering detail: `Turn::handle` already frees the turn slot at `result` (`self.busy = None`), so a new turn can start while the old process spends up to 3 s answering. Two `claude` processes then overlap briefly; the old one is idle and each has its own forked session.

### A.5 Storage and caching
- **Cache key = assistant node id.** A finished node's context never changes (children fork the session), so a snapshot is never invalidated.
- Store the raw CLI answer (minus `gridRows`, a terminal drawing grid; capped at 256 KB), not the normalised form. The normaliser can then improve without re-recording.
- Where: reuse the `settings` table, scope `node:<id>`, key `context_usage`, through the existing `Store::get_setting` / `set_setting`. No migration, primary-key lookup. Routine call, noted: any client can overwrite it with `settings.set`, which is acceptable for display-only data because the normaliser must distrust the shape anyway. Upgrade path: a `context_usage` table (migration `0002`) if pruning or queries are ever needed.
- Not the `events` table: it has no index on `node_id` and holds one row per text delta, so a lookup would scan it.

### A.6 When to refresh
| Moment | Action |
|---|---|
| Turn ends with a `result` | Capture once (daemon). |
| `context_usage` event arrives | UI updates the context bar from `total_tokens / max_tokens`; refetches the panel if it is open on that thread. |
| Panel opens | `context.usage {node_id: thread's last done assistant node}`. |
| Fork | Nothing. The new thread shows its parent's snapshot until its first turn ends. |
| Timer, focus, model change | Nothing. |

Known staleness: memory files, skills or MCP config edited between turns show up only after the next turn. The panel should say "as of last turn". A manual "refresh" needs a prompt-less process on a resumed session **[UNVERIFIED]**: not planned.

### A.7 CLI inputs relied on
| Input | Evidence |
|---|---|
| Request `{subtype: "get_context_usage", detail?: "summary" \| "full"}`, default `full` | **[schema]** |
| Response fields: `categories[{id?, name, tokens, color, isDeferred?, kind}]`, `totalTokens`, `maxTokens`, `rawMaxTokens`, `percentage`, `gridRows`, `model`, `memoryFiles[{path,type,tokens}]`, `mcpTools[{name,serverName,tokens,isLoaded?}]`, `agents[{agentType,source,tokens,…}]`, `isAutoCompactEnabled`, `apiUsage` (nullable); optional `skills{…, skillFrontmatter[{name,source,tokens,…}]}`, `systemTools[]`, `systemPromptSections[]`, `mcpInstructions[]`, `slashCommands{}`, `autoCompactThreshold`, `messageBreakdown{…}` | **[schema]** |
| `kind` ∈ `used, free, buffer, deferred`; row `id` ∈ `system_prompt, system_tools, mcp_tools, mcp_instructions, mcp_tools_deferred, system_tools_deferred, custom_agents, memory_files, skills, …`. The CLI's own note: classify on `kind` and `id`, never on the English name; treat unknown values as absent | **[schema]** |
| Reply envelope `{"type":"control_response","response":{"request_id","subtype":"success","response":{…}}}` | **[schema]** for the inner part; the envelope mirrors what the daemon itself sends (`permissions.rs control_response`). CLI → host direction **[UNVERIFIED]** |
| `claude -p` answers a host control request after `result`, before stdin closes | **[UNVERIFIED]**. The whole design rests on this. |
| `summary` makes no network call | **[schema]** wording only; **[UNVERIFIED]** in practice |
| Exact id of the messages row (text was cut at `message…`) | **[UNVERIFIED]** |

### A.8 How to verify safely (in this order; stop at the first failure)
1. **Done here**: the schema read above. Read-only.
2. **Zero-prompt probe, owner runs it** (starts the real CLI, sends no user message, so no model turn). In an empty temp directory, with the same env scrub as `command()`:
   `printf '%s\n' '{"type":"control_request","request_id":"probe-1","request":{"subtype":"get_context_usage","detail":"summary"}}' | claude -p --input-format stream-json --output-format stream-json --verbose --permission-mode manual`
   Expected **[UNVERIFIED]**: one `control_response` line, then exit at end of input with no `result`. This confirms the envelope and that `-p` answers at all. It does not confirm the "after `result`" timing.
3. **Build capture only** (A.4 without the normaliser): the daemon stores whatever JSON comes back. All tests use fake-claude.
4. **One real turn, owner runs it** (`scripts/smoke-real.sh`, haiku; the existing fixtures cost about $0.006 a turn). Read the stored raw answer from SQLite. This is the recording and it settles the timing question.
5. **Sanitise by script** into `fixtures/claude/context_usage.json`. The answer holds absolute paths of memory files, skills and agents under the home directory; replace them the way the existing fixtures use `/tmp/clerse-fixture-proj`. CLAUDE.md: never hand-edit, re-record. No recording script is in the repo today (`scripts/` has `e2e-fake`, `measure`, `shot`, `smoke-real`), so this step adds a small one.
6. **Write the normaliser** against that fixture.

If step 2 or 4 shows the CLI does not answer: stop. The fallback is the header-only panel plus the UI fix in A.9.

### A.9 Failure modes
- **No answer** (older CLI, or the timing guess is wrong): the 3 s deadline passes, no snapshot, `context.usage` → `null`. The existing 10 s `child.wait` timeout and `KillGroup` still bound the process.
- **Error answer**: same as no answer, without the wait.
- **Shape drift in a later CLI**: the normaliser skips what it cannot read; the raw answer is kept.
- **Client asks before the snapshot lands**: `null` first, then the event.
- **Daemon stops inside the 3 s window**: the snapshot is lost; the turn itself is already saved.
- **Large answer** (hundreds of skills): capped (A.5).
- **Privacy**: the payload holds local file paths, no credentials **[schema]**. It stays in the 0600 database and on the user's own socket.
- **Existing bug this fixes, root cause**: `views/live.rs context_tokens` adds up `result.usage`, which is the sum over every API call of the turn, and `derive.rs CONTEXT_MAX` is a fixed 200 000. In `fixtures/claude/allow.ndjson` (two API calls) the bar gets 81 260 tokens; the last call's real context is about 42 263; the window reported by `modelUsage.contextWindow` is 1 000 000 **[fixture]**. The `context_usage` event carries the right pair. UI-only stopgap, no protocol change: use the last entry of `usage.iterations`, which `Event::Result.usage` already carries.

### A.10 Tests
- `claude.rs` unit: `parse_line` on a success and an error `control_response`; an unrelated `request_id` is ignored by the turn.
- `claude.rs` unit: normaliser on `context_usage.json` (totals, kinds, items attached by id); on `{}` and on junk → `None` or empty rows, no panic.
- `tests/daemon.rs` (wrapper script sets `FAKE_CLAUDE_CONTEXT`):
  - a turn ends → `context_usage` event → `context.usage` returns the snapshot; `env.log()` shows the request line on stdin **after** the prompt, with `"detail":"summary"`;
  - fake answers `error` → `context.usage` is `null`, the node is `done`;
  - a second `turn.send` straight after `result` is not `busy`;
  - the snapshot survives `env.restart()`;
  - one slow test (about 3 s) where the fake never answers: the turn task still ends.
- Protocol: round-trip for the new call, event and records.

### A.11 ADR, effort, owner questions
- ADR: not required by the rules (no SPEC §4 change). It is the first time the daemon *sends* a control request to the CLI, so record it as a backend change in ADR 0005.
- Effort: **M** (driver loop change is the hotspot; the rest is plumbing).
- Questions:
  1. Is `summary` precision enough? (`full` means token-count network calls on every turn end; recommended: no.)
  2. Is an idle `claude` process lingering up to 3 s after each turn acceptable?
  3. Approve the zero-prompt probe (step 2) and one haiku turn for the recording (step 4)?
  4. Settings-table storage, or a proper table now?

---

## B. Permission mode pill

### B.1 What the CLI modes are
`--permission-mode` choices **[help]**: `acceptEdits, auto, bypassPermissions, manual, dontAsk, plan`. Meanings in the CLI's own words **[schema]**; `manual` is the flag's alias for `default` **[schema]**.

| CLI mode | CLI's description | Does every approval reach our bridge? |
|---|---|---|
| `manual` / `default` | "Standard behavior, prompts for dangerous operations" | **Yes.** Tools not covered by read-only handling or the user's own allow rules arrive as `can_use_tool` **[fixture]** `deny`, `ask`; ADR 0004 B1 smoke. |
| `plan` | "Planning mode, no actual tool execution" | Stricter than `manual`. How the plan approval arrives: **[UNVERIFIED]**. |
| `acceptEdits` | "Auto-accept file edit operations" | **No.** The CLI approves edits itself. |
| `auto` | "Use a model classifier to approve/deny permission prompts" | **No.** This is the exact case B1 fixed (owner's `defaultMode: "auto"` wrote a file with no card). |
| `dontAsk` | "Don't prompt for permissions, deny if not pre-approved" | Never asks; nothing unapproved runs, but the user is never asked either. |
| `bypassPermissions` | "Bypass all permission checks (requires allowDangerouslySkipPermissions)" | **No.** Needs `--dangerously-skip-permissions` or `--allow-dangerously-skip-permissions` **[help]**: forbidden by CLAUDE.md. |

### B.2 What each pill state can honestly mean
| Pill (preview) | Preview hint | Proposal |
|---|---|---|
| auto | "safe actions auto-approved, risky ones ask" | That sentence already describes CLI `manual`, which is what the daemon runs today. It is **not** CLI `auto`. Keep the behaviour, **rename the label to "ask"** so nobody maps it to the classifier mode later. No backend change. |
| plan | "read-only, proposes before changing" | `--permission-mode plan` for that turn. Allowed by the hard rules only if the three checks in B.6 pass. |
| bypass | "no prompts" | **Drop it** (recommended). See B.3. |

### B.3 "bypass" against the hard rule
CLAUDE.md: "Every tool approval goes through the permission bridge. Never pass `--dangerously-skip-permissions` or auto-allow tools the user didn't approve."

| Option | What it is | Verdict |
|---|---|---|
| 1. Drop | Pill has two states: ask, plan. | **Recommended.** Nothing to defend. |
| 2. Use what exists | `allow_always` already auto-allows one tool per project until the daemon restarts (`permissions.rs`, `always` set). Pressing "a" on the first Edit and Bash cards gives most of the comfort. | Zero work; point users here. |
| 3. "Allow all" answered by the bridge | CLI stays in `manual`. Every request still arrives as `can_use_tool`; the bridge answers `allow` at once and emits `permission_resolved` with a reason, so each one is logged and countable. Honest name: "allow all", not "bypass": nothing is skipped, the bridge answers. | Only with an ADR **and** the owner rewording the hard rule himself (is switching the mode an approval of every later tool?). Limits it would need: per turn only, never stored as a default, never from `global` settings; questions, plan approvals and `requires_user_interaction` requests still ask. Extra risk from ADR 0003: any same-user process, including the agent's own Bash, can reach the socket, so one `turn.send` with this mode would start an unattended turn. Not before socket trust is tightened. |
| 4. CLI `bypassPermissions`, `auto`, `acceptEdits` | The CLI decides, the bridge is not asked. | **Never**: breaks the hard rule as written. |

### B.4 Per thread or per turn
- **On the wire: per turn.** One `claude` process per turn, and the daemon has no thread concept (threads are the UI's fork heads, ADR 0004 D6). The mode is a spawn flag.
- **For the user: per thread**, with no daemon state: the mode is stored on the turn's user node (same as C), and the UI shows the nearest ancestor's mode and resends it.
- A click during a running turn applies to the next turn. The CLI has a `set_permission_mode` control request **[schema]**; not used: one more thing that could move the mode away from what the daemon set.
- Absent field = `ask` = `manual`. Old clients behave exactly as today.

### B.5 Protocol and daemon changes
```rust
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode { #[default] Ask, Plan }
// rides in TurnOptions.permission_mode (C.2); stored in NodeContent.permission_mode
```
A closed enum on purpose: `"bypass"`, `"auto"` or any other string fails to parse → `bad_request`. No client string is ever passed through to `--permission-mode`.

| File | Change |
|---|---|
| `claude.rs` `command` (lines 48–52) | The fixed `"manual"` becomes `match mode { Ask => "manual", Plan => "plan" }`. Keep the comment about the user's default mode. |
| `claude.rs` `start_turn` | Read `options.permission_mode`, store it on the user node. |
| `permissions.rs` `is_interactive` (66) | Add `ask.tool_name == "ExitPlanMode"`. Otherwise one "allow always" on a plan card would approve every later plan in the project unseen. |
| `permissions.rs` `allow_line` (241) | No change, and that is the point: the daemon never sends `updatedPermissions`, and `parse_line` drops `permission_suggestions` (the `deny` fixture carries `{type:"setMode", mode:"acceptEdits", destination:"session"}` **[fixture]**). So the daemon never asks the CLI to change mode. State this in the ADR. |

Storage: `NodeContent.permission_mode` in `content_json`, no migration.

### B.6 CLI inputs relied on, and the three checks plan mode must pass
| Input | Evidence |
|---|---|
| `--permission-mode plan` and `manual` are accepted | **[help]** |
| The explicit flag beats the user's `permissions.defaultMode` | ADR 0004 B1 smoke (for `manual`) |
| (1) In plan mode no write or command runs before approval | **[UNVERIFIED]** |
| (2) The plan approval reaches the bridge, expected as `can_use_tool` with `tool_name: "ExitPlanMode"` and the plan text in `input` | **[UNVERIFIED]** |
| (3) After we answer `allow` (no `updatedPermissions`), later writes in the same process still ask | **[UNVERIFIED]** |

How to check: the owner records `fixtures/claude/plan.ndjson` with the real CLI in plan mode (one haiku turn: "plan adding a file note.txt, then do it"), answering allow. The capture shows (2) and (3) directly. (1) needs the smoke run to look at the disk: the file must not exist before the approval. Fake-claude replays a capture whatever the answer (HUMAN.md known gap), so it proves wiring only.

If (2) fails (plan approval never reaches the bridge, or headless plan mode just ends the turn): plan mode still breaks no rule; the UI then treats the reply as the plan and the user sends the next turn in `ask`. If (3) fails: **do not ship plan mode.**

### B.7 Failure modes
- **A client sends an unknown mode**: parse error, `bad_request`, no turn starts.
- **Mode after approval**: the daemon keeps no state; the next turn uses whatever the client sends. If the UI keeps resending `plan`, every turn plans. Rule for the UI (owner question 2).
- **Plan card times out** (60 s default): the daemon denies, as for any request. Plans take longer to read than a Bash line; `permission_timeout_secs` is already a setting.
- **User's own allow rules** still let matching tools run unasked in `manual` (ADR 0004 B1, "not covered"). Whether they also apply in plan mode: **[UNVERIFIED]**; check (1) covers it.

### B.8 Tests
- `claude.rs` unit, replacing the single `manual` assertion in `command_scrubs_credentials_and_forks_on_resume` with a stricter one: for every `PermissionMode`, the flag value is in `{manual, plan}`, and the argv never contains `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`, `bypassPermissions`, `auto`, `acceptEdits`, `dontAsk`. This edits a safety assertion: show the diff to the owner (it becomes an allow-list, not looser).
- Protocol: `"permission_mode":"plan"` parses; `"bypass"` and `"auto"` do not.
- `tests/daemon.rs`: argv in `env.log()` has `--permission-mode plan` for a plan turn and `manual` otherwise; replaying `plan.ndjson`, the `ExitPlanMode` request reaches the client as `control_request`; after `allow_always` on it, a second plan turn still asks (pattern: `allow_always_is_never_remembered_for_questions`).

### B.9 ADR 0005 draft outline: "Per-turn permission mode"
1. **Context**: ADR 0004 B1 fixed the mode to `manual` after a real bridge bypass; the preview has an auto/plan/bypass pill; the CLI mode table (B.1); the CLAUDE.md hard rule quoted.
2. **Decision**:
   - closed enum `ask | plan`, mapped to `manual | plan`; per turn; stored on the user node; default `ask`;
   - the CLI modes `auto`, `acceptEdits`, `dontAsk`, `bypassPermissions` are never passed;
   - the daemon never sends `updatedPermissions` and never uses `set_permission_mode`;
   - `ExitPlanMode` is never remembered by "allow always";
   - the pill's "auto" is renamed "ask".
3. **Bypass**: rejected, with the options table (B.3) and what option 3 would need.
4. **Evidence**: `--help` output, the plan fixture, the smoke result for checks (1)–(3).
5. **Consequences**: B1's sentence "always `manual`" becomes "`manual` unless the user chose `plan`"; SPEC §4.4 (bridge mandatory) is unchanged; the test change in B.8.
6. **Also recorded here**: model + effort per turn (changes ADR 0004 D9) and the context-usage control request (first host → CLI control request).
7. **Open**: the mode after a plan is approved; the plan approval card (POST-V0 "Deferred").

### B.10 Effort and owner questions
- Effort: **M**. The code is small once C's plumbing exists; the weight is the ADR, the fixture and the smoke.
- Questions:
  1. Drop `bypass`? (Recommended: yes; `allow_always` covers the need.)
  2. After a plan is approved, does the thread's pill go back to "ask" by itself?
  3. Rename "auto" to "ask"?
  4. One haiku turn to record `plan.ndjson`, plus the smoke for check (1)?
  5. If option 3 is ever wanted: only the owner can reword the CLAUDE.md hard rule.

---

## Recommended order

| # | Step | Why here | Blocked on |
|---|---|---|---|
| 1 | **C: model + effort** (protocol → tests → PROTOCOL.md → review), including the model check for `global/model` | Flags are in `--help`, no fixture, smallest change; unblocks the picker already built (E9) and lays the `TurnOptions` plumbing B reuses | Owner review of the protocol change |
| 2 | Draft **ADR 0005** and get answers to B.10 and A.11 | Runs in parallel with 1; everything after waits on the owner | Owner |
| 3 | **A: context usage**, in the A.8 order: probe → capture → real recording → normaliser | Independent of B; fixes the wrong context bar | Probe + one recorded turn (owner) |
| 4 | **B: plan mode** (enum, flag, `ExitPlanMode` guard, tests) | Needs ADR 0005 accepted and checks (1)–(3) | ADR, `plan.ndjson`, smoke |
| – | `bypass` | Not planned | – |

Any time, separately (UI only): the context bar stopgap from A.9.

Each step ends with the usual checks (`cargo test --workspace`, clippy `-D warnings`, `cargo fmt --check`), a PROTOCOL.md update, and a run record in `docs/PROGRESS.md`.
