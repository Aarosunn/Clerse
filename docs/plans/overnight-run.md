# Overnight run 3: UX port, cleanup, optimise, real tests (owner go: 2026-12-19)

One hands-off run. The owner is asleep: no questions, nothing waits for review. This plan replaces
"How to work with me" and "When to loop vs. stay hands-on" in `CLAUDE.md` for the run. Architecture
guardrails and Hard rules in `CLAUDE.md` still apply. Limits from earlier runs do not apply unless
they are written here.

State: `docs/status/overnight-run-state.md` (read it first after any restart). Morning output: Deliverables.

## Goal
By morning the dev app (`crates/`) is the UX page (`artifact/ux.html` and its `ux-*` files) one to
one, on a cleaned-up codebase, measurably lighter and faster, proven with real Claude Code. Work
with full commitment: the port is doable tonight; do not hedge, stall or re-plan. The morning
report states exactly what passed and what did not.

## Owner decisions
- Port everything implemented on the UX page, one to one. UX changes are mostly canvas; Settings,
  Hub and menus are mostly ported already but are still checked.
- Open UX calls: decide, and log each one in the state file under "Calls made".
- Protocol, schema, driver and bridge changes are free: type, test, `docs/spec/PROTOCOL.md`, no waiting.
  A SPEC §4 change gets an ADR, written, not waited on.
- Code quality: fix architectural problems when found. No TODO / FIXME / workaround notes and no
  comment or doc that excuses a shortcut: fix the cause instead.
- Optimise after the port: memory down 80% (one fifth of the baseline), speed up 150% (2.5 times).
  Rewrite naive first-pass code. Baseline is measured after the port, before optimising.
- Real tests after optimising: every feature and corner with real Claude Code. Haiku wherever the
  test allows (model and effort switching need other models), on claude2 when possible, else the
  normal binary. Cap: $80 on claude2; $50 total on the normal binary. Per-process budget stays
  (`scripts/claude-capped.sh`); every run goes in `docs/status/cost-ledger.csv`.
- Accounts: use claude2, agy and codex first; this session last. Up to 4 builders at once.
- No pointless regression runs (see Checks).
- Git: tag before the run, local commits only, never push.
- This session orchestrates, reviews and is the only committer to `main`.
- Agent efficiency: after each builder ends, look at its log (tool calls, time, repeated commands).
  Cut redundant checking and slow steps from the next brief at once. Good results come before speed.
- Reviews by this session are spaced: one after the port, one after optimising, one final.

## Accounts and routing
| Account | Runner | Use |
|---|---|---|
| claude2 (Pro, any model) | `target-port-run/bin/run-c2 <name> <sonnet\|opus> <prompt> [worktree]` | builders (Sonnet; Opus for the hardest batch), reviews |
| agy (Gemini Pro) | `target-port-run/bin/run-agy <name> <model> <read\|edit> <prompt> [worktree]` | builders `gemini-4-neon-medium` or `gemini-helium-medium`; reviews at `-high`. Gemini models only |
| codex (Plus, small quota) | `target-port-run/bin/run-codex <name> <read-only\|workspace-write> <prompt> [worktree]` | chores only, `gpt-6-luna` low: locate code, summarise long output. The run never depends on it |
| this session | Haiku subagents | small chores; none while `target-port-run/run3/near-limit` exists |

- Wrap external runs in `target-port-run/bin/run-retry` so a usage limit waits for its reset and resumes.
- When an account is limited, move its next batch to another account; do not idle a lane.
- Usage: `agy usage`; claude2 `claude -p "/usage"` through the `run-c2` env; codex is not readable.
- Helium or Neon: first port batch goes to both on the same rows; keep the better one for agy builds.
- Runners never read credential files. Builders work in bypass mode with the runners' deny lists.

## Lanes
Worktrees `target-port-run/wt-1` .. `wt-4` (branch `run3-<n>`, own target dir `target-<n>`, seeded
with `cp -a --reflink=auto target target-port-run/target-<n>` so nothing compiles from zero).
Compiles go through `target-port-run/bin/cap-build`. Split by area so lanes do not collide:
1. protocol + daemon (whatever the parity rows need: records, events, store, features)
2. canvas: sections, tiling, drag and drop, main chat move, motion
3. chat window: messages, message actions, hidden replies, branches, radials, labels
4. Views: one file per View, Views window, loose cards, Add menu; then Settings / Hub / menu gaps
A protocol change lands on `main` first; lanes rebase onto it.

## Phases
0. Setup: tag `pre-overnight-run`; write `target-port-run/run3/session-id` (`$CLAUDE_CODE_SESSION_ID`);
   start the watchdog; make the worktrees.
