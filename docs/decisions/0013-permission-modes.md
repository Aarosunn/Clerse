# ADR 0013 — Permission modes (Ask / Auto / Plan / Bypass)
Date: 2026-12-08 · Status: accepted (owner ruling, C23d) · Supersedes: ADR 0006 §3 ("Per-turn permission mode") · Amends: CLAUDE.md Hard rules ("approval rule": Auto and Bypass allowed only when the user picked them for a chat window in the UI)

## Context
ADR 0006 restricted `PermissionMode` to `ask` and `plan` per turn so nothing could skip the permission bridge. The owner subsequently decided (2026-12-05 window ownership; 2026-12-08 port-run ruling) to support four permission modes — Ask, Auto, Plan, and Bypass — owned by the **chat or branch window**, defaulting to Ask, with strict safety invariants ensuring Auto and Bypass can never be activated accidentally or leak across branches.

## Decision

### 1. Four closed permission modes
`PermissionMode` is a closed enum (`crates/clerse-protocol/src/records.rs`):
- `ask` (default) → `--permission-mode manual`: asks through Clerse's permission bridge for every tool the user's own Claude allow rules do not cover.
- `auto` → `--permission-mode auto`: Claude's own classifier approves safe actions without hitting the bridge; unsafe actions still ask through the bridge (recorded: `dev/fixtures/claude/mode_auto.ndjson`).
- `plan` → `--permission-mode plan`: read-only planning; no project tools run, though recorded (`dev/fixtures/claude/plan.ndjson`) the CLI writes its own plan file under `~/.claude/plans/` without asking. A remembered "allow always" rule is not applied in a plan turn, and answering `allow_always` allows once without persisting a rule.
- `bypass` → `--permission-mode bypassPermissions`: the CLI skips permission prompts.

Any other string (`bypassPermissions`, `acceptEdits`, `dontAsk`, `manual`, etc.) fails to parse on the wire. No client string ever reaches `--permission-mode`.

