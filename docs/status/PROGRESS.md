# Clerse progress

Current status plus run records; every run must add a record here (CLAUDE.md). The two newest records are in full;
older ones were cut to a few lines on 2026-12-20 (full text: `git show pre-cleanup-2026-12-20:docs/status/PROGRESS.md`).
Records before 2026-12: `git show pre-cleanup-2026-12-20:docs/archive/PROGRESS-2026-11.md` (code and ADRs that cite PROGRESS "Next (v0.1)" P1, the
persistent-sessions plan, mean that section there; "Lead: real runs", cited by `tests/daemon.rs`, is only a pointer
there to the run-6 report in the run-notes backup). Plans of finished runs are in git history at the
same tag (`docs/plans/port-run.md`, `port-run-2.md`, `ux-run.md`, `overnight-run.md`); their reusable rules are in
`docs/plans/autonomous-runs.md`.

## Status (2026-12-20)
- Overnight run 3 and the owner fix round after it are closed: `main` 03a0407, full suite green (1759 tests, doc
  tests, `dev/scripts/e2e-fake.sh`). The Rust app is ported to `docs/artifact/ux.html` row by row (`docs/plans/parity.md`).
- Next step: the owner's hand test on a real display (`docs/status/hand-test.md`), the 12 decisions in
  `docs/status/HUMAN.md` (first section), the app-only text lists (`docs/status/app-only-text.md`, `-hub.md`).
- Older open owner items: `docs/status/HUMAN.md`.
- Local commits after `origin/main` (c24043b) are not pushed.
- Paths under `target/run-notes/` in older records are in the backup `~/Backups/clerse/run-notes-2026-12-07.tar.zst`;
  the side-chat log is `docs/status/live-progress.md`.

## Older records (cut)

### Run 7, phase 2 backend on `v0.1` + review fixes (2026-11-30)
- **What changed:** `--tools` allowlist with the Task tools (ADR 0010), per-branch plans, btw -> branch (ADR 0007
  amendment), soft delete + restore, Views in the DB (ADR 0011), `inbox.list`, `canvas.get/set`, yazi picker, streaming
  text kept in memory; migrations 0008-0016. Full record: `docs/archive/PROGRESS-2026-11.md`; per item: HUMAN.md "Run 7".
- **How verified:** workspace tests, clippy, fmt; fixture tests per fix; one real smoke (~$0.06).
- **Open:** not checked against the real CLI: `AskUserQuestion` / `ExitPlanMode` in `system:init` under `--tools`, and
  the btw-branch cost fix; owner sign-off on btws running Task tools unseen (HUMAN.md).

### Cleanup run before the port (2026-12-07/08)
- **What changed:** artifact source tracked in `docs/artifact/`; Read mode and the Antigravity task deleted (710 -> 673
  tests); crates reshaped into the core-area layout (0ec3707, moves only); docs audit; `target/run-notes/` backed up
  and trashed. Full record: `docs/archive/PROGRESS-2026-11.md`.
- **How verified:** fmt, clippy, 673 tests after every Rust step; Playwright on every artifact screen.
- **Open (owner):** README clips show the old rail (re-record); the 4 unmerged worktree branches tagged
  `archive/<name>`: delete or keep; `docs/plans/core-architecture.md` stays untracked (private notes, public repo).

### Docs trim and regroup (2026-12-08)
- **What changed:** `docs/` regrouped by job (`spec/`, `status/`, `plans/`, `decisions/`, `media/`, `archive/`; index
  `docs/README.md`); outdated SPEC parts archived; `design/HANDOFF.md` rules moved into the `clerse-theme` crate doc.
- **How verified:** link check 0 broken; fmt, clippy, 673 tests.
- **Left:** `migrations/0007_resume_point.sql` still names `docs/PROGRESS.md` (applied migration, never edited).