1. Parity list: one claude2 Sonnet agent writes `docs/plans/parity.md` from the UX page, `ux-menu.*`,
   `ux-demo.*` and `docs/plans/port-gap-map.md`. One row per behaviour: id, behaviour, UX source
   (file + search string), app status (done / part / missing), lane, the test that proves it. It is
   the builders' work list and the test list; builders get rows, not the whole UX page.
2. Port: lanes work through their rows. Merge per batch (Checks). Session review 1 at the end.
3. Cleanup: architecture and naming across crates, dead code out, excuses out. Then the full suite.
4. Baseline, then optimise: `scripts/measure.sh` in fixed scenarios (idle, one long chat, 20 tiles,
   streaming reply, drag): RSS, frame time, start-up time, daemon RSS. Record before and after in
   the state file. Never loosen a check or a scenario to reach a target. Session review 2.
5. Real tests: the daemon's `CLERSE_CLAUDE_BIN` points at `target-port-run/bin/real-claude` (claude2
   through the cap script; give it a fresh run dir under `target-port-run/run3/real` and a process
   limit that fits the $80 cap). Cover each parity row's workflow end to end: send, stream, tools,
   permission cards in every mode, branch, edit / retry, btw, Views, /clear, model and effort
   switch, subagents, resume after daemon restart, errors and denials. A real Bypass turn only in
   a throwaway temp project with a harmless prompt. Fix what fails, re-run only what failed.
6. Morning package (Deliverables), final session review, run record in `docs/status/PROGRESS.md`,
   state file `status: DONE`, stop the watchdog timer.

## Checks
- Builder: build + its crate's tests for the rows it touched. Nothing else.
- Merge gate (script, no tokens): `cargo build` + tests of the crates in the diff. One commit per batch.
- Full suite (`cargo nextest run --workspace`, doc tests, clippy `-D warnings`, `cargo fmt --check`):
  only at the end of phases 2, 3, 4 and 6.
- Never weaken, skip or delete a test, lint or assertion to pass. A test whose behaviour the UX page
  changed is rewritten to the new behaviour.
- A failing batch: up to 3 root-cause attempts (third at high effort or Opus), then revert that
  batch, log it in the state file, mark dependents, move on.

## Working rules (copy into every builder brief)
From a session where 15 minutes of edits took 3 hours because of test overhead.
- Match the check to the change: one targeted test or probe of the exact behaviour, seconds long.
  The wide suite is never the feedback loop for one change and never a debugger.
- Tests the change makes stale: fix them in ONE pass at the end of the batch, with the batch's new
  tests. Never rewrite tests step by step while building.
- A test you just wrote fails: check the product directly first (a 30-second probe). If the product
  is right, fix the test; do not rerun a slow run to find out.
- Every command has a timeout, and every wait inside a test has one, so a cascade of failures ends
  in seconds. A run far past its expected time is stopped and looked at, not waited on.
- Before any step expected to take over 5 minutes, write the expected time in the log; when a batch
  runs at twice its estimate, stop and find out why.
- Say in the batch result what was not checked.
- Orchestrator: full suite once per phase end, in the background, while the next work starts.

## Reliability
- Heartbeat: `touch target-port-run/run3/heartbeat` at every step.
- Any long job of your own writes its pid to `target-port-run/logs/<name>.pid` (emptied at exit),
  as the runners do, so the watchdog knows work is alive.
- Watchdog (`scripts/run-watchdog.sh`, every 5 minutes): reads this session's 5-hour usage, sets
  `near-limit` at 90%, and resumes the session headless when the heartbeat is over 15 minutes old
  and no job is alive. Start: `systemd-run --user --unit=run-watchdog --on-calendar='*:0/5' "$PWD/scripts/run-watchdog.sh"`.
- State file: update after every merge, phase change and decision. It must be enough to continue cold.

## Headless mode (after a watchdog resume)
Nobody sees the terminal and no notification will wake you. Each resume is one turn: read the
state file, merge and review what finished, start the next batches detached
(`target-port-run/run3/launch <name> bash target-port-run/bin/run-retry ...`: its own systemd user unit; a `setsid nohup` child dies with the watchdog service when the turn ends, found 2026-12-19 08:20), update the state file, touch the
heartbeat, end the turn. The watchdog calls you again when the jobs have ended.

## Deliverables (morning)
1. `docs/status/overnight-run-report.md`: one page. Ported, numbers before and after, calls made,
   anything failed or reverted, spend. No narrative.
2. Contact sheet `target-port-run/run3/sheet/index.html`: per parity row, the UX page and the dev
   app side by side from screenshots the tests already took; mismatches first.
3. Guided checklist in the report: the short list only the owner can judge (feel of drag and
   motion), with how to open the app on the prepared project.
