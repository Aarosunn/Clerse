# ADR 0007 — Side questions ("btw") run without the permission bridge
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Plan: `docs/plans/backend-attach-btw.md` section 3

Relaxes ADR 0001 #5 ("one `claude` process at a time") and SPEC §4.4 ("every tool approval goes through the
permission bridge") for one narrow case. No other SPEC §4 decision changes.

## Decision
- `aside.ask {node_id, prompt}` starts a second, short-lived `claude -p` while a turn may be running. It does not take
  `App.busy`. At most 2 run at once (`busy` for a third); 120 s wall clock, then it is killed and ends `error`.
- It forks the chat's last finished assistant session (`--resume <sid> --fork-session`); the running turn's prompt and
  text so far are added as plain text. No finished session: the chain is replayed as text. The framing sits in the user
  message, not `--append-system-prompt`, so the cached prefix is unchanged.
- **A btw can never be granted a permission.** Two layers: the CLI runs with `--permission-prompts none` (anything that
  would prompt is denied by the CLI itself) and without `--permission-prompt-tool`, and if a `control_request` still
  arrives the daemon answers `deny` (or "unsupported") at once. Nothing from a btw reaches `permissions::on_request`, so
  no permission card can come from one. `--permission-mode manual`, never `--dangerously-skip-permissions`.
- Tool restriction: `--disallowedTools Bash,Edit,Write,NotebookEdit,Agent` (plan option B). `TodoWrite` is the one tool
  left available, for btw ticking the plan (plan section 4, step 2); it is still denied if the CLI asks to prompt.
- `--no-session-persistence`: no transcript on disk.
- Storage: an `asides` table (migration 0005), not a "side" flag on `nodes`: every reader of `node.list` would
  otherwise have to filter it out. Question and answer are never in the DAG and never in the main session.
- Same model as the chat (`global/model`): a different model misses the prompt cache.
- `aside.delete` exists (a finished aside only); the plan listed it as "not now", the UI's btw history needs it.

## UNVERIFIED (needs a real run; recording commands are in the run report)
- That `--permission-prompts none`, `--no-session-persistence` and `--disallowedTools` work together with
  `--resume --fork-session` (plan U3, U4).
- Whether `--disallowedTools` keeps the prompt cache (U5): compare `usage.cache_read_input_tokens` for options A, B, C.
  If B loses the cache, switch to C (`--tools TodoWrite`) or accept the cost.
- The plan tool's name in `-p` (`TodoWrite` vs `Task*`, U6).

## Costs and limits
- A btw costs about one cache read of the chat plus a short answer. `cost_usd` inherits the same cumulative-total
  correction as turns (`per_turn_cost`). Rate limits are shared with the main turn.
- ADR 0003 still applies: any same-user process can call `aside.ask` and spend quota, as with `turn.send`.
