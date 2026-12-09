# Port run state

> Night 1 ended after part H (2026-12-08). Part C continues in `docs/status/port-run-2-state.md`
> (plan `docs/plans/port-run-2.md`); the C rows below are kept as night 1 left them.

The one source of truth for `docs/plans/port-run.md`. Status: todo / doing / done / stuck / blocked by <id>.
Re-read the plan's Rules and Watchdogs at every batch start. Calls = judgement calls made (one line, for the owner).

| Batch | Status | Depends on | Commits | Shots | Calls / notes |
|---|---|---|---|---|---|
| B1 e2e-fake without Read mode | done | | bfc88eb, 5750212 | B1-e2e-plan.png | e2e passes headless (peak 178 MB). It exposed 2 UI bugs, fixed with tests: follow-tail dropped when a turn started; culling ignored scroll offset. Pre-existing, not fixed: a reopened chat shows its top, not its tail. 678 tests |
| B2 real tier: helper, ledger, $50 stop | done | | 2ef2baa, eabefd8, c467406 | | Real tier in `crates/clerse-daemon/tests/real/`; every real claude goes through `scripts/claude-capped.sh` (--max-budget-usd 1 per process, process cap, stdout kept); ledger rows are true spend read from the kept stdout; a provisional reserve row covers killed runs. 1 real run, $0.006. 714 tests |
| B3 shot.sh pointer support | done | | f6c4cbb, 666309c | B3-e2e-view-held.png, B3-hover-chip.png | `SHOT_POINTER` steps (hover, click, dblclick, drag, mid-drag `shot`). swaymsg cursor cannot reach gpui on a headless seat, so a stdlib Python virtual-pointer client (`scripts/lib/virtual-pointer.py`) drives sway; e2e now drags a View and checks the saved delta exactly. 714 tests |
| B4 sanitizer + real captures | done | B2 | 3ac526a, 45ef9a0, f5df688, 9e81f81, 93bedc9, aef4c03, b6018db | | Sanitizer + free scan (no home/user/mcp names/tokens/billing state); recorder on the real tier; 2.1.339 captures: subagent (`Agent` tool, parent_tool_use_id, task_* system lines, no effort field), modes auto/plan (auto ran Write+Bash with no prompt; plan answered on Sonnet with --model haiku), /clear = new session in-process (cost restarts), aliases (fable = claude-fable-5-2, API accepts it), task tools never prompt. Findings in `fixtures/claude/README.md`. Real spend $0.68 (fable turn $0.51). 754 tests |
| B5 memory baseline | done | B1 | e65e413 | | `docs/status/memory-baseline.md`: largest peaks clerse-ui lib tests 222 MB, whole gate 306 MB, e2e 187 MB, app shot 167 MB (cap 4 GB). Fable review fixes applied by the coordinator (unit wording, two-rule guidance, re-measure commands) |
| H1 delete old Hub screens + migration | done | | b8f6c41, d737d7a, 072671c, 188bc13, 9b7520d | H1-preview.png, H1-rust.png | Palette, rail Search, Organize, Suggested, chips, details card, Starred, Trash gone; Recent/Archive; dd archives; open from Archive does not restore. Protocol: Trashed/starred/trashed_at/include_trashed removed (serde alias reads stale "trashed" as Archived); migration 0017. Launch opens the first non-archived workspace. Rust still shows the old sidebar/list look (H2b/H3). 732 tests |
| H2a collections store | done | H1 | 8ba37f6, e102994, 3e02eb8, d5fbe36 | | Migration 0018: `collections` (Inbox id 1, soft delete, `sort_order` so restores land between their old neighbours in any order); `collection.list/add/move/delete/restore`, `project.update {collection_id}`, `collections_updated` to every connection (all connections now hear "to all" events without subscribing); typed `ErrorCode`; migrations run with FKs off and refuse any new dangling key (set compare). Change+emit serialized by one App mutex. 751 tests |
| H2b sidebar | done | H2a | 45f142e, f8b6c44 | H2b-sidebar-preview.png, H2b-sidebar-rust.png, H2b-icons-hover-preview.png, H2b-icons-hover-rust.png | Sidebar per menu.js: New, Recent, Archive, collections with counts, New collection + slide-in/out name field, Waiting, Canvas, daemon card, `[` collapse 240↔68 with hover pill, ctrl-h focus + j/k, `<<`/`>>`, `d d` delete (toast + undo from the daemon's answer; rollback on refusal), toasts 2.2 s. Refused calls on the Hub show as toasts. Not built: pill reveal/glide motion. Geometry matches preview to the pixel. 777 tests |
| H3 list | done | H1 | d3fb37e, 26c28a1, d782540 | H3-recent-preview.png, H3-recent-rust.png, H3-narrow-preview.png, H3-narrow-rust.png | Five columns fitted like menu.js tableFit, Today / This week / Earlier at local midnight (jiff; zone re-read on Hub open), live pills (waiting wins; running from the oldest streaming reply), name-only `/` filter, empty states, idle Hub redraws each minute. New `project_activity {project_id, running_since}` broadcast keeps other canvases' running pills true. Column sort and chat-title search removed. 799 tests |
| H4a yazi marking | done (reviewed; fixes 5bb988a) | H2a, H3 | 652f1c9, 3e2d3c6, 85dab14 | H4a-range-preview.png, H4a-range-rust.png, H4a-archive-toast-preview.png, H4a-archived-rust.png | space / v / x / p / `d d` over the marked set per menu.js; new atomic `project.update_many` (one undo entry per action); busy canvases kept (UI decides from the pill source); marks/cut held by canvas id; a location change keeps a live range as marks (preview keeps a row-number range: looks like a bug); after `d d` the cursor stays on its canvas. Not built: destination count pulse. 816 tests | H4b drag onto a collection | done (reviewed; fixes 5bb988a) | H4a, H2b | ae6879d | H4b-over-preview.png, H4b-over-rust.png, H4b-dropped-preview.png, H4b-dropped-rust.png | Drag rows (Recent, collection view; not Archive) onto sidebar collections incl. Inbox and the icon sidebar; same `move_to` as `p` (one update_many, one undo); dragged set held by id; gpui 2 px threshold; small name-pill ghost. 826 tests |
| H5 archived restores on send | done on lane-c (818d4fc; claude2 Opus, 836 pass); merged to main d1b068d | H1 | | | |
| H6 Waiting list | done (7e1ab4d, b6890b6, a0c7ae1; reviewed R-A1; fixes d6c24e4, 452a935, 42e500a) | | | H6-list-rust.png, H6-list-preview.png, H6-open-rust.png, H6-open-preview.png | |
| H7a Settings shell + Daemon | done on lane-b (823d2aa, 5c2aa73; merges to main at a lane-A boundary) | | | H7a-daemon-rust.png, H7a-daemon-preview.png | |
| H7b always-allow rules | done on lane-b (ebc10f9, 9ba3838, 8e7aaeb; review grouped with H7c-d); merged to main d1b068d | H7a | | H7b-permissions-rust.png, H7b-permissions-preview.png | |
| H7c Usage | done on lane-b (2d618c2, 2da3996, 3135b83; Neon; review grouped H7b-d); merged to main d1b068d | H7a | | H7c-usage-rust.png, H7c-usage-preview.png | |
| H7d Cost | done on lane-b (9250cd9, 1852f18, 02f9189; Neon, 856 pass); review R-B1 H7b-d (claude2 Opus) running; merged to main d1b068d | H7a | | H7d-cost-rust.png, H7d-cost-preview.png | |
| H8a new canvas folder-first | done on lane-c (2cf27cb; claude2 Opus, 847 pass, e2e ok); review R-C1 (Neon xhigh) running; merged to main d1b068d | | | H8a-new-rust.png, H8a-new-preview.png, H8a-existing-rust.png, H8a-existing-preview.png | |
| H8b Hub undo, daemon card, V010 §9 | done (811264f, 87b0bb9, b368a99, 75246ce, e6c3592, fe93906, 47cc10e; claude2 Opus $7.94, 949 pass, e2e ok; split by Neon, every tree clippy-clean); reviewed R-H8b (Neon xhigh, fix-then-ship, 3 majors; fixed in Hfix) | H4a | | H8b-list-undone-rust.png, H8b-list-undone-preview.png, H8b-sidebar-daemon-rust.png, H8b-sidebar-daemon-preview.png | |
| Hfix final-review fixes | done (b737501, 9846aba, 8090945, f4a1d7d, 3a3a921, 4f28ddc, eafc642; Fable final review 6 items + R-H8b 6 items; claude2 Opus $4.31, 957 pass, e2e ok; split by claude2 Sonnet); reviewed R-Hfix (Neon xhigh): ship, 2 minors + 1 nit → HUMAN.md | H8b | | Hfix-waiting-rust.png | Waiting u/ctrl-r never reach the Hub stack (deliberate change); list ? sheet modal; lost undo steps dropped; always-allow names the tool; stop skips resume-miss retry |
| C1 rail | todo | H1 | | | |
| C2a Add menu | todo | | | | |
| C2b Note editor | todo | C2a | | | |
| C3 composer + menu | todo | | | | |
| C4 keys sheet | todo | | | | |
| C5 chat default size | todo | | | | |
| C6 resize | todo | C5, B3 | | | |
| C7 reset size | todo | C6 | | | |
| C8 drag chat | todo | B3 | | | |
| C9 drag carries section | todo | C8 | | | |
| C10 overlap push-down | todo | C9 | | | |
| C11 Section button | todo | | | | |
| C12 full screen | todo | | | | |
| C13 branch placement + hover icon | todo | | | | |
| C14 Tidy tiles Views | todo | | | | |
| C15 Views list popup | todo | | | | |
| C16 btw history list | todo | | | | |
| C17 hover radials | todo | C15, C16 | | | |
| C18 retry/edit switcher | todo | | | | |
| C19 descriptions on request | todo | | | | |
| C20a slash_commands in protocol | todo | | | | |
| C20b slash menu + natives | todo | C20a | | | |
| C21 /clear | todo | C20b | | | |
| C22 @file | todo | | | | |
| C23 permission modes | todo | B4 | | | |
| C24a subagents parser/protocol | todo | B4 | | | |
| C24b subagent strip | todo | C24a | | | |
| C24c subagent directory + drop-down | todo | C24b, C12 | | | |
| C25 Progress tab + link chain check | todo | | | | |
| C26 tapes for new flows | todo | | | | |
| C27 deny note + per-branch tasks | todo | | | | |
| C28 verify pass | todo | | | | |

## Log
(one line per resume, stop or watchdog event; per-step heartbeat goes to `target-port-run/heartbeat.log`)
- 2026-12-08 01:26 run start (session 1): baseline 673 passed / 2 ignored (test peak 306 MB); MemAvailable 18 GB, disk 46 GB; preview server `port-artifact-http` on 8740; morning page artifact 511c3f1b; cap wrappers in `target-port-run/bin/`.
- 2026-12-08 03:47 usage limit hit. B3 built (uncommitted in tree: .gitignore, ADR 0002 note, scripts/shot.sh, scripts/e2e-fake.sh, scripts/lib/) and Fable-reviewed; findings in `target-port-run/logs/B3-review.md`. Resume: relay findings to a builder, fix, re-gate, commit per `target-port-run/logs/B3-commits.md`; then B5, B4, H1 (briefs ready in `target-port-run/logs/`).
- 2026-12-08 04:31 resumed after usage reset (session 1 continues); B3 review fixes next.
- 2026-12-08 06:10 part B done; end-of-B `scripts/e2e-fake.sh` passed (peak 1.1 GB on the first run after a build; baseline 187 MB, B1 saw the same cold-cache peak).
- 2026-12-08 10:55 owner: run ends after part H (H8b + end-of-H e2e-fake); part C is a later run.
- 2026-12-08 11:00 owner: two lanes until H ends. Lane A on `main`: H3 → H4a → H4b → H8b. Lane B in worktree
  `target-port-run/wt-B` (branch `lane-b`, target dir `target-port-run/target-B`, -j 6, rules `target-port-run/LANE-B.md`):
  H7a → H7b, H7c, H7d → H6 → H8a → H5. Sonnet builds the small batches (H7b-d, H5); Haiku takes preview shots ahead.
  Lane B commits are cherry-picked onto `main` only when main's tree is clean; `lane-b` then rebases onto `main`.
  Reviews: one long-lived Fable reviewer per lane, resumed per review group (A: H3 · H4a+H4b · H8b; B: H7a · H7b-d ·
  H6 · H8a+H5). Disk guard: lane B stops under 15G free.
- 2026-12-08 12:40 merge flow: lane-b is rebased onto main in wt-B (lane B resolves conflicts there), then main fast-forwards to lane-b at a lane-A boundary when the root tree is clean.
- 2026-12-08 14:50 rebalance: lane A takes H6 then H8a (on main) after the H4 review fixes; lane B keeps H7b → H7c → H7d → H5. H8b runs last, after lane-b is merged into main, so its V010 §9 rewrite covers everything.
- 2026-12-08 15:10 owner: route builders and reviews to the owner's second Claude account (`target-port-run/bin/run-c2`, Sonnet/Opus) and Antigravity (`target-port-run/bin/run-agy`, Gemini 4 Neon; also Claude models on its own quota) to save this session's usage; one Fable review of all of H at the end. Both launchers smoke-tested (allow lists; rm/destructive git refused).
- 2026-12-08 15:40 external agents run with bypass (owner) + deny lists (hold under bypass, tested) + `target-port-run/bin/watch-agents.py` (kills on rm -r/destructive git/credential paths/writes outside repo; tested); HEAD saved as refs/port-safe/<name> per launch. H7c on agy Neon high.
- 2026-12-08 15:50 owner: no Claude models on agy (Gemini only); external accounts first, this session only when both are out; `target-port-run/bin/run-retry` waits for a usage reset and resumes the same conversation (LIMIT/RETRY/GAVEUP in logs/watch.log). Routing: builders H8a on Neon high, H7d/H5/H8b on claude2 Opus (or Neon when claude2 is limited); group reviews on Neon xhigh read-only; one Fable review of all H here at the end.
- 2026-12-08 15:22 lane C (worktree target-port-run/wt-C, branch lane-c, target-C, -j 4, MemAvailable >= 6G guard; rules target-port-run/LANE-C.md) so claude2 is not idle: H5 there on claude2 Opus via run-retry. H8a brief written (Neon, after H6).
- 2026-12-08 15:55 H5 done on lane-c (818d4fc). H8a moved to lane C on claude2 (free now; Neon on H7d, lane A on H6). Launchers now write DONE at process exit (claude -p emits a result while background work still runs); external prefix requires foreground builds.
- 2026-12-08 16:05 H8a committed on lane-c (2cf27cb, squashed: commit 1 alone would not build). Open: restored-by-folder-pick canvas keeps its old Recent position (no restored-at field) → H8b decides. Review R-C1 (H5+H8a) on Neon xhigh read-only.
- 2026-12-08 16:35 R-B1 (H7b-d, claude2 Opus) fix-then-ship → H7fix on Neon (lane B). R-C1 (H5+H8a, Neon) fix-then-ship → H8afix on claude2 (lane C), incl. restored_at migration 0020 (lane-b has 0019; resolve order at merge).
- 2026-12-08 16:45 H6 committed on main. Merge note: H6 copied H7a's keys sheet/large keycap/tildify (keep one copy), removed MenuScreen (lane B has one use), left Model.decided + fit.rs side-card param for the merge.
- 2026-12-08 17:05 H7fix on lane-b (3af84c4..307b2ae), H8afix on lane-c (ebc094a, 2793f3f, 3ce4cf4). MERGE-B (main→lane-b) on Neon. Then lane-c merges (0019 before 0020).
- 2026-12-08 17:20 H6fix on main. lane-b holds lane-c and main@d7f225f (merges bc9101f, 19b342b); merging lane-b into main now.
- 2026-12-08 17:35 lane-b merged into main (d1b068d; 944 pass, e2e ok). H8b started on claude2 Opus (root). Then: Fable review of all H, fixes, end-of-H e2e, morning page, PROGRESS, HUMAN, stop.
- 2026-12-08 17:20 RESUME NOTE (for a compacted coordinator):
  - Routing (owner): external accounts first. `target-port-run/bin/run-c2 <name> <sonnet|opus> <prompt> [workdir]` (claude2, bypass + deny list), `run-agy <name> <model> <read|edit> <prompt> [workdir]` (Gemini Neon only, no Claude models on agy), both wrapped by `run-retry c2|agy ...` (waits for a usage reset, resumes the session). Prompt = `target-port-run/EXTERNAL-PREFIX.md` + brief (builders) or `REVIEW-PREFIX.md` + scope (reviewers, READONLY=1 for c2). Reports: `logs/<name>.c2.json` `.result` / `logs/<name>.agy.json` `.response`.
  - Watcher: `python3 -I target-port-run/bin/watch-agents.py` (pid in logs/watcher.pid) writes KILLED/ALERT/STALL to logs/watch.log; launchers write DONE, run-retry writes LIMIT/RETRY/GAVEUP. Coordinator: Monitor `tail -n0 -F target-port-run/logs/watch.log` (re-arm every 30 min).
  - Now: H8b on claude2 Opus in the repo root, paused at claude2's 5-hour limit; run-retry resumes session 242abf83-bc09-45d2-81f3-9e7f1ac4790a at 18:02. When DONE: read report, commit per logs/H8b-commits.md, then launch Hfix (brief logs/Hfix-brief.md = Fable final-review fixes; prompt = EXTERNAL-PREFIX + brief) on claude2 Opus (or Neon high after Gemini's reset ~20:00 EST; Gemini 5h at 21%).
  - Then: a short Neon/claude2 review of H8b + Hfix (other family than the builder), fixes, end-of-H `scripts/e2e-fake.sh` on main, final morning page publish (target-port-run/page/build.py, artifact 511c3f1b-6a46-4a7b-ab79-9682601da2a2), PROGRESS.md record (night-1 section: H2b..H8b, external routing, reviews), HUMAN.md entries (owner calls listed in page/calls.md: plan flag on PermissionRequest, held answers lost on quit <5 s, lane-c dev DBs, scratch dirs and misnamed H8a shots to delete, worktrees wt-B/wt-C + target-B/C/t1 to remove, watcher/timers to stop), stop the loop.
