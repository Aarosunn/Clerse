# v0 progress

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
**P2** map `system:task_started` / `task_notification` → "tool running Ns" on cards.
**P3** UI: split `main.rs` into sidebar/canvas/modal/status, then restyle (owner will send design context).
**Option** Clerse-only Claude profile: daemon passes env through, so `CLAUDE_CONFIG_DIR=~/.claude-clerse`
works today; maybe add setting `global/claude_config_dir`.

ALL DONE (v0)

---

# UI rebuild from the design handoff (branch `ui/handoff-impl`)

Plan: `docs/PLAN.md`. Ratings: 5 = ship as the spec, 4 = one or two real flaws, 3 = visibly flawed, 2 = generic or broken.

## P0. Recon, harness, plan
- 2026-11-27 — **Harness: done.** `scripts/shot.sh <fixture> <out.png>` → 1600×1000 PNG from a private headless
  sway + grim (Xvfb is not installed and needs root). Keys can be typed with `SHOT_KEYS` (wtype).
- 2026-11-27 — **`--fixture`: done.** `clerse --fixture canvas-1` loads the workbench sample data into the pure
  `Scene` model and shows a placeholder view (real views land in P2). 6 scene tests.
- 2026-11-27 — **Tapes + replay: done.** `crates/clerse-tape` (record proxy, player, driver); 4 tapes in
  `fixtures/tapes/` recorded from the real daemon driven by `clerse-fake-claude`. `clerse --replay <tape>` ran a
  full recorded turn through the old UI headlessly. Open: fake fixtures are short (2 deltas per turn); a richer
  real-claude tape is recorded at P3.
- 2026-11-27 — **Canvas spike: done.** Thin viewport on upstream gpui 0.2.2; bezel-canvas, gpui-flow and
  gpui-node-graph each fail a pass criterion. Evidence: `docs/spikes/canvas-spike.md`.
- 2026-11-27 — **Plan review: done.** Fresh Fable reviewer: approve with changes, 12 findings, all folded into
  `docs/PLAN.md` (fork-head rule for thread windows, request keys scoped to a visible card, allow-always label,
  input ownership, line fallbacks, streaming-cost milestone, full key-conflict table, measured gate checks).
- **P0 gate: passed.**

## P1. Theme and components
- 2026-11-27 — **P1.1 tokens + fonts: done.** `crates/clerse-theme`: every handoff token by name, metrics, type
  scale measured from the mockups (crumb 16, title 15, body 14, label 13, meta 12, mono 12, menu title 24),
  Geist + Geist Mono v1.9.2 embedded with OFL text. Two tokens sampled beyond the table (window hairline,
  diff added row). Headless specimen confirms both families render.
- 2026-11-27 — **P1.2 shape painters: done.** Folder tab (curved slant; 42 / 31 / 58 px heights), clay frame with
  notched popouts and fillets, boxy rounded lines, dot grid, scroll fade (gpui `linear_gradient` works).
  Geometry is pure, 9 tests. Edges within 1–2 px of the mockups at 2×. Open: the mockup's attachment line
  fades in at its start; ours is flat.
- `scripts/measure.sh` added for the measured gate checks (pixel colour, colour regions, run length).
  Calibrated on canvas-1: rail 72 px, one `#8A4A3B` region.
- 2026-11-27 — **P1.3 components + gallery: done.** `--fixture gallery` (canvas family) and `--fixture gallery-menu`
  (menu family). Three review rounds by fresh Fable reviewers: 3/5 → 3/5 (canvas 4) → **4/5 both pages**.
  Measured checks pass (one `#8A4A3B` region per page, frame and rail sizes). Lead fixed three colour items from
  the gate review (cursor-row dot on accent, Deny label, send arrow).
  Screenshots: `scratchpad/p1r3/gallery@2x.png`, `gallery-menu@2x.png` vs `design/canvas/canvas-1-workbench.png`,
  `design/menu/menu-1-home.png`, `menu-4-organize.png`, `design/misc/misc-6/7`.
  Open (blocks a 5): selection bar "Select all" overflows on narrow bars; selection-bar API takes no handlers;
  margin attachment icons ~2 px small; tool-line stat not right-aligned; long two-line table cells clip without an
  ellipsis (gpui gives the text no definite width there); dead `PermOption.muted` field.
- **P1 gate: passed (4/5).**

## P2. Canvas workbench
- 2026-11-27 — **P2.5a scene data for canvases 2–5: done** (Sonnet). Scene gained stacks, dimmed windows + focus,
  lane label detail, summary cards. Lead removed invented filler text from the hidden back windows of a stack.
