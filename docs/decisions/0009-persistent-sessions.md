# ADR 0009 — Persistent stream-json sessions (amends ADR 0001 #2)
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Plan: `docs/PROGRESS.md` "Next (v0.1)" P1

ADR 0001 #2 said: resume always adds `--fork-session`, so every assistant node has its own session id. That stays true
for every **spawned** process. What changes: a turn that continues from the node a live process just produced no longer
spawns; it writes the next user message to that process's stdin (recorded, `fixtures/claude/multiturn.ndjson`: same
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
  `fixtures/claude/fork_at.ndjson`. UNVERIFIED: the text the CLI prints when the uuid is not in the session; the
  resume-miss fallback (rerun with the history as text) only matches "No conversation found".
- **Lifetime:** a turn that ended `done` parks its process in the pool under its node (the tip). At most
  `global/max_live_processes` idle processes (0-8, default 3; 0 = never keep one), least recently used killed first;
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
- **Side questions (ADR 0007):** unchanged except the fork is cut with `--resume-session-at` at the node it resumes, so a
  btw does not see turns a live process appended later. They never touch the pool and run while a process is live.
- A user message can arrive while the previous turn's process is still answering its context request (up to 3 s): the
  process is not idle yet, so that turn spawns a fork (correct, one spawn more). It is parked afterwards under its old
  tip and may serve a later turn from that node.

## Costs and risks
- A live process holds memory and its tool subprocesses (background shells) until it is evicted or times out.
- A continued session's transcript is one growing file; deleting a node in the DAG never rewrites it (the DB is the
  source of truth, the transcript a cache).
- A per-turn change of model or effort costs a spawn (and a cache miss for the new model), as before.
