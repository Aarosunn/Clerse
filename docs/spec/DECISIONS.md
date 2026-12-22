# Decisions (ADRs)

One entry per decision, numbered; code cites them ("ADR 0013", "D6", "#2", "amendment"). To add one: take the next number, write a short entry (date, status, rule, why, limits). When a decision changes, edit its entry to the current rule and say what it replaced and when. Full original texts of 0001-0022: `git show a5f4bdb6:docs/decisions/<file>`.

## ADR 0001: Rust daemon + GPUI client (replaces Tauri/React)
2026-11-26 · accepted (pending owner review)

`clerse-protocol` (serde), `clerse-daemon` (store, driver, permission bridge, socket), `clerse-ui` (GPUI). The daemon has no UI dependency; the UI reaches it only over the socket (one test starts a real daemon as a dev-dependency, still over the socket). Deviations from the first SPEC, checked on `claude` 2.1.332:
- #1 AskUserQuestion is an ordinary `can_use_tool` request: `allow` with `updatedInput.answers = {question: label}`. No hook.
- #2 Resume always adds `--fork-session` (two branches on one session would share a transcript). ADR 0009: a turn continuing a live process shares its session id; every spawn still forks.
- #3 `nodes.status` is draft|streaming|done|error; a node left `streaming` becomes `error` at daemon start.
- #4 Integer ids, unix-ms UTC times.
- #5 One turn at a time: replaced by ADR 0008. #6 bezel's gpui fork: moot (ADR 0002). #7 Unix socket: Linux and macOS, Windows deferred. #8 "Allow always" in memory: replaced by ADR 0012.

## ADR 0002: Canvas is a thin viewport on gpui, no canvas library
2026-11-26, spike 2026-11-27 · accepted (pending owner review)

Our own layer on gpui 0.2.2 (patched copy: `crates/vendor/gpui/CLERSE.md`): positioned elements in a clipped, pannable, zoomable world plus painted lines (`canvas/paint.rs`). Custom maths stays in pure `canvas/layout.rs`, `app/route.rs` and the zoom element. The spike rejected bezel-canvas (takes Enter, Tab, arrows, Esc, ctrl-z/c/v/x; its gpui fork cannot host a 0.2.2 view), gpui-flow (pans on every wheel event, zoom never scales content) and gpui-node-graph (another fork).
- **Zoom**: sizes in rems; one custom element overrides the rem for the world (`Window::with_rem_size`, only inside element phases), quantised to whole zoom percents (`quantize_rem`). Range 0.2-2. Keys bind in context `"Canvas && !TextInput"`.
- **Anchors**: `canvas()` probes record bounds in prepaint; the line layer is the world's last child and reads them the same frame. Lines run in gutter lanes, not through windows. **Anchor fallback**: a culled window has no probes, so its link uses the layout rect (source: the window edge at the message's last measured offset, else the edge's middle; target: the layout rect); no link disappears because an end is off screen.
- **Perf**: off-screen windows are culled; a thread builds only messages near its view (`chat/window/heights.rs`). Text is real text at every zoom (ADR 0022).

Findings: cost grows with element count (gpui rebuilds the tree each frame). Headless, 30 windows x 10 messages, release: pan 12 ms CPU; zoom with full text 29-33 ms (each zoom is a new font size, so gpui's glyph caches miss); 8 ms with the rem rounded; not measured on the Intel iGPU. gpui 0.2.2: `PathBuilder::cubic_bezier_to` takes (to, ctrl_a, ctrl_b); `#[gpui::test]` breaks under `use gpui::*`; `AnyView::cached` does not help pan. `Cargo.lock` pins `libc 0.2.189` and `mio 1.2.0`: `xattr 0.2` (via gpui's `zed-async-tar`) fails against libc >= 0.2.190 (not re-tested).

## ADR 0003: Socket trust model
2026-11-26 · accepted (v0)

The socket is the whole API, `permission.respond` included. Any process of the same user, the agent's own Bash tool too, can connect, answer its own prompts, cancel turns, spend quota or set `global/claude_bin` (open in `docs/status/UNSETTLED.md`). Accepted for v0 (single user, local machine). Mitigations: socket 0600 in a 0700 directory, DB files 0600, data dir 0700; the child `claude` env drops every `CLERSE_*` variable and the provider credentials; "allow always" is never remembered for AskUserQuestion or other user-interaction requests. Obscurity-grade against a hostile agent: it can still find the socket by path. Not built: check `SO_PEERCRED` and refuse peers that descend from the running `claude` pid (walk `/proc/<pid>/stat`; each turn has its own process group).

## ADR 0004: UI rebuild from the design handoff
2026-11-27 · accepted (B1 pending owner review)

The handoff (`design/HANDOFF.md`, removed 2026-12-08; its rules are in the `clerse-theme` crate doc) replaced the old SPEC visuals; behaviour comes from SPEC and the daemon.
- D1 (headless screenshots: sway + grim), D2 (`PROGRESS.md` location) and D4 (replay is a fake daemon on a socket, `dev/clerse-tape`, so the UI still reaches data only through the protocol) are settled tooling.
- D3 Mockup zoom labels are sample data: fixtures draw at scale 1.0; real data shows the real zoom (100% = natural size).
- D5 j/k move by node, plus a message cursor in the window: a light grey marker, never orange.
- D6 Other UI-only state stays in memory. (Until 2026-12-22 the UI also kept a list of the nodes that head a branch, `ui.fork_heads`; the node says it now: ADR 0024.)
- D7 Open keys: replaced by SPEC §7 "Keys". D8 "Deny and tell Claude why" is `deny` + `message`, not `defer` (`N` in the Waiting list). D9 Model picker edited `global/model`: replaced by ADR 0006 section 1.

**B1 (2026-11-27, safety; owner review pending).** The daemon always passes an explicit `--permission-mode` (`manual` for Ask; ADR 0013 adds the rest). Why: the real-claude smoke run wrote a file with no permission card. The owner's `~/.claude/settings.json` has `permissions.defaultMode: "auto"`, the spawned `claude` inherited it, and the request never reached the bridge (fake-claude tests cannot see this). Not covered: tools matched by the user's own `permissions.allow` rules are still allowed without asking (approvals the user gave). A two-line change in a hands-on area (driver, safety), so it still needs the owner's review (`UNSETTLED.md`).

**UI layers** in `clerse-ui`, dependencies running views -> scene -> model: (1) **model** (`state/`): pure, no gpui; `Model::key` and `on_response` return `Vec<Call>`; owns keymap, permission queue, reconnect. (2) **scene** (`canvas/scene.rs`, `derive/`, `canvas/layout.rs`, `app/route.rs`): pure; what one screen shows. (3) **views** (`app/`, `chat/`, `canvas/paint.rs`, `hub/`): gpui; draw a scene, turn input into `Model::key` / `Call`s, no protocol knowledge.

