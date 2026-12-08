# v0 progress

> Archived 2026-12-08: the full run log from 2026-11-26 to the 2026-12-08 cleanup. Current status and new run records: docs/status/PROGRESS.md.

> The 2026-12-07 cleanup removes `target/run-notes/`; paths under it in older records are in the backup `~/Backups/clerse/run-notes-2026-12-07.tar.zst`. The artifact moved to `artifact/`, the side-chat log to `docs/status/live-progress.md`.
> Cut 2026-12-07: Read mode, the Antigravity task, and the Hub's Files and Columns views (entries below are history). Their mockups (`reading-*`, `menu-2`, `menu-3`, `canvas-3`, `misc-5`) are deleted (git history); finished plans and `V0.md` moved to `docs/archive/`.

Acceptance criteria: `docs/SPEC.md` §6.1. Orchestrator updates this file; `ALL DONE` at the bottom ends the overnight loop.

## Tasks
- [x] P0 restructure repo, spec → `docs/SPEC.md`, ADR 0001, fixtures recorded, `clerse-protocol` crate
- [x] D  daemon: store, ipc, claude driver, permission bridge, fake-claude, 21 tests (commit "feat(daemon)")
- [x] U  GPUI client (commit "feat(ui)"), verified visually with fake-claude, screenshots in /tmp/claude-1000/clerse-ui-test/
- [x] I  integration: real-claude socket smoke PASS; live-window e2e with fake-claude PASS (screens: /tmp/claude-1000/final/*.png)
- [x] R  fable reviews of daemon (13) and UI (15) → all fixed
- [x] W  docs: PROTOCOL.md, README (re-check against daemon behaviour in R)

## Run log
- 2026-11-26 02:10 — P0 done. Wire format verified live against claude 2.1.332 (4 haiku turns).
- 2026-11-26 02:25 — daemon + ui agents (opus) dispatched in parallel; docs (sonnet) done.
- 2026-11-26 02:40 — daemon done, checks green; fable review of daemon dispatched; ui still running.
- 2026-11-26 03:00 — fable daemon review: 13 findings (no data loss). Added turn.cancel to protocol. Sonnet fix pass dispatched (items 1-13). Note: subagents see a stale session-start CLAUDE.md snapshot and report it as outdated; the file on disk is current.
- 2026-11-26 03:05 — UI done (27 tests). Next: fable review of UI in parallel with daemon fix pass; then I (end-to-end) on default target.
- 2026-11-26 03:25 — daemon fix pass committed (35 tests). Orchestrator fix: only chmod dirs the daemon creates (was: unconditional chmod 700 of the socket's parent, e.g. $HOME).
- 2026-11-26 03:30 — **Real-claude smoke (haiku, ~$0.02) via socket: PASS.** Write → control_request → allow → file created; branch from that reply resumed with context ("hello.txt"); sibling branch Bash rm → deny → graceful end; every assistant node has its own session id; restart → 6 nodes intact. Daemon criteria §6.1 #1–#6 verified against the real CLI.
- 2026-11-26 03:45 — fable UI review: 15 findings (4 must-fix: modal key-steal → mis-approval, prompt loss offline, stale queued prompt, branch reply during modal). UI fixer + daemon fixer (global permission events, live node.list) dispatched (sonnet).
- 2026-11-26 04:10 — UI + daemon fix passes committed. Workspace: 83 tests, clippy -D warnings, fmt all green.
  Live window e2e (fake-claude, Hyprland): ctrl-n add project → prompt streams → Write modal → y →
  f from a reply → n → daemon killed + restarted → UI reconnects, tree intact → sibling fork from #2 → d.

## SPEC §6.1 acceptance
- [x] daemon answers project.list [] · [x] project.add · [x] turn.send streams + persists (real claude)
- [x] branch.create → independent branch (real claude: distinct session ids, resume keeps context)
- [x] restart keeps tree · [x] control_request → modal → y continues / n ends gracefully (real claude)
- [x] GPUI window: sidebar, canvas, input, modal overlay · [x] keyboard-only j/k f Enter Esc y/n/a/d

## Run record
What changed: full pivot (ADR 0001); 3 crates; ~7k lines Rust incl. tests; 83 tests.
How verified: tests on replay fixtures; real-claude socket smoke; live-window e2e with screenshots.
Open questions: see docs/HUMAN.md.

## Next (v0.1) — planned 2026-11-26, not started
**P1 Persistent stream-json sessions** (daemon only, protocol unchanged; hands-on per CLAUDE.md):
- Spike first (1 haiku turn each): confirm hidden flag `--resume-session-at <message-uuid>` works with
  `-p --resume <sid> --fork-session`; confirm a live stream-json process accepts a 2nd user message after `result`.
- Store per assistant node `(claude_session_id, last_message_uuid)` (migration 0002).
- Keep one live `claude` per branch tip: `turn.send` from the node a live process last produced → write the
  next user message to its stdin (no spawn). Otherwise spawn `--resume sid --resume-session-at uuid --fork-session`.
- Idle processes: cap N live (LRU), kill after idle timeout; cancel/shutdown kill the process group as today.
- Tests: fake-claude learns multi-turn stdin; assert no respawn on continue, respawn+flags on fork.
- Measure: per-turn overhead before (~1.7 s) vs after.
Spike 2026-11-26 (3 haiku calls, $0.019; fixtures `multiturn.ndjson`, `fork_at.ndjson`): PASS.
- Live process takes a 2nd user message after `result`: same session id, `system:init` re-emitted each turn.
- `--resume SID --resume-session-at <uuid of turn's last assistant msg> --fork-session` → new session id,
  history cut at that message (answered APPLE, not the later BANANA).
- Timing: cold turn 4.68 s wall / 1.07 s API; warm 2nd turn 1.89 s wall / 1.82 s API (~0.07 s overhead).
- `total_cost_usd` is cumulative per session and a resume inherits the whole source session's total (even
  past the fork point). v0 bug: resumed nodes show cumulative cost. Fix: per-turn = total − last total seen
  for that source session.
P1 built on `v0.1` (run 6, ADR 0009): migration 0007 `nodes.last_message_uuid`; `live.rs`; settings
`global/max_live_processes` (default 3) and `global/live_idle_secs` (default 600); fake-claude is multi-turn;
per-turn cost = total - largest total of the session. Fake-claude timing (6 chained turns, `measure_turn_overhead`,
ignored test): 16.9 ms/turn spawning each turn, 14.5 ms/turn continuing (the fake spawns in ~2 ms, so this only shows
the daemon adds nothing). Real numbers: see the "Lead: real runs" command in the run-6 report.
**P2** map `system:task_started` / `task_notification` → "tool running Ns" on cards.
**P3** UI: split `main.rs` into sidebar/canvas/modal/status, then restyle — done as the UI rebuild below.
**Option** Clerse-only Claude profile: daemon passes env through, so `CLAUDE_CONFIG_DIR=~/.claude-clerse`
works today; maybe add setting `global/claude_config_dir`.

ALL DONE (v0)

---

# UI rebuild from the design handoff (branch `ui/handoff-impl`)

Sources: SPEC §5 / §6.1 / §7 for behaviour, `design/HANDOFF.md` and the 14 mockups for visuals. Lead plans,
dispatches and reviews; Opus / Sonnet subagents implement; every review is a fresh Fable reviewer, capped at
2 review rounds per screen by the owner. Ratings: 5 = ship as the spec, 4 = one or two real flaws, 3 = visibly
flawed, 2 = generic or broken.

## Final report (2026-11-28)

### Phases
| Phase | Result |
|---|---|
| P0 recon, harness, plan | **Done.** `scripts/shot.sh` (headless sway + grim), `--fixture`, `clerse-tape` record/replay, canvas spike (thin viewport on gpui 0.2.2; ADR 0002), plan reviewed. |
| P1 theme + components | **Done, 4/5.** `crates/clerse-theme`: tokens, Geist / Geist Mono, shape painters, components, gallery pages. |
| P2 canvas workbench | **Done; 4 of 5 canvases at 4/5, canvas-5 at 3/5** after the 2-round cap. Thin viewport, lane routing (property-tested), one entity per window. |
| P3 live backend | **Done.** Derive Model → Scene, live wiring, SPEC §6.1 checklist with fake claude (`scripts/e2e-fake.sh`) and real claude (haiku, $0.023), streaming cost 12.7–14.2 ms CPU per frame (bar 16). Live layout fix pass reviewed and fixed. |
| P4 Reader | **Done.** Fixtures 4/5 both; live Reader from the Model; `r` / `c` / `tab` view switch. Code review 3/5 → all findings fixed. |
| P5 menu, inbox, palette, settings | **Done.** Fixtures 4/5 on six screens, menu-2 3/5 with its one must-fix fixed after review; live menu from `project.list` / `node.list` / requests; inbox answers real requests incl. deny with a reason; settings edit only `global/permission_timeout_secs` and `global/model`. Code review 3/5 → all findings fixed. |

### Ratings: screenshot vs target
Screenshots are reproducible: `scripts/shot.sh <fixture> out.png` (add `SHOT_SCALE=2` for 2×).

| Fixture | Target | Final |
|---|---|---|
| `gallery` / `gallery-menu` | design/canvas/canvas-1-workbench.png, design/menu/menu-1-home.png | 4 / 4 |
| `canvas-1` | design/canvas/canvas-1-workbench.png | 4 |
| `canvas-2` | design/canvas/canvas-2-folder-canvas.png | 4 |
| `canvas-3` | design/canvas/canvas-3-sections-board.png | 4 |
| `canvas-4` | design/canvas/canvas-4-lanes.png | 4 |
| `canvas-5` | design/canvas/canvas-5-focus-stage.png | **3** (margin-icon row stretch, body top padding, dim contrast) |
| `reading-1` | design/reading/reading-1.png | 4 |
| `reading-2` | design/reading/reading-2.png | 4 |
| `menu-1` | design/menu/menu-1-home.png | 4 |
| `menu-2` | design/menu/menu-2-columns.png | 3 → must-fix fixed after review, not re-reviewed |
| `menu-3` | design/menu/menu-3-files.png | 4 |
| `menu-4` | design/menu/menu-4-organize.png | 4 |
| `misc-5` | design/misc/misc-5-command-palette.png | 4 |
| `misc-6` | design/misc/misc-6-permission-inbox.png | 4 |
| `misc-7` | design/misc/misc-7-settings-sheet.png | 4 |

Every screen passes the accent check (`scripts/measure.sh <png> regions 8A4A3B 1.2 400` gives the mockup's count).
What blocks a 5 across screens: 1–3 px drift, the ↵ keycap glyph taller than the mockup's, Geist rendering ~2 %
narrow, a few glyph and text-tier differences.

### Decisions
Recorded in `docs/decisions/0004-ui-rebuild-decisions.md` (D1–D9) and SPEC §7.3 / §7.7. The ones that change
behaviour you will notice:
- Request keys are y / a / n / d everywhere (mockups show digits); "Deny and tell Claude why" is `N` in the inbox.
- `tab` opens the menu, `r` / `c` switch Reader / Canvas; they also work while a request card is up, never while
  typing. Switching view selects the thread that owns a pending card.
- Request keys answer only a card that is on screen; elsewhere the key brings the card up and does nothing else.
- Live mode never shows data the daemon has no source for (SPEC §7.7): no collections, starred, notes, decision
  history, per-tool timeouts or allow rules; Agent is "Claude Code" for all.
- misc-5's backdrop is the real canvas-1 fixture, not the mockup's simplified one.

### Backend changes
- **B1** `crates/clerse-daemon/src/claude.rs`: claude is spawned with `--permission-mode manual`, because the
  owner's global `defaultMode: auto` let the real CLI approve tools without the bridge (found by the real smoke
  run). Two lines + a test. **Owner review pending** (ADR 0004).
- No protocol changes.

### Open issues (priority order)
1. Owner review: B1 and ADRs 0001–0004 (`docs/HUMAN.md`).
2. Branches share one working copy (SPEC §4.3, by design until worktrees).
3. ~~`scripts/e2e-fake.sh` intermittent~~ fixed in a18a530 (the input registered its text handler only when
   painted focused; cached canvas windows replayed an unfocused paint). 8/8 runs pass since.
4. The minimap popout can cover a window's reply box at the bottom right.
5. canvas-5 at 3/5; menu-2's fix not re-reviewed.
6. Live Reader: side-item heights are estimated; context items (PDF, notes, side chats) are not shown.
7. Live menu: other projects are a snapshot taken when the menu opens; `menu_live` clones nodes per frame
   (fine at current sizes; marked with its ceiling). AskUserQuestion can only be declined from the inbox.
8. Inbox key hints don't shrink on narrow windows.
9. From v0: resumed nodes show cumulative session cost (see "Next (v0.1)" above).
10. `clerse-fake-claude` replays a Write-deny fixture whatever the UI answers: tests prove wiring, not semantics.

### How it was verified
`cargo test --workspace` (249 tests), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt
--check`, `scripts/e2e-fake.sh` (every step checked over the socket), a fake-claude menu run (Home → inbox → `y`
→ request gone over the socket → Enter opens the thread), one real-claude smoke run in P3. `--replay` checked against the P3.3 tape: no regression
(debug builds need `SHOT_AFTER=20` for the first big render; P3.3's numbers are from a release build).

## History (condensed)
- **P0–P1 (2026-11-27):** harness, tapes, spike, plan review; theme reviewed 3/5 → 3/5 → 4/5.
- **P2:** canvas view built; review round 1 canvas-1 4/5, canvases 2–5 3/5; one fix pass; round 2 as above.
- **P3:** derive and wiring; a subagent's false "verified" report caught by the lead (the key tool dropped the
  first key; a draft was lost on re-derive) → `scripts/e2e-fake.sh` now checks every step over the socket.
  Real smoke found the bridge bypass (B1). Streaming cost brought under 16 ms by painting the dot grid once and
  skipping dots under windows. Live layout fixes (clipping, branch heights, lanes, crumb, auto-pan) then a code
  review (3/5: selection steal during a request, auto-pan undoing manual pans, zoom on new thread) → fixed.
- **P4–P5:** fixture screens through two review rounds each; live wiring by two parallel agents; code reviews
  3/5 each (request answered off screen, reconnect without re-subscribe, invented settings rows, dead palette
  commands, and more) → all fixed with tests.
- The run paused four times on usage limits; no work was lost (state in git + this file).

# UI follow-up (2026-11-28, on `main`)

Owner's asks: fit any window size, render markdown, I-beam cursor, clickable controls without new backend
calls, general animations. The 5/5 polish round was dropped by the owner (fix lists kept outside the repo).

- **Resizing (cb57358).** Pure sizing rules in `views/fit.rs`; canvas fits and centres a freshly opened project,
  Reader side columns shrink then hide, menu sidebar collapses to icons, side card and table columns drop,
  overlays centre and scroll. Minimum window 760x520. `scripts/shot.sh` takes `SHOT_W` / `SHOT_H`.
- **Markdown (435a129, 254617a).** `markdown::parse` (pulldown-cmark) → blocks carried by the scene; replies and
  user bubbles render bold, lists, headings, code blocks, quotes, tables on the canvas and in the Reader; menu
  excerpts inline-only. A streaming tail closes open markers. Fixtures: `gallery-md`, `canvas-md`.
- **Clickable controls + motion (this commit).** A click calls the same model or view action as its key. New
  controls (model picker `ctrl-m`, attach menu `ctrl-u`, menu sort `s` / `S`, Status filter `f`, settings model
  list `m`) are UI-only state (`ui_state::Controls`, `menu_live::MenuUi`) and send nothing. Menu clicks reach the
  model as `MenuView` events → `Model::menu_click` → `menu_live::click`. **Permission buttons are hover-only on
  purpose** (keys still answer): a mouse path to approvals needs the owner's review. Motion: timings in
  `clerse-theme/src/motion.rs`; popovers, palette and sheet fade in, the app's own camera moves ease, view switches
  and new windows fade in; `CLERSE_NO_MOTION=1` turns it off (`shot.sh` sets it).
- **Verified:** 304 tests, clippy, fmt; all 18 fixtures pixel-identical at rest at 1600x1000 against shots taken
  before this work (reading-1 differs by ~5 px from the diff-clip fix). Clicks are covered by gpui tests; the
  headless compositor has no pointer, so hover and motion have not been seen running: owner to check by hand.
- **Open:** Continue / Branch is a label only (the next send still continues); grid view, pick-up cards, Files kind
  chips and the inbox sort chip are not clickable; `i` cannot bring back a side card hidden for width; italic is
  upright (Geist has no italic face); links are not clickable; a half-typed link shows raw while streaming;
  streaming parse cost not measured; the model picker popover covers the card's Deny button while open; the
  waiting animation is undecided (six candidates shown to the owner).

# Autonomous run 2 (2026-11-28 evening, on `main`, owner away)

Owner's ask: launch screen → organization view → open projects; port the settled window-preview features to
the canvas; wait on contested ones. "Organization view" read as the menu's Home (workspace table).

- **Flow (d6c1b87).** The live app starts on Home behind the splash; the first `project.list` opens the first
  project underneath and loads every other project for the table; Enter / click opens a project's canvas. With
  no projects it falls back to the canvas (ctrl-n). A reconnect on the menu re-subscribes and reloads.
- **Launch animation (34d8e21).** The approved preview motion in `mark::launch_pose` (5.6 s): grow from the
  tail with buds in reveal order, lively pause, rotate away, appear again, settle; hover with tilt, eye drifting
  opposite, quarter turns once settled. The splash now covers the window and fades onto Home.
- **Composer (5095aa6).** Brick send button with a chunky arrow on the selected window (compact ones stay
  grey), lighter fill while typing instead of a focus border, more padding.
- **User bubbles (33a3b6d)** on the right, as wide as their text (canvas and Reader).
- **Folding (5bfe349).** Folded tabs end in a plus; nothing folds while a window is expanded.
- **Bumps (e05a2e3).** Messages arriving in an open window rise in (sent) or fade in (reply).
- **Empty thread (07df3c3).** Grey mark + "What are we working on?".
- **Fix (a18a530):** the e2e flake's root cause (see open issue 3).
- **Verified:** tests, clippy, fmt on every commit; `scripts/e2e-fake.sh` 8/8 after the fix; headless shots of
  the flow, launch frames, composer, bubbles, parked cards, empty thread (outside the repo).
- **Skipped as contested (owner to decide):** dragging windows freely (the canvas is auto-laid-out; free
  positions are a design change), fonts (Claude-like serif/sans not yet tried by the owner), removing
  Continue / Branch, context vs usage meter, the working animation's eye style and the pane glow (handoff
  avoid list), think-length keywords (preview only), per-word fade of streamed text.
- **Judgement calls to check:** compact send buttons stay grey; the empty-thread mark is grey (board rule); the
  minimise button still shows in focus stage (it does nothing there); the launch plays its full 5.6 s on every
  start before Home shows.

# Run 4: preview port to new link v19, JecGXZwZ v23, L2tcXA8W v31 (2026-11-29, on `main`)
Owner's ask: port the preview (UI only, no backend/daemon changes) from where run 3 stopped (new link v13)
through L2tcXA8W v31. Sonnet agents built (worktrees cherry-picked onto main), Fable reviewed. Recon:
`target/run-notes/port-map-2.md`. Rules: `target/run-notes/run4/RULES.md`.

- **Tool rows** (0a93854, 37e9f38, 585734e): wrench rows with ✓/✗/spinner/still mark, folded reads, global
  minimise; Fable review fixes (index→node keying 3a612e9, wait time not counted, heredoc first line).
- **Turn states** (8d9c3e7, 70ac69a): stopped keeps the partial reply + tag; failed is a quiet row (no Retry);
  stop square on the send button.
- **Edits** (68f59f3, e4f47e3, be98666, 1283023): "Edited N files +a −r" fold, diff preview on the approval
  card, side-by-side diff (snippet only: no file context), failed edit row + banner.
- **Plan card** (966575c, bc51b1a): latest TodoWrite as a plan card; dismiss to a "Plan n/total" note.
- **Queue tray** (487cf17 + C2): sends during a turn are held, sent on Done, returned to the box on stop/error.
- **Look** (0887f99, 8982b56, c48d36f, 81608f0, fb17951, 081695f, aea65c3, 5a5a10b): waiting frame solid then
  border pulse (ADR 0004 addendum), 40 px follow, drop-down unroll, 32 px fold base, model picker one box with
  Effort column (label only), fork icon gone.
- **Viewer** (511193b, b36b1fa, 47e53e7, c947db9, df0fdd9, 958a61d, 99a26b7, a74c1e8): attachment windows get the
  Viewer look + solid link; shift-p pins a reply's file; drag by tab, minimise, tabbed Viewer, tear-off, Tidy tiles.
- **View** (0415501): 90% standard view, bigger home chat. **Bar** (bc51b1a): New chat button.
- **Docs** (81071a3): `docs/plans/` backend plans for skipped features + backend and UI design audits (report only).
- **Verified:** fmt, clippy -D warnings, `cargo test --workspace` 377 passed on final main; headless fixture
  shots per step under `target/run-notes/run4/`. Not verified live: drag, tear-off, Tidy tiling, queue send,
  stop click, hover/pulse motion (no pointer headless; gpui tests only).
- **Skipped (backend):** Retry/edit, link viewer to chat, image attach, btw, context breakdown, permission mode,
  sending model/effort, btw ticking plan. **Not built:** editable Note (needs a multi-line editor).
- **Open:** flaky `the_pointer_lights_grid_dots_on_bare_canvas_only` (audit-ui C4: fails under load); audit-ui C1
  ("denied" substring marks OS errors as rejections); zoom reset also clears dragged Viewer positions.

# Run 5: preview port to L2tcXA8W v46, 5KNwcSaE v16, Dsov v4 (2026-11-29, on `main`)
Owner's ask: port the preview UI changes since run 4 to the app (UI only), then design new features in the preview.
Changed mid-run by the owner: stop after the port (Phase A); Phase B (preview design) not started. Sonnet builders
in worktrees cherry-picked onto main, two batched Fable reviews. Recon: `target/run-notes/run5/port-map-3.md` (canvas)
and `port-map-3-menu.md` (menu). Rules: `target/run-notes/run5/RULES.md`. Preview Dsov v5 has a Before/After switch
(Before = the preview as run 5 found it).

- **Canvas:** Shift + left-drag pans from anywhere on the canvas (49fc0f7; scoped to the canvas, 6111021); rail: gear
  for Settings, "!" for Waiting on you, spacing 18/24/16, logo opens the menu home (6b89061..0195e85); bottom bar
  loses Add, rail `+` opens an Add drawer with concave joins, Chat live, Note/Image/File/Progress disabled
  (186c0f3..5876631); Viewer: orange header tab only, grey frame, lighter surface (8ab8ef4, fade fix 9f396ac).
- **Menu:** agent marks lead workspace and recent-chat rows (Agent column gone), "chats" not "threads", filter chips
  Status + Agent, compact status pills (waiting = brick), details panel tidy, `h` at the left edge of Files goes back,
  gear everywhere (M1, to 4ba283f); Waiting on you + Canvas pinned at the sidebar bottom, orange New button (cursor-row
  colour), collapsible sidebar (`b`/chevron) with hover bulge and 280 ms slide (M2, to 99701af); search bar centred
  over the main card, collapsible details card (`i`/chevron, 40 px strip), palette drops from the top bar, Suggested
  cards open their chat and fold with `p` (M3, to 99360bb). Collapse states persist in `data_dir()/ui-prefs.json`
  (UI-only file; missing/broken = defaults).
- **Review fixes:** review A (`run5/review-A.md`, 14 findings) all fixed: bulge click fell through to the table row,
  slide replayed on every reopen, stale hover bulge, shift held swallowed rail/bar/Reader clicks, dead shift-pan zone
  after `ctrl-n`, drawer opened while typing left Insert mode, plus colours and three tests that asserted nothing.
  Review M3 (`run5/review-M3.md`, 7 findings): the 3 medium fixed (first click after a slide was lost, stale bulge
  after reopen, details slide from a never-drawn card) plus a no-op test (1f639df..fb3557d); 3 low left open.
- **Verified:** fmt, clippy -D warnings, `cargo test --workspace` 405 passed on final main; headless shots per batch
  under `target/run-notes/run5/{A,B,V,M1,M2,M3,fix}/`. Not verified live (no pointer headless): hover bulge feel,
  slide/collapse animations, drawer open, shift-drag on a real mouse; gpui tests cover clicks and state only.
- **Lead calls (check):** daemon button kept, no house button; `[`/`]` stay workspace switch; multi-chat not ported
  (to be designed first); Add drawer shows disabled rows; New button exempt from accent-once; shift+click on a button
  inside a window pans instead of clicking; collapse chevron hidden below 960 px.
- **Skipped:** Settings (post-v0), Waiting-on-you content (being redesigned, see `run5/LEFT-OFF.md`), file-popup
  outline (app has no floating file popup), multiple chats / "selected chat is main". Not ported (motion polish):
  logo press scale/turn, bulge glide between rows, Suggested fold height tween, search focus ring, label fade
  during the sidebar slide, drawer reveal animation, top-bar controls tween.
- **Blocked on protocol:** chat titles + descriptions; stars, collections, Archive/Trash; agent field (Codex mark
  shows only in fixtures). Plan: `docs/archive/plans/backend-run5-ports.md` (the ticking pill turned out UI-only).

# Run 6: app port, preview designs, experiments, backend v0.1 (2026-11-30, `main` + branch `v0.1`)
Owner's plan (via side, approved 00:50): port Dsov v6, Before/After, 7 preview designs, 8 experiments ($25 cap),
backend on a new branch `v0.1` (nothing merges until owner review). Rules: `target/run-notes/run6/RULES.md`; walk-through:
`target/run-notes/run6/TOUR.md`; log: `docs/notes/live-progress.md`. Sonnet builders in worktrees, 9 Fable reviews
(`run6/review-1..7*.md`, `run6/exp-interpretation.md`). One usage-limit pause, resumed after reset.

- **Step 1, app port (main 05380bf..1748f7b):** rename branch and Viewer windows by double-clicking the title (titles in
  `UiState`, UI-only). Review 1: keys typed in the field reached the canvas keymap (with a pending request "y" approved
  it) and IME over select-all panicked: fixed with 9 more; 1 cosmetic low left. 422 tests.
- **Step 2:** Dsov v7 Before/After (Before = Dsov v6).
- **Step 3, preview designs (Dsov v8..v15, fake data, not ported):** Branching, Multiple chats, btw history, hover
  radials, Artifacts space, subagent directory, Read mode on live state. Each: demo button + "Decisions to review".
  Review 2: 2 high, 7 medium fixed (v15); lows 13, 16, 17, 19 left.
- **Step 4, experiments (b5b74d3; real cost ≈ $2.9, weekly usage 2% → 11%, stopped under the 12% line):** official
  inputs only (no session-file writer); base session + forks for shared prefixes; cache marker layout; reflink
  `target/`; resume works from another folder; rewind covers Write; PreCompact fires on auto. Results in
  `docs/archive/plans/transcript-rewrite-experiment.md` and `docs/POST-V0.md`. Skipped: sonnet E-B, owner-run real-prefix probe.
- **Step 5, backend on `v0.1` (50 commits on main, tip 0fe105b, rebased on main; NOT merged):**
  retry/edit as sibling turns, daemon timing, typed ends, per-turn cost fix (ADR 0005); context breakdown, ask/plan
  mode, model+effort per turn (ADR 0006); attachments, btw as daemon asides (ADR 0007); concurrent turns per chat,
  `chat.update` / `project.update`, chat titles/descriptions/stars/collections/archive/trash, ticking pills (ADR 0008);
  persistent stream-json sessions (ADR 0009). Migrations 0002-0008. Reviews 3-7 fixed except lows noted in each file.
- **Real CLI facts recorded** (`target/run-notes/run6/recordings/`): bad model = `result` `is_error` +
  `api_error_status` 404; missing session / missing uuid = `error_during_execution` + `errors[]` text (both now trigger a
  replay fallback); `get_context_usage` answers after `result`; image blocks on stdin work; no task-list tool in `-p`;
  btw with the chat's own tool list keeps the cache and `--permission-prompts none` denies Write/Bash; a parked process
  starts an unsolicited paid turn when a background shell finishes (now killed); `task_started` / `task_notification`
  exist (P2 mapping not built).
- **Verified:** `v0.1`: 554 tests, clippy, fmt; `scripts/smoke-real.sh` passed twice (haiku). main: 422 tests.
- **Owner decisions before merging v0.1** (details `run6/review-7-branch.md`, `docs/HUMAN.md`): btw relies on the CLI's
  own deny (not our bridge); plan mode's unasked plan-file write; ADR 0005-0009; live process defaults (3, 10 min) and
  background shells dying with them; 3 s settle wait; two chats sharing one working tree; agent-written titles; trash
  not stopping turns; `cost_usd` meaning; one-way migrations (back up `~/.local/share/clerse/clerse.db`).
- **Open:** item 6 of review 7 (unknown `ItemState` erased on save); P2 task-event mapping; real per-turn overhead
  measurement for P1; editable description is one line; Organize/Collections views not on live data; UI of v0.1 not
  checked by eye beyond the smoke shots. Two `clerse-daemon` processes from before this run (pids 1070404, 1073220,
  started ~1 day earlier) were left running.

## Run 7, phase 2 backend on `v0.1` + review fixes (2026-11-30)
- **What changed (P2):** `--tools` allowlist with the Task tools (ADR 0010); per-branch plans (`plan.get`,
  `plan_updated`) incl. btw ticks; btw -> branch resuming the btw's own session (`aside.branch`, ADR 0007 amendment);
  soft delete + restore for btws and branches; off-canvas chats; Views in the DB (ADR 0011) and linked Views in the
  context; `inbox.list`; `canvas.get/set`; ctrl-o yazi picker; streaming text kept in memory. Migrations 0008-0015.
  Details per item: `docs/HUMAN.md` "Run 7 P2a-d".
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

# Run 7: v0.1.0 on branch `v0.1` (2026-11-30 to 2026-12-01, owner away)
Spec: `docs/V010-SPEC.md`. Rules: `target/run-notes/run7/RULES.md`; phase notes `run7/PHASE-0..4.md`; log
`docs/notes/live-progress.md`. Owner review list: `target/run-notes/run7/TOUR.md` (20 items) and the visual
version `run7/tour/TOUR.html`. 151 commits on `v0.1` since the spec commit; not merged, not tagged.

- **P0 setup:** v0.1.0 spec on main (b8b6d98); `v0.1` rebased on main (clean); live DB backed up
  (`~/.local/share/clerse/backup-run7-20261130-2043`, integrity ok); ADR 0010 (`--tools` allowlist + Task tools) and
  ADR 0011 (Views in SQLite).
- **P1 preview:** `run7/preview/` mirrors v0.1.0 (terminal View and Files / Columns removed, v0 switch, workspace =
  own canvas, Views merge + link chain, read mode per spec §8, Hub fixes). Published as a new artifact (SAA5F6tS v2).
  Fable review-p1: 20 findings, all high / med fixed.
- **P2 backend:** see the "Run 7, phase 2" record above (task-tool plans, btw -> branch resume, soft delete,
  off-canvas chats, Views in DB, linked View context, inbox, canvas layout, picker, streaming writes; migrations
  0008-0016).
- **P3 UI port** (`run7/port-map.md`): G0 plumbing (undo stacks, key remap `b` / `u` / `ctrl-r` / `a` / `[` `]`, plan
  card from `plan.get`); G1 canvas rows per chat, per-workspace canvas, close / reopen + undo, crumb switcher, history
  per chat; G5 Hub (no Files / Columns, `dd` Trash + undo, picker, inbox with decided + 5 s hold, search); G3 btw panel
  / history keys + radials; G2 Views from the daemon, look, Tile, link chain, Views panel; G4 read mode. OOM root cause
  found (`shapes::dashes` zero float step) and every cargo run put under a 4 GB cap. Fable review-p3: 3 high, 12 med,
  45 low; highs + 10 meds fixed.
- **P4 tests + cleanup:** flaky wall-clock tests pinned to a test clock; `scripts/e2e-fake.sh` extended with the v0.1
  flows; dead code removed (old card grid, old Reader bodies, icons, tokens). Fable whole-branch review-p4: 2 high,
  9 med, 25 low; 18 fix commits 2ec511b..238d0f5 (permission keys only answer a drawn card; `turn.send` selects only
  in the sender's chat; btw -> branch drawn as a branch; tick to the branch tip; >256 KiB View tabs truncated; camera
  reveals a new branch / View with its parent; `tests/` build trap removed). 14 lows left with reasons.
- **P5 wrap:** `run7/TOUR.md` + `run7/tour/TOUR.html` (fresh e2e shots in `run7/p5-e2e/`), this record,
  `docs/POST-V0.md` side notes (041b551).
- **How verified:** `cargo test --workspace`, clippy `-D warnings`, `cargo fmt --check`, all under the 4 GB cap, green
  at the end of P4 and again in P5; `scripts/e2e-fake.sh` all checks passed (P4 twice, P5 once); lead's
  `scripts/smoke-real.sh` passed (P4); migrations dry-run on schema-1 and schema-7 copies (review-p4). Real quota for
  the whole run ~$0.2 of the $10 cap (fixtures, P2 smoke, P4 smoke; never in tests).
- **Not verified:** a real pointer (radials, tab drag, read-mode drag, chain hover); yazi / portal picker (no desktop
  session); migrations on the owner's real DB; release build.
- **Open questions (owner):** the "Decisions for you" list in `run7/TOUR.md` (D1-D13: task list per chat, btw Task
  tools unseen, purge age, `assistant_delta` rows, canvas.set event, View deviations, `ctrl-n` / `ctrl-o`, trashing a
  running chat, opening trashed items, Note row + Organize, inbox hold, CLAUDE.md fixture version 2.1.332 vs 2.1.333,
  merge + tag); the run-6 sign-offs still open (same file); `docs/HUMAN.md` run-7 items.

## Run 7, after the wrap: tested tour, fixes, preview polish, refactor (2026-12-02, owner mostly away)
- **Tour reworked:** three agents drove all 17 v0.1.0 features with the mouse in a private headless sway (virtual
  pointer, fake claude, private socket and data dir; reports `run7/verify/{A,B,C}.md`): 15 passed, 2 failed. Tour v3
  (artifact YSF4zXRS) = owner calls only: 14 behaviour + 7 look questions with recommendations. Keyboard review moved
  post-v0 (`docs/POST-V0.md`). Owner said "make decisions": all recommendations adopted (`run7/DECISIONS-v3.md`).
- **Bug fixes (17 commits, 6f0b0c6..b80bca5):** Hub New / Workspaces + open the picker; first workspace by mouse;
  chat counts exclude branches; one-click workspace switch; palette over the canvas; crumb owns its clicks; new
  permission cards scroll into view; turn status only in its own window; status cleared on workspace switch; window
  controls act on the first click; smaller copy / clipping fixes. "Old chat not resumed after migration" was a
  truncated log, not a bug (`run7/verify/resume.md`).
- **Decision fixes (9 commits, 93bbd5e..644b4ce):** trashing a running chat cancels its turn first; rings show while
  a request waits (y/a/n guard unchanged); opening a trashed chat or workspace restores it; a new branch is placed
  clear of its parent; plan card ring; btw history on the left; minimised View shrinks to its tab; "View" wording;
  Hub inbox Allow / Always / Deny clickable through the same `decide()` + hold + undo path as the keys.
- **Refactor (23 commits, e3fe4f9..bdae712):** behaviour-preserving split of clerse-ui and clerse-theme into feature
  modules (largest product file 792 lines, was 6407); 3 identical helpers deduped, dead camera / zoom fields removed.
  Daemon untouched; the claude driver split is planned for owner review. Summary: `run7/refactor/SUMMARY.md`
  (artifact GZV3JLj8).
- **Preview:** Dsov v20 (post-v0 Antigravity subagent, Before | v0 | After switch) and v21 (polish: branches never
  overlap, consistent branch names and crumb, the look calls above; `agy-preview/polish/NOTES.md`).
- **How verified:** fmt, clippy `-D warnings`, `cargo test --workspace` (696 passed, 2 ignored) under the 4 GB cap
  after each merge and after every refactor commit; `scripts/e2e-fake.sh` passed after the decision fixes and after
  the refactor. `views::stats::tests::spread_and_cpu_clock` is a pre-existing CPU-clock flake under load (passes
  alone). New UI fixes were checked by unit / gpui tests; only the decision fixes were also looked at on screen.
- **Open questions (owner):** review the permission-adjacent changes (Hub inbox clicks, rings in request mode); the
  daemon split plan and test-only code (SUMMARY.md); the three Antigravity preview questions (Hub row, radial start,
  result card straight into the chat); rail shows the "clerse" wordmark, not the workspace name (gpui cannot rotate
  text); then merge `v0.1` into main and tag v0.1.0. Not merged, not pushed, not tagged.

## Cleanup run before the port (2026-12-07/08)

Plan: `docs/plans/cleanup-run.md`, run hands-off; one commit per step, Fable review per batch. Not pushed.

- **What changed (9 commits, 58daee8..this one):**
  - Artifact source moved out of the git-ignored `target/run-notes/presentation/deck` into tracked `artifact/`
    (58daee8); the side-chat log to `docs/notes/live-progress.md` (961c988). `target/run-notes/` (251 MB) was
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
- **Open questions (owner):** `docs/POST-V0.md` (another session's uncommitted edits, untouched) has 8 stale
  paths; README clips show the old rail and should be re-recorded; HUMAN.md "drop permission-mode bypass" vs the
  Bypass-wanted decision; ADR 0001–0004 review status; delete the 4 tagged worktree branches or keep them.
