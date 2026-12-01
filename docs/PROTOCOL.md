# Clerse client protocol

The contract between the daemon and any client (GPUI, Quickshell/C++, web, `socat`).
Source of truth: `crates/clerse-protocol/src/lib.rs`. **If this doc and the Rust types disagree, the Rust types win.**

## Transport

- Unix domain socket, newline-delimited JSON (NDJSON): one message per line, UTF-8, `\n` terminated. Newlines inside strings are escaped, so split on `\n` safely.
- Socket path: `$CLERSE_SOCKET` if set; else `clerse.sock` in the per-user runtime dir (`$XDG_RUNTIME_DIR/clerse/` style, via the `directories` crate, app `dev.clerse.clerse`); else in the local data dir. Data dir (SQLite): `$CLERSE_DATA_DIR`, else the OS data dir.
- One connection carries both directions: send requests any time; events arrive interleaved with responses. Match responses by `id`.
- Linux and macOS only in v0.

## Envelopes

Request (client to daemon). `id` is a client-chosen u64; `params` is always an object (`{}` if none):

    {"id": 1, "method": "project.list", "params": {}}

Response (daemon to client), echoing `id`. Exactly one of `result` or `error`:

    {"id": 1, "result": [...]}
    {"id": 2, "error": {"code": "not_found", "message": "..."}}

Event (daemon to client), tagged by `"event"`, flat fields, never has `id`:

    {"event": "assistant_delta", "node_id": 4, "text": "hi"}

To tell them apart: has `event` = event; else has `id` = response (then `error` present = failure, else `result`). A `result` of `null` is a valid success.

Error codes (`error.code`): `bad_request`, `not_found`, `busy`, `internal`. `busy` = that chat already has a turn running, or `global/max_concurrent_turns` turns run (ADR 0008). Unknown methods or malformed params are a `bad_request` (clients must not rely on message text). A line that is not valid JSON, or has no readable `id`, is answered with `id: 0`.

## Methods

IDs are integers (`ProjectId`, `NodeId` = i64). Timestamps are unix milliseconds, UTC.

