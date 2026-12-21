# Overnight run 3 state (plan: docs/plans/overnight-run.md, now in git history; rules: docs/plans/autonomous-runs.md)

status: DONE

Closing record. The run and the owner fix round after it are closed; the step-by-step log was cut on 2026-12-20
(full log: `git show pre-cleanup-2026-12-20:docs/status/overnight-run-state.md`). `scripts/run-watchdog.sh` reads this
file and stops at the `status: DONE` line above: keep that line.

- **What ran:** phases 0-6 plus the owner-added functional acceptance (2026-12-19), then the owner fix round
  (2026-12-20, 01:50 to 11:00). Rollback tag `pre-overnight-run` = 05d3e59. Lanes:
  worktrees `target-port-run/wt-1..5` and branches `run3-1..4`, `run3-5b` were removed in the 2026-12-20 cleanup (all merged); branch `run3-5` is kept (commits not in `main`).
- **Final commit:** `main` 03a0407. Nothing pushed.
- **Final checks (fullsuite p15 on 03a0407):** fmt, clippy, nextest 1759 passed / 13 skipped, doc tests,
  `scripts/e2e-fake.sh` every stage: all green. Row pass 161 PASS / 2 FAIL / 41 not automatable; the two (C7 dot
  trail, C15 stale step) were then fixed in 03a0407.
- **Where the rest is:** what changed, numbers, calls made, spend and the owner's decisions:
  `docs/status/overnight-run-report.md`; run records: `docs/status/PROGRESS.md`.
- **Waiting on the owner:** hand test (`docs/status/hand-test.md`), the 12 decisions in the report, the app-only
  text lists (`docs/status/app-only-text.md`, `app-only-text-hub.md`).

## Lessons worth keeping
- The release profile is fat LTO + 1 codegen unit: a measuring rebuild costs 10-35 min. Optimise lanes measure with
  `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true`
  (1-2 min); only the final table uses the true profile.
- The merge gate skips the build when a merge has no crate change (a docs merge once cost a 30-minute cold build).
- Perf readings taken while lanes compile are noisy: re-measure on a quiet machine.
- agy Neon at `-high` drains its 5-hour window about 4x faster than `-medium`: medium for builders, high for one
  short read-only review at a time. In the one trial, Neon was slower than Helium (22 vs 6 min) but more complete.
- One protocol record has one writer lane; merges are merge commits per batch (no squash), so lanes can take `main`
  without rebasing.
- The orchestrator reads stats and tails only, never full diffs, to save its own 5-hour window.
- Headless pictures hid real-display problems; look work needs measured side-by-side pictures (see PROGRESS.md,
  owner fix round, "Lessons").