### Port run, night 1 (2026-12-08)
- **What changed:** part B, test setup: `dev/scripts/e2e-fake.sh`, the real tier (`crates/clerse-daemon/tests/real/`,
  `dev/scripts/claude-capped.sh`, `docs/status/cost-ledger.csv`, $50 stop), `SHOT_POINTER` steps, fixture sanitizer and
  recorder. Part H, the Hub from `docs/artifact/menu.js`: collections (migrations 0017, 0018, typed `ErrorCode`), list,
  marking, Waiting sheet (answers held 5 s with undo), Settings (Daemon, always-allow rules, Usage, Cost), New canvas,
  one Hub undo stack.
- **How verified:** fmt, clippy, full suite per commit under a 4 GB memory cap (673 -> 957 passed, 13 skipped);
  `e2e-fake.sh`; Rust vs preview shots. Real spend $0.68. Memory then: whole gate peak 306 MB with `cargo test`,
  213 MB with nextest. Rule kept: a cap hit is a suspect, rerun that binary alone; never raise the cap.
- **Open:** HUMAN.md "Port run night 1". Older: a reopened chat shows its top; an aside's TaskUpdate changes the
  parent's plan; the btw cost base; plan mode answered on Sonnet with `--model haiku`.

### Port run 2, part C: the canvas (2026-12-08 to 2026-12-10)
- **What changed:** the canvas ported from the artifact in three lanes: geometry (resize, drag, sections, full
  screen, attempts switcher ADR 0016), daemon + composer (slash commands, subagents, permission modes ADR 0013,
  `/clear` ADR 0015, `@file`, descriptions ADR 0014), rail and popups (Add menu, note editor, keys sheet, Views list,
  btw history, deny note). Fix rounds up to F5 (safety: old forks could inherit Bypass; migrations 0024-0026).
  `b5f9d69` -> 626c15b, 331 commits. `docs/plans/component-map.md` comes from this run.
- **How verified:** gate per commit; nextest + doc tests + `e2e-fake.sh` per batch (957 -> 1497 passed, 13 skipped);
  Rust vs artifact shots. Every batch reviewed; every fix-then-ship fixed. Real spend $0.
- **Open:** the end-of-C Fable review and other-family reviews of F1a-F5 are owed; R-F5 minors; per-branch CLI task
  lists (C27 part 2): all in HUMAN.md "Port run 2" and "Known gaps". A Viewer drag passes no drawn origin, so "undo of
  a first placement wipes a later resize" (R-A9) can still happen there. Review nits never fixed: fan ids keyed by
  fan, gallery tip titles, `code_of` char literals, `known_or_guessed_head` cache, composer send button sharing
  `slash_key`'s body, e2e `sleep 0.6` and splash skip, agent tab width estimate, `replace` dropping agents spawned
  after the read, `about_row` CR. (Tidy notes dropped: run 3 removed Tidy.)

### Review fix 1: tree-walk indexes (2026-12-10, 6d46fe2)
- **What changed:** migration 0027 adds `nodes_by_parent` and `nodes_by_session`. Root cause: every step of a window
  walk and `line_tip` read the whole `nodes` table under the store lock.
- **How verified:** an `EXPLAIN QUERY PLAN` test per query (red before); 2000-node chat in a 32k-node DB, debug
  build: `window_head` 19.5 s -> 0.22 s, `window_line` 40.9 s -> 0.24 s. 1498 passed.
- **Open:** `window_head` is still ~0.1 ms per node on the line: look again only if chats reach many thousands of
  turns. `current_window_sessions` (0.25 s) reads every visible node by design.

### Review fix 2: restore after /clear keeps context (2026-12-10, a2b298f)
- **What changed:** root cause: a restore after `/clear` can split the newer line into its own window whose epoch
  came from its head (epoch 0), so its next turn went out bare. `window_epoch` now takes the largest of the
  `window_epochs` row, the head's epoch and the last node's epoch (`line_epoch`). ADR 0015 amended.
