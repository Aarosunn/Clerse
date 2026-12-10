# Clerse progress

Current status plus the latest run records; every run must add a record here (CLAUDE.md). Older records: `docs/archive/PROGRESS-2026-11.md` (code and ADRs that cite PROGRESS "Next (v0.1)" P1, the persistent-sessions plan, mean that section there).

## Status (2026-12-08)
- The overnight port run (`docs/plans/port-run.md`) finished part H (2026-12-08 evening): its state table is
  `docs/status/port-run-state.md`, its record is the "Port run, night 1" section below, and its morning page is the
  private artifact "Clerse port run, night 1".
- v0 and run 7's v0.1 work are on `main`; the cleanup before the port is done.
- Tests: see the latest port-run record below; clippy `-D warnings` and `cargo fmt --check` clean on every commit.
- The commits after 947eb53 (`origin/main`) are not pushed.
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

## Port run, night 1 (2026-12-08)

Plan: `docs/plans/port-run.md` (owner-approved, hands-off). State: `docs/status/port-run-state.md` (batch table with
commits and judgement calls). Morning page: private artifact "Clerse port run, night 1". Not pushed. The run ended after
part H as the owner decided (10:55); part C is a later run.

- **What changed:**
  - Part B (test setup): B1 `scripts/e2e-fake.sh` without Read mode (+ two UI bugs fixed); B2 real tier
    (`crates/clerse-daemon/tests/real/`, `scripts/claude-capped.sh`, `docs/status/cost-ledger.csv`, $50 stop);
    B3 `SHOT_POINTER` pointer steps; B4 fixture sanitizer, recorder, CLI 2.1.339 captures; B5 `docs/status/memory-baseline.md`.
  - Part H (the Hub, from `artifact/menu.js`): H1 old screens and star/trash removed (migration 0017); H2a collections
    store (migration 0018, `collection.*`, typed `ErrorCode`); H2b sidebar; H3 list (fitted columns, day groups, live
    pills, `project_activity`); H4a marking (`project.update_many`); H5 sending to an archived canvas restores it;
    H6 Waiting sheet (held answers with a 5 s undo, countdowns, deny reason, keys sheet; `requested_at`); H7a-d Settings
    (Daemon, always-allow rules, Usage from rate-limit events, Cost); H8a New canvas folder-first; H8b one Hub undo stack
    (60 entries, verbatim toasts, refused steps leave it), the list's `?` sheet, daemon card, V010-SPEC section 9
    rewritten to what shipped; Hfix: fixes from the final Fable review and the H8b review (Waiting's `u` never reaches
    the Hub stack, sheets are modal, lost undo steps dropped, stop skips the resume-miss retry).
- **How it was run:** three lanes (A on main, B and C in worktrees, merged at `d1b068d`). From mid-afternoon, builders and
  reviewers ran on a second Claude account and Gemini Neon (owner's call), each review by the other model family
  (R-B1, R-C1, R-A1, R-H8b: all fix-then-ship, all fixed); one Fable review of everything since `ce1610d` at the end. Its fixes (Hfix) got a last Neon review (R-Hfix): ship, two minors
  and a nit, listed in HUMAN.md.
  Commit splits were done by helpers as patch files, every intermediate tree clippy-checked before commit.
- **How verified:** fmt, clippy `-D warnings`, the full test suite on every commit under the run's memory caps
  (673 at the start → 957 passed, 13 skipped at the end); `scripts/e2e-fake.sh` at the end of part B, after flow changes
  and at the end of part H (all checks passed, peak 184 MB); UI batches compared Rust and preview shots of the same state.
  Real `claude` spend $0.68 of $50.
- **Open questions:** listed in `docs/status/HUMAN.md` under "Port run night 1" (plan flag on `PermissionRequest`, held
  answers lost on quit, `note_activity` under the mutex, undo matched by call equality, toast casing, always-allow
  wording, the Settings Model row). Older: a reopened chat shows its top (pre-existing); an aside's TaskUpdate changes
  the parent's plan (C27); the btw cost base; plan mode answered on Sonnet with `--model haiku` (C23).

## Port run 2, batch F5: review leftovers (2026-12-10)
Fixes for R-F2c, R-F2ab, R-F2e, R-F4 and R-F2d findings on `main` (eacf953..1e1dbd1); the run's state file has the
batch row.
- **Notes the reviews asked to record:**
  - `30b2f08` says "test(e2e)" but also re-applies `25c44b7` (Tidy's section box + its test); on its own it fails the
    e2e spots after Tidy until `1749616`. Bisecting with `scripts/e2e-fake.sh` lands there (R-F2e 3; not rewritten).
  - Tidy keeps tiling Views and placing branches from the chat's rect, not `Win::footprint` (R-F2e 2): the artifact's
    `C.tidy` does the same; only the section box counts the subagent strip (comment in `canvas/tidy.rs`).
  - A Viewer drag still passes no drawn origin, so R-A9's "undo of a first placement wipes a later resize" can still
    happen on that path (R-F2ab, open).
- **Left for a later batch:** R-F2c nits (fan ids keyed by fan, gallery tip titles), R-F4 nits (`code_of` char
  literals, `known_or_guessed_head` cache), R-F2d nits (composer send button sharing `slash_key`'s body, status hidden
  only while suggestion rows draw, e2e `sleep 0.6`), R-F2ab minors (e2e splash skip, splash 50 ms test clock, agent tab
  width estimate / scrolling row, `replace` dropping agents spawned after the read) and nits (`topmost_unfolded` doc,
  `about_row` CR, description field cap shot).
- **How verified:** each fix's test seen red, per-commit gate; batch gate in the run's state file.
