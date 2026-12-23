# v0.2.0 run: state
status: DONE
ended: 2026-12-23 (finish line 17:00, aim 16:00; owner, 23 Dec 11:50 and 13:47)
plan: docs/plans/v020-run.md (rules: docs/plans/autonomous-runs.md). Tag before the run: `pre-v020-run`.
Orchestrator session: ebcf39de-dfff-4250-915f-595a58066d23. Lanes: `.runs/wt-L1`..`wt-L7`, target `.runs/target-L<n>`.
Briefs: `.runs/briefs/V-<row>.md` (common part `.runs/briefs/V-COMMON.md`). Gate: `.runs/run3/gate L<n> "<msg>"`.

## Now
The run is over. Code frozen at `b1fc837a` (23 Dec 13:55); after it only documents and one line of `dev/packaging/PKGBUILD`.
All five checks on it: 3,675 of 3,675 tests. Measured against v0.1.0 at 14:05 (`README.md`), package built and its programs
tested (rough handling 91 of 91, real Codex). What is left: `docs/status/v030-list.md`. The owner installs, tries it on a real
display and pushes `main` and the tag `v0.2.0`.

Before:
Phase 2, features and drivers. Phase 1 closed on `9c5680b3` at 03:35: 2065 tests, doc tests, clippy, clippy with replay, fmt all green; only the complete `e2e.sh` run is still open (row E2E).

## Rows
Status: todo, build (lane), review, merged (commit), blocked. A row is merged only with its proof (a named test or a shot).

| Row | Status | Lane / runs on | Notes |
|---|---|---|---|
| F1 protocol and schema | merged 02:53 | L1, session xhigh | RF1's 8 findings fixed. Open: `cost.rs` `by_chat` counts a first-message branch as its own chat; the 9 tapes are not re-recorded (`.runs/tmp/F1/tapes.py`, never run). Dev databases older than `e4788b4e` must be deleted |
| F2 driver trait | steps 2 to 4 merged 02:58; steps 5 to 9 merged 03:19; steps 10 to 12 merged 03:25: row done, xhigh review by claude2 after 06:12 | L16, session xhigh, folder target-L2 until 06:00, then target-L1 | review on claude2; also decides the limit of 8 turns at once. Turn code is now `execution/turn.rs` and `start.rs`, allow/deny lines `drivers/claude/lines.rs` |
| F3 section layout, pure | merged, reviewed | L3, claude2; review here | 11 findings (`.runs/briefs/RF3.findings.md`): 2, 4, 5, 8, 11 go into P1, the rest into P3a. 123,000 random layouts agree with the page but for finding 5. ADR 0028. `e2e.sh` needs its pointer spots after the `view` shot measured again (**before phase 1 ends**) |
| P1 + P2 drags, box, stacking; P5a tab row | merged 02:32 | L7 (contained L4) | RP1's 6 findings in work in L4. For V: dragging a tab, zoom while dragging, lost pointer and focus, loose card back in. P3b (tab ordering) and P5b are free to start: `on_hold_tab` gives the tab's box; the row does not report all boxes yet |
| P3a Views windows, symbols, tabs, light | merged | L7, session | no dragging |
| E2E finds windows by name, not pixels | build | L3, session (taken over 00:53) | app writes `CLERSE_UI_MAP` for tests; part 1 (map, helpers) merges alone. 03:40: complete e2e on `9c5680b3` 6 of 7 parts green in 1:03; `attempts` red for a real bug (hidden reply's line 0 px wide in full screen), fix in gate L5; rows and break passes running |
| D3a ACP below the trait | paused to 01:12 | L2, claude2 | shares `drivers/rpc` with Codex |
| RD1a review of the Codex lower half | done | claude2, xhigh | 11 findings: `.runs/briefs/RD1a.findings.md` |
| D1b fixes of those findings | merged | L8, session | all 11 were real. The "not proven" list in `drivers/codex/mod.rs` needs one real Codex run with D1/D2; the second security review (H) reads `connection.rs` `answer`, `deliver`, `end_commands` and `wire.rs` `can_allow` |
| P7a picker, thumbnails, right radial | merged | L7, session | the app never had the cut-off picker. Merging the two galleries into one (1,860 lines to move) goes to C; thumbnails in sent messages to P7b |
| F1a F1's six finished commits, early | merged 01:32 | L6, session | merged up to fc4f5b84 so that P4 and P10 can start; F1 goes on in L1 and must not merge main before that Holds RF1 finding 1 until F1 lands. |
| Briefs P4, P5, P6, P7b, P10, P11b; design of F2 (read and approved) | done | session, no compiling | `.runs/briefs/V-<row>.md`, `F2.design.md` |
| RD1b, RP3, RP78 reviews | done | claude2 | `.runs/briefs/<name>.findings.md`. RD1b (9, none lets anything approve itself) goes into DA |
| RF1 (xhigh), RF5 (xhigh), RP1 reviews; CLEAN list | done | claude2 | started 01:22 CLEAN list: `.runs/briefs/CLEAN.findings.md`, for phase C. |
| PROBE five real Haiku questions | done | session, $0.07 | `.runs/tmp/PROBE/FINDINGS.md`; added to the briefs of P4, P6, P11c. Fork during a turn works; the self-started turn can be stopped for almost nothing |
| FX fixes from RP3 and RP78, with P1's fixes from RP1 | merged 03:13 with F5 | L13, session | interface lanes go through the gate one at a time from here on |
| D1 Codex above the trait (parts A-G of `V-D1.md`) | A, B, C merged 02:18; E-G build since 03:36 | L7 (`v020-L7b`), session | nothing ran against a real Codex yet. For E: `app.codex.get(&Launch::new(bin, neutral_folder), limits)`, only sessions keep the `Arc`; `accounts::cli` still refuses Codex; fill the account's `models`; `TurnStart.access` stays `None`. Review hotspots: `Access::differs`, `Rights` (wire.rs), `happened`, `forget_thread`, `unfollowed`, `leave` (connection.rs), `shared.rs` `get` holds its lock while a process starts. To prove by a real run: the folder stays unmarked, edits work after widening, a subagent's turn can be interrupted |
| D2 Codex permissions, questions, limits (A-F of `V-D2.md`) | todo | B, F before F2; A after D1-C; rest after F2 | about 13 short real Codex turns for D1 + D2, through `.runs/bin/real-codex` (40 turns at most) |
| P3b tab order, symbols, other section (5 commits of `V-P3b.md`) | todo | needs P1 merged, P5a | a View keeps its owner and is sent with the chat it stands in |
| P9 /clear keeps places (4 commits of `V-P9.md`) | todo | needs P1, P4 part 5 | |
| P11c idle budget, folder question (4 commits of `V-P11c.md`) | todo | needs F2, P11b | one real Haiku check |
| DA = D1 parts A, B, C; DB = D4-1, D5-1, D2-B, D2-F | DA, DB 1, 2 and D2-B merged (03:00); D2-F merged 03:18: row done | part F in L7 (`v020-L7b`, folder target-L7), session | D2 part C must show a long command whole in the chat's card and fill `files` and `details` (noted in `V-D2.md`) |
| D4 second Claude account (5 parts), D5 move a chat (3), D6 agents on any model (7) | D4-1, D5-1 merged 01:58; D2 parts B and F in work | L11, session | `V-D4.md`, `V-D5.md`, `V-D6.md`. ADR 0029 = D6. Tell F2 that `execution/history.rs` exists |
| BENCH scripts for the first benchmark | written, dry runs only | L8, `.runs/tmp/BENCH/README.md` | no real frame time yet. **22 Dec about 21:00: trial build, then `prepare.sh <main>`** (two full release builds, up to 90 min each; must end before 01:50). Night command in the README (sets the performance profile and puts the old one back). Two patches to look at: `tools-120hz.patch`, `wheel.patch` |
| FEEL tools and checklist for phase V | ready | `.runs/tmp/FEEL/` | `compare.py` (names a late, slow, linear or wrong move), `record-app.sh <action>` (81 of 160 actions have a line, 71 to write), `CHECKLIST.md` (156 behaviours in 5 packages split by file). Seen: the chat's tab is 28 px too wide. Needs from the UI map: `opacity`, unclipped `bounds`, `cam`. Timings only with a release build in the quiet window |
| P4a branches, daemon half | merged 02:18 | L9, folder target-L6 (link target-L9) | xhigh review on claude2 after 06:12; hotspots `end_with`, `begin_turn`, `restore_attempt` (turn.rs), `delete_branch`, `stop_turns`, `answer_or_spawn`. For P4b: the UI must use `Node::is_branch`, `is_chat`, `toward_chat`, else archiving a first-message branch answers `bad_request`. For F2: `claim_turn` gives a `TurnSlot` guard, end turns through `end_with`. Known: the cost report counts a first-message branch as its own chat |
| P4b branches, UI half (4-9) | commit 4 (`758e84c4`, one branch rule; P9 may start) on main 04:01; 5 and 6 (`ae526ddc`) on main; 7-9 (`aa2cee83`) in the gate as L1, L1, session | needs P4a, P1 | one real run needed: can the CLI fork a chat while it runs; from P1: dragging the counter on the chat's own line opens the first folded branch, ctrl-dragging your message makes a new branch (artifact; main does neither) |
| P5a tab row, tab state (commits 1-2 of `V-P5.md`) | build | L7, session | prompt ready |
| P5b agent windows (3-7) | todo | needs P1, P7a, F1 | the row stores Claude agents' conversations (`--forward-subagent-text`) |
| P6 shells | todo | daemon half needs F1, F2; UI half needs P5 | one real Haiku run first: interrupt of a self-started turn, a failing shell, a shell ending inside a turn |
| P10 usage per account, marks; E2E part 1 (UI map) | merged 02:46 | L12 | the usage page matches in layout. Cost page marks need three new protocol fields. Watch `a_long_canvas_list_scrolls_and_follows_the_cursor` (30 s). For V: the Hub's greys are still v0's (end of `.runs/tmp/FEEL/CHECKLIST.md`) |
| P7b accounts and efforts in the picker | todo | needs F1a, P7a | prompt ready; its commit 1 is shared with P10 |
| P11b newer data, backup, old daemon | writing | L14, claude2, resumes 06:12 | prompt ready; idle budget after F2, folder question after D1's shape is known |
| F4 one window engine | merged | L4, claude2 | 50 of 50 canvas fixtures pixel-identical. P5/P6: set `pane`, fill `Body::Thread`, one `ThreadWindow` per agent or shell; `reply_rows` builds an agent's answer |
| P8 names, full screen, small things | merged | L6, session (taken over 23:35) | all six parts done. Not checked: motion by eye, the waiting state against its recording, renaming a branch from its own tab in the live app |
| F5 render base and counters | merged 03:13 with FX and P1's review fixes | L5, session xhigh | part e (0.8-2.9 ms per frame) not reached: 31.8 to 13.2 ms (long-chat), 29.0 to 9.9 (tiles-20) on a loaded, capped machine. For S: the root view (rail, bars, minimap) renders every frame; `motion::pulse` dots render their chat. **Every lane that changes how often a scenario draws runs `perf-gate.sh --update` and says why.** 22 Dec evening: `.runs/tmp/F5/quiet-window.sh prepare` (full release build), measuring takes 9 min |
| F6 motion base | merged | L6, claude2 | not watched in motion yet: phase V. `app/` and `chat/window/` still use `motion/old.rs` |
| CAP recordings for the drivers | done | session, Sonnet | `.runs/tmp/CAP/FINDINGS.md` + recordings; F2, D1, D2, P6 read it, it wins over DRIVERS.md |
| RES speed research | done | session, Sonnet | `.runs/tmp/RES/speed.md`; input for F5 and phase 4. gpui 0.3.0 exists: backport pieces, no upgrade in this run |
| P11a fixes without protocol | merged | L2, session | find `claude` and six bugs done. The gpui panic fix has no test and was never reproduced. Logo not reproduced in headless; the owner checks it at the end |
| D1a Codex below the trait | merged | L7, session | branch squashed (`v020-L7b`): an early commit held private bits of the recordings. Not reviewed yet: `Shared::route`, `forget_thread` (who owns an ask), `supervise`, with D2 |
| REF artifact recordings | done | session, Sonnet | `.runs/tmp/REF/INDEX.md`; for P1-P9 and V |
| P1-P11 | todo | | split below |
| D1-D6 | todo | | split below |
| S, V, H, C, E | todo | | phases 3-6 |

## Testable parts per row
- **F1**: a) accounts table, `account.list`, `account_id` on turns, nodes, asides; b) tool `kind`, multi-file patch, `tool_output`;
  c) `thinking_delta` and stored thinking; d) optional cost and context categories; e) usage per account with named windows;
  f) two modes, old `ask`/`plan` read as Auto; g) driver on permission request and allow rule, stored deny reason;
  h) child chats (`parent_node_id`, `tool_call_id`) and agents table; i) shells: record, list, event, stop, tell;
  j) retry and edit replace, undo restores (ADR 0024); k) `version` call and stop request;
  l) fresh schema, versioned from v0.2.0.
