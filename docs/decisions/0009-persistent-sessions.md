# ADR 0009 — Persistent stream-json sessions (amends ADR 0001 #2)
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Plan: `docs/status/PROGRESS.md` "Next (v0.1)" P1

ADR 0001 #2 said: resume always adds `--fork-session`, so every assistant node has its own session id. That stays true
for every **spawned** process. What changes: a turn that continues from the node a live process just produced no longer
spawns; it writes the next user message to that process's stdin (recorded, `dev/fixtures/claude/multiturn.ndjson`: same
session id, `system:init` again, ~0.07 s overhead instead of a spawn + resume). The continued session then holds
several nodes. No SPEC §4 decision changes.

## Decision
- **Per node:** `nodes.last_message_uuid` (migration 0007) = the `uuid` of the last top-level `assistant` line of the
  node's turn (`CliEvent::MessageUuid`). `claude_session_id` is as before (the process's session at the end of the turn).
  Written at `result`, before the chat's turn slot is released. Rows from before have none.
- **Reuse:** `turn.send` from assistant node A takes the idle process whose last node is A (`live::Pool::take`) when
  (a) A has a resume point, (b) the process was started with the same bin, cwd, **model, effort and permission mode**
  as this turn (ADR 0006: those are command-line flags; no recorded control request changes them, so a difference means
  a spawn), (c) it is not a `turn.resend` (always a fork, ADR 0005) and (d) it is still alive.
- **Otherwise spawn** `--resume SID --resume-session-at UUID --fork-session` (the `--resume-session-at` part only when A
  has a uuid). The new process has a fresh session id, so spawned branches still never share a transcript. Recorded:
  `dev/fixtures/claude/fork_at.ndjson`. The text the CLI prints when the uuid is not in the
  session is `No message found with message.uuid of: <uuid>` (taken from the 2.1.332 binary's strings, NOT recorded;
  `dev/fixtures/claude/gone_uuid.ndjson` is `gone.ndjson` with that text). The resume-miss fallback (rerun with the history
  as text) matches it and "No conversation found", for turns and btws (review-7 #1).
- **Lifetime:** a turn that ended `done` parks its process in the pool under its node (the tip). At most
  `global/max_live_processes` idle processes (0-8, default 3; 0 = never keep one; the default is not backed by a measurement of memory use), least recently used killed first;
  an idle process is killed after `global/live_idle_secs` (1-86400, default 600). An error result, a cancel, a crash or
  a resume miss kills the process (SIGKILL of its group, as before). Daemon shutdown kills idle ones too.
- **Concurrency (ADR 0008) unchanged:** a turn holds its process while it runs, so it is neither idle nor evictable. An
  idle process is not a running turn: `claim_turn` and `max_concurrent_turns` never see it. Total processes can reach
  `max_concurrent_turns + max_live_processes`.
- **Context usage (ADR 0006 section 2):** the `get_context_usage` request after `result` is the same, and the turn
  waits for its answer (or 3 s) before parking the process, so the answer lands on the right node. Anything an idle
  process prints later (a late answer) is dropped when the next turn takes it.
- **Cost:** the CLI's `total_cost_usd` is cumulative per session, and a fork inherits the whole source session's total
  (spike: even past the cut). A turn's cost is its total minus the largest total any node of the session it continued
  or forked recorded (`Store::session_cost_base`; for an unshared session that is the parent's total, as before).
  Side questions use the same base.
  Amended 2026-12-19: the turn's cost is now read from `result.model_usage_since_last_result`, because a resumed
  process no longer inherits the source's total in CLI 2.1.353 (the subtraction gave 0); the base only serves a
  `result` without that field.
- **Side questions (ADR 0007):** unchanged except the fork is cut with `--resume-session-at` at the node it resumes, so a
  btw does not see turns a live process appended later. They never touch the pool and run while a process is live.
- A user message can arrive while the previous turn's process is still answering its context request (up to 3 s): the
  turn waits for that process (`live::Settling`, `Pool::take_wait`) and continues in it, so no second spawn. A Stop
  during the wait ends the turn at once, without touching the process (review-7 #3). (Earlier drafts spawned a fork;
  the code does not.)
- **Unsolicited output while parked (recorded, `dev/fixtures/claude/bg_idle.ndjson`, from `bg.ndjson`):** when a background
  shell ends, the CLI wakes by itself (task_notification, a new `init`, an `assistant`, a `result`): a paid turn nobody
  sent. A parked process that prints any of `assistant`, `result`, `control_request`, `system:init` or
  `system:task_notification` is killed at once (logged), so the next send spawns with `--resume-session-at`. Background
  shells therefore die with their process (when it is killed, evicted, idles out or the daemon stops); owner decision
  in `docs/status/HUMAN.md`.
- Lowering `max_live_processes` kills the extra idle processes at once (`Pool::trim`, review-7 #4).

## Costs and risks
- A live process holds memory and its tool subprocesses (background shells) until it is evicted or times out.
- A continued session's transcript is one growing file; deleting a node in the DAG never rewrites it (the DB is the
  source of truth, the transcript a cache).
- A per-turn change of model or effort costs a spawn (and a cache miss for the new model), as before.
