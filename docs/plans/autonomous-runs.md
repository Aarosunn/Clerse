# Autonomous runs: rules and lessons

Reusable rules from the five finished hands-off runs (port run 1 and 2, 2026-12-08/10; UX run, 2026-12-15;
overnight run 3, 2026-12-19; v0.2.0 run, 2026-12-21/23). Plans and records are in git history: the first four at tag
`pre-cleanup-2026-12-20` (`docs/plans/*-run*.md`, `docs/status/PROGRESS.md`), the last at tag `v0.2.0`
(`docs/plans/v020-run.md`, `docs/status/overnight-run-state.md`, `docs/status/speed-log.md`).

A run's own plan wins where it differs from this file.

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

### Template
```
# <name> run: <what it is for>
Status: approved by the owner, <date>. State: <file>. Ends <date and time>, or when <finish line>.
## Goal            one paragraph; sources in order; what is dropped first when time runs out, and what never
## Owner decisions limits on money, quota, push, dependencies, quiet hours
## Phases          # | phase | when | done when
## Work            row | what | source | needs | files (one builder per row, files keep builders apart)
## Numbers         metric | today, measured | goal | known floor
## Who does what   which account builds, reviews, tests; how many at once
## Machine         compiles at once, disk and memory limits
## Before the first builder   ledger row, tag, state file, watchdog
```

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
| `run3/gate-many`, `run3/after-merge` | finished parts go through one gate together; then the app is clicked through |
| `run3/rows-main`, `run3/speed`, `run3/trim`, `run3/waitc2` | full behaviour pass; the hour in numbers; delete unused caches; wake me when a claude2 job ends |
| `bin/real-codex`, `bin/real-claude-long`, `bin/real-spent` | real Codex with a turn limit; one long real Claude session; dollars so far |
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
- codex (ChatGPT Plus, `run-codex`): reviews and tests, never code. A run never depends on it.
- How many builders at once: the run plan says (2 when it does not). Never stop a running builder to save quota: when a limit stops one, wait
  for the reset and resume (`run-retry`). If an account is out, its next batch goes to another; do not idle a lane.

## Checks
- Builder: build plus the tests of the crates it touched. Nothing else.
- Merge gate (script, no tokens): `cargo fmt --check`, build, tests of the crates in the diff. One commit per batch.
- Full suite (nextest, doc tests, clippy `-D warnings`, fmt): once per phase end, in the background.
- `dev/scripts/test/e2e.sh`: at a part's end and in every batch that changes a flow it drives; that batch updates it.
- Never weaken, skip or delete a test, lint or assertion. A test of behaviour the design changed is rewritten.
- Failing batch: up to 3 root-cause attempts (third at high effort or Opus), then `git revert` it (never reset),
  log it in the state file and `docs/status/v030-list.md`, mark dependents blocked, move on.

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

### From the v0.2.0 run (41 hours, 3,675 tests at the end)
**What to do from the first hour**
- Real use and outside reviews. Testers who work in the app like a person found what no test did. One 15-minute Codex review found
  as much as an hour of ours: of its first 16 candidates 12 were confirmed in the first round, none refuted. Both began only on the second evening.
- Write the comment and lint rules into the first brief. 26,000 comment lines had to be cut to 7,300 afterwards.
- Set goals after the first measurement and with the known floor. The 10x goals were set before; 11 of 31 were met.
- Ask what is good enough before the end. "95 % of ordinary use; only lost work, unapproved actions or a stuck app count" ended the
  search for ever rarer faults.

**What limits the speed changes; look each hour which one it is**
- Usage: do not let two accounts run empty together. Have briefs ready before a reset. A finished job must wake the orchestrator.
- Processor: check its power limit first. At 15 W a compile took 71 s, at 45 W 34 s. The limit was found after four
  hours and stood for eleven and a half, because only the owner can lift it (root): look before they go to sleep.
- Compiles: 4 at once; short ones first. Seven builders filled them; nine waited 71 minutes in one hour, 123 in another.
- Checks: gather parts that are ready into one check. Alone, each cost 3 to 5 minutes. After five in one lump a failure is hard to place.
- Disk: keep 35 GB free. Delete the build folder of a finished lane at once. Caches deleted every few minutes make every build slow.

**Builders**
- Write the whole part, then compile. Test the crates it touched; the check runs everything.
- Merge main once, as the last step. One part at a time changes the documents.
- Search for tests that state a rule before changing the rule.
- A report names exact places: that made most fixes take under 30 minutes.

**Tests and scripts**
- A test that reads the wall clock fails under load. Fix its cause at the first failure; it holds up every other lane.
- A hanging test ends after two minutes in the gate (nextest profile `gate`).
- Test and lint a crate with the features of the whole workspace. Alone it is built with fewer, and that hid faults several times.
- One build folder for each lane, never a link to another one's. Two lanes in one folder mixed old and new code and cost several checks.
- Click through the app after every merge and run the full behaviour pass every few hours, in parallel jobs.
- Replace a shared script with `install -m 755` and try it once. A missing executable flag stopped every build.

**Measuring**
- Both versions back to back, on a quiet machine with the same power limit; one rehearsal before the real one.
- Two daemons that run from the same file share its pages: give each a copy of its own.

**At the end**
- Look for processes that still run from the run's folders (`/proc/*/cwd`). Three test sessions were found waiting five hours later.
- Save unmerged branches and unsaved files, then delete lanes, build folders and scratch. The last run left 100 GB.