- 18:20 H8b committed (7 commits). Next: R-H8b findings + Hfix brief as one fix batch (Neon high if Gemini quota, else claude2), claude2 review, end-of-H e2e on main, finish.
- 18:50 Hfix committed (7). End-of-H gate + e2e running on main. R-Hfix waits for Gemini (20:02). Open doubt for owner: undo matches answers by call equality.
- 19:25 RESUME NOTE 2: every batch is done and committed; end-of-H gate on main da36960: fmt ok, clippy clean, 957 pass / 13 skip, doc ok, e2e-fake all checks passed (peak 184 MB). Drafts written: PROGRESS night-1 record, HUMAN.md "Port run night 1" calls + cleanup, target-port-run/page/{progress.md,human.md,figures.json}, shot names in the H6/H7/H8a rows.
  - Waiting on: R-Hfix (Neon xhigh review of Hfix, `git diff 092de3f`), run-retry pid 2486222 resumes it at 20:02. Result: `jq -r .response target-port-run/logs/R-Hfix.agy.json`; DONE line in logs/watch.log.
  - If R-Hfix has a blocker/major: one fix batch on claude2 (`run-retry c2 <name> opus <prompt>`; prompt = EXTERNAL-PREFIX.md + brief), split into patches by claude2 sonnet (see logs/Hfix-split-brief.md; check `sha256sum -c` of a snapshot), commit, re-run gate + e2e. Minors/nits: list them in HUMAN.md instead.
  - Finish: `python3 -I target-port-run/page/build.py` then publish_files index.html + new shots (artifact 511c3f1b-6a46-4a7b-ab79-9682601da2a2, base version in target-port-run/page/artifact.json; set a "verdict" in figures.json); commit docs; stop helpers the run started (`kill $(cat target-port-run/logs/watcher.pid)`, `systemctl --user stop port-watchdog.timer port-artifact-http`, `systemctl --user reset-failed port-inhibit`), then edit HUMAN.md cleanup line to say they are stopped; ScheduleWakeup stop + TaskStop monitors.
- 20:20 R-Hfix: ship (2 minors, 1 nit, listed in HUMAN.md; no fix batch). Finish: morning page, docs commit, helpers stopped, loop stopped.