**Who owns input.** The model owns the mode (normal / insert / modal request / add-project) and every decision that leads to a `Call`. One text input is live at a time (the selected window's composer, plus modal fields); it owns editing only. Enter hands the text to `Model::submit`; the view asks `ModalGuard` before forwarding y / n / a / d. (Keeping one live input is open in `UNSETTLED.md`.)

**Streaming.** Events mutate the model at once; `WinId` is the thread's head `NodeId`, so window entities survive re-derivation.

**Known limits, on purpose.** Request keys act only on the card on screen, after a grace period, never while typing; a request for another project only raises the Waiting badge. One event subscription per connection: other projects' Hub rows show the last `node.list` snapshot. A client that lags the broadcast channel silently skips events (logged, no resync event); the UI re-lists on reconnect. Mockup data with no daemon source stays fixture-only.

Addendum 2026-11-29: the "waiting" highlight is a solid `tokens::WAITING` frame (`#C27A4E`), no glow; its border pulses `#D45A46` <-> `#5E2C25` over 1.8 s, solid with motion off.

## ADR 0005: Retry and edit-and-resend are sibling turns
2026-11-30 · accepted. What a window shows of them: ADR 0024 (`resend_of` now always names the first attempt).

`turn.resend {node_id, prompt?}` always makes a new sibling turn: a new user node under the same parent (a new root for a root) with `content.resend_of = node_id`, then its reply. A sent node, its reply and tool calls are never changed or deleted (a failed turn may have run tools; branches share the directory). It always forks (ADR 0009): it resumes the parent assistant's session with `--fork-session`, never the failed attempt's; a parent in `error` falls back to replaying the chain as text; a root starts fresh. A `--resume` turn that fails with "No conversation found" before any output reruns once without `--resume`, history as text (`content.resume_fallback`). Rejected: rewriting the old turn in place.

## ADR 0006: Per-turn model and effort, context usage, per-turn permission mode
2026-11-30 · accepted. Amended ADR 0004 D9 and B1.

**Section 1: model and effort.** `turn.send` takes optional `model` and `effort`. Model: the turn's, else `global/model`, else the CLI default; effort: the turn's, else no `--effort`. `effort` is a closed enum (`low medium high xhigh max`); `model` goes through `check_model` (1-100 characters, no whitespace or control characters, not starting with `-`), also on `settings.set global/model` and the stored setting at turn start. The choice is stored on the sent user node (`content.model`, `content.effort`); clients read it from the nearest ancestor user node and resend it, so forks inherit; `turn.resend` reuses the original's. Unverified: `--model` switching the model on `--resume --fork-session`; `--effort` on resume.

**Section 2: context usage.** After a successful `result` the daemon sends `get_context_usage` with `detail: "summary"` (the default `full` makes token-count API calls every turn end) to the turn's own process and keeps it open up to 3 s. The answer is stored per assistant node (`settings` scope `node:<id>`, key `context_usage`) and never goes stale, since a finished node's context never changes. No answer: `context.usage` is `null`. Recorded: `-p` answers after `result` (`context_usage.json`; not settled: that it used `summary`).

**Section 3: per-turn permission mode.** Replaced by ADR 0013. Findings that still matter (`plan.ndjson`): in plan mode the CLI wrote `~/.claude/plans/plan-<name>.md` with no `can_use_tool`, so that write skips the bridge (open in `UNSETTLED.md`; SPEC §11); `ToolSearch select:ExitPlanMode` found nothing, so an `ExitPlanMode` card never arrives in `-p` (Plan is gone since: ADR 0023). The daemon never sends `updatedPermissions` or `set_permission_mode`.

## ADR 0007: Side questions (btw) run without the permission bridge
2026-11-30 · proposed, needs owner sign-off (relaxes SPEC §4.4 and ADR 0001 #5)

- `aside.ask {node_id, prompt}` starts a second short-lived `claude -p` while a turn may run, outside the turn slots. At most 2 at once (`busy` for a third); 120 s wall clock, then killed and `error`.
- It forks the chat's last finished assistant session at that node (`--resume-session-at ... --fork-session`), adds the running turn's prompt and text so far as plain text, or replays the chain as text if there is no finished session. The framing is in the user message, not `--append-system-prompt`, so the cached prefix is unchanged. Same model and effort as the chat.
- **No approval is ever given to a btw.** Two layers: the CLI runs with `--permission-mode manual --permission-prompts none` (anything that would prompt is denied by the CLI itself) and without `--permission-prompt-tool`; and if a `control_request` still arrives the daemon answers `deny` (or "unsupported") at once. Nothing from a btw reaches `permissions::on_request`, so no card can come from one. Never `--dangerously-skip-permissions`.
- **What that does not mean:** it does not mean no tool runs. Tools the CLI runs without asking (read-only ones, anything the user's own allow rules cover, the Task tools) still run, with no card, in the chat's working tree, and their rows are not shown to the user. Only what would need an approval is denied. Recorded (`aside_deny.ndjson`): a btw told to Write a file and run `touch` had both denied by the CLI, no file, no `control_request`. The daemon's own deny is a second layer the CLI does not exercise with these flags, so the property rests on the CLI's deny: hence the sign-off.
- **Tools** are the chat's exact `--tools` list (ADR 0010), never a btw-only list: any tool flag changes the prompt prefix (measured: chat's list read 25,244 cached tokens, wrote 337; a btw-only list read 0, wrote 23,291). A btw's `TaskUpdate` ticks the chat's plan (ADR 0010).
- Stored in `asides`, not on `nodes`: question and answer are never in the DAG or the main session. `aside.delete` is soft. ADR 0003 applies: any same-user process can call `aside.ask`.
- **Amendment 2026-11-30: transcripts are kept** (no `--no-session-persistence`), so `aside.branch` ("turn into branch") resumes the btw's own forked session (id on the aside row): no rerun, warm cache. The branch's first turn is made from the btw's question and answer without a model call; a gone transcript reruns once with the chain as text; no session or finished answer: the question is re-asked as a plain turn. Cost: one transcript per btw in the CLI's own store (Clerse never reads it). If the CLI denied calls in the btw, the branch's first turn gets a one-time note (`deny_note`). Unchanged: no approval is ever given to a btw. Unchecked on the real CLI: a btw transcript resuming with `--fork-session`.

## ADR 0008: One turn per window, several windows at once
2026-11-30 · accepted; the unit amended 2026-12-22. Replaced ADR 0001 #5.

The unit is the window: a chat, or a branch of it, by its head (`Store::window_head`; every attempt at a message is in one window, ADR 0024). A second `turn.send`/`turn.resend` into a busy window gets `busy`. In all at most `global/max_concurrent_turns` run (1-12, default 2, the quota guard; a branch counts like a chat, also the one a send is just making), else `busy`; never queued. `turn.cancel {node_id?}`, and "deny and stop" at a permission timeout, stop that window's turn only; without a node, every turn.

**Amendment 2026-12-22.** The unit was the chat, so two branches of one chat never ran at once. A branch is a full chat (owner, v0.2.0), and the CLI can fork a session while another process writes it, as long as the fork names the message it starts at (`--resume-session-at`; probed 3 of 3). What is shared stays per chat (`root_of`): the task list, the slash commands, the agents.

**Amendment 2026-12-22 (b).** The setting went up to 8; it goes up to 12, for the ten windows at once that v0.2.0 aims for. The 8 was a number only: nothing in the daemon is sized by it. What bounds it in practice is the account's quota and the memory of one CLI process per turn; the default stays 2.

Btws have their own cap. The bridge publishes `request_id = "<node_id>:<n>"`, `n` being a number of ours, since two processes can send the same id. Risks: two processes may edit one directory (as for forks, SPEC §4.3); "allow always" is per (project, tool), so one given in chat A also covers chat B of the workspace.

## ADR 0009: Persistent stream-json sessions
2026-11-30 · accepted. Amended ADR 0001 #2; cost amended 2026-12-19, stop 2026-12-22.

A turn continuing from the node a live process just produced writes the next user message to its stdin instead of spawning (`multiturn.ndjson`: same session id, `system:init` again, ~0.07 s instead of spawn + resume); that session then holds several nodes. `nodes.last_message_uuid` = the uuid of the turn's last assistant line.
- **Reuse** needs: an idle process whose tip is the parent node; a resume point; same bin, cwd, model, effort and permission mode (command-line flags; no control request changes them); not a `turn.resend`; not across a `/clear` boundary; process alive. **Otherwise spawn** `--resume SID --resume-session-at UUID --fork-session` (`fork_at.ndjson`), so spawned branches never share a transcript. The CLI's text for a missing uuid (`No message found with message.uuid of: <uuid>`) is from the 2.1.332 binary, not recorded.
- **Lifetime:** a `done` turn parks its process under its node. At most `global/max_live_processes` idle (0-8, default 3, 0 = never keep; the default is not backed by a memory measurement), least recently used killed first; killed after `global/live_idle_secs` (1-86400, default 600). An error, stop, crash or resume miss ends the process group; so does daemon shutdown. A running turn holds its process; idle ones never count against `max_concurrent_turns`.
- **Unsolicited output while parked** (`bg_idle.ndjson`): a finished background shell wakes the CLI by itself, a paid turn nobody sent. A parked process that prints `assistant`, `result`, `control_request`, `system:init` or `system:task_notification` is killed at once, so background shells die with their process. The same while the daemon still waits, up to 3 s after a reply, for the context answer (2026-12-22; before, such a turn was written onto the finished reply). Owner decision open in `UNSETTLED.md`.
- **Stop** (2026-12-22; before, a stop always killed the process at once). `turn.cancel` writes the CLI's own `interrupt` to stdin. The CLI kills the tool that runs and ends the turn with a `result` whose `terminal_reason` is `aborted_…` (`interrupt_text.ndjson`, `interrupt_tool.ndjson`: 0.01 to 0.03 s), so a stopped reply keeps its last words and says what it cost. The time limit stays with us: no end of the turn after 3 s, and the process group is killed. It is killed at once, without an interrupt, in the two cases that were never recorded: before the CLI has begun with the message, and while a permission request is open ("deny and stop" must not let the CLI act on one). An ask that comes after the interrupt is not shown and not answered; the process is killed. Side questions are still killed: nothing of theirs is kept.
  - **Background shells:** an interrupt ends the turn and the tool it waits for, not the shells it left running (recorded in an idle process and in a turn the CLI had started by itself; not in a turn of ours); a kill ends them all. Today both end the same way: after a stopped turn the daemon does not park the process but ends it, and its shells with it. The next message replays the chat as text, as after a kill.
  - **Open:** parking a stopped process, so that the next message goes on in it and its shells live (row P6 needs that). The recordings allow it: the same process took the next message and knew the last number it had written before the stop.
- **Cost:** `total_cost_usd` is cumulative per session and a fork inherits the source's. A turn's cost is read from `result.model_usage_since_last_result` (2026-12-19: in CLI 2.1.353 a resumed process no longer inherits the total, so total minus base gave 0); only a `result` without it falls back to total minus the largest total recorded for the session it continued (`session_cost_base`, never negative). Btws the same.
- Risks: a live process holds memory and tool subprocesses until evicted; a model or effort change costs a spawn and a cache miss.

## ADR 0010: The driver passes an explicit `--tools` allowlist
2026-11-30 · accepted. Spec: SPEC §7 (Plan and subagents).

`claude -p` has no plan tool by default; `--tools ...,TaskCreate,TaskUpdate,TaskList` adds them (verified 2.1.332; `CLAUDE_CODE_ENABLE_TASKS` does nothing, `TodoWrite` is gone). `--tools` is an allowlist (unnamed built-ins do not exist). It never approves anything: every approval still goes through the bridge, and the user's own deny rules still win.
- **The list** is the `TOOLS` constant in `drivers/claude/command.rs`: `Task, Bash, Read, Edit, Write, Glob, Grep, NotebookEdit, WebSearch, WebFetch, Skill, ToolSearch, Monitor, TaskStop, TaskCreate, TaskUpdate, TaskList, AskUserQuestion`. `ToolSearch` must stay (the Task tools load through it). `WebFetch` is kept though 2.1.333 did not expose it. `AskUserQuestion` is asked every time, never "allow always"; a btw refuses it. Task tools never ask.
- **Left out on purpose:** scheduling and remote tools (`Cron*`, `ScheduleWakeup`, `RemoteTrigger`, `PushNotification`); worktree tools (`EnterWorktree`, `ExitWorktree`: SPEC §4.3); agent-bus tools (`SendMessage`, `ListAgents`, `Workflow`: SPEC §4.7); `EnterPlanMode`, `ExitPlanMode` (no plan mode, ADR 0023); `DesignSync`, `ReportFindings`, `McpTaskCheck`.
- A tool in `system:init` outside the list (MCP, newer CLI) is logged once per process, never fatal, never removed; a tool a newer CLI adds is unavailable until the constant changes; a changed list changes the prompt prefix once. A btw passes the same list (ADR 0007).
- **Task list:** the CLI keeps one per session id and every spawn forks, so the daemon sets `CLAUDE_CODE_TASK_LIST_ID=clerse-<chat root id>-<root created_at>` (`-e<epoch>` after a `/clear`) on every chat process and btw: per chat, not per branch, since a fork resumes a transcript that already names tasks #1..#n. Ceiling: `TaskList` in one branch shows a sibling's tasks. The daemon never reads `~/.claude/tasks`.
- **Plans are per branch**, built from `TaskCreate`/`TaskUpdate` tool uses (subagent events skipped) once the result says it worked (table `plans`; a node's plan is its nearest ancestor-or-self row). A btw's `TaskUpdate` applies only its status, at the plan at the chat's tip, and the next turn gets a one-time `note`; creates, deletes and renames are logged, not mirrored (open in `UNSETTLED.md`).

## ADR 0011: Views are stored in the daemon's database
2026-11-30 · accepted. Storage shape replaced by ADR 0017.

Views live in SQLite beside the DAG, not in a UI file: the UI can restart or be absent, and a UI file would split the source of truth. Delete is soft. A diff or output points at its tool call; notes and images are stored as data (images inline, so many large ones make `view.list` big). Window geometry is canvas layout (ADR 0018). Clients create every View (`view.create`); the daemon does not create Views from a turn. Linked View -> context: attachments the daemon adds carry `view_id`; a View's current rendering is compared with the newest tagged attachments on the new message's ancestor chain, so a fork from before a send gets it again. The logged `view_updated` event omits image `data`. Extends SPEC §4.2.

## ADR 0012: Always-allowed tools persist; a timeout can deny and stop
2026-12-08 · accepted (coordinator decision H7b). Replaced ADR 0001 #8.

- `permission.respond` with `allow_always` writes an `AllowRule {id, project_id, tool, created_at}`; the bridge reads the table per request, so rules survive restarts. **Skips:** never for a question, never for a request the CLI flags as needing the user.
- `allow_rule.list`, `.delete` (soft), `.restore` (by id, so Hub undo/redo stay valid).
- `global/permission_on_timeout`: `continue` (default: deny, Claude carries on) or `stop` (deny and cancel the turn via the turn-cancel path: reply `error`, `end = "cancelled"`, tool row `timed_out`). Neither ever approves anything.
- Why this stays inside the bridge: a rule exists only because the user pressed "Always allow" on a request the bridge showed; the auto-allow is the bridge answering on the user's standing word and is reported (`permission_resolved`, outcome `allowed`). Nothing is passed to the CLI (no `--allowedTools`); removing a rule makes the tool ask again.

## ADR 0013: Permission modes (Ask / Auto / Plan / Bypass)
2026-12-08 · accepted (owner ruling, C23d); **the four modes, the Ask default and the fork rule (1, 3, invariants 3 and 4) are superseded by ADR 0023**. Still in force: the window owns its mode (2), the window-boundary rule (3), invariants 1, 2, 5 and 6. Replaced ADR 0006 section 3. Amends the CLAUDE.md hard rule: Auto and Bypass only when the user picked them for a chat window in the UI.

**1. Four closed modes** (`PermissionMode`; any other string, e.g. `bypassPermissions`, `acceptEdits`, `dontAsk`, `manual`, fails to parse; no client string reaches `--permission-mode`):
- `ask` (default) -> `manual`: every tool the user's own allow rules do not cover goes through the bridge.
- `auto` -> `auto`: the CLI's classifier approves safe actions; unsafe ones still ask through the bridge (`mode_auto.ndjson`).
- `plan` -> `plan`: read-only planning; recorded, the CLI still writes its plan file under `~/.claude/plans/` unasked (SPEC §11). "Allow always" rules do not apply in a plan turn.
- `bypass` -> `bypassPermissions`: the CLI skips prompts.

**2. Window ownership.** The chat or branch window owns its mode, default `ask` (not the HTML artifact's `auto`), stored in `settings` scope `window:<head>` key `permission_mode` (head = the window's head node; no migration). `chat.set_mode {node_id, mode}` (emits `chat_mode_updated`) and `chat.get_mode` (`ask` if never set). `settings.set` refuses any `window:*` scope and the `permission_mode` key; no global setting or env var is ever read for the mode. A mode change evicts the window's idle process (the ADR 0009 pool key includes the mode). `TurnOptions.permission_mode` on `turn.send` is legacy: `ask` and `plan` only, `auto`/`bypass` are `bad_request`; the app sends none. The pill in the window head (click cycles ask, auto, plan, bypass; `ctrl-l` toggles Plan) is built, with an approvals-off look for Bypass.

**3. Fork rule: every new window starts in `ask`**, whatever its parent's mode, so a Bypass or Auto parent never leaks into a child. Every creation path makes a fresh window boundary in Ask: a new root chat; a branch (`branch.create`, from the tip or an older node); a direct fork (`turn.send` on an assistant node that already has a visible continuation or forked-off child, `Store::child_left`); a btw-branch (`aside.branch`, session path and re-ask fallback both); a sub-branch of a Bypass branch. Window boundaries come from one rule (`is_window_boundary`, `data/store/clear.rs`): a root; a node with a `window:<id>` mark; or (rule 3, `forked_off`) a user node that forked off its parent's window because an older candidate sibling existed when it was made, deleted ones counted. Old data: migration 0023 marks every project `ui.fork_heads` id, btw-branch head and unsent non-root draft `ask` unless already marked (else such a branch, made from its parent's newest reply, was taken for the parent's continuation and inherited its Auto/Bypass and `/clear` epoch). Direct forks from before the marks are windows only through rule 3, which needs the older sibling's row: migration 0025 marks each, and `purge_deleted` repeats that before hard-deleting soft-deleted siblings.

**4. Safety invariants, each pinned by its own test:**
1. `aside_command` and `describe_command` keep their fixed `--permission-mode manual --permission-prompts none`, never attach `--permission-prompt-tool`, never adopt the window's mode.
2. `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`, `acceptEdits` and `dontAsk` never appear in any command the daemon builds (`command`, `aside_command`, `describe_command`).
3. `auto` and `bypassPermissions` reach the CLI only from a mode stored for that window by `chat.set_mode`: never from a default, global setting, `settings.set`, env var, `TurnOptions` or inherited value.
4. Fork isolation: every branch, fork and btw-branch starts in Ask. (A retry or an edit is no window of its own: it runs in its window's mode, ADR 0024.)
5. The assistant node stores the model the CLI actually answered with (`message_start` or top-level `assistant.message.model`, else `result.model_usage_since_last_result`/`modelUsage`, ignoring `"<synthetic>"`), not the requested alias or `init`'s model: in Plan mode `--model haiku` was requested and `init` said `claude-haiku-5-5`, but the CLI answered on `claude-sonnet-5-5` (`mode_plan.ndjson`).
6. The bridge stays active under Auto and Bypass: any `can_use_tool` the CLI still sends goes through `control/permissions.rs` as in Ask and is never auto-answered.

**5. `PermissionRequest.mode`** (omitted when `ask`; on live events and `inbox.list`) lets clients tell a Plan-mode request from the rest. Auto and Bypass hand approval (partly or fully) to the CLI when the user picks them; a mode change costs a spawn plus `--resume-session-at`.

## ADR 0014: Descriptions on request
2026-12-08 · accepted (owner ruling, C19d). The 2026-12-07 tour decision: only the user writes a chat's description unless they ask Claude.

- **Today:** finishing a turn writes no description. `apply_initial_auto_meta` gives a window an auto title at its first message, and a new branch also a description from it; `on_turn_completed` (`features/chat.rs`) refines a root chat's auto title after a successful turn. Neither overwrites an owner-written title or description. A root's description is the user's, or on request.
- **`chat.describe {chat_id}`** runs a one-shot `claude -p` on the btw command path (`describe_command`): `--permission-mode manual --permission-prompts none` (no bridge; any `control_request` denied), `--tools ""`, `--no-session-persistence`, the chat's model, `--fork-session` over the latest finished session of the current `/clear` epoch (one text-replay retry if gone). A fixed prompt asks for one sentence of at most 200 characters; the daemon trims, cuts at a word boundary, stores it on the root with `described_by = agent` (replacing any prior one, since the user asked), unless the user edited it meanwhile (`busy`, nothing overwritten). No finished session: `bad_request`; same chat twice or over 2 at once: `busy`.
- It is hidden from btw history; its cost goes into `asides` with `status = 'internal'`. Main-turn `--tools` is unchanged (ADR 0010). `--tools ""` misses the chat's cached prefix: accepted, it runs only on request and can never act on the workspace or prompt. Rejected: a describe tool in the main turn (changes the prefix every turn).

## ADR 0015: `/clear` (fresh session, epoch boundary, 7-day retention sweep)
2026-12-08 · accepted (owner ruling, C21d). Amended 2026-12-10 (FIX2).

Clerse never sends a literal `/clear` to the CLI. Recorded (`session_clear.ndjson`, CLI 2.1.339): the CLI resets in process, with a new `session_id` and `total_cost_usd` back to 0 (which would break per-turn cost); both transcripts stay on disk.

**1. `chat.clear {node_id}`** (window head). Refused with `busy` while a turn runs in the window; it never cancels one. It evicts the window's idle process. The next turn spawns without `--resume`, `--resume-session-at` or `--fork-session` and never re-injects pre-clear messages, even on a resume-miss fallback. A window whose current epoch has no non-draft message: no-op. Visible branches hanging off the cleared messages become standalone root chats (`detached_from`, see the amendment of 2026-12-22); the head's title and description reset.

**2. Epochs** (migration 0021): `nodes.session_epoch`, `window_epochs`, `replaced_sessions`. Older messages stay above a divider. A branch, fork or btw from a post-clear node (epoch N) resumes the new session and never sees pre-clear history; from a pre-clear node it resumes the old session (on disk 7 days, then the text replay). A retry/edit keeps the original's epoch. Plans, the task list, linked-View history and `chat.describe` are scoped to the epoch.

**3. Retention and deletion gate.** The daemon sweeps `replaced_sessions` at start and hourly. Root: `CLERSE_TRANSCRIPTS_DIR`, else `<home>/.claude/projects` (via `directories`). Project key: the cwd with every non-`[A-Za-z0-9]` character replaced by `-` (checked on 2.1.339 fixtures). **Strict gate: all must hold before `remove_file`, else logged and kept:**
1. `session_id` is a canonical lowercase hyphenated 128-bit UUID that re-formats identically, and the file name is exactly `<uuid>.jsonl` (no globbing, no separators).
2. The cwd key is one normal path component (not empty, `.`, `..`, no `/` or `\`).
3. `symlink_metadata` shows `<root>` and `<root>/<key>` are real directories, not symlinks, and `canonicalize(<root>/<key>) == canonicalize(<root>).join(<key>)`.
4. `<root>/<key>/<uuid>.jsonl` is a regular file (not a symlink or directory).
5. `replaced_at + 7 days <= now` (`RETENTION_MS = 604_800_000`).
6. The session is not the current session of any visible window in any project (unsent drafts that will resume their parent's session included).
Handled rows (deleted or already gone) are removed; a missing key directory (a newer CLI may shorten long keys with a hash) drops the row and leaves the file. Tests point `CLERSE_TRANSCRIPTS_DIR` at a temp dir through a guard that refuses to run if it is unset, outside `temp_dir()` or under `.claude`. Rejected: deleting at once (breaks a branch or btw from a pre-clear node right after); cancelling a running turn. The first turn after `/clear` pays a spawn, no warm cache.

**Amendment 2026-12-10 (FIX2): a window is in the epoch of its last message, unless cleared since.** A restore can split a line off into a window of its own (rule 3): restore a deleted continuation after a newer one was sent, the window cleared and a message sent. Its head predates the clear, so its epoch fell back to 0 and its next turn had no context (BR5). Rule (`line_epoch`): the largest of the window's `window_epochs` row, its head's `session_epoch` and its last node's. `Store::window_epoch` and the sweep's `current_window_sessions` both use it, so the sweep keeps exactly the session a line resumes. A restored line that rejoins a window cleared while it was hidden starts fresh. Not covered: a restore after a clear but before any message at the new epoch leaves the split-off line at epoch 0, resuming the cleared session again. No migration or protocol change.

**Amendment 2026-12-22: a detached branch remembers where it was cut from.** `/clear` moves no window (artifact `36a66998`), but the node said only that it was detached, so a client gave it a section of its own. Two questions, two answers: the chat (session, sends, mode, lists) is the root, as before; the section is where the window was. `detached_from_clear: bool` becomes `detached_from`: the head of the window that was cleared, a branch's too. `section_chat` (`clerse-protocol`) follows it to the chat whose section that is, over several clears. A branch that was minimised at the clear has no window and gets none: `docked` goes, `off_canvas` is set, so it is a closed chat in the lists. The artifact drops it with its message; the app must not lose a conversation. Rejected: `branch_of` as the answer (absent on a branch from a chat's last reply); storing the section on the node (the layout already holds the tile).

## ADR 0016: Retry/edit attempts are one message with a `‹ n/N ›` switcher
2026-12-09 · **superseded by ADR 0024** (2026-12-21). Every retry and edit was a window of its own in the daemon; the client drew one attempt, the newest unless flipped, with a pill counting them.

## ADR 0017: A View holds exactly one item
2026-12-19 · accepted (overnight run 3). Replaced the tabbed storage of ADR 0011.

`View.item` (diff, file, output, note, image, progress, list) replaces `tabs`; `place {x, y, w, h}` puts a View loose on the canvas (none = tiled in its chat's Views window). `view.create` returns the existing live View (not deleted, not closed) of the same window for the same thing: `diff`/`file`/`output` with content, matched on `(kind, path or title)` and replacing its item with newer content; `progress`, once per window. Notes, lists, images and empty cards are each their own. Migration 0028 split each tabbed View into one per tab (the first keeps the id).

## ADR 0018: Chat sections as stored canvas layout
2026-12-19 · accepted (overnight run 3). Amends the layout storage of ADR 0002/0011.

`CanvasLayout.sections` (`project:<id>/canvas_layout` in `settings`, no migration) holds one `SectionLayout` per chat (by `root`): the chat column, a tile tree of open branches and one Views window, where folded/closed tiles return, and flags. `canvas.set` stores the whole layout and sends no event. The daemon checks structure only (finite numbers, positive sizes, `views_name` at most 80 characters, shares in `(0, 1)`, at most 4096 sections/windows and 256 tiles per tree, no duplicate tile), not that roots, branches or Views exist; clients drop gone tiles on load. `windows` is still accepted for older data.

## ADR 0019: Display-only reply edits and hidden replies
2026-12-19 · accepted (overnight run 3). Extends SPEC §4.2 and ADR 0005.

`reply.update {node_id, hidden?, display_text?}` for finished, visible assistant nodes only (`""` clears the text; at most 1,000,000 characters), stored in `content.hidden` / `content.display_text`. `content.text` and Claude's session are never changed: transcripts and the resume-miss replay read `content.text`; clients show `display_text` and collapse a hidden reply. So the DAG and the transcript cache cannot drift and the prompt cache is untouched.

## ADR 0020: Docked branches
2026-12-19 · accepted (overnight run 3). Extends SPEC §4.2. `branch.promote` (an attempt becomes a branch) removed by ADR 0024.

`branch.dock {node_id, docked}` stores `content.docked` on the branch's window head (folds it onto its parent message's switcher, or back to a tile); refused for a root; `/clear` detaching a branch clears it. It only changes metadata: no rows or transcripts are copied.

## ADR 0021: Text deltas are not written to the event log
2026-12-19 · accepted. Deviates from the old SPEC §5.2 ("persists events rows for replay").

`assistant_delta`, `thinking_delta`, `tool_output` and `aside_delta` reach subscribers but get no `events` row (a row per token: 809 rows and a 4 MB WAL for one 4000-token turn; nothing reads them). Nothing durable is lost: the full text is in the node row, written at each text block's end, on tool calls, at turn end and on a clean shutdown; `node_updated` logs it too. A crash mid-block loses that block. A running aside has no in-memory overlay: `aside.get`/`aside.list` show its text as of the last save.

## ADR 0022: No placeholder bodies at low zoom
2026-12-20 · accepted (owner decision). Replaced the low-zoom part of ADR 0002 "Perf".

A window never draws messages as grey placeholder bars; text is real text at every zoom. The old body below 0.6 drew bars of each message's line count; the owner never agreed to it and the bars read as broken text. Speed is kept by culling, building only messages near the view and the quantised rem. A restored camera is clamped into 0.2-2, not raised to 0.6.

## ADR 0023: Two permission modes: Auto (default) and Bypass; Ask and Plan removed
2026-12-21 · accepted (owner decision), built in the v0.2.0 run. Supersedes ADR 0013's four modes and its Ask default, and ADR 0004 B1 (always `--permission-mode manual`). Amends the CLAUDE.md hard rule: Auto as a new chat's default is allowed (it is the user's choice, made once here); Bypass still only when the user picks it, for a window or for the chat a branch is made from.

- **Ask removed, Auto is the default.** Auto still asks for risky actions (the CLI's own classifier). Not checked: that Auto works on every account and model; if one lacks it, the daemon needs a fallback to the CLI's manual mode.
- **Plan removed, `/plan` too.** In `claude -p` there is no "approve this plan" step (`ExitPlanMode` never arrives; ADR 0006 §3), the CLI writes `~/.claude/plans/<name>.md` without asking (`dev/fixtures/claude/plan.ndjson`), and a flip restarts the window's process, because the mode is in the pool key (ADR 0013 §5). The interactive CLI switches mode inside the running session and shows an approval prompt; ours was read-only with neither. The owner can ask for read-only in words, and Auto still stops on risky actions.
- **A new branch keeps its chat's mode**, Bypass too (owner, 2026-12-21, artifact `caeade72`): a branch is the same work going on, and its pill says the mode. It is copied when the branch is made (`branch.create`, `aside.branch`, a direct fork); after that each window changes alone. The daemon announces a branch in Bypass (`chat_mode_updated`), so no client shows Auto for it.
- **An agent never takes Bypass from its parent.** The user picked Bypass for a chat they talk to; a child chat an agent starts (D6) runs without them. It starts in Auto; whoever starts it in Bypass has to ask the user for that chat. The daemon holds this itself: `chat.set_mode` is refused in an agent's chat and in every branch made in it, and a stored Bypass there counts only while the chat that started it is in Bypass too.
- **What reads as what:** `chat.set_mode` takes the two words only. A stored value the daemon does not know (`ask`, `plan`, a damaged row) and a mode a client does not know are Auto, never Bypass. `turn.send` has no mode of its own any more, and an "allow always" rule holds in every turn, since no turn is read-only.
- **Bring Plan back only when** the approval step works in `-p`, or the CLI can switch mode inside a running process. Neither is checked.

## ADR 0024: A retry or an edit replaces the turn; undo brings it back
2026-12-21 · accepted (owner decision, artifact `ca47b089`; v0.2.0 run). Supersedes ADR 0016 and the promote part of ADR 0020; keeps ADR 0005's rule that nothing sent is ever changed or deleted.

- **What the owner decided:** retry and a saved edit replace the answer and everything after it; undo brings the old turn back, redo the new one. The `n/N` counter counts explicit branches only.
- **On the append-only DAG this is one mark.** A retry is still a new sibling node with `resend_of` (always the first attempt). Exactly one attempt at a message stands; the others are `replaced`. `turn.resend` inserts and swaps the mark in one transaction; `turn.restore {node_id}` only swaps it, so undo is a restore of the old attempt, redo a restore of the new one, and neither runs anything. `replaced` and `resend_of` are columns (`nodes`), and a unique index on "standing attempts per message" makes two of them impossible.
- **A window is a set of messages, not of attempts.** All attempts, with all that follows them, are in one window (one mode, title, `/clear` epoch, kept on the first attempt). The window's line goes through the standing ones. So a retry runs in its window's mode (before: always Ask), and needs no window of its own; the window rule has one case less.
- **A turn only continues the line.** Sending to a reply that left the line, or retrying a message on it, is refused: the client restores it first. Branches made from replaced replies stay and stay usable. A cleared message is neither retried nor restored (Claude's session no longer has it): it can be branched from. `/clear` closes every attempt's session; the transcript sweep keeps every session a restore could still resume.
- **An explicit branch names the message it is a version of** (`content.branch_of`), so the counter needs no guess from the tree's shape; `branch.create {message_id}` makes one beside a message, a chat's first one too.
- **Amendment 2026-12-22: one rule for "is a branch".** A branch made at a chat's first message has nothing above it, so it is a root node, and "no parent" no longer means "a chat". `content.branch_head` is set where a branch is made; a node with it is a branch until a `/clear` of the window it hangs off detaches it (`detached_from`). `Node::is_branch`, `is_chat` and `toward_chat` (`clerse-protocol`) are the only place that says so: such a branch is named, docked, deleted and detached like any other, and shares its chat's task list, commands and agents. Before, the client kept a list of its own and the daemon refused to dock or delete it.
- **Amendment 2026-12-22: stop, then restore.** `turn.restore` in a window whose turn runs (undo while the retry still answers) stops that turn and then restores; before, it was refused with `busy`. The stopped attempt stays, ended `cancelled`, so redo finds it. `node.delete` stops the turns in the branch the same way. Both wait at most 15 s for the stop (`STOP_WAIT`), then answer `busy` and change nothing.
- **Gone:** `branch.promote`. Its use (keep an attempt as a branch) is `branch.create` beside the message, before retrying.
- Rejected: an undo that deletes the new attempt (redo would need to run again, and it cost money); storing the chosen attempt per window (two places to keep in step); a list of undo steps in the daemon (undo order is the client's).
- Files are not part of it: an undone turn's edits stay on disk, as with any turn.

## ADR 0025: The protocol names accounts and CLIs, not Claude
2026-12-21 · accepted (v0.2.0 run, `docs/spec/DRIVERS.md`). Codex, agy and a second Claude login come later in the run; the protocol and the schema change once, now.

- **Account** = one login of one CLI (`accounts`: driver, name, CLI path, settings folder; row 1 = the user's own `claude`). Clerse stores where a login lives and hands that folder to the CLI (`CLAUDE_CONFIG_DIR` for Claude). It never opens the folder, never stores a secret and never signs in. An account can be changed, not removed: nodes, btws and replaced sessions name it.
- **The login depends on the account only**, never on the shell that started the daemon (2026-12-22). An account without a folder has the CLI's own default one: an inherited `CLAUDE_CONFIG_DIR` is removed for it (and named once in the log), as are the inherited variables that carry or pick a login (list: `drivers/claude/command.rs`). Otherwise account 1 would run, and spend, as another login when the daemon is started from another terminal. Whoever has the only login elsewhere sets it with `account.update`. The real test tier does exactly that with the `CLAUDE_CONFIG_DIR` it is started with, so its runs keep their login.
- **A turn names its account**; without one it takes the account of the node it is sent from. A session belongs to the account that made it: a turn on another account starts fresh with the history as text, the same way a lost session does. The account's CLI is part of what a parked process is matched on, so a process is never reused across logins.
- **The history as text says what was done, not only what was said** (`execution/history.rs`, 2026-12-22): one line per tool call, by kind, at its place in the reply; never its output, never thinking. It has one budget for every model, 300,000 bytes (about 100,000 tokens: less than half of the smallest window seen); over it, the first user message and the newest messages stay and the text says how many are missing.
- **Capabilities, models and effort levels come with the account** (`account.list`), so a client asks instead of knowing. Effort is a string: each CLI has its own levels. The daemon only checks that it is one safe word.
- **Always-allowed tools are per CLI** (`allow_rules.driver`): `Bash` in one CLI is not `Bash` in another.
- **A tool says what it does** (`kind`), beside the CLI's own name for it. Clients group, word and draw by kind; the driver, which knows its CLI, maps the names and puts what a client shows under the same `input` keys. An allow rule keeps the kind too, for its icon. An edit's result is a list of files, since one Codex patch changes several.
- **An ask has our own id** (`<node_id>:<n>`, counted by the daemon), not the tool's and not the CLI's: CLIs number per process, some asks have no tool. It names its CLI (`driver`). What the user writes with a deny is kept on the tool call (`permission.message`), so a restart shows it; `deferred` is an outcome of its own. Clients no longer read either out of display text.
- **An ask says what may be offered** (`allow`: `no`, `once`, `always`), since CLIs differ: a question takes no "always", and a CLI may not say clearly what it wants. What a build does not know reads as `no`, and the daemon refuses an allow on a `no`.
- **Thinking is kept** in the reply (`content.thinking`), each stretch with its place among text and tools, and streams like text (ADR 0021: not in the event log). Claude's needs `--thinking-display summarized`: without it the CLI prints empty thinking blocks (recorded 2026-12-21, CLI 2.1.354).
- **Live tool output is an optional event**, not stored: no CLI we drive is known to need it. Codex may send none.
- **An unknown cost is null, never 0.** A CLI may give no price (agy), a turn may end before it says, and a session's total may be unknown or start again; `usage.cost` counts such turns (`turns_without_cost`) instead of pricing them at 0. Context categories are optional for the same reason: some CLIs give totals only.
- **Limits** are a list of named windows per account, stored on the account; an account that reported none has no record, so nothing can show 0 % for "unknown".
- **A daemon says which protocol it speaks** (`daemon.version`) and stops when asked (`daemon.stop`): the daemon outlives the app, so after an update an old one may still answer. The number is raised for changes that are not plain additions; a release number alone would not tell two builds of one release apart.

## ADR 0026: Agents and background shells are stored records
2026-12-22 · accepted (v0.2.0 run). Both were known only while a process lived: agents in daemon memory, shells not at all.

- **An agent is a child chat** (table `agents`, `agent.list`, `agent_updated`), named by the reply and the tool call that started it, whatever the CLI. Three kinds fit one record: an agent the CLI runs inside its own turn (Claude), one that is a thread of the same process (Codex), and one the daemon will run itself (`spawn_agent`, D6). `child_node_id` names the agent's own chat. See the amendment below for how it is filled.
- **An agent's own chat is made of ordinary nodes**, marked with `agent_id` on each. The mark keeps it out of `node.list`, so no client takes it for a chat of the project; what it cost counts to the chat that started it, and it is purged with the reply that started it. `agent.nodes {agent_id}` reads it.
- Every change is stored before it is announced. An agent still running when its turn ends is over with it: `done`, `failed`, or `stopped` when the user stopped the turn. At the daemon's start all of them are `stopped`. `stuck` is there for a driver that can tell; none does yet.
- **A permission request says which agent asks** (`agent_id`): by the tool call, which Claude reports under the agent, or by the agent's id when the CLI puts one on the request (declared by the Agent SDK, in no recording yet).
- **A background shell is a record** (table `shells`, `Shell`, `shell_updated`), named like an agent by the reply and the tool call that started it; it belongs to that reply's window and outlives its turn. The owner's rule (2026-12-21): Claude never reacts by itself when one ends. So the record says whether the CLI knows (`told`) and whether its reply was waiting for it (`waited`), and the message that tells it carries the shell's id (`content.shell_id`), since nobody wrote that message.
- **Only the record and its table exist yet; nothing fills them, and `capabilities.shells` is false.** Today a parked process is killed as soon as one of its shells ends, which takes its other shells with it and loses how the first one ended, so a list would be wrong. The calls come with the behaviour (row P6, after the driver can hold the CLI's own turn): `shell.list {node_id}`, `shell.output {shell_id, from}` (the text after byte `from` and the new end, read from the file the CLI names), `shell.stop {shell_id}` (Claude: `stop_task`, recorded 2026-12-22), `shell.tell {shell_id}`.

**Amendment 2026-12-22 (row P5c): the agent's own chat is written.**

- **Shape.** Two nodes, made when the agent is: a user node with its task word for word (Claude: the call's `prompt`; Codex does not tell it, so the agent's name stands there), and one reply that is written like any other (`execution/reply.rs` serves both) until the agent ends: `done`, or `error` with `cli_error` (failed) or `cancelled` (stopped). The usual node events carry both; a client tells them by `content.agent_id`. Each piece is stored as it is for a reply, so a stop, a crash or a daemon restart keeps what was said.
- **Claude** gets `--forward-subagent-text`: the agent's text comes as whole messages, never as deltas. **Codex** sends the child thread's own events, deltas too.
- **Cost: nothing is put on an agent's nodes.** Claude already counts it into the turn's `model_usage_since_last_result`: in the recording with a forwarded agent the turn's own `usage` has 0 five-minute cache tokens, the total has 21,489, which is exactly the agent's one message; `subagent.ndjson` says the same. Codex reports no cost at all. A second figure on the agent's reply would count it twice.
- **An agent started by an agent** is a record of its own under the reply that started it, in the first agent's chat. Its `chat_id` is the outer chat, so `agent.list`, the cost of the chat, a purge and `/clear` find it without knowing how deep it is.
- **An agent that speaks after its end runs again** until the next end, or its turn's: Claude answers the call of a background agent at once, long before the agent is done.
- **A later message to an agent** (`SendMessage`, Codex's `interacted`) is not shown: no recording has one. What the agent then says goes on in the same reply.

## ADR 0027: One fresh v0.2.0 schema in a new file
2026-12-21 · accepted (v0.2.0 run; the owner: no data from v0.1.0 has to survive).

- The database is `canvas.db` in the data dir, with one migration (`migrations/0001_v0.2.0.sql`) instead of the 28 of v0.1.0. v0.1.0's `clerse.db` is neither opened nor deleted: a v0.1.0 daemon still finds its data.
- The file is marked (`application_id` = "Clrs"). A database that has tables but not the mark (someone pointed the daemon at a v0.1.0 file, or at another program's) is refused with a message and left as it is.
- **Newer data is refused.** A `user_version` above the migrations this build has (or a negative one) stops the daemon before anything is written, also not the leftover `-wal` (`refuse_newer`, `data/store.rs`). The daemon listens only once its data is open, so the app never connects to one about to refuse; it reads the reason from the last line of `<data dir>/daemon.log` and shows it.
- **A migration copies the database first** (`data/store/backup.rs`): SQLite's online backup to `canvas.db.v<n>.bak` beside it, `n` the schema it holds. No copy, no migration. A copy is never replaced (the next is `.v<n>.2.bak`), and one equal to the last is not kept, so retrying a migration that fails does not fill the disk. Clerse never deletes a copy.
- **The app goes on only with a daemon of its own version** (`Finder`, `app/client.rs`; `state/no_daemon.rs`). It asks `daemon.version` before anything else and compares protocol, then release. An older daemon is told to stop when idle, or with `force` on "Restart now"; the daemon itself refuses while it is busy, so nothing is cut off between the question and the stop. A newer one is never stopped, and an app replaces a daemon once, so two versions can't restart each other forever. v0.1.0's daemon knows neither call: the app says how to stop it.

## ADR 0028: A section is two split trees with own widths; many Views windows, stacks, no fold

2026-12-21, v0.2.0 run (row F3). Amends ADR 0018. Follows the owner's decisions of 2026-12-21 in the artifact (`docs/artifact/versions/ux/`).

- **Two trees.** `col` is the left column, with the chat always its top tile and other tiles only below it; `tree` holds everything right of it. Nothing goes above or left of the chat, so `flipped` is gone.
- **Own widths.** Each tile's own width is stored in `widths`, apart from the trees. What is drawn is computed from those and the section's width by one rule (`canvas::section::fit`): opening something never widens a section that has room, tiles right of the chat give before the chat does, and the section grows only by what the minimums lack. A tile that leaves and returns finds every width as it was. The artifact keeps the width on the tile itself; a table keeps it while the tile is away too.
- **Views windows** are a list (`windows`), each with its cards, name and minimised flag; `stacks` groups several in one place, and only the shown one is a tile.
- **No fold.** A section does not fold, and a Views window minimises instead. `folded`, `views_folded` and the other `views_*` fields are gone; data from v0.1.0 is not migrated.
- **The client settles.** The daemon checks only that a layout is well formed (the chat on top of `col`, no tile twice, limits); ids it does not know are accepted, and the client drops what is not open. A change of what is open is stored without an undo step.

## ADR 0029: Codex chats
2026-12-22 · accepted (v0.2.0 run, rows D1). How a chat runs on `codex app-server` (`drivers/codex`). One process per account holds the threads of all its chats.

- **Rights come from the chat's mode only, and are checked.** Auto = Codex's sandbox on the project folder without network, asking to leave it. Bypass = `danger-full-access` and approval `never`, only when the user picked it. A side question or a description = `read-only` and `never`. Before anything is sent, the rights Codex reports are compared with those; any difference ends the chat with the reason. The same holds later: when Codex reports other rights for an open thread (more, less or not readable), its turn is stopped and ends as failed with the reason, and the next message goes on in a fork with the rights the user picked. Clerse never shows a mode that is not in force.
- **A sandboxed command cannot reach Clerse.** Clerse's socket obeys every process of the user (ADR 0003), so a command that could connect to it could answer its own ask. In the sandbox of Auto and in the read-only one, `connect()` to a unix socket fails with `EPERM`, in the runtime folder and in the project (tried on 2026-12-22 with Codex's own `command/exec` and exactly these policies; without a sandbox it connects). So the socket does not check who connects. A command that the user lets out of the sandbox, and any in Bypass, can reach it, as Claude's can.
- **No folder question.** `thread/start` with a writable sandbox marks the folder as trusted in the user's own Codex config. So a thread starts read-only and gets its rights in a second step, which does not mark it. The daemon compares the trusted folders before and after, and gives the thread up if one was added. A Codex that does not serve `config/read` skips this check; the log says so.
- **A side question has no MCP tools.** The sandbox does not hold what an MCP server does. The user's servers, apps and plugins are turned off for that thread, and Codex must then name none that is on; otherwise nothing is asked. A chat keeps them: the user talks to it, and it asks.
- **Always a fork, never `thread/resume`.** A chat goes on in its open thread, or in a fork cut at the turn it goes on from, as with Claude (`--fork-session`). If Codex refuses the fork, a new thread gets the history as text, once. A side question's thread is not saved, so a branch made from it starts that way.
- **Stop ends one chat.** The turn is interrupted and its commands are ended. A chat whose turn does not end gives up its thread. Only a Codex that did not answer the request is killed; its other chats then end and say why.
- **Subagents stop with their parent's turn**, so that nothing works on unseen.
- **An unconfirmed message is not sent again**: Codex may still run it.
- **What Codex asks (row D2; amends ADR 0012).** In Auto Codex asks when something has to leave its sandbox, so an allow covers more than the tool's name says. Every fact of an ask is on its card: the whole command, each file with its change, each host, right or folder that goes with it. An ask that holds something the card cannot show (an edit without its change, input for a running command, a field in a shape we cannot read) can only be denied: the card offers no allow, the bridge refuses one, and the driver checks again before it sends one.
  - Rules are named after what they cover, not after the tool: "any command outside the sandbox", "any edit outside the sandbox" (not "outside this folder": Codex also asks for protected paths inside it), "network access to <protocol>://<host>". They hold for one agent and one project, and are never copied: a chat that moves to another agent reads none of its old rules.
  - Offered once only: a command that brings more rights, an edit that opens a folder for longer, a host whose name is not plain ASCII (it can read as another one), "more rights for this turn", and what an MCP server asks.
  - A part of an ask that Clerse does not know (a field of a newer Codex, on the ask, on a file of an edit, or where it would run if that is not this computer) is on the card by its name and value, and the ask is offered once only: the user sees all of it and decides (owner, 2026-12-22). Ids, times and Codex's own answers are left out by name (`NOT_SHOWN` in `wire.rs`).
  - Codex hears `accept` for one ask at a time. Its own "for this session" and "with this rule" answers are never sent, because the user could not see or take back what they allow.
  - The mode is no answer: should Codex ask in Bypass, there is a card. In a side question the answer is no.
  - A question by request (`requestUserInput`) gets the option the user picked, never an "allow". One that asks for a secret can only be declined, because Clerse stores answers. So can one that approves a tool of an MCP server (Codex can put that as a question): it does not show the tool's input, and among its options are a yes for the session and one for good.
  - A no with words: Codex's `decline` has no place for them, so they follow it as a message in the running turn (`turn/steer`): "The user said no to that: ...". A no without words, or by the deadline, sends nothing more.
  - `/compact` alone is Codex's own compaction (`thread/compact/start`), a turn without a message. Its list of steps, which it sends whole each time, is the chat's plan (ADR 0010).
- **The account appears by itself** when the daemon finds a `codex` at its start and there is no Codex account. Clerse does not look whether it is signed in; a turn says so if not. `CLERSE_CODEX_BIN` names another binary; a path without a file means none.

## ADR 0030: A View keeps its owner and is sent with the chat it stands in
2026-12-22 · accepted (v0.2.0 run, row P3b; the owner's decision in the artifact, commit `032831b8`).

- **Two answers, both already stored.** The owner is `View.node_id`, the message it was opened from; moving the card never changes it. Where it stands is the section whose stored layout lists it (`CanvasLayout.sections[].windows[].cards`); a card no section lists stands with its owner. No field was added: a second place that says where it stands could disagree with the first.
- **It is sent with the chat it stands in.** A drop in another chat's section sets `linked_id` to that chat, also when the user had unlinked the card. The daemon already sends the Views linked to a chat, so nothing changed there. A move inside a section leaves the link alone.
- **A View is in one section.** `canvas.set` refuses it in two. An older layout that has it in two is read with the first one.
- **What the owner keeps:** the card's grey name ("Chat / Branch", "(closed)", "(deleted)"), its place in the owner's Views list, and its light when the owner is selected. A closed or deleted owner leaves the card where it is.
- **The chat it stands in** hides it when that chat closes. When that chat is deleted the card goes back to its owner, so nothing is lost; restoring the chat does not take it back.
