# ADR 0007 — Side questions ("btw") run without the permission bridge
Date: 2026-11-30 · Status: proposed, needs owner sign-off (it relaxes SPEC §4.4) · Plan: `backend-attach-btw.md` section 3, in git history before 2026-12-20 (tag `pre-cleanup-2026-12-20`, `docs/archive/plans/`)

Relaxes ADR 0001 #5 ("one `claude` process at a time") and SPEC §4.4 ("every tool approval goes through the
permission bridge") for one narrow case. No other SPEC §4 decision changes.

## Decision
- `aside.ask {node_id, prompt}` starts a second, short-lived `claude -p` while a turn may be running. It does not take
  `App.busy`. At most 2 run at once (`busy` for a third); 120 s wall clock, then it is killed and ends `error`.
- It forks the chat's last finished assistant session (`--resume <sid> --fork-session`); the running turn's prompt and
  text so far are added as plain text. No finished session: the chain is replayed as text. The framing sits in the user
  message, not `--append-system-prompt`, so the cached prefix is unchanged.
- **No approval is ever given to a btw.** Two layers: the CLI runs with `--permission-prompts none` (anything that
  would prompt is denied by the CLI itself) and without `--permission-prompt-tool`, and if a `control_request` still
  arrives the daemon answers `deny` (or "unsupported") at once. Nothing from a btw reaches `permissions::on_request`, so
  no permission card can come from one. `--permission-mode manual`, never `--dangerously-skip-permissions`.
- Tools: the chat's own list (plan option A; was option B, amended 2026-11-30 after the real recording). Since ADR
  0010 that means the chat's exact `--tools` allowlist (same prefix), and never a btw-only `--disallowedTools`. Any tool flag changes the prompt prefix: B read 0 cached tokens and wrote 23,291, A read 25,244
  and wrote 337. Safety rests on `--permission-prompts none` (nothing that would prompt runs; no `control_request`
  appeared) plus the daemon's own deny. Tools that need no approval still run: read-only ones in the chat's working
  tree, and (ADR 0010) the Task tools on the chat's shared task list; the daemon mirrors only status ticks
  (`docs/status/HUMAN.md`, needs sign-off).
- ~~`--no-session-persistence`: no transcript on disk.~~ Amended 2026-11-30 (below): the transcript is kept.
- Storage: an `asides` table (migration 0005), not a "side" flag on `nodes`: every reader of `node.list` would
  otherwise have to filter it out. Question and answer are never in the DAG and never in the main session.
- Same model and effort as the chat (its newest turn's choice, then `global/model`): a different model misses the prompt cache.
- `aside.delete` exists (a finished aside only); the plan listed it as "not now", the UI's btw history needs it.

## What "cannot be granted a tool" means (corrected after review-5)
It means: **no approval is ever given.** It does not mean no tool runs. Tools the CLI runs without asking (read-only
ones, anything the user's own allow rules cover) still run in a btw, with no card, in the chat's working tree, and
their rows are not shown to the user in the Reader (Reader cut 2026-12-07). Everything that would need an approval is denied by the CLI itself
(`--permission-prompts none`): recorded in `dev/fixtures/claude/aside_deny.ndjson`, a btw told to Write a file and run
`touch` got both calls denied by the CLI ("no approval surface"), `permission_denials: [Write, Bash]`, no file created,
no `control_request`, cache read 77k. The daemon's own deny of a `control_request` is a second layer that the CLI does
not exercise with these flags. The safety property therefore rests on the CLI's own deny; the owner must sign off.

## Verified against the real CLI (2.1.332, haiku, 2026-11-30; `dev/fixtures/claude/aside_A.ndjson`)
- `--permission-prompts none --no-session-persistence --resume <sid> --fork-session` work together (U3, U4).
- Option A keeps the cache (U5). Options B and C lose it.
- No task-list tool (`TodoWrite` or `Task*`) exists in a `-p` session under these flags (U6): the model searched for it
  and found nothing. A btw cannot tick the plan through a tool; the UI's display overlay is all that works.

## Costs and limits
- A btw costs about one cache read of the chat plus a short answer. `cost_usd` inherits the same cumulative-total
  correction as turns (`per_turn_cost`). Rate limits are shared with the main turn.
- ADR 0003 still applies: any same-user process can call `aside.ask` and spend quota, as with `turn.send`.

## Amendment 2026-11-30: btw transcripts are kept (run 7 P2c)
- Why: the owner-reviewed btw rule (SPEC §7, side questions) says "Turn into branch" RESUMES the btw's own forked session: no rerun, cache
  warm, forked from when the btw was asked. With `--no-session-persistence` there is no transcript to resume, so P2b
  re-asked the question (one more answer, docs/status/HUMAN.md).
- Decision: `aside_command` drops `--no-session-persistence`. The btw's `session_id` (from its init; the rerun's when
  the forked session was gone) is stored on the aside row (migration 0012, store only, not in the protocol).
  `aside.branch` makes the branch's first turn from the btw's question and answer without a model call; its reply
  node carries the btw's session id, so the branch's next message resumes it with `--fork-session` (every spawn forks).
  A gone transcript is handled like any turn's: one rerun with the chain (incl. the btw's question and answer) as text.
  No session or no finished answer (cancelled, failed, older btws): the P2b re-ask stays as the fallback.
- Cost: one transcript per btw under `~/.claude/projects/` (the CLI's own store; a disposable resume cache per
  CLAUDE.md, never read by Clerse). The btw session holds the btw framing line and, when a turn was running, the "main
  chat has continued" text: the branch's next turn sees those as history.
- Unchanged: no approval is ever given to a btw; the flags that make that true are untouched.
