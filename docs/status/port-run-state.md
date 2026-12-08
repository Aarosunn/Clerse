# Port run state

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
| H5 archived restores on send | todo | H1 | | | |
| H6 Waiting list | doing (lane A) | | | | |
| H7a Settings shell + Daemon | done on lane-b (823d2aa, 5c2aa73; merges to main at a lane-A boundary) | | | | |
| H7b always-allow rules | doing (lane B) | H7a | | | |
| H7c Usage | todo | H7a | | | |
| H7d Cost | todo | H7a | | | |
| H8a new canvas folder-first | todo | | | | |
| H8b Hub undo, daemon card, V010 §9 | todo | H4a | | | |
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