- **How verified:** store repro, nested restores and the end-to-end test red before, green after; 1504 passed.
- **Open:** (1) deleting `old` again does not put the split-off line back (it stays its own window; a test pins it).
  (2) A restore after `/clear` but before any post-clear message leaves the split-off line at epoch 0: it resumes
  the cleared session; a fix needs more than this rule (e.g. copying the clear row on restore). (3) The UI shows the
  split-off line's old mode pill until it reloads (R-F4 nit).

### Arch package 0.1.0 (2026-12-10, d8d9dd2)
- **What changed:** `packaging/` (PKGBUILD, `clerse.desktop`, `clerse.svg`, `clerse.install`); README "Install on
  Arch". No product code changed. Runtime needs: glibc, libgcc, libxcb, libxkbcommon(-x11), vulkan-icd-loader, wayland.
- **How verified:** `makepkg -f`, package listed and extracted, `desktop-file-validate`, `dev/scripts/shot.sh` with the
  extracted binaries.
- **Open:** the daemon spawns a bare `claude` from the PATH it inherits: a launcher that goes through systemd may
  not find `~/.local/bin/claude` (suggested: fall back to that path and show the path used; not done). No version
  check stops an old daemon after an update (`docs/plans/v0.2.0.md` item (d)). No LICENSE file at the repo root. The
  package is built with `-C target-cpu=native`: this machine only.

### FIX3: the probe's three bugs + entrypoint label (2026-12-11)
- **What changed** (evidence: `docs/archive/probe-2026-12-11.md`): an unsent draft no longer takes the main chat's
  next slot (`derive/windows.rs` `thread_map`; every send drew as a new branch window); a saved zoom below `LOD_ZOOM`
  is raised on restore; warm greys from the artifact's `warm()` as plain constants in `tokens.rs`;
  `CLAUDE_CODE_ENTRYPOINT=clerse` on every claude process (override `CLERSE_CLAUDE_ENTRYPOINT`). Commits 786a875,
  b08822d, 207c0d6, 9efcc06.
- **How verified:** each test red before; 1509 passed; `e2e-fake.sh`; real check on a copy of the owner's db ($0.528).
- **Open:** $0.517 of that spend was Opus inside a Haiku turn (a main-account session resumed on claude2); the turn
  footer showed $0.0091 while the CLI's `total_cost_usd` was $0.527 (run 3 later made a resumed turn's cost the CLI's
  own figure, ADR 0009 amended; this case was not re-checked). The daemon's window rule still treats an UNMARKED
  draft as a continuation candidate, so such data would disagree with the UI.

### FIX4: lag measured, window borders, see-through frame (2026-12-11)
- **What changed:** lag verdict: the debug build is the cause (77-105 ms between frames; release ~16.7 ms, 9-11 ms
  CPU per frame): run release. Window border in design px, radius 12, shadow scaled by zoom, selected tab 50, FRAME
  at 50% alpha (`FRAME_A`). Launch stays on the Hub. Commits e55905b, 32b2552, eeeaa8d, 27f864b, 90f1f27.
- **How verified:** 1513 passed; `e2e-fake.sh`; shots beside the artifact.
- **Open (owner):** tab height and title size, message padding and composer margin differed from the v0 artifact and
  were left; the reference is now `docs/artifact/ux.html` (owner fix round below).

### UX run and follow-ups: the canvas preview (2026-12-16)
- **What changed:** `docs/artifact/ux.html` and `dev/scripts/ux-check.js` only. Tiled sections (size, ratios and folds
  survive reload), View cards that drag and tile in a binary split tree, rename in place, undo / redo, message action
  rows, hide a reply, display-only reply edit, one `‹ n/N ›` switcher for retry, edit and branch. Owner's branch model
  from the follow-ups: a branch is another version of one of YOUR messages, never of a reply; ctrl-drag your message =
  that version opens as a chat tile; ctrl-drag a reply = a note View. Review page: private artifact "Clerse UX
  updates" (https://claude.ai/artifact/G6kqVm75L9bh6uf7uhBAsF); it predates the follow-ups.
