# Autonomous runs: rules and lessons

Reusable rules from the four finished hands-off runs (port run 1 and 2, 2026-12-08/10; UX run, 2026-12-15;
overnight run 3, 2026-12-19). Their plans are in git history (tag `pre-cleanup-2026-12-20`: `docs/plans/port-run.md`,
`port-run-2.md`, `overnight-run.md`, `ux-run.md`, `port-gap-map.md`); their records too (`docs/status/PROGRESS.md`).

Current run: `v020-run.md`; where it differs from this file, it wins.

A run is autonomous only when the owner approved its plan in `docs/plans/` (`CLAUDE.md` "Approved autonomous runs").
Then nothing waits for review. Architecture guardrails and Hard rules in `CLAUDE.md` always apply.

## What a run plan needs
- Goal, owner decisions, and sources in order (which wins when they disagree).
- One state file in `docs/status/`: batch table (status, depends on, commits, notes) plus "Calls made". Update it
  after every merge, phase change and decision. It must be enough to continue cold. The run creates it at its start
  (`docs/status/overnight-run-state.md` is the path `dev/scripts/runs/watchdog.sh` reads; with no file the watchdog
  does nothing) and ends it with a `status: DONE` line, which stops the watchdog.
- Checks (below), lanes if any, deliverables for the owner (one-page report, pictures first).
- A work list of rows, not prose: one behaviour per row with its source, status and proof.

## Runners and helpers (`.runs/`, git-ignored, machine-local)
| Helper | Use |
|---|---|
| `bin/run-c2 <name> <sonnet\|opus> <prompt> [worktree]` | builder or reviewer on the claude2 account |
| `bin/run-agy <name> <model> <read\|edit> <prompt> [worktree]` | Gemini builder or reviewer |
| `bin/run-codex <name> <read-only\|workspace-write> <prompt> [worktree]` | chores and reading only |
| `bin/run-retry` | wraps a runner: waits out a usage limit and resumes |
| `bin/cap-build cargo ...` | compile under an 8 GB cap with a slot limit (add `-j 8` yourself) |
| `bin/cap-run` | run tests, the app or the daemon under a memory and time cap |
| `bin/real-claude` | `CLERSE_CLAUDE_BIN` for real tests: claude2 through `dev/scripts/real/claude-capped.sh` |
| `run3/gate <n> "<msg>"` | merge gate for lane n: merge main, build, test the crates in the diff, merge to main (needs `.runs/wt-<n>`, see Lanes) |
| `run3/launch <name> <cmd...>` | start a job in its own systemd user unit (survives a headless turn) |
| `dev/scripts/runs/watchdog.sh` | watchdog timer (below) |

Runners never read credential files. Builders run in bypass mode with the runners' deny lists.

## Accounts and quota
Check at the start of a run which accounts still work (the owner said not all of these plans will last).
- Main session (Claude Max): orchestrates. Its weekly limit matters most, so it runs few builders of its own.
- claude2 (Claude Pro, second login, `run-c2`): builds and reviews first and may use up its weekly limit. Medium
  effort; high only on a batch's third attempt.
- agy (Gemini AI Pro, student plan, `run-agy`): Gemini models only, never its Claude models. The models offered change
  per sign-in: run `agy models` and `agy usage` before planning.
- codex (ChatGPT Plus, `run-codex`): small quota; chores and reading only. A run never depends on it.
- How many builders at once: the run plan says (2 when it does not). Never stop a running builder to save quota: when a limit stops one, wait
  for the reset and resume (`run-retry`). If an account is out, its next batch goes to another; do not idle a lane.

## Checks
- Builder: build plus the tests of the crates it touched. Nothing else.
- Merge gate (script, no tokens): `cargo fmt --check`, build, tests of the crates in the diff. One commit per batch.
- Full suite (nextest, doc tests, clippy `-D warnings`, fmt): once per phase end, in the background.
- `dev/scripts/test/e2e.sh`: at a part's end and in every batch that changes a flow it drives; that batch updates it.
- Never weaken, skip or delete a test, lint or assertion. A test of behaviour the design changed is rewritten.
- Failing batch: up to 3 root-cause attempts (third at high effort or Opus), then `git revert` it (never reset),
  log it in the state file and `docs/status/UNSETTLED.md`, mark dependents blocked, move on.

## Working rules (copy into every builder brief)
From a session where 15 minutes of edits took 3 hours because of test overhead.
- Match the check to the change: one targeted test or probe, seconds long. The wide suite is never the feedback loop.
- Tests the change makes stale: fix them in one pass at the end of the batch.
- A test you just wrote fails: probe the product first (30 seconds). If the product is right, fix the test.
- Every command and every wait inside a test has a timeout. A run far past its expected time is stopped and read.
- Before a step expected to take over 5 minutes, log the expected time; at twice the estimate, stop and find out why.
- Say in the batch result what was not checked.
- Reuse before writing: look in `crates/clerse-ui/theme/src/components/` and the gallery (`clerse --fixture gallery-parts`);
  new shapes go in `clerse-theme` with a gallery entry.