| Method | Params | Result |
|---|---|---|
| `project.list` | `{include_trashed?}` | `Project[]`; trashed workspaces are left out unless `include_trashed` is true |
| `project.update` | `{project_id, starred?, collection?, state?}` | `Project`. Sets what is given; `collection` `""` clears it (free text, at most 60 characters, else `bad_request`); `state` is `active` \| `archived` \| `trashed`, and `trashed` is soft: it stamps `trashed_at` and deletes nothing (restoring clears the stamp). Emits `project_updated` to every connection. `not_found` |
| `chat.update` | `{node_id, title?, description?, by, starred?, collection?, state?}` | The chat's root `Node`. A chat is the tree under its root node and its metadata lives in that node's `content` (`bad_request` when `node_id` is not a root, `not_found` when unknown). `by` (`owner` \| `agent`) says who writes `title` (at most 120 characters) and `description` (at most 400): an `agent` write never replaces an `owner` one (it succeeds and changes nothing, so it cannot fail a turn), an `owner` write replaces anything (an owner text over the limit is `bad_request`, an agent's is cut), `""` clears (a cleared title falls back to the client's derived one, and the agent may write again). Only the owner may set `starred`, `collection` or `state` (`bad_request` for `agent`); `state` works as in `project.update`. Emits `node_updated` when something changed. After a chat's first successful reply the daemon itself writes title and description as `agent` (the reply's first sentence; the title cut at 60 characters, the description at 200), when the chat has neither |
| `chat.canvas` | `{node_id, off_canvas}` | The chat's root `Node`. Closes (`true`) or reopens (`false`) a chat on the canvas (V010-SPEC 2): sets `content.off_canvas` on the root; the chat stays in every list, nothing else changes and a running turn keeps running. Emits `node_updated` when it changed. `bad_request` when `node_id` is not a root, `not_found` if unknown |
| `project.add` | `{path}` | `Project` (an existing path returns the existing project; a trashed one is restored to `active` and `project_updated` is emitted) |
| `node.list` | `{project_id}` | `Node[]` in tree preorder (siblings by id). Deleted branches (`node.delete`) are left out; a trashed chat is still listed (its root carries `state`) |
| `node.delete` | `{node_id}` | `null`. Deletes the branch starting at `node_id` (V010-SPEC 3, undo): soft, the node is stamped `deleted_at` and it and its whole subtree leave `node.list`; `turn.send`, `branch.create` and `aside.ask` on any node in it are `not_found`. Emits `node_deleted`. `bad_request` for a root (a chat goes to the trash with `chat.update` `state: "trashed"`, the one trash for chats) or while a turn runs in the subtree; `not_found` if unknown or already hidden. Purge (hard delete after a while) is a store function nothing calls yet |
| `node.restore` | `{node_id}` | `Node[]`: the nodes that came back, in preorder; `[]` when `node_id` was not deleted. Emits `node_created` for each. A deeper branch deleted on its own stays deleted. `not_found` if unknown |
| `branch.create` | `{project_id, parent_id?}` | `Node`: new empty `draft` user node under `parent_id`, or a new root |
| `turn.send` | `{node_id, prompt, model?, effort?, permission_mode?, attachments?}` | `TurnStarted` `{user_node, assistant_node}`; fills `node_id` if it is a draft, else adds a user child to it (an assistant node). A user node that is not a draft is `bad_request` ("send from the assistant reply or a draft"). `model` (alias or full name, 1-100 chars, no whitespace or control characters, not starting with `-`; else `bad_request`) and `effort` (`low` `medium` `high` `xhigh` `max`; any other value fails to parse) are per-turn choices, both optional. Model precedence: the turn's `model`, then the `global/model` setting, then the CLI default; effort: the turn's, else no `--effort` flag. `permission_mode` is `ask` (default; CLI `manual`: every tool the user's own allow rules do not cover asks) or `plan` (CLI `plan`: no project tools run; RECORDED (`fixtures/claude/plan.ndjson`): the CLI writes its own plan file under `~/.claude/plans/` with NO permission request, so that `Write` has no `permission` on its tool row, and the plan comes back as plain reply text; no `ExitPlanMode` request arrived); a closed list, so `bypass`, `auto` or anything else fails to parse and no client string reaches the CLI. `allow_always` on an `ExitPlanMode` request is not remembered. A remembered "allow always" is not applied in a plan turn (every request asks). All three are kept on the sent user node (`content.model`, `content.effort`); a client shows a thread's choice from its nearest ancestor user node and resends it each turn. A `turn.resend` reuses the original's. Progress arrives as events. `busy` if that chat already has a turn running, if `global/max_concurrent_turns` turns run, or if `node_id` is a reply still being written (a chat is the root chain; a root's retries and edits count as the same chat, ADR 0008) |
| `aside.ask` | `{node_id, prompt}` | `Aside` (status `streaming`). A side question ("btw", ADR 0007): a second short-lived `claude` that forks the chat's last finished session as of `node_id` (plus the running turn's text as plain text), with no permission bridge: no approval is ever given (the CLI is told to deny anything that would prompt, recorded in `fixtures/claude/aside_deny.ndjson`; tools that need none, such as read-only ones, still run, unseen). Not a DAG node; not in `node.list`; does not take a turn slot (ADR 0008), so it answers while a turn runs. `busy` when 2 already run, `bad_request` for an empty prompt, `not_found` for an unknown node. 120 s limit |
| `aside.list` | `{project_id}` | `Aside[]`, newest first. Persisted; a daemon restart turns a streaming one into `error` |
| `aside.cancel` | `{aside_id}` | `null`. Kills that aside only; it ends `error` with `end = "cancelled"`. No-op if not running |
| `aside.delete` | `{aside_id}` | `null`. Hides a finished aside (soft; `aside.restore` undoes; it leaves `aside.list`). Emits `aside_deleted`. `bad_request` while streaming, `not_found` if unknown or already deleted |
| `aside.restore` | `{aside_id}` | `Aside`. Undoes `aside.delete` and emits `aside_updated`; a no-op (no event) when it was not deleted. `not_found` if unknown |
| `aside.branch` | `{aside_id}` | `Aside` with `branch_node_id` set. Turns a btw into a branch (V010-SPEC 5, ADR 0007 amendment) under the reply the btw forked (the last finished assistant node at or above its `node_id`). A finished btw with a stored session: no model call; the branch's first turn is a user node (the question, on that turn's model, effort and permission mode) and a `done` assistant node holding the btw's answer and tools with `claude_session_id` = the btw's own session (`cost_usd` left out: it was the btw's), so the next `turn.send` on it resumes that session (`--fork-session`; a transcript the CLI no longer has is replayed as text like any turn). Emits `node_created` ×2, then `aside_updated`. A btw without an answer or session (cancelled, failed, from before the amendment): the question is asked again as a plain turn from that reply, with the turn's events like `turn.send` (`busy` as `turn.send`). A btw that already has a branch returns it unchanged (no second branch); when that branch was deleted, a new one is made and replaces the link. `bad_request` when the btw was asked before the chat's first reply, `not_found` if unknown |
| `view.list` | `{project_id}` | `View[]` of the project, oldest first; deleted ones left out (V010-SPEC 4, ADR 0011). `not_found` for an unknown project |
| `view.create` | `{project_id, node_id?, linked_id?, state?, tabs}` | `View` (`state` defaults to `open`). Emits `view_updated`. `not_found` when `node_id`, `linked_id` or a tab's `node_id` is not a node of the project or is in a deleted branch; `bad_request` for an unknown `kind`/`state`, more than 32 tabs, a title over 200 characters or with control characters, `text` over 256 KiB, or an image whose `media_type` is not `image/png\|jpeg\|gif\|webp` or whose `data` is not base64 up to 5 MiB |
| `view.update` | `{view_id, state?, tabs?, linked_id?, unlink?}` | `View`. Sets what is given: `state`, `tabs` (the whole list, e.g. after a tab drag), `linked_id` (link to that chat/branch) or `unlink: true` (both = `bad_request`). Emits `view_updated`. Errors as `view.create`; `not_found` for an unknown or deleted View |
| `view.delete` | `{view_id}` | `null`. Soft: the View leaves `view.list`; `view.restore` undoes. Emits `view_deleted`. `not_found` if unknown or already deleted |
| `view.restore` | `{view_id}` | `View`. Undoes `view.delete` and emits `view_updated`; a no-op (no event) when it was not deleted. `not_found` if unknown |
| `attachment.get` | `{id}` | `Attachment` (the `AttachmentRef` fields plus `data`, encoded as it was sent). `not_found` for an unknown id |
| `turn.resend` | `{node_id, prompt?}` | `TurnStarted`. Asks the sent user node `node_id` again as a **new sibling turn** (ADR 0005): a new user node under the same parent (a new root if `node_id` is a root) with `content.resend_of = node_id`, text = `prompt` (edit-and-resend) or the original text (retry), then a new assistant reply. The original turn is never changed. Resumes the parent assistant's session as `turn.send` does. `not_found`; `bad_request` for an assistant node, a draft or an empty `prompt`; `busy` as for `turn.send` (the original root and every re-ask of it are one chat). Events as `turn.send` |
| `context.usage` | `{node_id}` | `ContextUsage` snapshot taken when assistant node `node_id`'s turn ended, or `null` (turn failed or was cancelled, the CLI did not answer within 3 s, node older than the feature, or not an assistant node). `not_found` for an unknown node |
| `plan.get` | `{node_id}` | `PlanTask[]`: the plan of the branch as it stood at `node_id` (the stored plan of its nearest ancestor-or-self; `[]` when none). `not_found` for an unknown node (ADR 0010) |
| `turn.cancel` | `{node_id?}` | `null`. Kills the running turn of the chat `node_id` belongs to (its whole process tree); without `node_id`, every running turn. No-op if none runs; `not_found` for an unknown node. The assistant node ends `error` with `content.end = "cancelled"` (`content.error` keeps the text "cancelled" for display only; `node_updated` + `error` events); its pending permissions resolve (`permission_resolved`, reason "turn cancelled"). The turn slot is free again by the time the `error` event is sent |
| `events.subscribe` | `{project_id}` | `PermissionRequest[]` still pending, across all projects. Then this connection receives that project's events, plus every project's `control_request` / `permission_resolved`. Replaces any earlier subscription on the connection |
| `permission.respond` | `{request_id, decision, updated_input?, message?}` | `null` |
| `settings.get` | `{scope, key}` | stored JSON value or `null` |
| `settings.set` | `{scope, key, value}` | `null`. `global/max_concurrent_turns` is a whole number 1-8 or `null` (default 2; `bad_request` otherwise). `global/model` gets the same check as a turn's `model` (`bad_request`); `null` or `""` clears it (back to the CLI default). `global/max_live_processes` (0-8 or `null`, default 3) is how many idle `claude` processes the daemon keeps for the next message of a chat (lowering it kills the extra idle ones at once); `global/live_idle_secs` (1-86400 or `null`, default 600) is how long an idle one lives; `bad_request` otherwise (ADR 0009; no wire change otherwise: `turn.send` from the node a live process produced just writes to it) |

`decision` is one of `allow`, `deny`, `allow_always` (allow, and auto-allow this tool in this project until the daemon restarts), `defer` (Phase 2; v0 treats it as deny with a message).

## Events

Delivered only to connections subscribed to the node's project, except `control_request`, `permission_resolved` and `project_updated`, which go to every subscribed connection whatever its project (so a user viewing B can approve a tool for a turn in A). `node.list` mid-turn reflects the streaming node's text so far (saved per delta).

| `event` | Fields | Fires when |
|---|---|---|
| `node_created` | `node` | a node is created (e.g. the assistant node at turn start), or came back with `node.restore` |
| `node_deleted` | `node_id` | `node.delete` hid this node and its whole subtree; clients drop them |
| `node_updated` | `node` | status or content changed: draft filled, turn finished or failed |
| `assistant_delta` | `node_id, text` | a chunk of assistant text streams in (append to `content.text`) |
| `tool_use` | `node_id, id, name, input, started_at?` | the assistant calls a tool |
| `tool_result` | `node_id, tool_use_id, content, is_error, finished_at?` | a tool call finishes (content truncated) |
| `control_request` | the `PermissionRequest` fields, flat (incl. `tool_use_id?`) | a tool needs approval (includes `AskUserQuestion`) |
| `permission_resolved` | `request_id, allowed, reason, tool_use_id?, outcome?, resolved_at?` | (`reason` is display text; branch on `outcome`) a request was answered by any client, or timed out; also with reason "turn ended" / "turn cancelled" when its turn ends first; also for requests auto-allowed by `allow_always` (reason "... is always allowed for this project"), which were never announced by a `control_request`. Clients must ignore unknown `request_id`s |
| `result` | `node_id, text, cost_usd? (this turn's), session_id?, usage, is_error, reason?` | the turn's final result |
| `aside_delta` | `aside_id, text` | a piece of a side question's answer streams in (append) |
| `project_updated` | `project` | `project.update` changed a workspace (star, collection, archive, trash); carries the whole `Project`; sent to every connection, whatever project it subscribed to |
| `aside_deleted` | `aside_id` | `aside.delete` hid an aside; sent to every connection of the project (clients drop it) |
| `aside_updated` | `aside` | an aside was created (`streaming`), finished (`done`), failed (`error`) or got a branch (`branch_node_id`); carries the whole `Aside` |
| `context_usage` | `node_id, total_tokens, max_tokens` | after a successful turn, the daemon stored its context snapshot; fetch the breakdown with `context.usage`. Small on purpose (every event is a database row) |
| `plan_updated` | `node_id, tasks` | the plan stored at `node_id` changed: a `TaskCreate` / `TaskUpdate` of that node's turn succeeded, or a btw asked at that node changed a task's status. `tasks` (`PlanTask[]`) is the whole plan, as `plan.get` returns it for that node |
| `view_updated` | `view` | a View was created, changed or restored; carries the whole `View` |
| `view_deleted` | `view_id` | `view.delete` hid a View; clients drop it |
| `error` | `node_id?, message, reason?` | a turn-level failure |

## Records

- **Project**: `id, path, name, created_at`; optional, omitted while default: `starred` (bool), `collection` (string), `state` (`archived` \| `trashed`; absent = `active`), `trashed_at` (unix ms).
- **Node**: `id, project_id, parent_id (null = root), role ("user"|"assistant"), status ("draft"|"streaming"|"done"|"error"), content (NodeContent), claude_session_id (null until known), x, y (reserved, ignore), created_at`. A turn is a user node plus its assistant child.
- **NodeContent**: `text` (default `""`); optional, omitted when empty: `tools` (ToolCall[]), `cost_usd` (cost of THIS turn: the CLI's cumulative `total_cost_usd` minus the total last seen for the session the turn resumed; rows from before this fix hold the cumulative total), `session_cost_usd` (the CLI's cumulative total at the end of the turn, as reported), `model` (user node: the model the turn asked for; assistant node: the model the CLI reported in `system/init`), `effort` (user node: the level the turn asked for), `permission_mode` (user node: `ask` | `plan`, absent = `ask`), `resume_fallback` (assistant node, default false: the CLI no longer had the parent's session, "No conversation found with session ID", so the daemon ran the turn again once without `--resume`, replaying the history as text; cost is then that run's alone), `error` (set when status is `error`), `end` (EndReason), `api_status`, `resend_of` (user node: the sent user node this one re-asks, set by `turn.resend`), `finished_at` (assistant node: unix ms when the turn left `streaming`, whatever the reason; turn duration = `finished_at - created_at`; absent while running and after a daemon restart, when the end is unknown). **Chat metadata** (on a chat's ROOT node only, see `chat.update`; omitted while default): `title`, `title_by`, `description`, `described_by` (`owner` | `agent`), `starred`, `collection`, `state` (`archived` | `trashed`), `trashed_at`, `off_canvas` (closed on the canvas, `chat.canvas`).
- **Request line limit**: a request line over 32 MB gets `bad_request` (id 0) and the connection is closed (input is discarded unbuffered first).
- **Aside**: `id, project_id, node_id? (the chat node it was asked from), question, status ("streaming"|"done"|"error"), content (NodeContent: `text` = the answer, plus `tools`, `cost_usd`, `model`, `error`, `end`, `finished_at`), created_at, branch_node_id? (set by `aside.branch`: the user node of the branch's first turn; the client's "→ branch" tag)`. Verified against the real CLI (`fixtures/claude/aside_A.ndjson`): `--permission-prompts none --resume --fork-session` combine (the btw's transcript is kept since the ADR 0007 amendment; the recording also had `--no-session-persistence`), and no tool flag is passed because any would lose the prompt cache (ADR 0007); the argv is in `claude::aside_command`.
- **Attachments** (`turn.send.attachments`, `content.attachments` on the user node): an **AttachmentInput** is `{kind ("image"|"file"|"diff"|"note"), name, media_type?, data}`; `data` is standard padded base64 for `image` (`media_type` required: `image/png|jpeg|gif|webp`) and UTF-8 text for every other kind. The client reads the bytes itself; the daemon never opens a user path. The node records **AttachmentRef**s `{id, kind, name, media_type?, size}` (`size` = decoded bytes), never the bytes: fetch them with `attachment.get`. Limits (any breach is `bad_request` naming the attachment, before a node is created or `busy` taken): at most 20 attachments, image <= 5 MB decoded, text <= 256 KB each and 1 MB in all, 20 MB total, name 1-200 chars with no control characters or newlines, PDFs not supported. What Claude receives: with no attachments the stdin `content` is the plain prompt string (unchanged); with attachments it is an array of blocks: image blocks first, then one text block per text attachment (`<attachment kind="file" name="...">...</attachment>`), then the prompt as the last text block. The prompt still must not be empty (an image alone is not a message). `content.text` is only what the user typed. A `turn.resend` re-sends the original's attachments (same rows, refs copied to the new node). If the session cannot be resumed and the history is replayed as text, earlier attachments appear by name only (`[attached image: shot.png]`). Data is kept forever (no delete). Verified against the real CLI (`fixtures/claude/attach.ndjson`): `claude -p` accepts `image` content blocks on stream-json stdin (the model read the picture, via its own image cache); text attachments need no CLI feature.
- **View** (`view.*`, ADR 0011): `id, project_id, node_id?` (the turn it was made at; its chat is that node's root), `linked_id?` (the chat/branch whose context gets it before each message; absent = unlinked), `state` (`open` \| `minimised` \| `hidden` \| `closed`; an unknown value reads as `unknown`), `tabs` (ViewTab[], in order), `created_at, updated_at`. Window geometry is canvas layout, not part of a View. A **ViewTab** is `{kind, title, node_id?, tool_use_id?, path?, text?, media_type?, data?}`: `kind` is `diff` \| `file` \| `output` \| `note` \| `image` \| `progress` (unknown reads as `unknown`); content Claude made is referenced (`node_id` + `tool_use_id` of the tool call), content the user made is stored (`text` for a note or file, `data` + `media_type` for an image, encoded as in AttachmentInput). `path` is a label; the daemon never opens it. A tab whose node was purged keeps its `node_id`: render it as gone.
- **ToolCall**: `id, name, input (any JSON), result` (omitted while running), `is_error` (default false), `started_at` / `finished_at` (unix ms: when the daemon saw the `tool_use` / `tool_result`; `finished_at` absent while running or if the turn ended first).

- **EndReason** (`content.end`, and `reason` on the `result` / `error` events): why a turn ended. Status stays `done` / `error`; clients branch on `end`, never on `content.error` text, which is for display. Values: `completed` (the only one with status `done`), `cancelled` (`turn.cancel`), `overloaded` (API status 529), `rate_limited` (429), `auth` (401/403), `api_error` (any other API status), `cli_error` (error result with no API status, e.g. max turns), `spawn_failed`, `crashed` (process exited without a result), `daemon_restarted`, `internal` (turn task panicked). Clients must treat an unknown value as `unknown` (serde `other`) and show the `error` text. `api_status` is the HTTP status the CLI reported, when it was a number. The error `result` shape is recorded for a bad model (`fixtures/claude/api_error.ndjson`: `subtype:"success"`, `is_error:true`, `api_error_status` 404 → `api_error`); other error shapes (e.g. a 529) are still UNVERIFIED, and an unrecognised error is `cli_error`. Migration 0003 backfills `end` for old finished turns from the old error text, once.

All times come from the daemon's clock, the same as `created_at` (`finished_at` is clamped to never precede its start). A client on another machine must not compare them with its own clock. Old rows get `finished_at` backfilled by migration 0002; tool times are not backfilled.
- **ContextUsage** (`context.usage`): `node_id, captured_at (unix ms), model, total_tokens, max_tokens, auto_compact_threshold?, categories[]`. A **category** is `{id?, name, tokens, kind, items[]?}`: `kind` is `used` | `free` | `buffer` (reserved for auto-compact) | `deferred` | `other` (a value a client does not know); classify on `kind` and `id` (the CLI's row id: `system_prompt`, `memory_files`, `skills`, ...), never on `name`, which is the CLI's English label. `items` are the rows under a category (`{name, tokens}`: memory files, skills, agents, tools) when the CLI listed them. The daemon gets it by writing a `get_context_usage` control request (`detail: "summary"`, so no token-count calls) to the turn's own `claude` process right after a successful `result`, and keeping the process open for at most 3 s. Recorded against CLI 2.1.332 (`fixtures/claude/context_usage.json`): `claude -p` answers after `result`, in a `{"type":"control_response","response":{"subtype":"success","request_id":..,"response":{...}}}` envelope. Real rows include `system_tools_deferred` (kind `deferred`: listed but NOT part of `total_tokens`) and `autocompact_buffer` (kind `buffer`); `messages` has no items (the CLI's `messageBreakdown` is not parts of that row). Still UNVERIFIED: the row shapes of `mcpTools` / `agents` / `memoryFiles` when non-empty. See ADR 0006. The raw answer (minus the terminal grid, capped at 256 KB) is kept per node in `settings` (scope `node:<id>`, key `context_usage`).
- **PlanTask** (`plan.get`, `plan_updated`): `id` (the CLI's task id, "1", "2", ...; unique per chat), `subject`, `description?` (omitted when empty), `active_form?` (label while it runs), `status` (`pending` | `in_progress` | `completed`; an unknown value reads as `unknown`). Built by the daemon from Claude's `TaskCreate` / `TaskUpdate` tool calls once their result says they worked (recorded: `fixtures/claude/plan_tasks.ndjson`); subagent calls are skipped; the CLI's own task files are never read. Each node whose turn changed the plan stores its own copy, so every branch keeps its own plan; a node without one shows its nearest ancestor's. Turns and btws of one chat share one CLI task list (`CLAUDE_CODE_TASK_LIST_ID`, ADR 0010), so a btw's `TaskUpdate` is real: the daemon applies its status change (never a create, delete or rename) to the plan at the btw's `node_id`, and the chat's next turn from that branch point carries one `note` attachment named "Plan changes from a side question" listing the changes (sent once; visible on the user node like any attachment). A btw asked while the chat has a plan is told it may use `TaskUpdate` (text added to its question).
- **PermissionRequest**: `request_id` (opaque, `"<node_id>:<the CLI's id>"`: two live turns can send the same CLI id), `project_id, node_id, tool_name, input, tool_use_id?` (the `ToolCall.id` it is for, when the CLI said), `description?, decision_reason?, deadline_ms`.
- **ToolPermission** (`ToolCall.permission`): what the permission bridge did for that call: `outcome` (`pending` | `allowed` (allow, allow_always, or auto-allowed) | `denied` (deny or defer) | `timed_out` | `cancelled` (the turn ended or was stopped first, or the daemon restarted) | `unknown` for values a client does not know), `requested_at`, `resolved_at?` (absent while pending). Absent on a tool that never asked (the user's own Claude allow rules covered it) and on old rows; a deny from the user's own Claude deny rules never reaches the bridge, so it is absent too. The turn writes it, the bridge only reports: it is on the node by the time the `tool_result` is. Run time of a tool that waited = `finished_at - permission.resolved_at`.
- **Decision**: see above.

After a daemon crash mid-turn, `streaming` nodes become `error` on restart.

## Turn lifecycle

1. Connect, `project.list` (or `project.add`), pick a `project_id`.
2. `events.subscribe {project_id}`; handle the returned pending `PermissionRequest[]` (a client reconnecting mid-turn sees these).
3. `node.list` to load the tree. Keep order after events with the same preorder rule (siblings and roots sorted by id; a node with a missing parent is a root).
4. `branch.create {project_id, parent_id}` returns a draft node (skip to step 5 to add a child to an answered node).
5. `turn.send {node_id, prompt}` returns `TurnStarted`; `node_updated`/`node_created` events follow for the same nodes.
6. `assistant_delta` events stream text; `tool_use` / `tool_result` events report tool calls.
7. If a tool needs approval: a `control_request` event arrives and the turn pauses.
8. Any client answers with `permission.respond`.
9. Every subscribed client gets `permission_resolved`; the turn continues.
10. `result` arrives with final text, cost, `session_id`.
11. `node_updated` carries the finished assistant node (`status` `done`, or `error`). Treat that node as authoritative over locally accumulated deltas.

## AskUserQuestion

Arrives as a `control_request` with `tool_name: "AskUserQuestion"` and `input.questions` listing the questions and options. Answer with `allow` and `updated_input` = the original `input` plus an `answers` map from question text to chosen option label:

    {"id": 9, "method": "permission.respond", "params": {"request_id": "r1", "decision": "allow",
      "updated_input": {"questions": [...], "answers": {"Which DB?": "SQLite"}}}}

## Timeouts and deny

`deadline_ms` (unix ms) is when the daemon auto-denies an unanswered request; it then emits `permission_resolved` with `allowed: false` and a reason. A late `permission.respond` for a resolved request is a `not_found` error. `allow_always` is never remembered for `AskUserQuestion` or any request the CLI flags as needing user interaction: those prompt every time. `deny` takes an optional `message` passed back to the agent as the reason.

## Example session

    socat - UNIX-CONNECT:"${CLERSE_SOCKET:-$XDG_RUNTIME_DIR/clerse/clerse.sock}"

Type one line at a time; replies and events print as lines:

    {"id":1,"method":"project.add","params":{"path":"/home/me/code/demo"}}
    {"id":2,"method":"events.subscribe","params":{"project_id":1}}
    {"id":3,"method":"branch.create","params":{"project_id":1}}
    {"id":4,"method":"turn.send","params":{"node_id":1,"prompt":"say hi"}}
    {"id":5,"method":"permission.respond","params":{"request_id":"<from control_request>","decision":"allow"}}

Expect `{"id":4,"result":{"user_node":...,"assistant_node":...}}`, then `assistant_delta` lines, then `result` and `node_updated`.