- 2026-11-27 — **P2.3a routing: done** (Opus). `route.rs`, pure; lanes in the gutters between window columns;
  property test over 500 generated layouts (no overlap, no crossing, no line through a window). Lane spacing set
  to the measured 7 (closed gutter) / 14 (open gutter). Open: canvas-1's attachment line lands outermost, the
  mockup has it between the two branch lines.
- 2026-11-27 — **P2.1 / P2.2 / P2.4 canvas view: built** (Opus; interrupted once by a usage limit, resumed).
  Thin viewport (rem-size zoom, pan, LOD < 60%, culling), one entity per window, real composer input, anchor
  probes feeding the router, `o` toggles attachment windows, j/k move the message cursor. 119 tests incl. three
  gpui tests (full composer only on the selected window; typing does not trigger canvas keys; wheel scrolls the
  window, not the canvas). Measured checks pass on all five canvases (one accent region; rail 72; frame colour).
  `scripts/shot.sh` now sends a warm-up key (the first wtype key was being dropped).
- 2026-11-27 — **Review round 1** (five fresh Fable reviewers): canvas-1 4/5, canvases 2–5 3/5. One consolidated
  fix pass (Opus): message column follows window width, per-window content scale, focus bar, lane rule from the
  mockups (14 px band), per-window drafts, pure `select.rs`, cached routing, two panics removed. 124 tests.