- Look before claiming a visual: close-up shot beside the reference, measure geometry. Compare colours against CSS
  values and `tokens.rs`, never preview pixels (Chrome screenshots render the dark backgrounds a few steps off).

## Lanes
- Split by file area so lanes do not collide; name the shared files a batch may touch (additive edits only).
- One worktree and one target dir per lane (`git worktree add .runs/wt-<n> -b <branch>`, `target-<n>` seeded with
  `cp -a --reflink=auto .target ...`; none exist between runs). Always pass `CARGO_TARGET_DIR`; never `cargo clean` through a symlink.
- Sync by merge, not rebase. A protocol change lands on `main` first. Reserve migration and ADR numbers in the plan.
- One builder per tree. Builders commit in their own lane (no `--amend`, no red commits); only the orchestrator
  commits to `main`.

## Safety
- Every daemon or app launch uses a private `CLERSE_SOCKET` and `CLERSE_DATA_DIR` under `.runs/`; tests
  that touch transcripts set `CLERSE_TRANSCRIPTS_DIR` to a temp dir.
- Real tier: every real `claude` goes through `dev/scripts/real/claude-capped.sh` with a ledger row; sum
  `docs/status/cost-ledger.csv` first and stop at the cap. A real Bypass turn only in a throwaway temp project with
  a harmless prompt. Never a real `/clear` that deletes files.
- Never: `sudo`, `git push`, `git reset --hard`, `git clean`, force flags, `rm -rf`, work outside the repo, stopping
  anything the run did not start. Tag before the run.
- Memory: compile under `MemoryMax=8G`, run under `MemoryMax=4G` with `RuntimeMaxSec` (two OOM kills crashed the
  owner's terminal before the caps). A cap hit is a suspect: rerun that one process alone; only a repeatable overrun
  is a bug. Never raise the cap. Under 15 GB free disk: `cargo clean` one lane's target dir.

## Reliability
- Heartbeat: `touch .runs/run3/heartbeat` at every step. Long jobs write their pid to
  `.runs/logs/<name>.pid` so the watchdog knows work is alive.
- Watchdog (`dev/scripts/runs/watchdog.sh`, every 5 minutes): reads the session's 5-hour usage, sets `near-limit` at 90%,
  resumes the session headless when the heartbeat is over 15 minutes old and no job is alive and writing. It lists jobs
  silent for 45 minutes in `.runs/run3/stuck`, holds new compiles (`pause-builds`) under 25 GB of disk or 6 GB of
  memory, and stops resuming after the state file's `until: YYYY-MM-DD HH:MM`. Start:
  `systemd-run --user --unit=run-watchdog --on-calendar='*:0/5' "$PWD/dev/scripts/runs/watchdog.sh"`. Stop the timer at
  the end (`systemctl --user stop run-watchdog.timer`).
- Sleep inhibitor for the night: `systemd-run --user --unit=port-inhibit systemd-inhibit --what=idle:sleep sleep 14h`.

## Headless mode (after a watchdog resume)
Nobody sees the terminal and no notification will wake you. Each resume is one turn: read the state file, merge and
review what finished, start the next batches detached (`.runs/run3/launch <name> bash
.runs/bin/run-retry ...`; a `setsid nohup` child dies with the watchdog service when the turn ends),
update the state file, touch the heartbeat, end the turn. The watchdog calls you again when the jobs have ended.

## Lessons
- Before the run the owner disables plugins that inject style rules or ask questions into subagents, and starts the
  session in bypass mode with the deny hook (`~/.claude/hooks/deny-in-bypass.sh`). On a denial: reach the goal a
  safer way or skip and log; never work around it.
- The shared Playwright MCP browser is often locked by another session: take preview shots with a script
  (`.runs/bin/preview-*.cjs`) against `python3 -m http.server` in `docs/artifact/`.
- After each builder ends, read its log and cut redundant checking from the next brief.
- Port from a row list, not from the whole design page: builders get rows.
- The release profile is fat LTO + 1 codegen unit: a measuring rebuild costs 10-35 min. Optimise lanes measure with
  `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true`
  (1-2 min); only the final table uses the true profile. Perf readings taken while lanes compile are noisy.
- The merge gate skips the build when a merge has no crate change (a docs merge once cost a 30-minute cold build).
- agy Neon at `-high` drains its 5-hour window about 4x faster than `-medium`: medium for builders, high for one short
  read-only review at a time. In the one trial Neon was slower than Helium (22 vs 6 min) but more complete.
- One protocol record has one writer lane; merges are merge commits per batch (no squash), so lanes can take `main`
  without rebasing.
- The orchestrator reads stats and tails only, never full diffs, to save its own 5-hour window.
