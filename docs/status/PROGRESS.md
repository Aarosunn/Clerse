# Clerse progress

Current status plus the latest run records; every run must add a record here (CLAUDE.md). Older records: `docs/archive/PROGRESS-2026-11.md` (code and ADRs that cite PROGRESS "Next (v0.1)" P1, the persistent-sessions plan, mean that section there).

## Status (2026-12-10)
- Port run 2 (`docs/plans/port-run-2.md`, part C: the canvas) finished its build and fix batches on 2026-12-10; the
  owner stopped it before the end-of-C Fable review. State table: `docs/status/port-run-2-state.md`; record: "Port run
  2, part C" below; morning page: the private artifact "Clerse port run, night 2". Night 1 (part H):
  `docs/status/port-run-state.md` and its record below.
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

## Port run 2, part C: the canvas (2026-12-08 22:08 → 2026-12-10)

Plan: `docs/plans/port-run-2.md` (owner-approved, hands-off). State: `docs/status/port-run-2-state.md` (batch table
with port-safe refs, commits, shots and judgement calls). Morning page: private artifact "Clerse port run, night 2".
Base `b5f9d69` → `main` 626c15b (+ this record): 331 commits (304 non-merge). Not pushed.

- **What changed (part C, ported from the artifact's canvas):**
  - Lane A (canvas geometry): C0 shared components + `docs/plans/component-map.md`; C5 chat default size; C6 resize
    handles; C7 reset size (+ View resize); C8 drag; C9 drag carries its section; C10 overlap push-down; C11 Section
    button; C12 full screen; C13 branch placement; C14 Tidy; C18 retry / edit attempts switcher (ADR 0016); C28
    verify-and-fix pass.
  - Lane B (daemon + composer): C20a/C24a slash commands and subagents in the parser and protocol; C19d descriptions
    on request; C22d file-list RPC; C23d permission modes; C21d /clear; C25d link chain sends changed tabs; C23u mode
    pill + approvals-off cue; C20b slash menu; C21u /clear in the window; C22u @file completion; C3 composer + menu;
    C19u description edit; C24b subagent strip; C24c subagent directory.
  - Lane C (rail and popups): C1 rail; C2a Add menu; C2b Working Note editor; C4 keys sheet; C15 Views list; C16 btw
    history; C17 hover radials; C25u Progress tab; C26h Hub tapes; C27 part 1 deny note (part 2, per-branch CLI task
    lists, blocked: HUMAN.md).
  - Fix rounds: C0fix, A2fix, A3fix, B1fix, C1fix, C1fix2, then the Fable review F0 of all of part C and its fixes
    F1a, F1b, F2a-F2e, F3, F4 (safety: old forks after a purge lost their window and could inherit Bypass; migrations
    0024/0025), F5 (leftovers; migration 0026, the deny note is taken by the user node that carries it).
- **How it was run:** three lanes (A on main, B and C in worktrees, merged into main as each finished). Builders: this
  session (Opus/Sonnet) early, then a second Claude account (claude2, Opus, effort medium) for every builder and review
  from 2026-12-09 on (owner); Gemini Neon reviewed by the other family until its quota ran out (to 2026-12-15), after
  which reviews were Claude Opus, same family. codex and agy Gemini Hydrogen only as read-only helpers claude2 calls
  (`target-port-run/bin/ask`); claude2 used them twice in the last batches. Every batch got a review or a coordinator
  diff read; every fix-then-ship was fixed.
- **How verified:** fmt, clippy `-D warnings` and the touched crates' tests on every commit under memory caps; full
  nextest + doctests + `scripts/e2e-fake.sh` per batch and at each merge gate (957 passed / 13 skipped at the start →
  1497 / 13 at the end-of-C gate M13 on 626c15b). UI batches compared Rust and artifact shots of the same state
  (`target-port-run/shots/`). Real `claude` spend this run: $0 (ledger total still $0.69 of $50).
- **Not done:** the end-of-C Fable review (owner stopped the run before it); other-family reviews of F1a-F5 (Gemini
  out); review minors and nits listed in the F5 record below and in HUMAN.md; C27 part 2; the "working" mark at the
  end of a running thread.
- **Open questions:** in `docs/status/HUMAN.md` under "Port run 2" (taste calls, e2e flakes, fan near the rail,
  mislabelled 30b2f08, purge_deleted with no caller, R-F5 minors).
- **Last review (R-F5, F5):** ship. Minors left: the plan note (`plan::take_note`) is still taken before the user node
  exists (same failure mode the deny note had); a failed `take_deny_note` fails a turn whose user node is already
  sent; undo `give_up` runs once per unwritten call of a partly written entry (untested for Steps); `turns_out`'s
  unwritten and disconnect removals are untested. Nits: the fan's rail check covers the left rail only; the
  `subagent.list` guard scans all nodes.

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

## Review fix 1: tree-walk indexes (2026-12-10)
BR5 "suggested fix batch" 1 (BR1 index finding), commit `6d46fe2`. Headless builder run, owner-approved.
- **What changed:** migration 0027 adds `nodes_by_parent` on `nodes(parent_id)` and `nodes_by_session` on
  `nodes(claude_session_id)`. Root cause: every step of a window walk (`window_children` → `window_head`,
  `window_line`, `child_left`) and of `line_tip` read the whole `nodes` table under the store lock, and
  `session_cost_base` scanned it once per turn. `WINDOW_CHILDREN`, `LINE_TIP` and `SESSION_COST_BASE` are now consts
  so the test plans the exact SQL the store runs.
- **How verified:** `migration_27_indexes_the_tree_walks_and_the_session_lookup` builds a version-26 DB with rows,
  opens it (rows intact, walks read them), and checks with `EXPLAIN QUERY PLAN` that each query uses its index and
  scans no `nodes`. Seen red before the migration (`SCAN nodes`). BR1's timing repro, run from a scratch copy (not
  committed), debug build, 2000-node chat in a 32k-node DB: `window_head` 19.5 s → 0.22 s, `window_line` 40.9 s →
  0.24 s, `line_tip` 0.78 s → 9 ms, `cost_report` 2.0 s → 0.25 s, `session_cost_base` 25 ms → 0.6 ms, `child_left`
  22 ms → 0.1 ms. Gate: nextest 1498 passed / 13 skipped, doc tests clean, clippy `-D warnings`, `cargo fmt --check`.