- **How verified:** `node dev/scripts/ux-check.js` after every step (last: 1600x1000 120/120, 1366x768 119/119,
  1920x1080 119/119); a Playwright probe per follow-up. Checks were replaced only where the owner changed the spec.
- **Open (preview):** stacking two chat tiles leaves each at its minimum height; the main chat cannot be stacked or
  moved; the left ring and the keyboard can still branch from a reply into a window; hidden replies, reply edits and
  folded branches are not saved across reload; three chat tiles drop the zoom to 40% at 1366 wide; not built: tabs
  below a minimum size, dragging a window into another section, sections without a chat. Every edit was made by the
  main session, so the diff has had no second reader.

## Overnight run 3: the app becomes the UX page, then proven through the window (2026-12-19)
Plan `docs/plans/overnight-run.md` (in git history, see the top); closing record `docs/status/overnight-run-state.md`; owner's report
`docs/status/overnight-run-report.md`. Base tag `pre-overnight-run` (05d3e59); about 330 local commits, nothing pushed.
- **What changed:** the Rust app was ported to the UX page row by row (`docs/plans/parity.md`, 204 rows: 197 done, 5 part,
  2 differ by decision): tiled sections, section fold / drags / motion, one-item View cards and the Views window, loose
  cards, reply hide and display edit, docked branches and promote, multi-line composer, tool panel, camera rows, Hub and
  Settings rows. Then cleanup, an optimise phase, and (owner's addition during the run) functional acceptance through the
  real window.
- **Protocol / decisions:** `View.place` (migration 28), `reply.update`, `branch.dock`, `branch.promote`; text deltas are
  no longer logged as event rows (ADR 0021); tool calls carry an optional `text_offset` so a reply is drawn in the order
  it happened; `project.add` announces a new project to every connection; a resumed turn's cost is the CLI's own figure
  (ADR 0009 amended). All in `docs/spec/PROTOCOL.md`.
- **Numbers (true release, median of 3):** UI memory 285-336 MB -> 43-60 MB (target one fifth: met, the 20-tile case
  just); start-up 650-740 ms -> 190-215 ms (target 2.5x: met); daemon 11.5-13.2 -> 8.2-9.0 MB; render time per frame
  unchanged at 0.12-0.32 ms (target 2.5x: not met).
- **How verified:** final `main` ca731ae: fmt, clippy, 1678 tests, doc tests, `dev/scripts/e2e-fake.sh` all green. Real
  Claude (haiku): `dev/scripts/real-run3.py` 26 of 26 daemon scenarios; `dev/scripts/live-e2e-real.sh` green twice; row-by-row
  through the window (`dev/scripts/live-rows.sh --real`) 121 of 123 drivable rows; break-it pass
  (`dev/scripts/live-break.sh --real`, release build, 4 sessions of 27 min) 16 of 18 cases every round with no crash, hung
  turn, lost message or leftover `claude` process (the other two failed for harness reasons). A read-only review by Gemini
  Neon found 7 problems; all fixed. The window-level passes found about 25 bugs the unit suite had not (stop on a waiting
  card, lost queued message, reply order, hover buttons, memory leaks per drag / zoom / long reply, slow `/` list with the
  real CLI's command count, and more): each fixed with a test.
- **New test tooling:** `dev/scripts/lib/live.sh` (private headless session + 10 s memory / crash sampler),
  `dev/scripts/live-rows.sh` + `dev/scripts/live-rows.d/{A,B,C}.sh` (parity rows through the real window), `dev/scripts/live-break.sh`
  (rough handling, `--jobs=N`), `dev/scripts/live-e2e-real.sh`, `dev/scripts/perf.sh`, `dev/scripts/real-run3.py`.
- **Spend (conservative ledger):** second account about $9.50 of $80; main account about $12.90 of $50.
- **Open questions (for the owner, details in the report):** stepped canvas zoom (5% / 10%) added to bound text caches;
  icon column beside a reply (not on the page); `/pl` + Enter prefers a skill over `/plan`; section stops at the window
  edge; integrated-GPU default unverified on a real display; frame-time target missed. Not checked: a real display, a
  human session, sessions longer than an hour, 41 rows that cannot be driven headless; the contact sheet was not
  regenerated after the afternoon's fixes; the last fake row pass has 7 failing rows (S4, S31, V7: Esc does not restore a Hub / Settings / Views screen, app or step not settled; C15, C16, C37, S2, S24: step or session-order issues), 156 pass.

## Owner fix round after the first hand test (2026-12-20)
The owner ran the release app on a real display for ten minutes and found the look and motion were not the UX page's
(no pinch zoom, content too large in a small window, stepped zoom, grey placeholder bars, janky streaming, missing
working animation, different context and model popups, no sideways scroll in a View, stray texts). Headless tests had
not seen any of it. Rule for the round: `docs/artifact/ux.html` is the reference; no new features. Details and the table
"what you reported / what happened": `docs/status/overnight-run-report.md` (top section).
- **What changed:** pinch and ctrl + wheel zoom (gpui 0.2.2 copied to `vendor/gpui` with pinch gestures added; list of
  changes in `vendor/gpui/CLERSE.md`); a chat's section fits the window on open and resize; continuous zoom at the page's
  timings; placeholder bodies removed (ADR 0022); paced streaming reveal with fade; the page's working mark; message cursor
  bar only on `j` / `k`; context panel and model picker ported; model display names + effort; sideways scroll in a file
  View; splash until the first project list; about 40 of 46 audited motion differences; 75 audited look differences by
  screen (Hub, Settings, Views, tools panel, side chat, composer, canvas chrome, chat and branch windows, collapsed tools as
  inline wrenches); about 30 page tooltips; Hub list and Settings pages scroll.
- **How verified:** each lane: fmt, clippy, nextest before merge; close-up pairs of the app beside the page with measured
  boxes (`.runs/run3/shots/{look-c,look-c2,verify1}/`); final `main` 03a0407: full workspace suite all green (1759
  tests, doc tests, `dev/scripts/e2e-fake.sh` every stage); row pass 161 PASS / 2 FAIL / 41 not automatable, the two then fixed (C7 a real regression: dot trail not drawn; C15 a stale step); perf on a true
  release build: UI 45-61 MB, start-up 141-216 ms (the round cost about 2 MB). Cost and Usage numbers proven exact from the
  CLI to the screen by `dev/scripts/real-cost.py` (5 real turns, $0.13).
- **New tooling:** `dev/scripts/observe.sh` (owner-run recorder of frame times, memory and marked shots on the real display),
  `dev/scripts/real-cost.py`, fixtures `canvas-look`, `canvas-look-full`, `hub-list-keys`; `docs/status/hand-test.md`;
  `docs/status/app-only-text.md` (+ `-hub.md`): every text the app shows that the page does not, for the owner to strike.
- **Lessons:** headless pictures hid real-display problems, and "matches the page" claims from code reading were wrong:
  look work needs measured side-by-side pictures. Parallel look lanes collide in shared files (theme `motion.rs`,
  `chat/window/*`): split by crate area, at most two wide, or expect a merge round per lane. Tests that assert right
  after an animation need a test clock, not sleeps.
- **Open (owner):** the 12 decisions in the report (reply font, icon column, status line and other app-only texts, Hub
  size at scale 1.5, vendored gpui, mark colour, question card extras, full path on the edit card, bare-canvas scroll,
  composer in unselected windows, branch delete button, italic mono). A lone new chat is drawn as a tile where the page
  draws a free window. Not done: attachment chips with thumbnails; scale in entry animations. Nothing was checked on a
  real display: the hand-test list is the next step.
