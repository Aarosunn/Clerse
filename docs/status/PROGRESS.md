# Clerse progress

Current status plus the latest run records; every run must add a record here (CLAUDE.md). Older records: `docs/archive/PROGRESS-2026-11.md` (code and ADRs that cite PROGRESS "Next (v0.1)" P1, the persistent-sessions plan, mean that section there).

## Status (2026-12-08)
- v0 and run 7's v0.1 work are on `main`; the `v0.1` branch was merged and deleted in the cleanup.
- The 2026-12-07/08 cleanup is done: `artifact/` tracked, Read mode and the Antigravity task removed, crates reshaped into the core-area layout, old docs archived.
- Tests: 673 passed, 2 ignored; clippy `-D warnings` and `cargo fmt --check` clean.
- The commits after 947eb53 (`origin/main`) are not pushed.
- Next: plan the port of the artifact design to the GPUI app + daemon (`docs/spec/V010-SPEC.md`), see `docs/plans/v0.1-slim.md`.
- Open owner items live in `docs/status/HUMAN.md`.
- Paths under `target/run-notes/` in older records are in the backup `~/Backups/clerse/run-notes-2026-12-07.tar.zst`; the side-chat log is `docs/status/live-progress.md`.

## Run 7, phase 2 backend on `v0.1` + review fixes (2026-11-30)
- **What changed (P2):** `--tools` allowlist with the Task tools (ADR 0010); per-branch plans (`plan.get`,
  `plan_updated`) incl. btw ticks; btw -> branch resuming the btw's own session (`aside.branch`, ADR 0007 amendment);
  soft delete + restore for btws and branches; off-canvas chats; Views in the DB (ADR 0011) and linked Views in the
  context; `inbox.list`; `canvas.get/set`; ctrl-o yazi picker; streaming text kept in memory. Migrations 0008-0015.
  Details per item: `docs/status/HUMAN.md` "Run 7 P2a-d".
- **Review fixes (`target/run-notes/run7/review-p2.md` "Fixes"):** `AskUserQuestion` / `ExitPlanMode` back in
  `--tools`; a btw's branch hangs under the reply it forked at ask time (migration 0016); btw ticks reach the chat's
  tip and only statuses are mirrored (creates/deletes logged; risk in HUMAN.md); the first turn on a btw branch
  reports its own cost (was 0.0 in the real smoke); `view_updated` is logged without image bytes; linked Views send
  only changed tabs and count toward the message limits; `canvas.get` validates; `aside.branch` refuses deleted btws
  and deleted branches.
- **How verified:** `cargo test --workspace`, clippy `-D warnings`, `cargo fmt --check`; each fix has a fixture test
  (fake-claude only). Real CLI: lead's P2 smoke (RECORDING.md, ~$0.06). Not verified against the real CLI: that
  `AskUserQuestion` / `ExitPlanMode` appear in `system:init` under `--tools`; the btw-branch cost fix (assumes the
  killed btw never persists its total).
- **Open questions:** owner sign-off on btws running Task tools unseen (HUMAN.md); lows left in review-p2.md.

## Cleanup run before the port (2026-12-07/08)

Plan: `docs/archive/plans/cleanup-run.md`, run hands-off; one commit per step, Fable review per batch. Not pushed.

- **What changed (9 commits, 58daee8..this one):**
  - Artifact source moved out of the git-ignored `target/run-notes/presentation/deck` into tracked `artifact/`
    (58daee8); the side-chat log to `docs/status/live-progress.md` (961c988). `target/run-notes/` (251 MB) was
    backed up to `~/Backups/clerse/run-notes-2026-12-07.tar.zst` (141.9 MB, 5109 entries), then trashed.
  - Parked post-v0 code deleted: Read mode, the Antigravity task, the page's internal v0 gate from the artifact
    (92861a4, −488 lines); Read mode from the Rust UI and theme (583d54a, −4716 lines, 41 Read-only tests deleted
    with it, 710 → 673 tests).
  - Crates reshaped into the core-area layout, moves only (0ec3707): protocol `records/messages/events/paths`;
    daemon `data/control/execution/comm/drivers/features`; UI feature folders.
  - Docs audit (11f664e, −3687 lines): `V0.md` and 7 finished plans archived to `docs/archive/`; outdated
    mockups, preview page and the Read mode screenshot deleted; cut marks in SPEC, V010-SPEC, ADRs, HANDOFF.
  - Tracked the design icons, `v0.1-slim.md` and `cleanup-run.md` (80cd05a).
  - Over-engineering audit fixes, behaviour-neutral (a79594d): constant params, one confusing alias, two private
    modules, dead artifact paths. No unused dependencies found.
  - Leftovers: 4 merged branches deleted (`v0.1` and 3 worktree branches); 4 unmerged worktree branches tagged
    `archive/<name>` and kept; `cargo clean` freed 51 GiB.
  - This commit: CLAUDE.md (new layout, the two test tiers and $50 real-quota cap), README, PROTOCOL.md source
    path, `v0.1-slim.md` stale facts.
- **How verified:** fmt, clippy `-D warnings`, `cargo test --workspace` after every Rust step (673 passed, 2
  ignored; identical per crate across the moves-only reshape). Artifact: inline-script parse check, then Playwright
  on every screen, Guide demos and keys with no console errors; each change published (last 1796707178-2179) with
  live file hashes matching the repo.
- **Deviations from the plan:** UI fixtures stayed in `crates/clerse-ui/src/fixtures/` (they back the `--fixture`
  dev screens, not only tests); protocol data types went to `records.rs`; the old `views/canvas.rs` became
  `canvas/paint.rs`; `docs/plans/core-architecture.md` stays untracked (private business notes, public repo).
- **Open questions (owner):** README clips show the old rail and should be re-recorded; HUMAN.md "drop
  permission-mode bypass" vs the Bypass-wanted decision; ADR 0001–0004 review status; delete the 4 tagged worktree
  branches or keep them. (POST-V0's stale paths were fixed in the docs regroup below.)

## Docs trim and regroup (2026-12-08)

- **What changed:** outdated parts of SPEC (§7.1/7.2/7.4–7.6, §8, §13), PROGRESS, the side-chat log and two finished
  plans archived (full copies in `docs/archive/`); V010-SPEC's cut Read mode and done backend list shortened;
  `design/HANDOFF.md` removed (its rules now in the `clerse-theme` crate doc); the side session's POST-V0 notes
  committed (3708090). Then `docs/` regrouped by job: `spec/`, `status/`, `plans/`, `decisions/`, `media/`,
  `archive/`, with a one-line index in `docs/README.md`. File names unchanged; every reference repointed (docs,
  CLAUDE.md, README, 5 code comments, artifact demo data, memories).
- **How verified:** link check over docs, CLAUDE.md and READMEs: 0 broken; fmt, clippy `-D warnings`, `cargo test
  --workspace` 673 passed; artifact scripts parse and the Guide demos run with no new errors (the model popover's
  `getBoundingClientRect` on null at `index.html:2357` during rapid demo restarts is pre-existing). Fable reviewed each
  batch.
- **Left:** `migrations/0007_resume_point.sql` still names `docs/PROGRESS.md` (applied migration, not edited).