- **F2**: a) trait, commands, events, capabilities; b) Claude behind it, fixtures unchanged; c) permission lines in the driver;
  d) pool counts connections; e) scrub list per driver.
- **F3**: a) column under the chat; b) own widths and fit; c) opening never widens a section with room; d) an edge or gutter moves
  only its neighbours; e) landing box = drop, same function; f) many Views windows and stacks in the tree; g) minimise and back;
  h) the canvas layout records (protocol) are F3's, so that they have one writer.
- **F4**: a) one window model for chat, branch, agent, shell; b) one item list and one body; c) per-kind differences are data.
- **F5**: a) pan and drag reuse a finished window's paint; b) counters for redraws, layouts, allocations; c) gate script + baseline.
- **F6**: a) every duration and curve of the artifact as a named token; b) reduced motion in the one place; c) callers moved.
- **P1**: branch, Views window, card, message, counter drags; Esc; lost focus; one undo step each.
- **P2**: stack under chat; fit after a move, close, minimise; room rule; edge rule; widths after a restart.
- **P3**: many windows; symbol; stack tabs; reorder; card across sections; two-way light; no auto-open; no fold.
- **P4**: branch turns at the same time as the chat; explicit branch; retry and edit replace with undo; counter; inherits; pull out.
- **P5**: chip; list; tabbed window; open all; minimise one; close with undo; red states.
- **P5 also** (owner, 2026-12-21): remove the right radial completely, code, tests and gallery picture; no window shows it since M46.
- **P7 also**: the gallery's `ask` and `plan` pills go with the modes. **C**: every gallery picture is checked against the artifact.
- **P6**: fan button; list; window; Tell Claude; survives the CLI's own end of turn.
- **P7**: account column; efforts by model; Auto and Bypass; thumbnails; picker over everything.
- **P8**: rename in header; own tab; full screen; edited files unfold; Waiting selection; glide back.
- **P9**: /clear keeps places. **P10**: marks; usage per account; logo.
- **S also**: compare Intel and NVIDIA frame times under load (`CLERSE_GPU`); the default stays the owner's call.
- **P11**: find claude; backup; newer data; old daemon; idle budget; bugs 1-6; repo settings question.
- **D1**: schema pinned; version check; fake server; text; tools; diffs; stop; resume; fork. **D2**: permissions; questions; plan;
  limits; models; rules per driver. **D3**: fake ACP agent; text, tools, permissions; agy; no Bypass. **D4**: second account; its usage;
  its transcript folder. **D5**: replay with tool lines; trim; divider. **D6**: ADR; tool; caps; rights; stop with parent.

## Calls made
- 2026-12-21: three old ledger rows had commas inside the test name, so the real tier refused the whole ledger. Commas became
  semicolons; amounts unchanged. The $0.62 spent before the run still counts in the sum (the run has $49.38).
- 2026-12-21: `docs/status/overnight-run-state.md` keeps its old name, because the watchdog reads that path.