- **Open questions:** no other index added. `current_window_sessions` (0.25 s) reads every visible node by design
  (the transcript sweep), one pass, not per step. `window_head` is still ~0.1 ms per node on the line (point lookups
  plus JSON decode); fine at this size, worth a look only if chats reach many thousands of turns.
  `line_tip`'s btw-branch list scans `asides` once per query (small table).

## Review fix 2: restore after /clear keeps context (2026-12-10)
BR5 first major, plan `target-port-run/briefs/FIX2.plan.md` option (c), owner-approved 2026-12-10. Commit `a2b298f`.
- **What changed:** root cause: a restore after `/clear` can split the newer line off into its own window, whose
  epoch came from its head (made before the clear, epoch 0), so its next turn went out bare. `window_epoch` now takes
  the largest of the `window_epochs` row, the head's epoch and the last node's epoch on `window_line(head)`
  (`line_epoch`); `current_window_sessions` uses the same function. ADR 0015 amended. No protocol, UI or mode change.
- **Epoch readers:** follow the rule via `window_epoch`: `turn.send` (and so its task list and linked-View context),
  the turn-end park check, `chat.clear`, `chat.describe`; the sweep via `line_epoch`. Their own epoch: a fork,
  branch or resend at send (`target.content.session_epoch`), `branch.create` (parent's), btw ask and branch (the
  node's), `plan_at` (walks the chain while node epochs match), `NodeContent.window_session_epoch` (the row only, for
  the UI's divider). `context.rs` reads no epoch.
- **How verified:** seen red before the fix, green after: the BR1 store repro, nested restores, failed/streaming/
  resent last message, and the BR5 end-to-end test (u3 spawned without `--resume`; now `--resume`, Ask, task list
  `-e1`, and the restored line spawns fresh in the user's Bypass). Old-data and restore-before-message tests pass
  both ways (they pin behaviour). Every third random sweep-vs-store trial now starts from the BR5 split (random steps
  reached 0 splits in 400 trials; now 10 in 60). Gate: nextest 1504 passed / 13 skipped, doc tests clean, clippy
  `-D warnings`, `cargo fmt --check`.
- **Open questions:**
  - The plan's undo/redo row is wrong: deleting `old` again does NOT put line c back in r. The new `deleted_seq` comes
    after c was made, so rule 4 keeps c forked: line c stays its own window in Ask (epoch 1, context kept). Not
    changed (window rule, out of scope); the test pins it.
  - A restore after `/clear` but before any post-clear message leaves the split-off line at epoch 0: it resumes the
    cleared session (pre-clear context returns), as before this fix. The sweep keeps that session while the line
    would resume it; once gone, the driver's resume-miss retry replays the epoch-0 chain as text. Fixing it needs
    more than this rule (e.g. copying the clear row on restore).
  - The stale-pill nit (R-F4: the UI shows the split-off line's old mode until it reloads) is still open. The UI's
    "cleared" divider still shows on that line: it is drawn where node epochs rise (`derive/windows.rs`).

## Arch package 0.1.0 (2026-12-10)
Headless builder run, owner-approved. Commit `d8d9dd2` (packaging + README); plan `docs/plans/v0.2.0.md`. No product code changed.
- **What changed:** `packaging/PKGBUILD` (version from the workspace `Cargo.toml`, `--bin clerse --bin clerse-daemon`,
  `options=('!lto' '!debug')`), `clerse.desktop` (Exec/Icon/StartupWMClass `clerse`), `clerse.svg` (the outline logo,
  ACCENT_TEXT on a CANVAS tile with a FRAME edge), `clerse.install` (post-upgrade: stop the old daemon). README
  "Install on Arch"; `.gitignore` ignores `/packaging/*.pkg.tar.*`, `src`, `pkg`.
- **Dependencies:** ldd: glibc, libgcc, libxcb, libxkbcommon, libxkbcommon-x11 (daemon: glibc, libgcc only).
  `/proc/<pid>/maps` of the running window: libvulkan.so.1 (vulkan-icd-loader), libwayland-client.so.0 (wayland); the
  rest of the maps are the GPU drivers' own libraries. No libfontconfig/freetype (fonts bundled, fonts.conf parsed in Rust).
- **How verified:** `makepkg -f` (BUILDDIR in scratch); package listed and extracted; `.PKGINFO` checked;
  `desktop-file-validate` clean (namcap not installed); `scripts/shot.sh` with the extracted `clerse` and the fake CLI:
  window drawn, daemon `exe` = the extracted `clerse-daemon` on the shot's private socket, none left after.
- **Open questions:**
  - PATH: the daemon spawns a bare `claude` from its own PATH, inherited from whatever started it. Today Hyprland's
    PATH has `~/.local/bin`, so a menu start through rofi/caelestia finds it; a launcher that goes through systemd
    (uwsm/app2unit) or another session may not. Suggested fix (product code, not done): fall back to
    `~/.local/bin/claude` when `claude` is not on PATH, and show the path used in the app.
  - Old daemon after an update: no version check, stops only on SIGINT/SIGTERM. Packaging prints what to do;
    real fix is item (d) in `docs/plans/v0.2.0.md`.
  - The repo has no LICENSE file at its root (`license=('MIT')` comes from `Cargo.toml`).
  - The package is built with this machine's `-C target-cpu=native` (makepkg.conf), so it is for this machine only.

## FIX3: the probe's three bugs + entrypoint label (2026-12-11)
Headless builder run, owner-approved. Evidence: `docs/status/probe-2026-12-11.md`. Scratch: `target-port-run/tmp/FIX3/`.
Commits: `786a875` (+ `bcfc15e` rustfmt) draft slot · `b08822d` restored zoom · `207c0d6` warm greys · `9efcc06` entrypoint label.
- **Draft slot** (`derive/windows.rs` `thread_map`): root cause, the UI took a message's lowest-id non-fork child as
  its continuation, so the owner's old draft 3 (its `ui.fork_heads` entry lost) became the main chat's next message
  and every send drew as a new branch window. Drafts now rank after sent messages; a draft alone still ends its chat
  and is drawn (as its own window when something was sent beside it). The daemon's window rule already skips it
  (`window:3` is marked), so both sides agree. Test `an_unsent_draft_does_not_take_the_main_chats_next_slot`.
- **Restored zoom** (`placement::camera_restored`, used by `restore_camera`): root cause, no lower limit on the
  saved zoom (owner's 0.5 < `LOD_ZOOM` 0.6, so all sketch lines). Raised to `LOD_ZOOM` about the canvas centre.
- **Warm greys** (`tokens.rs`): the artifact's own `warm()` ran once over the constants (118 change; tool
  `FIX3/apply-warm.cjs`); plain constants, no runtime transform. `colours_match_handoff_table` (owner-approved) and
  `mode_pill_colours_match_the_artifact` now pin the warm values. FRAME unchanged.
- **Entrypoint** (`finish_command`): `CLAUDE_CODE_ENTRYPOINT=clerse` on every claude process; an inherited value is
  replaced; owner override `CLERSE_CLAUDE_ENTRYPOINT`. README line, plan (e) text updated. PROTOCOL/SPEC do not
  mention the child env (unchanged).
- **How verified:** each fix's test failed before the fix (the override test did not compile before: new fn).
  Gates: nextest 1509 passed (13 skipped), doc tests ok, clippy `-D warnings` clean, fmt clean, `e2e-fake.sh` all
  checks passed. Shots `FIX3/shots/warm-canvas-1.png`, `warm-menu-1.png`: canvas #161211, chat #221E1D, hub
  sidebar #151110, hub list #1D1918 = the probe's artifact column.
- **Real check** (claude2, Haiku, $0.528, ledger row): dev daemon started by hand with `CLAUDE_CODE_ENTRYPOINT=cli`
  in its env, dev UI, COPY of the owner's db (`FIX3/real/`). First canvas opened at 60% (saved 50%), readable;
  main chat 1→2→4→5. Two sends from the main chat became nodes 12 (parent 5) and 14 (parent 13): main line, no
  new window (`FIX3/real/shots/09-sent-20s.png`, `13-sent2-20s.png`). Label: the claude2 wrapper `c2-claude` drops
  `CLAUDE_CODE_ENTRYPOINT` (probe design), so the second send went through `FIX3/label-pass` (`global/claude_bin`),
  which logs what the daemon gave and forwards it as `PROBE_ENTRYPOINT`: log `clerse`; `/proc/<pid>/environ` of
  the real claude process: `CLAUDE_CODE_ENTRYPOINT=clerse` (`FIX3/real/env-seen.txt`, `label-pass.log`).
- **Open questions:**
  - Canvas frame alpha (artifact paints FRAME at 50% over the canvas; app opaque): owner has not decided.
  - $0.517 of the spend was Opus inside a Haiku turn (`PROBE1/real/claude-7.ndjson` modelUsage): resuming the main
    account's session on claude2, as the probe warned. Clerse's turn footer showed $0.0091 (the Haiku part only?),
    while the CLI's `total_cost_usd` was $0.527: worth a look at which number the daemon stores.
  - The daemon's window rule treats an UNMARKED draft as a continuation candidate; data with such a draft would
    still disagree with the UI (owner's draft is marked, so not seen). Not changed (daemon window rule, scope).
  - Driving slip on the copy only: keys typed in normal mode renamed the copy's chat ("ply with the single word
    pong") and two stray `i`s went into prompts. The owner's own db was never touched.

## FIX4: lag measured, window borders, see-through frame (2026-12-11)
Taken over from claude2 (usage limit). Scratch: `target-port-run/tmp/FIX4/` (`perf.sh`, `serial.sh`, `shotapp.sh`,
`art/geo2.cjs` + `art/shot.cjs` measure the artifact in Chromium). Item 4 (fresh chat on start) cancelled: launch
stays on the Hub (7721f5d). Dev-profile `opt-level` experiment dropped by the owner (runs release); Cargo.toml unchanged.
Commits: `e55905b` stats/wheel tooling · `32b2552` see-through frame · `eeeaa8d` zooming border/shadow/radius ·
`27f864b` test token fix · `90f1f27` selected tab 50.
- **Lag:** owner-db copy, headless 1600x1000, same actions. Debug: 77–105 ms between frames, 94–157 ms CPU/frame.
  Release: ~16.7 ms (60 fps), 9–11 ms CPU/frame. Debug with deps at opt-level 2: ~17 ms pan, 34–48 ms scroll,
  12–18 ms CPU/frame, but a clean build 5m26s → 8m21s (user CPU 321 s → 1998 s); incremental rebuilds equal (~5 s).
  Verdict: the debug build is the cause; run release.
- **Geometry vs artifact** (artifact world px, Chromium; app shots at 60%): body border 2 px fixed in the app vs
  2 world px (1.2 at 60%) → now design px (measured 2.0 → 1 px run, artifact ~1.2 antialiased); radius 14 → 12;
  shadow fixed 0/8/20/-2 → 0/10/28 scaled by zoom; selected tab 46 → 50; tab cover follows the zoomed border.
- **Frame:** FRAME at 50% alpha (`FRAME_A`); shot pixel on the frame #2F221E → #231A17 = artifact.
- **Gates:** nextest 1513 passed (13 skipped), doc tests ok, clippy `-D warnings` clean, fmt clean, `e2e-fake.sh`
  all checks passed (with the Hub start; no script change needed). Shots: `FIX4/cmp/final-vs-artifact.png`,
  `FIX4/cmp/tabs-final.png`, `FIX4/cmp/corners.png`.
- **Open (owner):** the artifact draws every window's tab at 50 with an 18.5 px / 800 title, and stretches its tab
  shape with the tab's width (viewBox 300x42, preserveAspectRatio none); the app keeps the canvas-1 hierarchy
  (other windows 31 tall, 13 px titles; slant from the height). Messages padding (artifact 14/88/30, gap 20) and
  composer margin (16) vs app (17/LIST_LEFT/4, 15) not changed. Empty branch windows are as tall as the artifact's
  windows (860x833); the artifact never shows an empty branch.

## UX run: the canvas preview (2026-12-16)
Plan `docs/plans/ux-run.md` (approved autonomous run). Scope: `artifact/ux.html` and `scripts/ux-check.js` only;
`before.*` untouched. Review page: private artifact "Clerse UX updates"
(https://claude.ai/artifact/G6kqVm75L9bh6uf7uhBAsF), one card per change with before / after, clips and tick boxes.
Preview: "Clerse Artifact" live version `1797419193-65ed`.

| Step | What changed | Commit | Live version |
|---|---|---|---|
| A1 | Header tails end ~16px before the first button | d4a0443 | 1797398416-fb70 |
| A3 | `scripts/ux-check.js`: headless regression check, 3 sizes | 8435c3b | (script) |
| A1b | Branch tile stays inside the section on small windows (found by the check) | fc68843 | 1797398500-5f49 |
| G | Card rows 8px apart (owner ask, "gaps in the verticals") | b9e9ac2 | 1797398706-6c5f |
| A2 | Minimised View leaves a stub in the Views window; the radial kept | 2944977 | 1797398926-5924 |
| A4 | Section size, ratios, folds survive reload; double-click gutter/edge = default | 670f504 | 1797400774-77fb |
| A5 | Folds and reflow glide (260ms) | eefc2c0 | 1797402591-3212 |
| B6-8 | View cards drag by their header: reorder, out = loose, back in | f603468 | 1797403649-2ed4 |
| C10 + D11 | Rename in place; undo/redo for rename, fold, drag | 53e474b | 1797404396-46b9 |
| E6 | Right-side branch ring and branch handle removed | 380380b | 1797404934-3135 |
| E3-E5 | Message action rows; hide a reply; edit a reply (display only) | 86db6b9 | 1797406527-f9d1 |
| E1, E2, E7, B9 | One `‹ n/N ›` switcher for retry, edit and branch; branches are chat tiles in the row; fold docks a branch; branch tiles reorder | ed80132 | 1797419193-65ed |

- **How verified:** `node scripts/ux-check.js` after every step; last run 1600x1000 114/114, 1366x768 113/113,
  1920x1080 113/113 (real mouse: folds, drags, rename, undo, five reloads, message actions, version switcher, tile
  reorder; console clean). Close-up screenshots read for every visual change. `UX_TRACE=1` logs what moves the camera.
- **Bugs the check found and that were fixed at the root:** branch tile 27px out of the frame at 1366 (nudge glide
  added deltas to a tiled branch); hidden-reply line squeezed to 17px (flex shrink); tile header drag lost at low zoom
  (no pointer capture on press); an older "slide the new View into view" camera pan fighting the launch fit, which
  could leave the section ~700px off screen (now free Views only).
- **Checks changed because the layout decision changed (not loosened):** "chat ~52% of the section" now measures the
  chat against chat + Views column; the persist check drags the bottom edge instead of the gutter between stacked
  tiles, which no longer exists. Waits now also require the camera at rest.
- **Open questions (also on the review page):** "verticals" read as vertical gaps; the switcher counts folded versions
  only; a folded branch shown in place is read-only (a send returns to the chat's line); three chat tiles drop the zoom
  to 40% at 1366 wide (tabs below a minimum size not built); chat tiles share the row equally (no gutter between
  them); branch tiles do not leave the section; folded branches, tile order, hidden replies and reply edits are not
  saved across reload; nothing was bound to `f`; the second older camera pan (new branch) was switched off without
  being caught misbehaving; the headless page sometimes froze ~0.5s mid camera fit, not checked on a GPU browser.
- **Not done:** stretch items (tabs below min size, new window splitting the focused tile, drag a window into another
  section, sections without a chat). No claude2 builders or reviews were used: every edit was made by the main
  session, so the diff has had no second reader. Rename + undo went out as one commit, and E1/E2/E7/B9 as one.
- **For the Rust port later:** the switcher extends ADR 0016 (attempts) to branches; no ADR was written, since this
  run changed the preview only.

## UX follow-ups after the owner's review (2026-12-16)
Owner-directed changes to `artifact/ux.html`, each published and committed on its own (f99e094, 5514e81 and the
commits around them); preview live version `1797442466-192b` and the one after it.
- **Messages:** a hidden reply is a bare line; an edited reply has one toggle after its last word; the reply editor
  spans the message and no longer picks up a folded tool line's time and tick.
- **Branching (owner's model):** a branch is another version of one of YOUR messages, never of a reply. The branch
  button opens no window: the switcher shows the next version and an empty box to type in. Flipping to a folded branch
  swaps the message text too; the note line is gone. Ctrl-drag your message = that version opens as a chat tile;
  Ctrl-drag a reply = a note View of its own, and the reply folds. Drags carry a window-shaped blob.
- **Tiling:** tiles right of the main chat and the cards in the Views window each sit in a binary split tree (as
  Hyprland's dwindle layout): drop on a tile's left / right / top / bottom half to split it there; a see-through box
  previews the exact landing place; every split has a gutter; a tile that leaves for a while comes back to its place;
  both trees are saved across reload and restored by undo. The main chat is always the left column.
- **How verified:** a Playwright probe per change, then `node scripts/ux-check.js`: 1600x1000 120/120, 1366x768
  119/119, 1920x1080 119/119. Checks for the reply branch button, the insertion bar, the note line and the row reorder
  were replaced by checks of the new behaviour (owner changed the spec); none was dropped without a replacement.
- **Open:** stacking two chat tiles leaves each at its minimum height (the section grows to fit); the main chat cannot
  be stacked or moved; the left ring and the keyboard can still branch from a reply into a window; hidden replies,
  reply edits and folded branches are still not saved across reload; the "Clerse UX updates" review page predates
  these changes.

## Overnight run 3: the app becomes the UX page, then proven through the window (2026-12-19)
Plan `docs/plans/overnight-run.md`; state log `docs/status/overnight-run-state.md`; owner's report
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
- **How verified:** final `main` ca731ae: fmt, clippy, 1678 tests, doc tests, `scripts/e2e-fake.sh` all green. Real
  Claude (haiku): `scripts/real-run3.py` 26 of 26 daemon scenarios; `scripts/live-e2e-real.sh` green twice; row-by-row
  through the window (`scripts/live-rows.sh --real`) 121 of 123 drivable rows; break-it pass
  (`scripts/live-break.sh --real`, release build, 4 sessions of 27 min) 16 of 18 cases every round with no crash, hung
  turn, lost message or leftover `claude` process (the other two failed for harness reasons). A read-only review by Gemini
  Neon found 7 problems; all fixed. The window-level passes found about 25 bugs the unit suite had not (stop on a waiting
  card, lost queued message, reply order, hover buttons, memory leaks per drag / zoom / long reply, slow `/` list with the
  real CLI's command count, and more): each fixed with a test.
- **New test tooling:** `scripts/lib/live.sh` (private headless session + 10 s memory / crash sampler),
  `scripts/live-rows.sh` + `scripts/live-rows.d/{A,B,C}.sh` (parity rows through the real window), `scripts/live-break.sh`
  (rough handling, `--jobs=N`), `scripts/live-e2e-real.sh`, `scripts/perf.sh`, `scripts/real-run3.py`.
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
not seen any of it. Rule for the round: `artifact/ux.html` is the reference; no new features. Details and the table
"what you reported / what happened": `docs/status/overnight-run-report.md` (top section); log:
`docs/status/overnight-run-state.md`.
- **What changed:** pinch and ctrl + wheel zoom (gpui 0.2.2 copied to `vendor/gpui` with pinch gestures added; list of
  changes in `vendor/gpui/CLERSE.md`); a chat's section fits the window on open and resize; continuous zoom at the page's
  timings; placeholder bodies removed (ADR 0022); paced streaming reveal with fade; the page's working mark; message cursor
  bar only on `j` / `k`; context panel and model picker ported; model display names + effort; sideways scroll in a file
  View; splash until the first project list; about 40 of 46 audited motion differences; 75 audited look differences by
  screen (Hub, Settings, Views, tools panel, side chat, composer, canvas chrome, chat and branch windows, collapsed tools as
  inline wrenches); about 30 page tooltips; Hub list and Settings pages scroll.
- **How verified:** each lane: fmt, clippy, nextest before merge; close-up pairs of the app beside the page with measured
  boxes (`target-port-run/run3/shots/{look-c,look-c2,verify1}/`); final `main` 03a0407: full workspace suite all green (1759
  tests, doc tests, `scripts/e2e-fake.sh` every stage); row pass 161 PASS / 2 FAIL / 41 not automatable, the two then fixed (C7 a real regression: dot trail not drawn; C15 a stale step); perf on a true
  release build: UI 45-61 MB, start-up 141-216 ms (the round cost about 2 MB). Cost and Usage numbers proven exact from the
  CLI to the screen by `scripts/real-cost.py` (5 real turns, $0.13).
- **New tooling:** `scripts/observe.sh` (owner-run recorder of frame times, memory and marked shots on the real display),
  `scripts/real-cost.py`, fixtures `canvas-look`, `canvas-look-full`, `hub-list-keys`; `docs/status/hand-test.md`;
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