- 2026-11-27 — **Review round 2 (final, cap = 2 rounds):**

  | Screen | Rating | Screenshot | Target |
  |---|---|---|---|
  | canvas-1 workbench | 4/5 | `scratchpad/p2f/canvas-1@2x.png` | `design/canvas/canvas-1-workbench.png` |
  | canvas-2 folder canvas | 4/5 | `scratchpad/p2f/canvas-2@2x.png` | `design/canvas/canvas-2-folder-canvas.png` |
  | canvas-3 sections board | 4/5 | `scratchpad/p2f/canvas-3@2x.png` | `design/canvas/canvas-3-sections-board.png` |
  | canvas-4 lanes | 4/5 | `scratchpad/p2f/canvas-4@2x.png` | `design/canvas/canvas-4-lanes.png` |
  | canvas-5 focus stage | **3/5** | `scratchpad/p2f/canvas-5@2x.png` | `design/canvas/canvas-5-focus-stage.png` |

  Measured checks pass on all five (one `#8A4A3B` region, rail 72 px, frame colour). No avoid-list items anywhere;
  the two line types read apart; only the selected window has the full composer; text matches the mockups.
  **What blocks canvas-5 at 4:** the three-icon margin stack stretches its message row (42 px dead gap), body top
  padding 11 px short, focus section darker than the dimmed sections, dimmed windows too contrasty.
  **What blocks a 5 elsewhere:** the same row stretch (permission card 4–6 px above the composer tab), attachment
  lines starting at the icon instead of the window edge, a few text tiers and glyphs, zoom cluster offset.
  Code review (canvas-1 reviewer): six items to fix before wiring to the live daemon (IME preedit panic, drafts
  not surviving scene changes, composer state moved as a template, per-delta deep clone, follow-tail, no
  virtualisation). All carried into P3.2 as `scratchpad/cards/p2-carry.md`; no third review round (owner's cap).
- **P2 gate: passed with one exception** (canvas-5 at 3/5 after two rounds, logged above per the 2-round rule).

## P3. Wire to the real backend
- 2026-11-27 — **P3.1 derive: done** (Opus). `derive.rs` + `layout.rs`: Model → Scene. 17 derive + 3 layout tests,
  incl. fork-at-a-leaf-then-Continue. `WinId` is `u64`. Decisions: windows in thread tree order; an empty project gets
  one "New thread" window; Read attachments use a Terminal body; a parked selected thread leaves no selected window.
- 2026-11-27 — **P3.2 wiring: done** (Opus; cut off twice by usage limits, resumed). Live `Workbench` drives the
  daemon through the Model: reconnect loop, per-window drafts and composer state, request keys y/a/n/d on the
  visible card with a ticking countdown, cross-project requests only raise the badge, fork heads persisted via
  `settings.set`, add-project field (ctrl-n), `?` help sheet, rail shows "offline". The v0 view is deleted;
  `no_colour_literals` now scans all of `src/`. Six pre-wiring code findings from the P2 review fixed (IME panic,
  drafts across scene changes, composer state per window, no per-delta deep clone, follow-tail, far messages drawn
  as spacers). 159 tests. **Lead caught a false "verified" report:** the first e2e screenshots showed no card and
  the keys typed as text; cause was the key-sending tool dropping the first key, plus a real bug losing a draft
  typed during a re-derive. `scripts/e2e-fake.sh` now checks every step over the socket and exits non-zero.
  Tests changed with the behaviour, not weakened: prompt text now lives in the text input; a request for another
  project no longer takes the keys (PLAN §2).
- 2026-11-27 — **P3.4 §6.1 checklist: done** (lead).
  - Fake claude, repeatable: `scripts/e2e-fake.sh` → "all checks passed" (project added; prompt stored with a reply;
    one pending request; after `y` none pending and claude received an allow; fork's parent is the assistant reply;
    same node count and fork head after a daemon restart).
  - **Real claude** (haiku, 3 turns, private socket; `scripts/smoke-real.sh`): Write request → card → `y` → file
    written; `f` fork → "forked ok" streamed in a second window joined by a branch line; `k`/`j`, Enter, Bash
    request → `n` → Claude: "The `ls -la` call was denied by the user … Stopping here as asked." (turn ended `done`);
    daemon killed → rail "offline" → restarted → 6 nodes back. Cost $0.023. Evidence: `docs/runs/p3.4/`
    (`smoke-1-card.png` … `smoke-7-recovered.png`, `nodes.ndjson`).
  - **Finding (safety, fixed): the permission bridge was bypassed on the real CLI.** The first smoke run wrote the
    file with no card: the owner's global `permissions.defaultMode` is `"auto"` and the spawned claude inherited it.
    Fix: the daemon passes `--permission-mode manual` (PLAN §8 B1, for the owner's review). Two extra single-turn
    real runs were spent finding this (5 real turns in total, not the planned 3).
  - §6.1: items 1–6 and 8 shown by the two runs; item 7's layout is replaced by the handoff (PLAN §4 table).
  - Open (seen in the run): a forked window is laid out too short once it holds the full composer, so its messages
    are hidden (`layout.rs`); the streaming window can be laid out below the viewport with nothing scrolling to it.
- 2026-11-27 — **P3.3 streaming cost: passed, thin margin** (Opus). `fixtures/tapes/long-stream.ndjson` (10 threads,
  400 deltas) replayed at 4× with the streaming window on screen, release build, headless compositor, 3 runs:
  one derive per frame during the stream (78/78, 79/79, 83/83; up to 18 events folded into one frame);
  render 0.32 ms median / 0.53 p95; derive 0.20 / 0.30 ms; **CPU per frame 14.2 / 13.6 / 12.7 ms** (bar: 16).
  Debug build is not representative (26 frames). Raw JSON + mid-stream shot: `docs/runs/p3.3/`.
  What got it under: perf showed 56% of main-thread time in gpui's draw-order tree, one entry per canvas dot;
  the dot grid was painted twice (now once) and dots under opaque windows are skipped (17–19 → 12.7–14.2 ms).
  New: `--replay <tape> --speed f`, `CLERSE_FRAME_STATS=<file>` (off unless set), a gpui test that 50 deltas between
  two frames cost one derive.
- **P3 gate: passed** (checklist transcript above). Open from the live screenshots, queued as a fix pass before P4's
  view work: canvas content draws over the crumb/frame when panned; a forked window is too short for its messages;
  many branches from one column collapse into one visual lane; long crumb titles overflow the popout; the minimap
  covers a window's composer at the bottom right.


## P4 / P5 (in progress — paused by a usage limit, 2026-11-27 late)
- **P4 Reader, fixtures: built and through one review round.** `reader.rs` (types + `place()` with a 500-case property
  test), `reader_fixtures.rs`, `views/reader.rs`. Round 1: reading-1 3/5, reading-2 3/5 (glyphs, tab collisions,
  5–11 px spacings). Fix pass done (all nine must-fix items; 196 tests). **Final reviews were running when the limit
  hit** (shots: `scratchpad/p4f/`). Not started: Reader step 2 (live data from the Model + the `r` / `c` switch).
- **P5 menu + overlays, fixtures: built, round-1 reviews partly in.** `menu.rs`, `menu_fixtures.rs`, `views/menu/`
  (root + shell, home, table, organize, inbox, columns, files, palette, settings). All seven render; accent check 1 on
  menu-1..4 and misc-6, 2 on misc-5 and 0 on misc-7 (same as the mockups themselves). Round 1 so far: menu-1 3/5,
  menu-2 3/5, menu-4 3/5, misc-6 3/5; menu-3, misc-5, misc-7 reviews were still running. Punch lists saved in
  `scratchpad/cards/p5-punch/` (shared causes: wrong folder glyph everywhere, text one tier too bright in the shell,
  2–6 px drift, numbers not in Geist Mono in the inbox; menu-2's card padding applied to the whole card).
  Not started: the P5 fix pass, final reviews, and live wiring (menu from `project.list`/`node.list`, palette with
  real commands, inbox answering real requests incl. deny-with-message, settings editing the two live keys).
- **Live-mode fix pass (Opus) was mid-flight** (canvas content over the crumb, short forked windows, lanes for many
  branches, crumb overflow, minimap over a composer, auto-pan to the selected window). Its edits are in the working
  tree, uncommitted beyond checkpoint 4b6c424; one of its tests was failing mid-edit.
- **To resume:** resume the live-fix agent; collect the remaining reviews (or re-run them: shots in `scratchpad/p4f/`
  and `scratchpad/p5r1/`); one P5 fix pass (shell/table owner first), final reviews, then live wiring for Reader and
  menu, then the final report. The scratchpad may not survive a reboot: punch lists for menu-1/2/4 and misc-6 would
  need re-reviewing if it is cleared.

## P4 / P5 (resumed after the limit, 2026-11-27 night)
- **P4 Reader, fixtures: gate passed.** Round-2 final reviews: reading-1 **4/5**, reading-2 **4/5** (accent 1 region
  each, matching the mockups; side items within 1 px of the mockup's y). Blocks a 5: reading-1 — right-column bottom
  fade hides the last diff row, Files tab glyph should be list-tree, btw reply spacing ~6 px tight, chat/pdf glyphs
  oversized; reading-2 — no drop shadow under side cards, back folder tabs lack their 1 px bottom edge, 4–11 px
  vertical drift in both side columns.
- **P5 round 1 complete:** all seven screens 3/5 (menu-3, misc-5 and misc-7 came in after the limit). Shared causes:
  backdrop scrims ~half the mockup's strength (misc-5, misc-7), wrong folder/trash glyphs, shell text one tier bright.
  Lead decision: misc-5 keeps the real canvas-1 fixture as its backdrop (the mockup's is a simplified canvas-1).
- Theme icons added for the P5 fix pass: folder-closed, trash, info, app-window (Lucide, stroke 2.5).
- **Live canvas fixes reviewed:** Fable code review 3/5 (stream stole selection during a request card; auto-pan undid
  manual pans while a window grew; new-thread centring kept the old zoom). Fixed in 12b482a with tests; camera maths
  moved to pure `views/camera.rs`. Still open: the minimap popout can cover a window's reply box at the bottom right.
- **P5 menu + overlays, fixtures: gate passed (final review round 2).**

  | Screen | Target | Round 1 | Final | Notes |
  |---|---|---|---|---|
  | menu-1 home | design/menu/menu-1-home.png | 3 | **4** | to 5: cursor-row secondary text tier, card time/outline tones, 2–3 px drift in table rule and side card |
  | menu-2 columns | design/menu/menu-2-columns.png | 3 | **3 → fixed** | the one must-fix (header shrank to content after the full-bleed change) fixed by the lead after review and checked by screenshot, not re-reviewed |
  | menu-3 files | design/menu/menu-3-files.png | 3 | **4** | fixture indents corrected after review; to 5: note wrap, chip icon tone, row 3 pitch |
  | menu-4 organize | design/menu/menu-4-organize.png | 3 | **4** | to 5: header/group-band rhythm, missing divider under marked rows |
  | misc-5 palette | design/misc/misc-5-command-palette.png | 3 | **4** | to 5: query text/caret size, icon sizes, scope chip offset |
  | misc-6 inbox | design/misc/misc-6-permission-inbox.png | 3 | **4** | keycaps now y / a / n / N from the data; to 5: 1–3 px nudges |
  | misc-7 settings | design/misc/misc-7-settings-sheet.png | 3 | **4** | scrim raised to ~68% after review; to 5: 2–3 px list drift, outer border under the accent card |

  Shots: `scratchpad/p5r2/`. Shared leftovers: the ↵ keycap glyph is taller than the mockup's; Geist renders ~2% narrow.
- Started: live wiring — R (view switch `tab` / `r` / `c`, Reader from live data), M (pure menu builders from
  `project.list` / `node.list` / requests, menu key reducer), then M integrates into R's seam.
- **Paused again (usage limit), tree clean.** The two live-wiring agents were stopped before editing anything.
  To resume: re-dispatch `scratchpad/cards/live-R.md` and `live-M.md` (Opus, in parallel), M integrates into R's
  `View::Menu` seam, one Fable review each, commit, then the final report.
- **Added to the run by the owner (2026-11-28): one cleanup commit after the final report.** Delete `spikes/canvas/`,
  `docs/spikes/*.png`, `docs/runs/` (numbers stay in this file); condense this file to one entry per phase plus the
  ratings table; fold PLAN §2 / §5 / §7 / §8 into SPEC and ADRs and drop the rest of PLAN. Then `cargo clean` and
  delete the scratchpad (not part of the commit).
