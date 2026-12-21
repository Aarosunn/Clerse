# ADR 0010 — The driver passes an explicit `--tools` allowlist, incl. the Task tools
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Spec: `docs/spec/V010-SPEC.md` section 10

`claude -p` has no plan tool by default, so the Plan card has nothing to read. Verified 2026-11-30 (claude 2.1.332):
passing `--tools ...,TaskCreate,TaskUpdate,TaskList` makes the tools appear in `system:init` and Claude uses them;
`CLAUDE_CODE_ENABLE_TASKS` does nothing; `TodoWrite` is gone. `--tools` is an allowlist: any built-in tool not named
is unavailable. No SPEC §4 decision changes (§4.1 still drives the official `claude -p`; §4.4: the list only limits
which tools exist, every approval still goes through the permission bridge; it never approves anything).

## Decision
- Every chat process (`claude::command`) passes `--tools <list>`. The list is one constant in `claude.rs`, so it is
  reviewed in one place. It names every built-in tool Clerse wants on purpose, plus `TaskCreate,TaskUpdate,TaskList`.
- Initial list (phase 2 checks it against a freshly recorded `system:init`; the owner can change it on review):
  `Task, Bash, Read, Edit, Write, NotebookEdit, WebSearch, WebFetch, Skill, ToolSearch, Monitor, TaskStop,
  TaskCreate, TaskUpdate, TaskList` (plus `Glob`/`Grep` if the CLI still exposes them). Left out on purpose:
  scheduling and remote tools (`Cron*`, `ScheduleWakeup`, `RemoteTrigger`, `PushNotification`), worktree tools
  (`EnterWorktree`, `ExitWorktree`: no worktrees in v0, §4.3) and agent-bus tools (`SendMessage`, `ListAgents`,
  `Workflow`, §4.7).
- The parser reads the `tools` array of each `system:init`. A tool there that is not in the list (an MCP tool, a tool
  a newer CLI adds) is logged once per process (`warn`), never fatal, never removed. Unknown fields stay ignored.
- Side questions (`aside_command`) pass the SAME list. ADR 0007 kept the btw's tool list equal to the chat's because
  any change to it changes the prompt prefix and loses the cache (recorded: cache_read 25k -> 0); passing the chat's
  exact `--tools` keeps that true.
- The plan is built from `TaskCreate` (subject, description, activeForm) and `TaskUpdate` (taskId, status) tool uses.
  Events with a `parent_tool_use_id` (a subagent's tasks) are skipped. Each branch has its own plan.
- A btw's `TaskUpdate` becomes a tick overlay on the main chat's plan and a short note on the chat's next turn (the
  removed `plan_ticks` / `PLAN_HINT` logic, rewritten for the new tool shape; `docs/archive/plans/backend-attach-btw.md`).
- Fixtures first: `dev/fixtures/claude/plan.ndjson` is re-recorded with the list; whether `TaskUpdate` runs under the
  btw's `--permission-prompts none` is recorded too (if it is denied, the btw tick is dropped and logged in HUMAN.md).

## Costs and risks
- A tool the CLI adds later is unavailable until the constant is updated; the init log line is how we notice.
- The list changes the prompt prefix once: sessions recorded or resumed from before the change miss the cache on their
  next turn.
- If a user's own settings deny a listed tool, their settings still win (the list never grants permission).

## As built (phase 2a, 2026-11-30; recordings `dev/fixtures/claude/plan_tasks.ndjson`, `btw_tasks`, `btw_fork_notasks`)
- List (`claude.rs` `TOOLS`): `Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,ToolSearch,
  Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList`. `WebFetch` is kept although CLI 2.1.333 does not expose it
  (harmless). `ToolSearch` must stay: the Task tools are deferred and loaded through it. Task tools never ask for
  permission (chat or btw).
- Task list: the CLI keeps one per session id and every spawn forks, so the daemon sets
  `CLAUDE_CODE_TASK_LIST_ID=clerse-<chat root id>-<root created_at>` on every chat process and its btws. Per CHAT,
  not per branch: a fork resumes a transcript that already names tasks #1..#n, and a fresh list would answer
  "Task not found". Ceiling: `TaskList` in one branch also shows a sibling branch's tasks. The daemon never reads
  `~/.claude/tasks`.
- Plans per branch: migration 0009 `plans` (one row per node whose turn or btw changed the plan; the plan at a node is
  its nearest ancestor-or-self row). Applied when the tool result says it worked ("Task #N created successfully",
  "Updated task #N ..."). Protocol: `plan.get`, `plan_updated`, `PlanTask`.
- btw: its `TaskUpdate` (status only) ticks the plan at its node and is sent once to the chat's next turn as a `note`
  attachment "Plan changes from a side question". A btw asked while the branch has a plan is told it may use
  `TaskUpdate` (never create or delete).

## Amendment (run 7 P2 review fix, 2026-11-30)
- Added `AskUserQuestion` and `ExitPlanMode`: without them Claude cannot ask the user a question card
  (`dev/fixtures/claude/ask.ndjson`) and a plan-mode turn can never send its plan approval. Both still go through the
  permission bridge (`permissions.rs` `is_interactive`: asked every time, never "allow always"). In a btw they are
  refused like any other prompt (`--permission-prompts none`). Not yet verified against the real CLI's `system:init`.
- Also left out on purpose: `EnterPlanMode` (plan mode is the user's per-turn choice, ADR 0006, not Claude's),
  `DesignSync`, `ReportFindings`, `McpTaskCheck` (not v0 features). The init warn line names them if a CLI exposes them.
- btw ticks (review-p2): the tick goes to the plan at the chat's TIP (newest reply not in a deleted branch, looked
  up when the tool finishes), not at the node the btw was asked at: the CLI list is per chat, so that is what the
  Plan card at the tip must show, and the note is taken by the next turn from the tip. Only the status of a btw's
  `TaskUpdate` is applied; creates, deletes and renames are logged, not mirrored (the CLI already ran them; risk in
  `docs/status/HUMAN.md`).