### 2. Window ownership and persistence
- The **chat or branch window** owns its permission mode, defaulting to **`ask`** (deliberate departure from the HTML artifact's `auto` default, kept by owner decision).
- Modes are persisted in the existing `settings` table under scope `window:<head>` and key `permission_mode` (no SQL migration needed), where `<head>` is the window's head node (the chat root or branch head).
- Two RPCs manage it:
  - `chat.set_mode {node_id, mode}` → `ChatMode {node_id, mode}` (resolved window head); emits `chat_mode_updated` when changed.
  - `chat.get_mode {node_id}` → `ChatMode {node_id, mode}` (`ask` when never explicitly set).
- `settings.set` refuses any write to `window:*` scopes or the `permission_mode` key (`bad_request`), and the daemon never reads any global setting or environment variable for permission mode.
- Changing the mode of a window with an idle pooled process (ADR 0009, whose process `Key` includes `mode`) evicts that process immediately so the next turn spawns with the new `--permission-mode`.
- Legacy `TurnOptions.permission_mode` on `turn.send` (ADR 0006) is kept only for `ask` and `plan` so existing Ask/Plan UI clients keep working until C23u. Sending `auto` or `bypass` in `TurnOptions.permission_mode` is rejected with `bad_request`: `Auto` and `Bypass` reach the CLI **only** from `chat.set_mode` on that window.

### 3. Fork and branch isolation (fork rule)
Every newly created window starts in **`ask`** regardless of its parent window's mode — a `Bypass` or `Auto` parent never leaks into a child window. Specifically, every creation path creates a fresh window boundary in `Ask`:
- a new root chat (`branch.create {parent_id: None}`),
- a branch (`branch.create {parent_id: Some(_)}`, whether from the tip or an older node),
- a direct fork (`turn.send` on an assistant node that already has a visible candidate child: one continuing its window or one forked off it, not a retry or branch head; `Store::child_left`),
- a retry or edit-and-resend sibling (`turn.resend` on either a root or non-root user node; unlike `root_of`, window head resolution does **not** follow `resend_of`),
- a btw-branch (`aside.branch`, both its session-carrying fast path and its re-ask fallback path),
- a sub-branch of a `Bypass` branch.

Branches made before these marks existed (before 123fb26) are marked by migration 0023: every id in a project's `ui.fork_heads` setting, every btw branch head and every unsent non-root draft gets `window:<id>/permission_mode = "ask"` unless it already has a mark (R-C6). Without it, such a branch made from its parent's newest reply was taken for the continuation of the parent's window and inherited its Auto / Bypass and `/clear` epoch. Direct forks from before the marks (a `turn.send` beside an existing child) are windows only through rule 4, which needs the older sibling's row; migration 0025 marks each child rule 4 classifies as forked off in Ask, and `purge_deleted` runs the same statement before it hard-deletes soft-deleted siblings (R-F3).

### 4. Safety invariants (each pinned by its own test)
1. **Aside & describe commands unchanged:** `drivers/claude/command.rs::aside_command` and `describe_command` keep their fixed `--permission-mode manual --permission-prompts none` flags and never attach `--permission-prompt-tool` or adopt the window's mode.
2. **Banned flags never emitted:** `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`, `acceptEdits`, and `dontAsk` never appear in any command built by the daemon (`command`, `aside_command`, `describe_command`).
3. **User-pick-only activation:** `auto` and `bypassPermissions` reach the CLI solely from a mode stored for that window via `chat.set_mode` — never from a default, global setting, `settings.set`, environment variable, `TurnOptions`, or inherited value.
4. **Fork isolation:** every branch, fork, retry/edit sibling, and btw-branch starts in `ask`.
5. **Actual reply model recorded in Plan mode:** the assistant node stores the model the CLI actually answered with (`stream_event:message_start` / top-level `assistant.message.model`, falling back to `result.model_usage_since_last_result` / `modelUsage`, ignoring `"<synthetic>"` from local commands like `/model`), rather than the requested alias or `system:init`'s model (B4 finding: `dev/fixtures/claude/mode_plan.ndjson` requested `--model haiku` and `init` echoed `claude-haiku-5-5`, while the CLI answered on `claude-sonnet-5-5`).
6. **Bridge stays active under Auto / Bypass:** any `control_request` (`can_use_tool`) the CLI still sends under `Auto` or `Bypass` goes through `control/permissions.rs` exactly as in `Ask` and is never auto-answered by the daemon.

### 5. Turn mode on `PermissionRequest` (plan-turn flag)
`PermissionRequest` gains `mode: PermissionMode` (`#[serde(default, skip_serializing_if = "PermissionMode::is_ask")]`), carried on both live `control_request` events and `inbox.list` (pending and decided). Clients (such as the Hub's Waiting list) can distinguish a Plan-mode request from an Ask, Auto, or Bypass request while older persisted rows deserialize cleanly as `ask`.

## Rejected alternatives
- **Removing `TurnOptions.permission_mode` immediately:** would break the existing Ask/Plan pill in `clerse-ui` before C23u updates the UI to `chat.set_mode`. Restricting it to `Ask | Plan` only preserves backwards compatibility with zero risk of escalating to `Auto` or `Bypass`.
- **Adding a `nodes` column (migration 0023):** unnecessary schema churn while migrations 0021 (C21d) and 0022 (C27) are reserved; `settings` under protected `window:<head>/permission_mode` persists cleanly across restarts with zero migration ordering hazards.
- **Using a boolean `plan_turn` on `PermissionRequest`:** carrying `mode: PermissionMode` is strictly more general (identifies Plan, Auto, Bypass, and Ask) at the same wire cost.

## Costs and risks
- `Auto` and `Bypass` delegate tool approval (partially or completely) to Claude Code's CLI when the user explicitly selects them for a window; C23u will pair Bypass with an unmistakable approvals-off cue in the window chrome.
- Changing a window's mode evicts its parked process, so the next turn pays a spawn + `--resume-session-at` (same cost as changing model or effort, ADR 0009).
- In `Plan` mode, the CLI may still write to `~/.claude/plans/` without raising `can_use_tool` (unchanged from ADR 0006, open question in `docs/status/UNSETTLED.md`).