- 2026-12-21: `codex app-server` adds every folder it opens to the trusted projects in the owner's Codex config. The recording left one
  entry there, `.runs/tmp/CAP/repo`. Not removed (it is the owner's file): **for the owner's report**. D1 must look for a way to avoid it.
- 2026-12-21: Gemini weekly quota on agy is at 0.6%, so D3's three prompts may not be possible; D3 is proven on the fake agent then.

- 2026-12-21 22:20, owner: "pick up the speed by 1.5x if possible". Claude2's 5-hour window and the three compile slots were the limits, not
  ideas or memory. Done: smaller debug info (cap-build, cap-run); work that hardly compiles starts before F1 is merged (P11a, D1a, REF), so
  7 build folders and 7 builders instead of 6; when claude2 hits its limit this session takes the row at once: `touch
  .runs/logs/<row>.superseded`, stop `<row>.retry.pid`, continue in the same worktree. Still at most 3 compiles.

- 2026-12-21: headless shots were torn because sway ran on the NVIDIA GPU and the app on Intel. `dev/scripts/lib/sway.sh` now takes the app's
  GPU. Perf numbers from before this are not comparable: phase 3 measures v0.1.0 again with the new script.

- 2026-12-21 23:25, owner: as much helpful work as possible on claude2, its week renews 03:00. A full 5-hour window is about 8% of its week, so
  the window is the limit, not the week. Four side jobs queued; when the window is out they wait for 01:10 (`run-retry`) and go on by
  themselves. Only rows that others wait for are taken over here. Side jobs run with `CAP_LOW=1` (never the last compile slot).
  **01:10: fill the new window at once.** F5's and F1's reviews also go to claude2.

- 2026-12-22 00:20, owner: release F1 in pieces; much more work that needs no compiler (briefs, designs, reviews, cleanup lists); write a
  whole part before compiling, clippy and full tests only in the gate (V-COMMON's last section). **claude2 first whenever it has quota**:
  at 01:11 E2E, D3a, RD1b, RP3, CLEAN; then P4, P10, reviews of F1a and F5. Its week renews 03:00.

- Logo (owner, 2026-12-22): leave it, the owner checks it again at the end. **For the owner's report**: name the places to look at (Hub top bar, rail,
  empty chat, taskbar).
- **For the owner's report**: a v0.1.0 daemon has no stop call, so before the first v0.2.0 start: `pkill -x clerse-daemon`.

- 2026-12-22 00:50, owner, after a review of what the run wasted: apply its five changes, twice as much **non-compiling** work at once, at most **4** compiles, quiet-machine tests from **02:00**
  (not 01:00). Done: `cap-build` (4 slots by memory, quick release profile unless `CAP_FULL=1`, 20 minute limit, tests run outside the slot),
  `gate` (rechecks only what both sides affect, `gate-hold`, says whether a failed test is flaky), V-COMMON's last section. F5's timings wait for
  23 Dec 02:00. Rows are merged part by part.

- D6: agents run in Auto also under a Bypass parent and stop when its turn ends; 3 at once for the whole daemon. D4 / D5 add two things that are
  not in the artifact: adding an account in Settings, the line "now on Codex". **For the owner's report.**
- D2: "Always allow" for a Codex command means any command outside the sandbox; the button says so. **Owner confirms in the report.**
- P11c: the owner decides where a folder answer can be changed later; until then only over the socket. P9: a branch detached by /clear has an x and no
  dash, unlike the artifact. **Both for the owner's report.**

- 2026-12-22 01:25, owner, going to sleep: three times the speed for work that does not compile, but only where it helps and never at the cost of
  quality; claude2 used up as far as possible before 03:00 and after it; most of this session's week may be used. So P4a (L9), DA (L10), DB (L11) and
  P10 (L12) **write first without a build folder**; each gets the folder of a lane whose gate has passed (tell the agent `target-L<n>`).
  Tonight nothing is measured, so nothing has to stop. On 23 and 24 Dec builders, gates and tests stop from 01:50 until the measuring is done.
- Owner said yes: both caches (`~/.cache/sccache`, `.target/debug/incremental`) were cleared at 01:24, once; 15 GB came free.
- 01:28, owner: "most of the subagents are always waiting on something". Cause: the four compile slots are the limit and the CPU is full. A benchmark
  trial build held a slot (stopped; not again before the measurements), and two bare cargo calls built outside the queue (`nextest list`,
  `nextest show-config`: these compile too). FX (L13) and P11b (L14, claude2) write first without a build folder.

- Hourly speed review (owner's request, 01:30; aim 3x): cron job of the session, table in `docs/status/speed-log.md`. After a restart of the session
  create it again. It does nothing in the measuring windows.
- RF1 (review of F1): 8 findings, 1 medium (a side question's branch takes the mode of the wrong window): F1's builder fixes them before gate L1. F1a may
  merge first. RP1: 6 findings, fixed by P1's builder after the merge. L7 (`b7350407`) contains L4: one gate for both, once the counter test is fixed.

- 01:35: claude2's 5-hour window is full until 06:10 (week 83%, renews 03:00). P11b (L14), P7b (L15) and the review RP5a resume by themselves at 06:12.
  The session's own window stood at 41% (renews 05:20) and rose about 0.7% a minute: **the windows are the second limit beside the compile slots**. Until
  05:20 start nothing that no other row waits for; first F1, F5, L4 + L7, P4a, DA, DB. After 06:12 big writing jobs go to claude2, xhigh reviews one at a time.

- 01:40: DA's nine review fixes (`20d90fbd`) go to main with DB's parts 1 and 2 (merge both into L11, one gate). DA merges D3a's `59d4ce37` (`drivers/rpc`)
  into L10 and ports the fixes; D3a (L2, claude2) merges main afterwards (`.runs/tmp/D3a/NEWS.md`: tell it so when it is resumed).

- Open for S: the plan's goal is 10 streams at once, the daemon allows 8 turns; the benchmark builds raise it to 16. F2 touches this code: decide there.

- **02:08, the machine runs at 0.9 of 5.4 GHz**: `intel-rapl-mmio:0` caps the package at 15 W (25 W short), on mains, 52 C, no thermal throttling. No power profile
  changes it (tried balanced and performance, 30 s each; power-saver restored). Lifting it needs root: only the owner can. Told them by a notification. The first
  benchmark must note this cap: numbers at 15 W cannot be compared with v0.1.0's older ones; measure both versions in the same night (the scripts do).

- 02:50, `.runs/run3/gate` is a train: a gate started while another runs merges that lane in, waits for it and merges without a second round. "LANE AHEAD FAILED":
  repair the lane ahead first, then start this one again. Old one: `.runs/tmp/gate.before-0250`.

- From F5: code that keeps absolute bounds while drawing adds `window.cached_view_offset(view)`. A lane that changes how often something is drawn runs
  `dev/scripts/tools/perf-gate.sh --update` and says why. `CLAUDE.md` and the `justfile` do not name `perf-gate.sh` yet (phase C).
  `.runs/tmp/F5/quiet-window.sh` measures `c6f22322`, not main: build it for main before the quiet window. After the merge gpui's own tests run once.

- From F2: a new CLI is an `impl Session`, a variant of `AnySession` and an arm in `open`, `fits`, `capabilities`, `models` (`drivers/mod.rs` explains it).
  Old imports from `drivers::claude`: the new places are in the message of `f16b5490`. P6 replaces `pool::self_turn` and must park a stopped session
  (else a Stop still ends its shells, and the next message sends the whole chat again as text; ADR 0009 "Open"). `CLAUDE.md`'s layout line is old (phase C).

- M70 (found by E2E, 22 Dec 03:20): after a send the keyboard went to the canvas, so text typed on could answer a permission card (`y` allowed an edit; v0.1.0 has it too).
  Fixed on main 03:32: the text box keeps the keys after a send, a dropped key restarts the 0.6 s pause, Enter during the pause goes to the text box. Tell the owner in the final report.

- `perf-gate.sh --update` rewrites every scenario. Keep only the numbers the change explains and put the others back, else the 2% slack adds up.
  Not explained yet, for S: long-chat layouts are 41,602 against 40,876 (since P1's probe per message), "working" draws 50 more primitives.

- `dev/fixtures/tapes/fork.ndjson` is older than `branch_head`: its branch replays as part of the chat. Re-record it with the other tapes.
- 03:46: this account is at 91% of its 5-hour window (renews 05:20). Nothing new starts before that; D1 (L7) and P4b (L1) go on and commit what is green.

- 04:01: hidden reply's line in full screen fixed and on main; E2E reruns `attempts`. D1 part E (`ddc2c08c`) in the gate as L9; when it is on main the orchestrator runs turns 1 and 2 of `.runs/tmp/D1/REAL.md` through `real-codex`; part F in work on L7.
- Codex security review (claude2, xhigh) must cover D1 part E too: hotspots `access()`, `send`, `open_thread`, `trusted_folders`, `withdraw`.

- 04:10: D1 part E on main. Real Codex, turns 1, 2 and 4 of REAL.md (3 turns, 6 processes used of 40 / 60): an edit in the folder runs with no card; a command outside it is stopped by the sandbox; when Codex asks to leave the sandbox a card without Allow appears, Deny arrives, nothing is written; no folder was newly trusted; 9 models known. Open: 3 (image), 5 (mode change), 6 to 9 (after part F). Script: `.runs/tmp/D1/real.py <daemon>`, `ASK=1` for the ask.
- A command the sandbox stops shows no card by itself: the model decides whether to ask.
- In the gate: L6 (P4b 5 and 6), L11 behind it (D1 part F, `4e1d8cda`). In work: P4b 7 to 9 (L1), D1 part G (L7), E2E rows (L3). This account was at 96% at 04:10: if the session stops, go on from here at 05:20.

- 04:12: D1 part G done (`cb040e09`), in the gate as L7, behind L11. Then real turns 10 and 12 of REAL.md BEFORE any other btw on Codex (are the user's servers really off?), then 3, 5 to 9, 11, 13. Security review must cover `turn_servers_off`, `servers_on`, `deaf`.
- For the owner: the wording of the Hard rules in `CLAUDE.md` for Codex (which binary, which variables are removed, what Bypass means) is ready in `.runs/tmp/D1/CLAUDE.md.patch` and NOT applied: hard rules change only by the owner. Its layout and env lines go with row C.

- 04:16: L6 (P4b 5, 6) and L11 (D1 F) on main. Real Codex turns 10 to 12 done with part G's daemon (9 of 40 turns, 17 of 60 processes): with the owner's own config a normal thread has 124 server and app tools, a side question 0; asked for a file it writes nothing. Left to it: Codex's own web search and image tool (for the security review: is that right for a side question?). A server given with `-c` on Codex's command line makes a btw fail ("invalid transport"): Clerse never does that. Open of REAL.md: 3, 5, 6 to 9, 13.

- D1 complete on main (E, F, G). P4b complete, last part in the gate as L1; what it changes for the scripts: `.runs/tmp/E2E/P4B-NEWS.md`. For the final report: a deleted branch's card that joined several edits of one file shows only one of them; unsent text in a branch is dimmed, not italic.

- 05:23: this account's window renewed (week 34%). Started: D2 parts C to E (xhigh, L7, `V-D2.l7.prompt.md`), P9 (L1, `V-P9.l1`), P5b (L5, `V-P5b.l5`), P3b (L11, `V-P3b.l11`). E2E still runs its rows (L3). Next free builder: P6 daemon half once P11b is through (both in `pool.rs`), P6 UI after P5b's engine. claude2 from 06:12: its four jobs, then reviews one at a time: Codex security, F2, P4.

- 05:25: all 13 real Codex checks of REAL.md done (19 of 40 turns, 22 of 60 processes), all as expected: image, restart (goes on by fork), mode change (new thread), btw, describe, branch of a btw, Stop in 0.3 s with the other chat running on and no command left, killed process (turn ends `crashed`, no command left, next message works), unknown fork refused. Script `.runs/tmp/D1/real2.py`.

- 05:52: on main: P9 part 1, P3b parts 1 and 2, D2 part C (Codex asks can be allowed). In the gate: P9 parts 2 and 3 (L4). In work: D2 a re-check of a changed diff, then D and E; P9 part 4; P5b; P3b part 3 to 5.
- Real Codex asks (28 of 40 turns, 24 of 60 processes): allow once, Stop with an open card, always and its removal, an edit outside the folder, the network, all as expected. NOT proven: an ask of a subagent (the model ran the command itself). Script `.runs/tmp/D2/asks.py <daemon> <parts>`.
- For the owner: "Always allow" for Codex covers any command (or any edit) outside the sandbox in that project, and its button says so. The test log `.runs/tmp/D2/lines.log` held replies with the owner's Codex settings for about a minute; those lines were removed unread.

- 06:06: P9 parts 2 and 3 on main; P5b's engine in the gate (L6); P5c (an agent's whole conversation: daemon, Claude, Codex) started in L4, prompt `V-P5c.l4`; P5b goes on with camera, removal of the old strip, fixtures.

- 06:12: P9 part 4 (motion of `/clear`) in the gate (L1), D2 part D (questions, no with words, plan, `/compact`) in L9, P5b's engine in L6. D2 goes on with part E. Real Codex turns 7 to 10 of `.runs/tmp/D2/REAL.md` wait for the daemon of part D.
- P9 leaves for row V, all differences from the page: the empty chat's box has its full height from the start of its glide (the page lets it grow); a cut-loose branch's head line turns into its stored description (the page keeps "Working on: ..."). Test `a_clear_lasts_to_the_last_messages_fade...` fails under `CLERSE_NO_MOTION=1` (older than P9).
- Codex questions that approve an MCP tool (`mcp_tool_call_approval`, read in its binary, not seen live) can only be declined: they do not show the tool's input.

- 06:24: D2 part D on main and right against the real Codex: a no with words and "put off" reach the running turn (`turn/steer` after `decline`), `/compact` ends by itself in 3 s and the chat still remembers, also after a restart of the daemon. Codex offers no plan tool on gpt-6-luna nor gpt-6.1-terra, so its plan is only tested with hand-written data. 7 more real turns used: 35 of 40, keep the last 5 for the security review and D6.
- Claude2 since 06:12: P11b, P7b, D3a, and RSEC1 (security review of the Codex driver at `26b132b6`, prompt `V-RSEC1`). RP5a's findings: `.runs/reviews/RP5a.md`, with P5b.

- 06:33: row D2 complete, part E in the gate (L7). E2E complete, in the gate (L3): e2e 7 of 7 twice in 1:01, rows 163 of 164 (the one fixed), break 16 of 18. Its agent goes on with **S1**: zoom hangs with two long replies on screen, CPU at rest, a held chat stops over the crumb bar, `long_thread` (daemon gives no answer in 5 s at turn 191 and more).
- `e7e7e537` does not build: skip it in a bisect. Not run yet with the new scripts: `--real`, `shot.sh` and `perf-run.sh` with `virtual-input.py`.
- P11b has L12's build folder (now `target-L14`) and compiles on claude2.

- 06:41: on main: P5b's engine, D2 part E (daemon tested again on a clean build folder: 695 pass). In the gate: P5c (L4), E2E (L3). P9's motion waits for its test without real time (L1).
- **RSEC1** (security of Codex, `.runs/reviews/RSEC1.md`, 17 findings): being fixed on claude2 in L7 (prompt `V-RSEC1-2`; first report after F1, F5, F7). F2 is disproved: in Codex's real sandbox no command can connect to a unix socket (`.runs/tmp/SEC/sandbox_socket.py`, no turn used). F3 (hooks, saved rules, tools that need no ask) waits for a check script. Rule given: show everything, never take the button away because something is long.
- One real Codex turn with a subagent (`asks.py <daemon> s`, counts 2 turns) runs on the first daemon that has P5c. Two Claude recordings for P5c wait too: a background agent, and an agent that starts an agent (prompts in its report, both Haiku).
- P7b has the folder `target-L15` and compiles on claude2. `.runs/run3/clean-caches` now also deletes old units of our own crates (8 GB per lane and day).

- 07:10: on main: P5c (agents' conversations), P9 part 4 (`/clear` plays its motion). In one joint check from L6: P3b parts 3 to 5 (row complete), P11b (row complete), D3a (ACP driver, not connected). P5b parts 5 and 6 (`dcb2b23e`) go in after it: its builder merges them onto L6 first.
- Real Codex: the ask of a subagent carries `agent_id`, no false alarm of the rights check. 37 of 40 turns, 28 of 60 processes. Real Claude: two recordings with agents, $0.0147 ($0.856 of $50 used).
- Started 07:01: P6 daemon half (L11, session), P11c (L14, claude2; the idle budget only after P6), D4 (L2, claude2). P5c's builder follows up the recordings (L4).
- Real runs waiting for me: D4 (its brief's list, `not_logged_in` recording), P11c (one Haiku run with "no").
- From P3b, for V: dropped on another chat a card opens a Views window there, on the page it lands loose; motion was compared by stills only. For the owner: undo of a deleted chat does not bring back a card that stood in it.
- From P11b, for H: `eprintln!` can panic on a full disk (the daemon logs to a file now).

- 07:42: on main: P5b parts 5 and 6, P5c's follow-up (background agents go on after their turn; two recordings), P3b, P11b, D3a. e2e on main 07:30: 6 of 7 parts; `attempts` still looks for the old strip (P5b's builder changes it).
- claude2 is out until 11:12. P7b (L15) and the security fixes (L7) were taken over by this account; P11c and D4 resume by themselves.
- **RP11b** (review of the data safety part, `.runs/reviews/RP11b.md`): 3 high, 3 medium, 5 low; no way to lose the database. Row **H1** (L4, session) fixes them: a lock on the database, log lines that never panic, background agents count as busy, clearer texts.
- For P6: an agent that works in the background is still stopped by the idle limit and the process cap, and its permission request after the turn kills its process.

- 08:00: P6's daemon half (`1c39e78b`, L11) in the merge check; its UI goes on. Four real probes of it wait for claude2: a background task of the session starts `.runs/tmp/P6/probes.py 1..4` at 11:14 (Haiku, at most $2; output `.runs/tmp/P6/run<n>.txt`); after a session restart start them by hand. Send the result to P6's builder.
- P7b (L15) found that dropping a picture could panic or hang gpui (`afc08c04`, reviewed: right); one more path is being checked (an old scene shown again).

- 09:15: on main (`6248ac38`, 2,337 tests): P9 and P5b whole, H1 whole, security fixes 1 to 5, S1's zoom, kept shapes (drag -15 % allocations), P6's daemon half. In the check: P7b. Then P5b's follow-up (L5, nested agents, answers in the list), P6's UI (L11), both being merged onto `v020-L15`.
- e2e on main 09:07: 6 of 7; `window` failed once under load (a message after `/clear` did not show within 9 s; alone 3 of 3 pass): P9's builder looks for a race.
- S1: 67 to 75 % CPU while one reply streams (release); in work after the zoom's review findings. `long-chat` layouts stand at +1.8 % of the baseline.
- V0 (L12, no compiling) records the app beside the artifact: `.runs/tmp/FEEL/FINDINGS.md`.
- For the final report: P6's builder read its own transcript under `~/.claude/projects` once (against its brief), H1's undid its own edit with `git checkout-index -f`, P5b's ran `git reset -q` once; nothing lost.
- Reviews waiting for claude2 (11:12), one at a time: P6's daemon half (pool, talk.rs), H1, P7b's gpui change, F2, P4a/P4b.

- 09:38: main `eb56acca`: agents of agents and answers in the list are in (2358 tests, PERF ok; the 09:09 check brought P7b, 2355 tests). Owner approved the Codex hard rules (`58abb06c`). CPU limit is now 45 W / 64 W (was 15 / 25; resets on restart), profile balanced: 2.55 GHz average instead of 0.80, 72-75 C. Benchmark: check the limit is the same for both versions, note it. Security fixes part 1 (`192a9b20`) in the check.

- 09:50: main `a9920066` (2387 tests, PERF ok; the check took 2.5 min at 45 W): security fixes 1 and 2, zoom fixes, P6 background shells. Four tests read the wall clock and failed on the faster CPU: they wait for the opening now. V0 (feel comparison) done: 25 findings in `.runs/tmp/FEEL/FINDINGS.md`. Building: D6 (L15, xhigh), V1 canvas feel (L5), V2 chat feel (L11), S1 streaming (L3), P9 late message (L1). Open row: F9, commands Codex leaves running (needs them as shells, ADR 0026/0029). claude2 back 11:10 (P11c, D4), then its reviews: P6 daemon half, the security fixes, H1, P7b's gpui change.

- 10:10: main has D6 parts 1 to 3 (ADR 0031; tools not offered yet), P9's follow-up (the message after /clear was late in debug builds under load, not lost), V2's first three; 2405 tests, e2e 8 of 8. `gate-many` clicks through the app by itself after a merge (`after-merge`). L1 now makes the UI tests independent of the wall clock. P11c's lane (L14) calls its ADR 0030: make it 0032 when it merges. CLAUDE.md layout line for `agent_socket`, `agents`, `agent_tools`: in the cleanup phase.

- 10:28: main has V1's first three (chat folds in place, close/undo selection, card flash) and D6 parts 4 and 5 (Claude chats start agents; fake CLIs only so far). Started: F9 (L7, Codex commands left running as shells), S2 (L4, large diffs, idle, root view). Real runs waiting for me: D6 (one Haiku chat starting one agent), D4, P11c, P6's probes 11:14.

- 10:45: main `ad01d14d` has D6 complete (agents on any account and model, Claude and Codex chats; fake CLIs only so far) and V2 (chat feel, without B-6: `.runs/tmp/V2/B-6.patch`, S2 applies it when zooming is cheaper). By themselves on claude2: 11:12 P11c, D4 and the security review RSEC2 (agents + first review's fixes); 11:14 P6's probes; from 11:18 the real agents test (`.runs/tmp/D6/real/run.sh`, at most $2). Later: P11c's folder question must also cover `start_agent_turn`; 3 real Codex turns left, one is for D6 as a Codex parent.

- 11:05: main `97db149b` has S1's streaming part 1 (an endless paragraph 77-94 -> 32-36 % CPU, three chats 36-48 -> 30 %, an ordinary reply unchanged at 25 %; the window's root is still drawn each frame: S2) and F9 (commands Codex leaves running are shells with a Stop; proven on the real Codex with 2 turns, 1 turn left). In the check: the UI tests' own clock (P9's builder, lane L1; now finds out why nine tests fail with motion off). The feel comparison is complete (FINDINGS.md, C-1..10, D-1..5, E-1): V3 builds it in lane L7 (branch `v020-L7b`). Decided: fan buttons stay clipped at the rail (C-6), a card dropped on a lone chat opens a Views window (C-7), long context rows scroll (D-1). `cap-build` starts one compile per second with 16 GB free (was 5 s; before: `.runs/tmp/cap-build.before-1050`).

- 11:25: main `f139d43a` (code `2badbadc`): the UI tests' own clock, V3's first four, motion turned off by the desktop. **Real runs:** P6's four probes (results in `.runs/tmp/P6/run1..4.txt`), D6 on the real CLI (one agent, btw, Stop: right), and a bug found by it: the CLI runs each Bash command in a session of its own, so our group kill misses it and a stopped agent's command lives on (probes 5 to 9; P6's builder ab6e8791e116ed21f, L11, fixes `drivers/process.rs`). $0.92 spent.
  In work: S1 (L3, its daemon part next), S2 (L4), V1 (L5: `c982bd55` drew more per frame, back to its builder; branch `keep-V1-part2`), V3 (L7: E-1, D-1, small ones), V4 (L1, ten leftovers), H2 (L15: broken CLI part failed 4 of its tests on main, branch `keep-H2-part2`), D6's builder af0e3964ec30c1eb6 (L12, **writes without compiling** until a lane is free: fixes of `.runs/reviews/RSEC2.md`, and the script for the last Codex turn). claude2: D4b (L2, parts 3 to 5 and `CODEX_HOME` only from the account), P11c (L14), RCORE (xhigh review of turns and branches, wt-rev).
  RSEC2 finding 1 (a Codex chat could leave its sandbox through a settings file and a Claude agent) goes into P11c's folder question: `.runs/tmp/SEC3/for-P11c.md`. Disk: 25 to 29 GB; the merge lane builds without incremental caches now, the cleaner takes what is idle for 30 minutes. `gate-many` refuses a lane that holds a failed part (then: keep it on a branch, `git -C .runs/wt-L6 checkout -B v020-L6 main`).

- 11:42: on main: KillTree (a Stop ends the agent's commands, seen with the real CLI), H2 part 2, V4 part 1 (`b2a30cd1`). In the check: S1's long chats, V3 part 2, P6's Stop with an open request (`86e9dc4e`), P11c parts 2 to 4. Real run of P11c: "no" and "yes" right; hole: a project in a subfolder of a repo is not asked, though the CLI starts the server of the git root's `.mcp.json` (`.runs/tmp/SEC3/for-P11c.md`; P11c fixes it with part 1). Review RCORE: nine findings, none critical (`.runs/reviews/RCORE.md`), fixed by RFIX (claude2, lane L7). perf-gate: no number is raised without the owner's yes; V1's tab word and time, larger title and lone fit wait in `.runs/tmp/V1/costs-more.patch` (stream shapes 27 to 29, stream glyphs 8 to 11, zoom glyphs 52 to 55). Commits to skip in a bisect: `7e306655` to `d599631b`.

- 12:07: on main `cce03073` (2530 tests, e2e 9/9): S1 part 2, V3 complete, P6's Stop with an open request, P11c parts 2 to 4, V1 complete but for `.runs/tmp/V1/costs-more.patch` (owner's yes needed). In the check: SEC3 (`da1b4e93`). Codex turns: 40 of 40 used; the last one proved RSEC2 finding 1 (Codex in Auto writes `.claude/settings.json` without a card; P11c part B closes it), 5 (its ask holds the call) and 12 (`disabled`). In work: V4 (a picked mode never falls back to Auto, L1), RFIX (L7, this account), P6 (own turns visible while agents run, L11), S1 start-up (L3), S2 (L4), H2 (L15, `unattended.sh` for the gap 13:45 to 15:15 when both accounts are at their limit). claude2 is back at 16:12: D4b (L2), P11c (L14). Owner cleared 21 GB. Tried: builds without line tables save 4 s of 15, not worth a full rebuild of every lane.

- 12:30: on main `a1f54a26` (2586 tests, e2e 9/9): SEC3, H2 part 3 (kill tests), S2 part 1 (long diffs, files, outputs), V4 complete (a picked mode never falls back to Auto), P6 complete (own turns visible while agents work). In the check: V1's last three details; the owner said yes to five limits (stream shapes 29, glyphs 11, layouts 34694, primitives 5930; zoom glyphs 55), nothing else goes up. perf-gate is skipped for merges without UI, theme, gpui or protocol changes (owner). New row FRESH (owner, 12:25: usage and context are asked for when looked at, brief `V-FRESH`, lane L12, probe `.runs/tmp/USAGE`). In work: RFIX (L7, all nine findings committed, merging P6), S1 start-up (L3), S2 root view (L4), H2 (L15: no frame when a second chat starts beside one of 200 turns, tested on the new main), FRESH (L12). Paused to 16:12: D4b (L2), P11c (L14).
- **Real runs for claude2 after 16:12, in this order** (its 5-hour limit is used up until 16:10; do not start one before): `checks.py 27` with `CARGO_TARGET_DIR=.runs/target-L11`, RFIX's F7 script, FRESH's context script, P11c's second script, D4's account runs. After usage ends (about 13:45 to 15:20) `.runs/tmp/H2/unattended.sh 15:15` runs alone.

- 12:55: on main `03ad2de3` (2640 tests, e2e 10/10): S1 complete (start 165 to 82 ms; floor in `.runs/tmp/S1/startup.md`), RFIX complete (nine findings), START (owner 12:36: `clerse` opens the folder it is started in, ADR 0034; `--home`, `--help`, `--version`), H2's freeze fix (long chats: at most 0.4 s behind in an 11-minute soak), FRESH (ADR 0033), S2's root view (a waiting chat 11160 to 3720 layouts). In work: S2 zoom shapes + B-6, then the canvas per frame (L4); H2 the undo step `8c87d059` and the daemon's memory per turn (L15). Paused to 16:12: D4b (L2), P11c (L14), both far behind main: they merge it once at their end.
- Real runs after 16:12, added: `.runs/tmp/FRESH/probe_resume.py` (all lines ok = turn `global/context_by_resume` on), `.runs/tmp/RFIX/f7.py run`. For D4b: a signed-out account is still asked for its usage (FRESH); its sign-in state should stop that.
- For the report: a builder ran `clerse --help` at 12:32, which opened the app on the owner's desktop with their data folder for 3 minutes (no chat, no message; empty `canvas.db` left there). "Deny and stop" and its line in Settings differ from the page: while agents work only the request is denied.

- 13:25: on main `28378189` (e2e 10/10): H2 complete (undo step whose answer never came, `bbf196ab`), S2's zoom shapes, B-6, the logo's eye (one pixel taller, nearer the design: 0.976 high per width, was 0.875), a waiting or working chat 0 layouts a frame, V5's five look fixes. In work: V5 (L7: the start that showed the default layout instead of the stored one, seen once; then dots, a section's edge selects, the crumb's list), S2 (L4: soft edges of small paths cut off by gpui, then a large View's body), P11d (L12: folder question for agents, changed files, subfolders; parts B and C of P11c, whose own job at 16:12 does only the idle budget). `unattended.sh` runs in L15 to 15:15 (break 28/28, long_thread passed); do not touch L15 before.
- Owner, 14:20: yes to B-10 ("12 passed" on a finished test command, brief `V-PASSED`, lane L12), 14:15: yes to one text shaped per drag (perf-gate `drag.shapes` 1).
- xhigh review on claude2 also: `5a34aa7e` (gpui `Window::draw_live`, `Frame::still`), P11d.

- 13:30: P11d finished (`7edba69e`, in the check): the folder question for agents, changed files, parents of a subfolder. **Real run, first of all after 16:12:** `CLERSE_REAL=1 python3 .runs/tmp/P11d/real.py .runs/target-L6/debug` ($0.03; `checks.py 27` also with `target-L6`, L11 and L12 are cleared). For its review and the report: a folder with only skills, commands or agent files is not asked about, though skills can bring hooks; Codex's `.codex` folder is not covered; what a script calls itself is not seen; in the home folder "no" does not leave out its own `settings.json`; an agent that waits in a workspace that is not open does not show in the Hub.

- 14:25: **Night of 23 Dec, agreed with the owner (14:22): laptop plugged in and unused 01:50 to 09:00.** 01:50 all builders, gates and tests stop. 02:00 to 04:00 full comparison with v0.1.0 at final quality (`night.sh`). From 04:00 builders fix what it shows. About 06:45 they stop again (last merge 06:30, then a release build that ends before 07:15), 07:15 to 08:45 the slow parts are measured a second time; if all features are in by then these are the final numbers, and a later change only repeats what it touches. The night of the 24th stays as the fallback. Not measured: other apps.
- On main `c816bbee`: C1 (cleanup, first half; 710 crates, was 745), V5 complete, CLAUDE.md's line on Auto (owner's yes 14:18). In work: ROWS (L5: full behaviour pass 14:10 shows failing rows, among them a message typed right after a Stop that was not sent), PASSED (L12), S3 memory (L4), BN tonight's measurements (L3).

- 14:40: BN done, tonight's measurement is one command; everything in `.runs/tmp/BENCH/README.md` ("This evening"). **About 21:00:** `R=$(git rev-parse main); PREPARE_NO_DRY=1 .runs/tmp/BENCH/prepare.sh $R` (release builds of both, up to 60 min), then `night.sh --dry $R` (25 min), read its Trouble list and the five pictures. **02:00:** `night.sh $R` (ends 03:55). **By 06:30** last merge, `prepare.sh $R2`, `night.sh --dry $R2 --again startup,drag`, **07:15** `night.sh $R2 --again` (ends 08:45). Unproven until the release build: link-time optimisation inside the 8 GB limit, power profile switch, 5 rounds in the time. Test folder moved from `~/.cache` to `/tmp/clerse-bench-project` (the builder had put it outside the repo). The empty chat's mark moves without a pause by design (about 120 frames/s): its CPU cost is one of tonight's numbers.
- PASSED on main `75327ed4`; its second part (end of a long output kept, commands cut at their end) and the line numbers of a cut file read are in the gate. ROWS and S3 go on.

- 14:45, owner: use this account's 5-hour window up before its reset at about 15:20. Started: four xhigh reviews, read only in `wt-rev` (briefs `V-REV2-{A,B,C,D}.md`, findings in `.runs/tmp/REV2/{A,B,C,D}.md` written as they go; they replace the reviews planned on claude2) and S2b (L7, remaining layouts per frame). Already at work: S3 (L4), ROWS (L5). **If the limit stops them: after the reset send each agent "go on"** (A a07e00ca8c331560c, B a13e5c6d4bd64648a, C a9f1fa12b3957567a, D a90374cda4a40ca0c, S2b a3e13385bc118048d, S3 ac1318609bd80aed9, ROWS a4a0d20cf65dcd618).

- 14:47: S3 on main `b53f0ddc` (daemon at rest 2.9 MB; working 5.0, 20 tiles 5.0 MB: both over the goal, decide after tonight's numbers; the first frame after a pause is measured too). The first review findings are confirmed by reading; three builders fix them: FIXA (L4, a6e075679505140cb: the folder card), FIXU (L12, a59ffb0c668eb6192: messages lost, misplaced, doubled), FIXS (L11, a333b560a5abb0b97: `/clear`, store, layout). BN (a5fd5aa1d41a25231) adds "first action after a pause". "go on" after the reset holds for these four too.

- 14:52: reviews A, B and D are done (findings with steps, fixes and tests: `.runs/tmp/REV2/{A,B,D}.md`), C still reads. FIXB started (L13, acda0121985c8e88b: Stop, crashes, what keeps running). FIXU also has: a message sent right after a Stop is put back unsent (`held.rs`), attachments do not follow a held message. Real runs to add after 16:12: FIXA's script (skills, agents, plugins, odd JSON in a folder), FIXB's recording (a Bash call that passes its timeout and goes to the background).
- Full behaviour pass on `v020-C1` (14:10 to 14:47): 126 pass, 38 fail, 41 not automated (`.runs/tmp/ROWS-1410`); ROWS sorts them.

- 15:08: this account at 99 %. In the gate: FIXS (finished), FIXU, FIXA, FIXC as far as committed. Then: FIXB (conflicts with FIXS in `start.rs`, `turn.rs`, with FIXA in `claude/session.rs`), later commits of FIXU/FIXA/FIXC, ROWS, S2b. FIXC = agent ac1318609bd80aed9 (L10). After the merges one xhigh review of FIXA (permissions) and of FIXS' `Store::context`.
- **The schema changed without a migration step** (`nodes.made_from`, FIXS): every v0.2.0 development database is unusable now, also the empty one that the slip of 12:32 left in the owner's `~/.local/share/clerse`. Before the owner opens v0.2.0 it must be gone or be told apart; check what the app says with such a file.
- `~/.debug` (owner's perf cache, 1.5 GB, mostly older) got about 224 MB from BN's trial: owner asked whether today's part may go, no answer yet.

- 15:25, limits reset, eight agents at work: FIXB (L13, acda0121985c8e88b, merges main itself), FIXC (L10, ac1318609bd80aed9), S2b (L7, a3e13385bc118048d, merges main itself), ROWS (L5, a4a0d20cf65dcd618, `--jobs`), H2 (L15, a3657942e359d4637), FIXS2 (L11, a333b560a5abb0b97: an old development database is put aside), REV3 (a97b6318f4c660ae9, xhigh, findings `.runs/tmp/REV2/E.md`), E (a2e61699e3b36ef64: evidence page and report draft in `.runs/tmp/E`). FIXU and FIXA are done; their last commits are in the gate.
- **H2's long run** (f1f12714, ended 15:13): all checks passed, but with many chats the app fell up to 60 s behind and the daemon grew to 94 MB with 12 idle processes. H2 looks for the cause on today's main. Must be solved or explained before the release.
- After 16:10 also: `CLERSE_REAL=1 python3 .runs/tmp/FIXA/real.py .runs/target-L4/debug` (2 processes, $0.03; without `touch=`: that would touch the owner's settings file), FIXB's recording.

- 15:32: main `d0a23890` has FIXS, FIXU, FIXA, FIXB, FIXC's C2 and C5. Held: FIXC's C4 (`da3aaa74`, three memory pairs running; the gpui test script `5971306d` on top; then `gpui.sh` goes into `.runs/run3/gate` for merges that touch `crates/vendor/gpui`, called through cap-build); S2b (seams between a diff's rows, its builder fixes them). FIXB's recording for commands moved to the background: `.runs/tmp/FIXB/record-moved.py` (after 16:10), then the fix B1. FIXA's real run can use `target-L6`.

- 16:06: main `022178e7`: FIXS2, FIXS3, FIXC whole, S2b's first part (stream 26700 -> 13400 layouts; edges on whole pixels), ROWS (`rows.sh --jobs=5`, 7 min; 164 of 164 on `0263297c`, runs again on `022178e7`), `gpui.sh` in the gate. All findings of the older reviews are closed (`.runs/tmp/E/audit.md`). At work: FIXA2 (L4, E1 to E5, E8, the changed script), H2 (L15, app behind with many chats), S2b (L7: tab, then canvas), V6 (L13: last 33 lines of the page, then the new rounding), **D3b** (L12, ad101f05bfe34343a: Antigravity basics, started early; the real `agy` never by a builder, `CLERSE_AGY_BIN=none` everywhere). E's page: `python3 .runs/tmp/E/page.py`; update its `data/reviews.toml` from the audit before the end.
- BENCH has a third variant "new + malloc limit" for a decision (0.6 to 8 MB less in the app against frame time).

- 16:20: main `919a5b2b`: FIXA2 and FIXA3 (permission card) in, 2784 tests. `e2e.sh shells` failed once after FIXA3: a tooltip under the resting pointer covered the line the test reads (test fixed with `park`, 3 of 3). Real runs on claude2, all in `.runs/tmp/REAL-1612/`: folder card with NO and YES as designed; a hook written during a reply is held (control without our settings: it ran); context by resume ok on every line; a command moved to the background recorded; an inner agent's request carries its own id and is heard after the main result. Unproven: plugins among the skills (folder not trusted). At work: RESUME (L4, a6e075679505140cb), FIXB1 (L11, acda0121985c8e88b), D3b, H2, S2b, V6, on claude2 D4b and P11c (resumed 16:12).

- 16:26: **known fault on main since 022178e7 (15:59): a click on a kept element (composer's button row) can get lost if the page draws between press and release.** S2b fixes it alone on `v020-S2b-click`, merge at once; not in the 21:00 trial build without it. Then S2b's canvas step (668a9c76: tiles-20 layouts 9542 -> 5064) and the tab. D3b goes on with step 2 (picker, pill); xhigh review of it runs (a6ff58bb4c4aa8ded -> `.runs/tmp/REV2/G.md`): must-fix findings before its merge. Real check 27 passes. Asked the owner: may `agy` be named in the CLAUDE.md hard rules.

- 16:34: main `b80e4f47` (H2: no freeze with many chats). In the merge check: FIXB1, P11c (idle budget), D4b (accounts). claude2 since 16:31 (its 5-hour window is new): **D5** (L3, `v020-D5`, prompt `V-D5b`), **REV4** (xhigh review of D4b, P11c, H2, FIXB1 -> `.runs/tmp/REV2/H.md`; tests in L5). This account: S2b (`v020-S2b-click` first), V6, D3b (L12: G1 to G12 of `.runs/tmp/REV2/G.md` before its merge), RESUME (L4: once per reply, no hooks), H2 `v020-GAP` (L15: a client that missed events is closed and reloads), FIXB2 (L11: `KillTree` can leave a stopped CLI). To run by me: D4b's two real tests (`real_capture_not_logged_in`, `real_two_logins`, commands in its report `.runs/logs/D4b.c2.ndjson`), RESUME's probe line, D5's real.py.
- Deleted at 16:33 (run-made): 5.2 GB of old program copies in `.runs/tmp/{FEEL/bin1-5,S2,S3,P9,V3}`, `target-L3`, `wt-L11/.target`; four stopped fake CLIs ended.

- 16:48: main `4a9fd4a3` (+ FIXB2 in the merge check): lost-click fix, P11c, D4b, FIXB1, both real login tests. REV4 (`.runs/tmp/REV2/H.md`): no must-fix; H1 to H9 are being fixed on claude2 (**FIXH**, L5, `v020-REV4`, prompt `V-FIXH`; decided there: `ANTHROPIC_CUSTOM_HEADERS` is scrubbed, a side question follows the newest message's account). RESUME gets two last conditions; its real probe is ok (no hooks, no cost). Owner said yes at 16:41: `agy` in the CLAUDE.md hard rules (done, 25780aca), this run's copies in `~/.debug` deleted (`perf --buildid-dir .runs/tmp/perf-ids` from now on). S2b: canvas step and tab on main by about 19:30, else the canvas step alone.

- 17:10: D5 (move a chat), RESUME and DOCS are on main (`d05d31ee`). The click-through's folder part failed there about one
  run in six: the script clicked Yes inside the 0.6 s in which a card takes no click; it waits now, 12 of 12 (`67a1f7ce`).
  In the merge check after the behaviour pass: FIXH (H1-H9), that wait, S2b's canvas step, D5b (Bypass stays with its CLI).
  Last strict review (REV2/I.md): **I1 must-fix**, a link through `/proc/self/cwd` gets hooks past the folder question ->
  `v020-FIXI`, with I2 (values of variables on the card) and I3; I4 (an edit could be asked twice) -> `v020-I4`; I5 (a
  branch's plan after `/clear`) -> `v020-I5`. BN: tonight's clients keep up with the new daemon. Open with the owner: the
  `large-ask` lines limit 348 -> 356. claude2: no job, 5-hour window at 86 % until 21:10.

- 17:30: on main `f5e9441e`: V6, I4, I5 (behaviour pass 164 of 164 on `d05d31ee`). In the merge check: D3b (Antigravity) + MODELS, then
  S2b's tab. **The owner said yes to `large-ask` shapes 348 -> 356** (17:29). FIXI: I1 and I3 green at `e27d3d9b`, merges main
  after D3b. Real agy: one whole turn right, then the weekly quota was gone; it says so as an ordinary answer -> D3b's
  follow-up `v020-D3c`. Running: V7 (text fades in by words), H3 (cases never run in the app), S2b (scroll pill, zoom step).
  Everything for tonight's build is to be green by 20:15.

- 17:47: main `535741c6`, 2952 tests, click-through 10 of 10. On main since 17:30: Antigravity chats, model names from the CLI, the tab that is kept while a reply grows, the folder question that follows every link and shows variable values. Behaviour pass on `f9dc2d56`: 163 of 164; M73 failed because the picture reader took the caret for a letter (the app was right); its text ends in "too" now, 4 of 4. In the merge check: M73, Antigravity's quota end as an error + its limits on the Usage page. Running: security review of the evening's merges (REV2/J.md, 19:15), documents (`v020-DOCS2`, 19:30), evidence data (19:30), pill/tile shadow/zoom (L7), text fade (L13), reliability in the real app (L15).

- 18:04: main `fd19eb20`: also the text fade by whole words, the Hub's close, fewer allocations (limits lowered), Antigravity's quota end + limits, `/compact` not offered there, the documents. In the check: H3 `cf336768` (five cases in the real app, four fixes). REV2/J.md: one must-fix (J1, Antigravity reads four folder names), five should-fixes, all in the folder question: `v020-FIXJ` in L5 (part 1 by 19:15, part 2 by 20:10; also a random case of the property test, `.claude -> .` + `.claude/skills -> .`). Running: `v020-SPLITD` (L4, daemon files split), `v020-V8` (L13, today's new screens + eight unchecked points), tile shadow and zoom (L7), `v020-H4` (L15, error texts, then one change derives one chat). After 21:10 on claude2: two small real runs for A F4 and F7 (a no and plugins; a held-back change). For the owner: `pkill -x clerse-daemon` once, the canvas starts empty (`canvas.db.old`).

- 18:40: **the owner: slower until about 20:00, then look at reliability, speed and cleanup and ramp up by what that shows.** Until then no new builder and no new job on claude2; the per-chat derive (`v020-H4`) and the window shadow (`v020-S2b-shadow2`) stop after their current step; the folder findings (`v020-FIXJ`), today's new screens (`v020-V8`) and the cleanup (`v020-C2`) go on, merges too. On main `4f84b9dd` (2987 tests): J1, J3 to J6, daemon files split, error texts, batch guard; behaviour pass 164 of 164 on `bfbe2645`. In the check: a growing reply parses only its end (`1a300184`).

- 18:42: **the owner: pause nothing, finish what is close and important; yes to the three drawing limits of the window shadow** (tiles-20 batches 1560 -> 1920, large-views batches 1080 -> 1242, large-views primitives 7755 -> 8355). Shadow (`v020-S2b-shadow2`) and per-chat derive (`v020-H4`) go on. Main `407e19a8`: a growing reply parses only its end. In the check: `61dee547`, the last findings of REV2/J.md. Look at reliability, speed and cleanup at 20:00 as asked.

- 18:46: **the owner (18:41): use as much of Codex as possible; the real Claude tests are approved from 20:00 on** ($50 cap stays). `.runs/bin/real-codex` now allows 3000 turns, 1500 processes, 2 hours each (was 40 / 60 / 10 min); signing in or out and the account's one free limit reset stay refused. Codex at 18:41: 0 % of 5 h (reset 23:41) and of the week (28 Dec), no paid credits. Running: two code reviews by Codex (`.runs/tmp/CX/review/{1,2}.md`, read-only, without the owner's config) and long real Codex sessions through the daemon (`.runs/tmp/CX/FINDINGS.md`, until 01:40). From 20:00: long real Claude sessions (claude2, once its window is back at ~21:10) + REV2/A F4 and F7.

- 18:55: the first two Codex reviews reported 16 possible reliability bugs from reading (`.runs/tmp/CX/review/{1,2}.md`; not verified yet, one looks real: a side question made into a branch can get Bypass for the wrong CLI). Builders CX1 (daemon, L5, `v020-CX1`) and CX2 (app, L4, `v020-CX2`) prove each with a failing test, then fix; first parts due 20:10. Third Codex review (its driver, approvals, folders) runs. Codex 5-hour window 46 % used, resets 23:41; week 7 %.

- 18:56, owner: Codex quota about half reviews, half testing (so far about three quarters reviews): "comprehensive testing, give it actual difficult workflows to try to use clerse for ... really stress test most features". No new review before the reset at 23:41, then one, the rest for tests. The test agent works through real projects in the app and keeps a table of features tried in `.runs/tmp/CX/FINDINGS.md`. The real Claude sessions after 20:00 get the same workflows. Open questions to the owner: up to $3 per test process (plan: $0.50); `touch` of claude2's `settings.json`.

- 18:58: shadow merged (`6d12b109`, 2,999 tests, click-through 10 of 10). Third Codex review: eight candidates in the Codex driver and approvals (`review/3.md`, one the same as before); builder CX3 (L7, `.runs/briefs/V-CX3.md`) starts after 20:20, when this account's 5-hour window is new (81 % used; tonight's parts need the rest).

- 19:05: CX1 part 1 on main (`0f4e68aa`: five confirmed faults and one more). V8 (`ec277d2f`) in the check. The real Codex sessions found two faults: typed text (queue, drafts) is lost when the app closes (brief `V-CX4.md`, L13, after 20:20 and after CX2's part 1), and a Stop between `turn/start` and `turn/started` is refused by Codex and not repeated (part 0 of `V-CX3.md`).

- 19:15: on main: V8, CX1 parts 1 and 2, CX2 part 1 (12 of Codex's 16 candidates of the first two reviews confirmed and fixed, none refuted), C2 (cleanup, second part). Open of the 16: a hung CLI outlives a killed daemon (own job after 20:00), and CX2's part 2 (three) runs. At 20:00 start: CX3 (`V-CX3.md`, L7), CX4 (`V-CX4.md`, L13), the hung CLI, C2's next files (`derive/mod.rs`, `state/daemon.rs`, `theme/components/window.rs`, others in its report). Owner to decide at the end (C2): `purge_deleted` (only tests use it), `aside.cancel`, `attachment.get`, protocol fields the app never reads, `docs/media/OG-LOGO.PNG`, tapes `ask`, `deny`, `fork`.

- 19:40, owner: "one process may use up to 10$ also ok on the touch test if its safe". Long real Claude sessions go through `.runs/bin/real-claude-long` ($10 for one process, never more than what is left of the run's $50; `--left` prints it). Touch test: `~/.claude-2/settings.json` is a regular file; only its time is set, contents neither read nor changed, and the old time is put back.
- 19:30: CX2 parts 2 and 3 on main (`f36428b5`, 3,032 tests): 15 of the first 16 candidates fixed, two typing faults of the app sessions fixed.

- 19:50, owner: feel first now ("could we focus more on that for now then purely on speed and reliability afterwards"): FEEL1 (chat, L5, `v020-FEEL1`) and FEEL2 (Hub, pages, last animations, L13, `v020-FEEL2`) run, feel expected done about 21:30; CX4 moves to L4 (about 20:20), then only reliability and speed.
- **Owner, 19:52, to do before the end (23 Dec evening, after the last feature change; phase 5):** go through the feature map (`docs/artifact/map/map-data.js`) thoroughly: every feature against the app and the parity list (`.runs/tmp/E/data/parity.toml`), `in`, `ver`, text, missing features, planned ones that are done, outdated pictures and demos (`pictures/capture.cjs`, `map-demos.js`); then `docs/README.md`, republish with the Clerse Artifact.

- 20:00 review (owner): reliability is furthest behind for its weight (about 90 %), speed 87, cleanup 70, feel 97 with the new findings of real use. Running: FEEL1 (L5), FEEL2 (L13; part 1 in the check), H4 (L15: allocation counts rose 8 and 11 %, not merged; by 20:35 or tomorrow), F22 (L7: coloured output freezes the app, must-fix, by 20:40), CX sessions with the fakes. Start at about 20:20: CX4 (L4, typed text kept over a close), CX3 (L12, Codex driver and approvals); at 21:10 on claude2: CX5 (L7 after F22, hung CLI), long real Claude workflows; C2's last files and more reliability after 21:30.

- 20:32: on main `9d8799f2`: FEEL1 (all), FEEL2 part 1, H4, CX3 part 0 (Stop before `turn/started`); in the check: F22 (coloured output froze the app: 23 s -> 0.4 s, debug), FEEL2 part 2. Running: CX4 (typed text over a close), CX3 part 1, FEEL2's last part, RC (real Claude workflows, `.runs/tmp/RC/FINDINGS.md`, from 21:12), CX sessions.
- For the owner at the end: questions can only be denied or opened in the Hub's Waiting list, as designed (answer there too?); Codex: a card for each `git commit` (sandbox keeps `.git` read-only) and for each `agent_result`; 26 chats stand in one column; edits made by a script show no diff; own messages are shown as typed, without Markdown (as in the artifact).

- 20:40: tonight's build is `ede16ac5` (code): behaviour pass and release build (`prepare.sh`) run; then `night.sh --dry`. On main since 20:32: F22, FEEL2 part 2 ("Other…" on question cards, clicks in the box), CX3 part 1 (four approval faults). Review of the permission changes by claude2 at 21:12 (`.runs/briefs/V-REV6b.prompt.md`, answer `.runs/tmp/REV2/K.md`; move `wt-rev` to main first). CX5 (L7) works on the hung CLI.

- 21:16: release builds of v0.1.0 and `ede16ac5` done 21:14 (`profile full`), rehearsal `night.sh --dry` runs. Main `3a2acc2d`: CX3 part 2, CX4 (typed text kept, ADR 0036), CX5 (guard process, ADR 0009), FEEL2 part 3. Reviews K (permissions: no must-fix, 8 small) and L (stored data: 4) read. Running: CX2's agent on L1-L4 (fixed on `v020-NOTES`, L12), then K1, K3, K4, K7, K8, F35, F36; CX3's agent on F7 (**confirmed with the real CLI: a held-back hook comes in when the user's settings file changes**; L7, `v020-K`), then K2, K5, K6; FEEL2 on F34 (**an unsent branch cannot be selected again, words go into the main chat**; L13), then questions with several answers, then "Third look"; H4's agent on F31 (a long chat jitters for ever; L4, `v020-F31`); RC (real Claude) and CX (Codex/Claude moves) test.
- Asked the owner 20:43, no answer yet: how many chats may reply at once (2 now, 12 proposed); questions without a deadline.

- 21:36: main `d7d0aa82`. Merged since 21:16: F34 (branch without a message), F7 (**closed, confirmed with the real CLI**, matcher `"*"`), K2, K5, K6, all of REV2/L and the rest of REV2/K, F35, F36. K3 decided: after an undo that parts a window the new one runs in Auto (test expects it; ADR 0023 says otherwise: tell the owner). Running: H4's agent F31 (L4), FEEL2 several answers, then F37-F40 and "Third look" (L13), new builders: tables in replies + model picker order (`v020-TABLE`, L5), changes lost with the connection (`v020-RESEND`, L12); RC long real Claude chats; CX tries the note fixes in the app. Budget guard `.runs/bin/real-claude-long` corrected (running chats were counted twice; `REAL_CLAUDE_CAP`). Rehearsal of the measurement still runs.

- **22 Dec 23:14.** Main `2a202c05` (3268 tests, click-through 10/10): Claude's answer after its own agents (proved with the real CLI), a stopped message behind a report goes along, only the user's click sends Bypass, a click answers its own card and keys the selected chat, Escape answers none, Retry runs on what the box shows, typed words wait for the new window, compaction shown, a chat reopens where it was left, failed agents count as failed. Reviews P (`REV2/P.md`) and Q (`REV2/Q.md`): Q1, Q2 (question cards) and Q3 (Retry and the folder question) are must-fix and with FEEL2 and TABLE; LONG (memory after 100 chats 18 to 4 MB, a send in a long chat 43 to 10 ms) is about to enter the check. Real Claude: 42-message chat lost nothing of the user's; $7.31 in all from tester RC; what is left for the morning stands at the end of `.runs/tmp/RC/FINDINGS.md`. All ends 01:40, `night.sh` 02:00.

- 00:03 on the 23rd: main 6e51b640 holds everything finished so far (five parts at 23:53, display fixes at 23:57, notes, undo of a cleared queue and kept picks at 00:01). With builders: the eight findings of Codex review 4 (lanes L12 and L7, until 01:10), the feel list (L13, until 01:15). Codex tester at work until 01:37. Behaviour pass on 6e51b640 runs. Then 01:45 to 01:50 everything stops, 02:00 `.runs/tmp/BENCH/night.sh ede16ac5d8d4c2589984641e2752f98018d360c8`. Work for 04:00: `.runs/tmp/MORNING.md`.

- 00:16 on the 23rd: main c78a37f8 (Codex review 4 findings 5 to 8, 3110 tests; last feel part, 2092 tests). Still building until 01:10: findings 1 to 4 (L12, `v020-REV4A`) and F57, the old model after a chat moved in another window (L4, `v020-F57`). Decided by the owner at 00:13: both changes to "Always allow" (item 12 of `.runs/tmp/MORNING.md`), built from 04:00. No question to the owner is open.

- **Rule from the owner, 00:36 on the 23rd:** when this account's week reaches 95 %, claude2 takes over most of the running of the speed measurements and the builds (`.runs/run3/launch`, Opus 5.6; `.runs/tmp/BENCH/README.md` has every command). This session then only merges to main, decides and answers the owner. Real Claude, Codex and compile limits stay the same.
- 00:36: main db942057 has all eight findings of Codex review 4 and F57. Behaviour pass 164 of 165, the one failure (C9) was its measurement, corrected in dev/scripts. **The 02:00 comparison measures `db94205761918cb55c952c189608f4d283d2a376` if its build is in `.runs/tmp/BENCH/new/INFO`**, else ede16ac5 (copy in `BENCH/new-ede16ac5`). Until 01:36 free tests: soak, two windows, break.

- 00:48: no agent, Codex or claude2 job runs. Free tests on db942057 until 01:36 (logs `.runs/logs/{SOAK-0035,BREAK-0035,night-dry-0040}.log`; two windows 5 of 5). **The 02:00 comparison starts by itself** from a background command (log `.runs/logs/night-0200.log`): do not start a second one; before 01:50 read the rehearsal's Trouble list (`.runs/tmp/BENCH/results/1223-0035-night-dry/summary.md`) and end everything else. From 04:00: speed findings first, then `.runs/tmp/MORNING.md` with the owner's rule for rare faults (only lost work, unapproved actions, a stuck app).

- 01:18: rehearsal of the comparison ran to the end, no script error. Endurance: flat but for the idle CLI processes of deleted chats (bounded by 4 GB / 1 hour). **break.sh: 135 of 193 cases failed**: the app waits 0, 1, 2, 4 ... 30 s before it connects again when connections hold under a minute, also when the daemon was only restarted (26a0ce6a); words stay in the box, nothing lost. First thing to fix at 04:00 (`.runs/tmp/MORNING.md`), then break.sh 30 minutes again. The 02:00 comparison is not touched by it.

- 03:28: **the first comparison is done** (02:00 to 03:26, `.runs/tmp/BENCH/results/1223-0200-night/summary.md`, valid): 9 of 31 goals met, 2 unclear, 20 not; v0.2.0 costs a half to an eighth of v0.1.0's CPU per frame, frames are 8.2 to 8.4 ms apart except zoom (9.29), first frame after a start 37 against 61 ms, message seen after Enter 52 against 93 ms, daemon idle 10.0 against 6.9 MB. In work until 05:50 (briefs `.runs/briefs/M-*.md`): ZOOM2 (L7), CONN (L12: reconnect, idle processes of deleted chats), ALWAYS (L4, xhigh), by claude2 QWAIT (L2) and FRAME (L13). Last merge 06:30, then the release build, second measurement 07:15.

- 23 Dec 05:00: on main since the last note: ROBUST and ZOOM2 (79a0a72f), INPUT parts 1 and 2 (dc07a33e). In the merge check: INPUT part 3 and CONN's last commits together. Then in this order: GUARD (by 05:25), ALWAYS (05:40, merges GUARD itself), ZOOM2 with FRAME (05:35, one builder solves the conflict in gpui's scene), PROOF (05:50, test scripts). claude2 is at its limit until 08:22; its two jobs are done or handed over. Last merge 06:30, release build 06:45, everything stops 07:00-07:15, second measurement 07:15-08:45, the comment branches after it. Codex's review 5 (8 faults of tonight's changes): 1, 2, 3, 4, 5, 6 fixed, 7 with ALWAYS, 8 with ZOOM2.

- 23 Dec 05:58: everything for the second measurement is on main (38b7bce8). Codex's reviews 5 and 6 (16 faults): all fixed. Behaviour pass of ea9769dd: 165 pass, 0 fail; running now on 38b7bce8, with the rough-handling pass (15670053, until 06:12) and the release build (`BENCH/prepare.sh 38b7bce8`, log prepare-final2.log). Then `night.sh --dry 38b7bce8 --again startup,drag`, everything stops at 07:10, `night.sh 38b7bce8 --again` 07:15-08:45. After it: zoom comparison main against the spread redraw (`.runs/tmp/BENCH-S/run.sh --only zoom,tiles-20,tiles-200-far`, old = BENCH/new, new = BENCH/new-spread), an owner's decision about four drawing limits; both real Claude retests (RC); the comment branches.

- 23 Dec 06:15: the comment review of all code and scripts is on main (5c707b5c, the same code as 38b7bce8, the version that is measured; 26,000 comment lines in .rs to 7,301). Release build and trials of both measurements done. Rough-handling pass on 15670053: 308 pass, 1 fail ("no frame within 10 s", app or check: being looked at). At work until 06:55: lost answers (L14), three small Codex and folder faults (L12), that check (L2), the evidence page's data. 07:05 silence, 07:15 `night.sh 38b7bce8 --again`, 08:45 `BENCH-S/run.sh --minutes 10 --only zoom,tiles-20,tiles-200-far`, 08:50 the real Claude retests (RC).

- 23 Dec 06:32: all of the night is on main (85fe3dd0). The second measurement begins now, not at 07:15: `night.sh 38b7bce8 --again --end 08:00`, then `BENCH-S/run.sh --minutes 10 --only zoom,tiles-20,tiles-200-far`. Nothing else may run until both have ended. After that: `.runs/tmp/DAY.md` (order of the day, work orders in `.runs/briefs/DAY-*.md`).

- 23 Dec 07:46: second measurement done (06:29 to 07:34, 12 rounds, no trouble; `BENCH/results/1223-0629-again/summary.md`): 11 of 31 goals met (was 9 and 2 unclear). CPU per frame zoom 1.71 to 0.72 ms, 20 windows 0.48, drag 0.63, reply 0.69; start 36.0 ms; 20 windows add 9.3 MB; daemon idle 10.1 MB (v0.1.0 6.9). Zoom gap p95 9.32 ms, unchanged. Zoom comparison (`BENCH-S/results/1223-0735`): the spread branch gives 9.33 to 8.83 ms for 19 % more CPU per frame (0.73 to 0.87) and four higher limits, still over 8.73: my advice is no, the owner decides. "No frame within 10 s": not in the release build (29 ms at most).
- 07:46: at work: L14 app faults, L15 daemon faults, L13 speed of a frame, L5 check against excuse comments. 08:21 real Claude retests (RC).

- 23 Dec 08:52: on main since the measurement: picked and pinned files, daemon faults (power cut, unread output), the check against excuse comments and the one for the layers, daemon tidy-up, the feature map (NOT published yet: evening). In the merge check: a Stop that could not read the database says so. Real Claude: ask rules 16 of 16, Stop with two agents, report after Bypass to Auto 4 of 4 (all passed; ledger 12.09 for v0.2.0, most of it caps; 15 processes left in `real-claude`). Rough handling: debug build 189 of 190 (long_thread, debug only), release build 135 of 135. At work: L14 UI tidy-up, L15 Retry in side windows, L13 speed of a frame, claude2 (L12, `M-SMALL`) small faults. Next: Codex review of the day's changes after 09:42.

- 09:51 (23 Dec): **the owner is happy with the speed (the 10x goals were only there to keep the work going): no more speed work. The whole run is paused** until they give their updates; helpers stop at the next good spot, nothing new starts, no merge. The hourly speed review is off (cron e42780fa deleted). Main is e225d5ef, version 0.2.0. claude2: 5-hour limit used up until 13:20.

- 09:59 (23 Dec): **the owner marks feel as done for this run**, speed is done too. Left: reliability (five fixes of v020-KNOWN to merge, four findings of Codex review 8, last tests on the release build), a last cleanup pass over what was merged after 08:47, the feature map, the package, the report. Still paused, waiting for the owner's updates.

## Facts that later rows need
- After F1: P5 filters `node_created` / `node_updated` on `content.agent_id` (only `node.list` hides agents' chats), rereads `agent.list` after a /clear
  detach; nothing writes `child_node_id` or `stuck` yet. P6: a parked process is still killed when one of its shells ends, with its other shells;
  background agents are marked over at their turn's end. P4: `turn.restore` exists, the UI has no undo of a retry; counter and docks go by tree
  shape, not `branch_of`. P11b: "Restart now" sends `force`; `daemon.version` has no shell count. D6: no event when an agent's effective mode
  changes with its parent's. UI: thinking and `turns_without_cost` are not drawn. `PillTone::Plan` goes in P7.
- **Tapes to record again after F1** (no `allow`, no tool `kind`): `stream-allow`, `deny`, `fork`, `hub-allow-rules`, `ask`, `hub-archive`, `hub-collections`,
  `hub-cost`, and `long-stream` with `clerse-tape synth`. How: fake CLI with `FAKE_CLAUDE_DELAY_MS=40`, `clerse-tape record`, then `drive`.
- C: CLAUDE.md layout (`agents`, `accounts`) and its hard rule on modes must say what ADR 0023 decided (Auto is the default, Bypass only by the user's pick).
- S: the breathing dots (`motion::pulse` in tabs, agents, plans) render their whole chat every frame; F5's `live` element draws them alone.
- 01:05: sccache hung on requests and held compile slots; `cap-build` and `cap-run` switch it off (`RUSTC_WRAPPER=`). The owner's setting is untouched.
- D4: account 1 has no settings folder of its own and inherits `CLAUDE_CONFIG_DIR` from the shell that starts the daemon, which can be the other login.
- H: a turn Claude starts by itself within 3 s of a result is written onto the finished reply today; F2 step 4-5 closes it, H checks it.
- "Edited 3 files" opens the left read panel in the artifact, it does not unfold inline (REF): check P8's part d against it.
- Claude CLI: when a background shell ends, the CLI starts a paid turn by itself. The artifact waits for "Tell Claude" (P6, F2 must hold it).
- Claude CLI: interrupt, mode and model work in a live process. Thinking text needs `--thinking-display summarized`.
- Codex: interrupt leaves the running command alive as a background terminal; D1a ends what the stopped turn started.
- S: a pending approval wakes the daemon once a second (wall clock, so that sleep counts); one timer that counts sleep would do.
- P4: when only the UI loses a fork mark, a draft sent there can take the chat's main place while the daemon keeps it a branch (`derive/`).
- P4: "this chat was named in its tab" is lost on a restart (the Chat tab says "Chat" again); it needs a protocol field.
- P4 or V: a file edited twice shows its total counts, but its row opens only the first diff (the artifact opens one combined diff). The
  tool line's +/- counts stand at the right; the artifact has them after the title and the time at the right. Opening a diff can push the
  open file panel partly under the rail.
- V: gpui draws nothing for a shadow with zero blur, so `focus_ring()` and the flash ring in `window.rs` are probably invisible.
- P3b: tab dragging starts at the free end of a stack's row today; tab hits are in `ViewsWinHit`. In very narrow sections symbols can cover the title.
- P4: the branch window's delete button goes (owner, 2026-12-21; hidden in the artifact).
- P4: a deleted branch's card stays but its diff or output is gone; the artifact keeps the content.
- D1: keep the `Connection` alive (dropping it ends the process); `answer(thread, ask_number, answer)`, never save ask numbers; offer Allow only if
  `Ask::can_allow` (for edits without a diff the connection does not enforce it: the driver must); `ChildStart` can repeat; `Opened::access == None`
  must not be shown as Auto.
- D1: ask about the folder before `thread/start` (it marks it trusted), together with P11's repo settings question. An async question is
  answered by the next user message. After `TooSlow` interrupt the turn; after a timed-out interrupt decide on `kill()` (ends every
  chat of the process). Make `codex` private in `lib.rs`. Add the folder, bin and fixtures to CLAUDE.md's layout.

## Real spend
See `docs/status/cost-ledger.csv`. Codex: 14 short turns (CAP). Antigravity prompts: 3 of 3 (17:28: one whole turn right; two met the used-up weekly quota).
