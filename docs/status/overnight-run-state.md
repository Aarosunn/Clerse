# Overnight run 3 state (plan: docs/plans/overnight-run.md)

status: DONE
phase: all phases closed (0-6 + owner-added 5b functional acceptance)
session: de4f86aa-4d48-4241-91ee-e067307e7965 (target-port-run/run3/session-id)
rollback tag: pre-overnight-run = 05d3e59 (set 02:17)
worktrees: target-port-run/wt-1..4 (branches run3-1..4, target-1..4 seeded); watchdog timer run-watchdog started
briefs: target-port-run/run3/BRIEF.md (common, prepend to each batch brief) + target-port-run/run3/briefs/

## In flight
OWNER AWAKE AND STEERING since 11:46 (rebooted; no watchdog: this interactive session is the only orchestrator; jobs run in own units via target-port-run/run3/launch). Owner's rules for the rest: work heavily with agy Neon, never idle, claude2 for one lane, main-session quota only for small side checks. Integrated GPU stays the default (owner call flagged for the report).
- 12:00 merged OPT part 1 (7b96fe2) and REAL (f55e4d9; 24/24 real scenarios, $0.83 claude2).
- perf `mid` (wt-1, main f55e4d9): target-port-run/run3/perf/mid.{json,txt}; started 12:30 while lanes compile, so timings are noisy; re-measure quiet at each merge.
- SCOUT, agy neon-high, read-only, 12:30: ranked optimisation list -> target-port-run/logs/SCOUT.agy.json
- 13:25 agy Gemini 5-hour window hit 0% (three neon-high jobs drained 52% in 45 min; resets 17:30). OPT-A, OPT-B, DOCS stopped (A and B without a commit) and were superseded.
- OPT-A (UI memory), this session's Sonnet subagent, wt-2, 13:30 · OPT-B (frame speed), this session's Opus subagent, wt-3, 13:30 · OPT-C (start-up, daemon, build profile), claude2 sonnet, wt-4, since 12:40. Briefs: briefs/OPT-{A,B,C}.md + the scout list in logs/SCOUT.agy.json.
- DOCS merged (component-map.md, spec notes, report draft docs/status/overnight-run-report.md with TBD numbers). Still open for the end: PROGRESS.md run record, final numbers in the report.
- OWNER 14:30: functionality matters as much as optimisation. Optimising stopped; OPT-A/B/C all merged (c025010). Phase 5b (owner go).
- 15:35 state: full suite p4 on c025010: fmt, clippy, nextest 1644 passed / 13 skipped, doc OK; e2e FAIL at the gutter drag (four tiles in a row not saved).
- FUNC0 harness merged 7c9d03c: scripts/lib/live.sh, live-rows.sh (24 of 204 rows driven: 21 PASS, 3 FAIL), live-break.sh (18 cases), live-e2e-real.sh. Real paths not yet run.
- App findings so far (fake claude): M69 ctrl+c / Stop do not stop a turn waiting on a permission card; M70 queued text not sent at turn end (message lost); drag released outside the window not saved and not undoable; C2 % goes to 90% not 100%; e2e gutter drag.
- MERGED 16:42 GUTTER 93bc40c (session Opus): not an optimise regression; reopening the only chat did not re-fit the camera and the placeholder got a saved place; e2e script updated to current UI, sets CLERSE_GPU=any (Intel-only driver tears frames in headless sway; real display not checked). e2e green twice in lane.
- MERGED 16:46 FIXM a6939b2 (claude2 Opus): M69 stop on a waiting card, M70 (Enter ignored over a card; click into text box lost keys), drag released outside saved, % to 100. Its notes for the fix loop: debug build ~30 s behind a very fast stream under software rendering (check on release); section stops at the edge when dragged outside; gpui 0.2.2 panics if modifiers arrive before a keymap (seen on harness relaunch only).
- FINAL PERF (93bc40c, true release, median of 3, 17:00, other lanes lightly active). Files: target-port-run/run3/perf/after.{json,txt}, after-notrim.*
  UI RSS MB idle / long-chat / tiles-20 / stream / drag: baseline 285 / 336 / 303 / 305 / 287 -> after 22.2 / 27.1 / 34.6 / 33.7 / 18.2 (file-page trim on, the default) ; 46.1 / 50.4 / 61.0 / 49.6 / 44.2 with CLERSE_CODE_TRIM=off. Target one fifth (57 / 67 / 61 / 61 / 57): met in all five either way (tiles-20 without trim: exactly at the line).
  Start-up ms: 743 / 673 / 649 / 650 / 648 -> 168 / 111 / 157 / 138 / 124 (4.1x to 6.1x; target 2.5x met).
  Daemon RSS MB: 11.5 idle, 13.2 stream -> 8.1, 9.4.
  Render time per frame p50 ms: 0.18 / 0.13 / 0.41 / 0.14 / 0.15 -> 0.16 / 0.10 / 0.27 / 0.12 / 0.15 (1.0x to 1.5x; 2.5x NOT met; it was already well under 1 ms). OPT-B's stream CPU per frame 26.7 -> 13.8 ms is a different measure (whole-process CPU, fast profile).
- MERGED 17:28 ROWS-B 0564b35 (session Sonnet): 35 rows PASS, 5 FAIL (C1 zoom limits 0.25..3.0 vs 0.2..2.0; C18, C19, C32, C11 section drags / fold not saved, measured before the gutter fix), 14 unreliable headless.
- MERGED: FIX2 a504a49 (claude2 Opus: zoom limits 20-200%; C18/C19/C32/C11 were the test's fault, pass on a real chat; all 60 B rows have passed), FIX3 40c2c16 (claude2 Sonnet: failed command opens its View, margin icon opens one View, fan order, hover row spacing), FIX4 8d52ee0 (claude2 Sonnet, logs R3FIX4.*: project_updated on add to every connection + PROTOCOL.md, New chat placeholder moves/folds, stale "no projects yet").
- OWNER CALLS for the report: the icon column beside a reply is not on the UX page (kept); section stops at the window edge when dragged out (row C18 vs page disagree); gpui 0.2.2 panics if wl_keyboard.modifiers arrives before a keymap (inside gpui, seen once in headless).
- p5 suite (8d52ee0): fmt, clippy, doc OK; nextest 1657 pass, 1 FAIL (daemon two_chats_stream_at_once..., timeout: flake or 2-worker stall?); e2e-fake FAIL at retry press; real e2e run 1 FAIL at "/pl + Enter did not store plan".
- MERGED 18:49 E2EREAL 60c6c87 (claude2 Sonnet): live-e2e-real.sh passes on real haiku twice (run3/func/e2e-real-2, -3; $0.035 total incl. failed tries, ledger updated); found + fixed: resumed turn cost showed $0. Open from it: text/tool order in a reply (ORDER lane), btw status line cut without ellipsis, /pl + Enter picks a skill over /plan (owner call).
- MERGED 19:05 SUITE5 2b38dd2 (claude2 Opus): daemon test race fixed in the test (not a stall; 100 of 100 under load), e2e retry position, two hover-button bugs (buttons vanished when the pointer jumped onto them; hover keyed by index).
- p6 suite on 2b38dd2: ALL GREEN (fmt, clippy, nextest 1660 passed / 13 skipped, doc, E2E_OK).
- MERGED 19:14: ORDER 9fde02b (claude2 Opus: tool calls carry text_offset, reply drawn in order; status line ellipsis), ROWS-C c0853ba (Neon: 52 rows PASS, 0 FAIL; 24-min soak flat, 0 crashes).
- MERGED 19:20 BREAK1 c411285 (claude2 Sonnet; lane 5 branch is run3-5b, gate now uses the worktree's own branch): 15 cases PASS, 3 FAIL on debug (long_thread no frame 16-48 s after 400 turns; zoom_limits_stream lag; socket_removed after zoom, undiagnosed). --jobs=N added. Open: debug app lags on long replies -> LAG lane must measure on release.
- First real row run (run3/func/rows-real, stopped after 14 rows): 6 PASS, 8 FAIL, mostly steps assuming the fake's replies; M65 (/vim sent as a turn) and M62 (message not stored) may be real.
- 19:26 claude2 hit its 5-hour limit (resets 22:42): LAG and ROWSREAL stopped (superseded files touched). Laptop slept 19:30-21:20.
- MERGED: REAL2 2f73d09 (Neon: 25 of 26 real socket scenarios PASS on c0853ba; #26 crash recovery cut by the claude2 limit: re-run `python3 scripts/real-run3.py 26` after 22:42; results run3/real/results-final.md), ROWS-A 2ca7248 (session Sonnet: full pass on 40c2c16+A: 119 PASS, 79 NOT-AUTOMATED, 6 FAIL of which 3 passed on retry and 3 were step bugs since fixed).
- p7 suite on c0853ba: fmt, clippy, nextest 1666, doc OK; e2e FAIL at the retry press (positions moved by the reply-order fix) -> E2EFIX.
- e81929b: real passes can run on another account: LIVE_REAL_CLAUDE=target-port-run/bin/main-claude LIVE_REAL_ACCOUNT=main (NOT used: owner has not answered whether real tests may use the main account; default stays claude2).
- MERGED 21:31: LAG e5fa15c (session Opus: on a release build all heavy-content cases pass, frames within 1.1 s of input; the debug lag is a debug-build cost; LIVE_PROFILE=release switch), E2EFIX b286fc6 (Neon: e2e green twice).
- p8 suite on b286fc6: ALL GREEN (fmt, clippy, nextest 1666 passed / 13 skipped, doc, E2E_OK). This is the final-main suite unless product code changes again.
- OWNER 21:38: real passes may run on the MAIN account while claude2 is out (haiku, capped; ledger label "main").
- REVIEW (Neon high, logs/REVIEW.agy.json) findings: memory.rs page trim can corrupt memory (swapped RELRO pages; smaps->madvise race) and frees no real RAM -> REMOVE (final UI memory = the no-trim numbers: 46 / 50 / 61 / 50 / 44 MB, target still met, tiles-20 at the line); list.rs block spans not counted in blanks; Esc after clicking the composer over a question card declines it; streaming() flips with interleaved tools and re-arms follow_tail; in-flight aside text lost on clean shutdown vs ADR 0021. Clean: chat-node persistence, text_offset, hard rules, protocol docs, the afternoon's UI fixes.
- MERGED 22:02 REVFIX 018cc27 (session Opus): memory.rs removed, list blanks, Esc from composer over a card, streaming() any item, btw text saved per block and on shutdown (ADR 0021 line added). Note: a running btw now reads back partial text; UI appends deltas, untested for doubling.
- BREAK PASS REAL done (main account, release build, 4 sessions x 27 min, run3/func/break-real; spend about $1.2, ledger rows in wt-4 commit): 16 of 18 cases PASS on every round; 0 crashes, 0 stuck turns, 0 leftover claude processes. stop_midstream 14 PASS then 11 "no stream started" = the 30-process cap of the session was used up (harness). fold_streaming 6 FAIL: the case switches the daemon between fake and real claude inside one chat, so real `--resume` gets a fake session id ("--resume requires a valid session ID") = harness; it passes on fake + release (LAG). FINDING: UI RSS grows in a session (34 -> 148 MB in 27 min in job2; 98, 83, 40 in the others) -> LEAK lane.
- ALL-ROWS PASS fake on 2ca7248 (run3/func/rows-fake): 149 PASS, 41 NOT-AUTOMATED, 14 FAIL (S4 S31 M29 M30 M31 M32 M35 M42 V2 V15 V21 V27 V31 V32; many are fixed-pixel steps stale after the reply-order change); soak in that 57-min session: UI RSS 44 -> 48 MB, 0 crashes.
- MERGED 22:40 LEAK bf31456 (Neon high): real leaks fixed with bounds + 11 tests: glyph/atlas caches grew with every distinct zoom rem size (drag lift, zoom glides) -> zoom rem quantized to 27 levels, lift scope dropped; parsed Markdown cache duplicated and never swept -> Arc-shared, swept, LRU 512 entries / 8 MB; one-frame measure of 16 full replies inflated gpui arenas -> block budget; sent history and per-chat maps capped/pruned. Per 100 reps: drags +22 MB -> 0; zoom steps +16 -> 0 at steady state; long replies +251 -> +106 (rest is the live thread). Owner check: zoomed text now steps in 5% (<=100%) / 10% (>100%) sizes; drag lift no longer scales text.
- p10 suite on bf31456: fmt, clippy, nextest 1673 passed / 13 skipped, doc OK; e2e FAIL at "gutter: dragging 60 px back did not narrow" (after the LEAK merge: quantized camera?).
- FINAL PERF on bf31456 (perf/final.*; true release, median of 3, two builder lanes active so timings noisy): UI RSS MB 44.8 / 49.3 / 59.7 / 48.5 / 43.3 (idle / long-chat / tiles-20 / stream / drag; baseline 285 / 336 / 303 / 305 / 287; one fifth met in all five); daemon 8.2 idle, 9.0 stream (11.5, 13.2); start-up 196 / 199 / 205 / 192 / 216 ms (743 / 673 / 649 / 650 / 648: 3.0x to 3.8x, target 2.5x met); frame p50 0.19 / 0.12 / 0.32 / 0.13 / 0.16 ms (0.18 / 0.13 / 0.41 / 0.14 / 0.15: about 1x, target 2.5x NOT met). THESE are the report's numbers (page trim is gone).
- MERGED 23:06 E2E10 (claude2 Opus, 4775eec): after zoom quantization, drags still used the exact zoom -> a held gutter drifted off the pointer; now one drawn_camera() for drawing, drags, drops, popups, minimap. Owner feel items: zoom glides step in 5%, bar shows exact zoom (46%) while drawn at 45%, fit margins vary up to 2.5 zoom points.
- p11 suite on 6be65aa: ALL GREEN (fmt, clippy, nextest 1676 passed / 13 skipped, doc, E2E_OK). real-run3.py 26 on claude2: PASS (26 of 26; run3/real/s26.log).
- Report drafted (docs/status/overnight-run-report.md, placeholders @SUITE@ @E2E@ @ROWSFAKE@ @ROWSREAL@ @C2@ @MAIN@ @NA@ @HEAD@ still to fill).
- MERGED 00:38 ROWSREAL a9bbf57 (session Sonnet, main account, $4.66; 21 real runs against a brief limit of 10): final real pass run3/func/rows-real-final2: 118 PASS, 5 FAIL, 81 NA; 3 of the 5 pass alone (rows-real-19) -> 121 PASS, 2 FAIL (S4, S31: also fail on fake), 81 NA (about 40 need fixture replays). Earlier real FAILs were step cascades, not app bugs. Finding: "/" list with the real CLI's 125 commands takes ~15 s to draw on debug -> SLASH lane.
- Ledger (conservative): main account $12.90 today, claude2 $9.50.
- MERGED 00:57 SLASH ca731ae (Neon medium): "/" list with 150 commands: release open 259 -> 77 ms, per key 80-104 -> 35-57 ms; debug open 7.7 s -> 0.5 s (only visible rows built, filter cached).
- p12 suite on ca731ae: ALL GREEN (fmt, clippy, nextest 1678 passed / 13 skipped, doc, E2E_OK). Scripts-only merges after it (ROWSREAL was before; ROWFIX ed0d1f6).
- CLOSED 01:35 (2026-12-20). ROWFIX (claude2 Sonnet, wt-1) was still on its second full fake pass; its 4 committed step fixes are merged (ed0d1f6); its first full pass: 156 PASS, 7 FAIL, 41 NA (run3/func/rows-fake-final). Its later commits, if any, stay on branch run3-1 for the owner / next session to merge. Open: S4, S31, V7 Esc-restore rows (app or step not settled).
- Report: docs/status/overnight-run-report.md. Run record: docs/status/PROGRESS.md. Watchdog timer: off since the 11:15 reboot. Nothing pushed.
- AFTER REVFIX merges: fullsuite p9; quick perf re-check not needed (no-trim numbers already measured: perf/after-notrim.*).
- BLOCKED on real claude (claude2 back 22:42, or owner OK for main account): ROWSREAL (briefs/ROWSREAL.md, wt-2), break pass --real, real-run3.py 26.
- STILL OWED after these: gate 1 (ROWS-A) and 5 (BREAK1); break pass on real (`live-break.sh <out> --real 30 --jobs=N`); copy ledger rows from lane worktrees into main (gate merges do it when committed there; rows-real writes to wt-2's file uncommitted: commit in wt-2 then gate 2); final review; report; PROGRESS.md; DONE.
- Real passes are started with `run3/funcrun <lane> <name> <timeout> <script> [args]` (out run3/func/<name>, log ends FUNC_END <status>).
- BREAK1 (agy Claude Sonnet medium, owner OK 15:55 to use agy Claude pool, Sonnet only), wt-5 (target-5/debug links to target-1, no cargo): make all 18 break cases trustworthy. Unit run3-BREAK1-*.
- OPT-A caveat for the report: its memory gain is a thread dropping clean file pages (CLERSE_CODE_TRIM); report UI RSS with the trim on and off.
- THEN, in order: gate 3 (GUTTER), 4 (FIXM), 1 and 2 (ROWS) -> `LANE=<free lane> fullsuite p5` (E2E_OK) and `LANE=<n> perfrun after` on a QUIET machine (plus one run with CLERSE_CODE_TRIM=off) -> phase 5b on the optimised build, in parallel, each with its own out dir under target-port-run/run3/func/: live-e2e-real (warm-up), live-rows --real, live-break --real (claude2 via bin/real-claude; Neon back 17:30 can drive break-it) -> fix loop, re-run only failures -> REAL socket re-run (scripts/real-run3.py) -> report final numbers + functional results, PROGRESS.md record, owner's 15-minute checklist, status DONE. No dedicated soak (owner: the sampler covers it).
(batch, account, worktree, started; briefs in target-port-run/run3/briefs/<batch>.md; logs target-port-run/logs/<batch>.*; reports: jq -r .result <batch>.c2.json / jq -r .response <batch>.agy.json)
HEADLESS since 08:00. Each resume: merge what finished, start next, end turn. Launch every job with `target-port-run/run3/launch <name> <cmd...>` (own systemd user unit; setsid/nohup children die with the turn).
TWO ORCHESTRATOR PROCESSES EXIST: the owner's interactive terminal session (pid 9455 at 09:10) never ended; it sleeps until its E2E subagent (Sonnet, in wt-4, started 06:38, still editing scripts/e2e-fake.sh at 09:09) reports. IF YOU ARE THAT INTERACTIVE SESSION: the headless watchdog resumes own the run now. Do only this: if the E2E subagent finished with a clean wt-4, run `target-port-run/run3/gate 4 "merge(run3): E2E ..."` (the gate holds a lock), add one line under Merged, end your turn. Start nothing else.
- E2E: the interactive session's Sonnet subagent, wt-4 (the claude2 E2E builder of 08:22 saw it and stood down; its report says typing + Enter DOES send in the live app; the first failure was script timing; possible product bug: a second `u` after a gutter drag did nothing: must be checked). Headless side: when wt-4 is clean and ahead of main and unit port-e2e-fix is gone, run `gate 4`. If wt-4 is still dirty with no file change for 30+ minutes, the subagent is dead: relaunch the E2E brief on claude2 (run-retry c2 E2E2 sonnet briefs/E2E.md wt-4).
- full suite p3 on main 8c58104, 09:52: `fullsuite p3`, log target-port-run/logs/full-p3.log (markers FMT_OK CLIPPY_OK NEXTEST_OK DOC_OK E2E_OK FULL_END; E2E is expected to fail until the E2E batch merges)
- OPT (phase 4), claude2 opus, wt-2, 09:52: brief briefs/OPT.md; baseline in target-port-run/run3/perf/baseline.{json,txt}. Then `gate 2`, then `target-port-run/run3/launch perf target-port-run/run3/perfrun after` (wt-1 synced, idle) and fullsuite p4.
- REAL (phase 5), agy neon drives, real claude = claude2 via target-port-run/bin/real-claude, wt-3, 10:00: 24 socket scenarios, results in target-port-run/run3/real/results.md, ledger rows. Started beside OPT to save time; after OPT merges, re-run it once on the optimised build (scripts/real-run3.py). Then `gate 3`.
- NEXT, in order: gate OPT (+ E2E) -> perfrun after + fullsuite p4 -> phase 5 real tests (write brief REAL: daemon with CLERSE_CLAUDE_BIN=target-port-run/bin/real-claude, haiku, every parity workflow, ledger rows in docs/status/cost-ledger.csv; claude2 builder drives it) -> phase 6 report (docs/status/overnight-run-report.md), sheet refresh, docs/plans/component-map.md names (views_panel.rs was split, divider_row renamed), PROGRESS.md run record, status DONE, `systemctl --user stop run-watchdog.timer`.
- merge: target-port-run/run3/gate <n> "<message>". A splash-test flake under load = rerun the gate.

## Merged
(batch, commit, rows)
- parity list: docs/plans/parity.md, 204 rows (61 done, 46 part, 38 part?, 48 missing, 11 differs)
- L1a (Neon), e08e82d, P7 P8 P9 P10 P12 P13 P14 P15 P18. Gate: 1426 passed, 13 skipped.
- L3a (Helium), 2e2846a, M14 M16 M18 M19 M24(row only) M34 M35 M37(part) M40 M46; left helpers without wiring for M9 M36 M38 M60 M61 M63 M68 M70 (redone in L3b). Gate: 1085 passed.
- OPT-C (claude2 Sonnet), 4adc513, 15:07: daemon idle 11.25 -> 7.4 MB, turn CPU 33 -> 10 ms, 21 -> 3 threads, no event row per streamed token (ADR 0021: check its crash guarantee in the final review), daemon built with opt-level s. UI start-up: remaining time is inside gpui. Gate: 1481 passed, 13 skipped.
- OPT-B (Opus), c023613, 14:58: stream CPU per frame 26.7 -> 13.8 ms (fast profile, noisy machine), long replies built near the view, coalesced deltas, node index, off-screen sections culled. Left: tiles-20 pan lays out every visible window (about 35% of the frame). Gate: 1184 passed.
- OPT part 1 (claude2 Opus), 7b96fe2 and REAL (Neon), f55e4d9: see Numbers MID and target-port-run/run3/real/results.md.
- E2E (interactive session's Sonnet subagent), df89593, merged 10:34: scripts/e2e-fake.sh rewritten for sections / cards / versions (97 checks, 56 shots, green twice in the lane), wtype last-key drop fixed in scripts/lib/drive.sh. No product bug found: every failure was the script driving old UI; typing + Enter sends in the live app. Steps added: dock a branch, hide a reply, Add drawer, fold section, tile drags. NOT re-run on main after the CLEAN/FIX/LEFT merges: fullsuite p4 must show E2E_OK. The interactive session has now ended its part and starts nothing else.
- CLEAN-ui (claude2 Sonnet), 8c58104: dead code out, renames (views_window, window_moves, loose card, drag_ghost), file splits, splash test on an injected clock. Gate: 1167 passed.
- FIX (Neon), c9209e4: 18 sheet mismatches fixed (sheet now 39 matches, 0 mismatches), S7 fade out, C38. Gate: 1175 passed.
- CLEAN-daemon (Neon), eebe2a3: PROTOCOL.md exact, ADRs, old-database upgrade test, dead code. Gate: 1523 passed, 13 skipped.
- LEFT (claude2 Sonnet), 4429aef: C8 C9 C11 C15 C16 C38(part) M5 V21 (ToolCall.patch) V24 V27, parity.md statuses. Gate: 1522 passed, 13 skipped.
- SHEET (Neon): target-port-run/run3/sheet/index.html, 57 app shots + UX shots, 15 mismatches listed.
- L4b (Opus; merge + V12 by Sonnet), db57038: V2-V12 V14 V16 V27 V30; duplicate landing box removed. Lane workspace run: 1616 passed. Gate: 1165 passed.
- L3c-2 (Sonnet), 12a60ad: M20 M21 M22 M23 M32 M47 M51 M52 M55 M69; M5 part. Gate: 1153 passed (one earlier run failed on the splash flake under load).
- L2b (Opus), 902ae98: C17-C19 motion, C22, C26, C32, C33 (real restart test), C34, C35. Workspace run in the lane: 1580 passed, 13 skipped. Open call for review: branch tiles keep the delete button (page hides it; decided call keeps close-branch).
- L2c (Neon then Sonnet), 6ae4bf3: C1 C4 C5 C6 C12 C13 C14 S4 done, C7 equal, C8 and C38 part. Gate: 1112 passed.
- L4a (Sonnet, c2 then session; merge by Opus), b6f4086: P2 P3 P6 V1 V3-model V13 V15-V23 V26 V28 V31 V32. Gate: 1449 passed, 13 skipped.
- L2a (Opus, c2 then session), 76d2290: P1 P4 C21 C23-C25 C27-C31 C3 S1; tidy.rs removed. Open: C22 waiting shot, C33 real restart test (both in L2b). Gate: 1432 passed, 13 skipped.
- L3c-1 (Sonnet), 6f19197: M67 multi-line composer + btw box (NoteEditor in composer mode). Gate: 1107 passed.
- PERF0 (Neon), dee16e5: scripts/perf.sh (5 scenarios, median of 3, release). frame_ms is the time inside Workbench::render, not the frame interval. First reading before sections: UI RSS 290-343 MB, daemon 11-12 MB, start-up 715-1340 ms.
- L3b (Neon), 65d1b93: M7 M9 M24-M26 M36-M38 M60 M61 M63 M68 M70 M72 wired; part? M1 M27 M30 M41 M54 M56 fixed. Left: M32 M47 (need canvas), M67. Gate: 1097 passed.
- L1b (Neon), 0ca8bbe: S2 S7 S8 S10 S27 S29 S30 S35 fixed, others verified equal. Open: S1 rail width is 72 in the app, 64 on the page (goes to lane 2, it owns fit.rs).

## Failed or reverted
(none)

## Calls made
(open UX and design calls decided during the run, one line each)
- Rename limit: 80 (code), not the guide text's 32.
- Chain button: visible and inert; daemon link data kept.
- Right radial and branch handle: removed once the branch button exists.
- Branch delete: the app's close-branch with undo stays (page hides its delete button).
- Permission modes: Ask/Auto/Plan/Bypass stay (page shows three).
- Fonts: Geist stays; the page itself uses Geist (Source Serif / DM Sans is only a demo look). Parity M12 is done, not differs.
- Hiding a reply goes on the u undo stack.
- "Fold": chat windows fold to a strip; a branch in a section docks on its message switcher.
- Usage/Cost: Claude only; empty providers hidden.
- Keys: current keys stay; only keys named in parity rows are added.
- Section and Tidy buttons removed with the section layout; relax stays.
- Protocol ownership: lane 2 owns P1/P4 (section record), lane 4 owns P2/P3/P6/V26 (View record), lane 1 the rest, so each record has one writer.
- Merges are merge commits per batch (not squash) so lanes can take main without rebasing.

## Numbers
(baseline and after: memory, frame time, start-up)
BASELINE (c9209e4, release, median of 3, scripts/perf.sh; frame_ms = time inside Workbench::render):
| scenario | UI RSS MB | daemon RSS MB | frame p50 / p95 ms | start-up ms |
|---|---|---|---|---|
| idle | 285 | 11.5 | 0.18 / 0.26 | 743 |
| long-chat | 336 | - | 0.12 / 0.17 | 673 |
| tiles-20 | 303 | - | 0.41 / 0.52 | 649 |
| stream | 305 | 13.2 | 0.14 / 0.25 | 650 |
| drag | 287 | - | 0.15 / 0.21 | 648 |
MID (main f55e4d9 = OPT part 1; measured 12:56 while three lanes compiled, so timings are noisy):
| scenario | UI RSS MB | daemon RSS MB | frame p50 / p95 ms (frames) | start-up ms |
|---|---|---|---|---|
| idle | 45 | 12.0 | 0.21 / 0.29 (134) | 202 |
| long-chat | 50 | - | 0.11 / 0.16 (1279) | 194 |
| tiles-20 | 60 | - | 0.41 / 0.55 (233) | 190 |
| stream | 65 | 13.2 | 0.13 / 0.25 (468) | 181 |
| drag | 44 | - | 0.16 / 0.24 (120) | 201 |
Memory target met in 4 of 5 (stream 4.7x), start-up target met (3.4-3.7x), frame_ms unchanged, daemon unchanged.
Targets: UI RSS one fifth (about 57-67 MB), 2.5x faster (frame and start-up).

## Spend
(real-test spend by account; account usage readings)
- 03:19: claude2 5-hour window used up (resets 06:52). agy Gemini 5-hour 35% left (resets 06:51), weekly 83% left. This session: new 5-hour window from 03:20, week 42% used.

## Agent efficiency notes
(what was cut from briefs and why)
- The release profile is fat LTO + 1 codegen unit: a measuring rebuild costs 10-35 min. Optimise lanes must measure with CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true (1-2 min); only the orchestrator's final table uses the true profile.
- The gate now skips the build when a merge has no crate change (a docs merge cost a 30-minute cold build).
- Neon at `-high` drains the agy 5-hour window about 4x faster than `-medium` (three high jobs: 52% in 45 min, no commit). Use neon-medium for builders; keep -high for one short read-only review at a time.
- Trial L1a: Helium 6.4 min, 1 commit, 908 lines, attempt.promote only clears resend_of. Neon 22 min, 8 commits, 1319 lines, handles promoting attempt 1. Neon kept for agy builds (quality first); Helium's wt-5 result dropped. Helium stays on the L3a batch it already started.
- This session's 5-hour window was at 67% at 02:40: orchestrator reads stats and tails only, never full diffs.

## Owner fix round (2026-12-20, after the owner's first hand test; owner away about 8 h from 03:20, runs autonomously)
Owner found by hand: look and motion differ from the page. Rule for this round: fidelity to artifact/ux.html first; no new
features. Owner approved (03:10, 03:20): look audit, capture tool, hand-test checklist, fix rounds from the audits, cost /
usage number check on real Claude (cents, Haiku), full suite + e2e + rows on final main, re-measure perf, clear disk as
lanes free (delete target-port-run/target-N only when lane N is merged and idle; never target/release = owner's app).
- MERGED: OWN-ZOOM 65bfa5f (pinch via vendored gpui in vendor/gpui, ctrl+wheel, fit on open / resize, continuous zoom);
  OWN-CHAT 43e74b7 (placeholder bars removed = ADR 0022, paced reveal, working mark, cursor bar only on j/k, no empty
  description row); ROWFIX last commits 30a6189. Hand-test list: docs/status/hand-test.md.
- Audits: run3/owner/motion-audit.md (46 rows). Briefs: run3/briefs/{OWN-*,MOTION-A,MOTION-B,MOTION-C,LOOK-AUDIT,OBSERVE}.md.
- IN FLIGHT 03:20: OWN-COMP (session Sonnet, wt-4), MOTION-C (session Sonnet, wt-3), MOTION-A (claude2 Sonnet, wt-2),
  MOTION-B (claude2 Sonnet, wt-1), LOOKAUDIT (Neon read, log logs/LOOKAUDIT.agy.json), OBSERVE (Neon, wt-5 branch run3-5b).
- NEXT: gate each lane as it reports; composer motion rows (send press, recoil, queue tray) after OWN-COMP; fix lanes from
  the look audit (include: every label / hint the app shows that the page does not = owner's "stray messages"); COSTCHECK
  (Cost and Usage page figures vs CLI numbers on real Haiku); then fullsuite, rows, perf on final main; update report and
  PROGRESS.md; owner decisions pending: Hub size at scale 1.5, mark colour, vendored gpui, bare-canvas scroll pans.
- 03:25 MERGED MOTION-A eedf70f (canvas-side motion; left open: popup close animations, View tab swap, ring flash, View ping),
  OBSERVE 8fe9e82 (scripts/observe.sh). Look audit: run3/owner/look-audit.md (75 rows, line numbers = row ids; line 92 =
  app-only extras = owner's "stray messages" list to show the owner). Look fix briefs by area: LOOK-V (wt-2, Views / tools /
  btw; RUNNING on claude2 Sonnet), LOOK-H (wt-1, Hub: start when MOTION-B ends), LOOK-C (wt-3, chat: start when MOTION-C
  ends; big, use Opus), LOOK-P (wt-4, composer + chrome: start when OWN-COMP ends). Then COSTCHECK, suite, rows, perf.
- 03:35 MERGED OWN-COMP b688eee (context panel + model picker from the page, model display name, sideways scroll in a file
  View, splash text until the project list is in). LOOK-P started (session Sonnet, wt-4). Disk: stale
  target-N/debug/incremental dirs are 11-17 GB each; delete a lane's when that lane is idle (done for lane 4).
  Running: MOTION-B (c2, wt-1), LOOK-V (c2, wt-2), MOTION-C (session Sonnet, wt-3), LOOK-P (session Sonnet, wt-4).
- 03:52 MERGED MOTION-C caa9d3f (chat column motion). MOTION-B (Hub motion, wt-1) done but its merge of main conflicts in
  crates/clerse-theme/src/motion.rs (two Tween structs): a session Sonnet agent is resolving in wt-1; then `gate 1`, then
  start LOOK-H there (claude2 Sonnet, briefs/LOOK-H.md). Running: LOOK-V (c2, wt-2), LOOK-C (session Opus, wt-3), LOOK-P
  (session Sonnet, wt-4), COSTCHECK (Neon, wt-5 run3-5b, briefs/COSTCHECK.md; real Haiku on claude2, <= 6 processes).
- 04:40 MERGED COSTCHECK 05b9f7a: scripts/real-cost.py; every Cost / Context / Usage number exact CLI -> SQLite -> protocol
  -> screen (5 real turns, $0.13 real, ledger cap rows $0.63, claude2). BUG found: Settings body does not scroll, rows 2+ of
  "Where it went" clipped -> added to LOOK-H brief. A stopped turn shows no cost (CLI gave no result message).
- Lanes done but merge conflicts with main (lanes overlapped in chat/window/body.rs and theme motion.rs): LOOK-V (wt-2,
  resumed on claude2 as LOOKVM to resolve), LOOK-P (wt-4, session agent resolving + taking software-Vulkan shots), MOTION-B
  (wt-1, merged main; session agent making two wall-clock tests deterministic: a_sent_turn_keeps_following..., 
  a_history_row_opens...). Gate order when ready: 1, 2, 4. Then LOOK-H on wt-1. LOOK-C (session Opus, wt-3) running.
- Headless shots: hardware Vulkan gives noise since about 04:00; use tmp/own-comp/lvp/clerse wrapper (software Vulkan).
- Lesson: parallel look lanes collide in shared files; after this round run fix lanes at most 2 wide, split by crate area.
- 04:56 MERGED LOOK-V 9da8b92, MOTION-B c1305e4 (one Tween; reveal test clock; popup settle helper). Running: LOOK-H (c2,
  wt-1), MOTION-D (c2, wt-2: popup close animations, View tab swap, ring flash, ping), LOOK-C (session Opus, wt-3), LOOK-P
  (wt-4: done, resolving a conflict in overlays.rs, then gate 4).
- 05:06 MERGED LOOK-P 291beac. REGR started (Neon medium, wt-4, briefs/REGR.md): e2e-fake + full fake row pass on the new
  main, fixes stale steps, lists real regressions. Running also: LOOK-H (c2, wt-1), MOTION-D (c2, wt-2), LOOK-C (Opus, wt-3).
- 05:31 MERGED MOTION-D ad0307f (popups wipe shut, jump flash = WindowFrame::lit, popup shadows zoom), LOOK-H 068903f (Hub +
  Settings look; Hub list and Settings pages scroll = the Cost clipping bug). VERIFY1 started (c2 Sonnet, wt-1,
  briefs/VERIFY1.md): picture + measurement check of every non-chat screen at the owner's three window sizes, fixes, and
  run3/owner/app-only-text.md (list of app-only labels for the owner). Running: LOOK-C (Opus, wt-3), REGR (Neon, wt-4).
  After LOOK-C: VERIFY2 for the chat window; then fullsuite + perfrun (true release) on final main; report.
- 05:42 LOOK-C (Opus, wt-3) done: 2 commits; merge of main conflicts (plan.rs, window.rs, chat/window/draw.rs): its agent is
  resolving, then taking software-Vulkan close-ups beside the page and fixing differences; then `gate 3`. Left undone by it:
  row 30 (collapsed tools as inline wrench), 37 (attachment chips / thumbnails need structured attachments), 66 (syntax
  highlight in permission diff), 81 / 69 (inline progress note, inline edit mark).
- OWNER DECISIONS collected this round (for the report): reply font Geist 14 vs page Source Serif 16.5 (parity open call 6);
  margin icon column (kept; page has none, costs a 59 px lane); branch trash button (kept, parity call 4); edit permission
  card shows full path (page: file name); question card keeps countdown + decline (page has neither); Hub size at display
  scale 1.5 (matches page; smaller = UI scale setting); working mark brick / cream vs grey; vendored gpui for pinch
  (vendor/gpui); two-finger scroll on bare canvas pans (page: nothing); composer in unselected windows (page: full composer,
  ADR 0004: one live input); italic mono font for comments (not bundled); Views greys unwarmed as the page renders them;
  search box clears collapsed chevron (app 42 px vs page); collapsed tools chip "N +" vs page's inline wrench.
- 06:40 MERGED LOOK-C 04e3e36 (chat / branch window look; alpha colours read as solid RGB fixed; /clear hold input safe;
  shots run3/shots/look-c/). ALL fix lanes of the round are merged. agy Gemini WEEK IS AT 0% (until 2026-12-26): no more
  Gemini lanes. REGR moved to a session Sonnet agent (wt-4; Gemini's step fixes kept as a wip commit).
  Running: VERIFY1 (c2, wt-1), REGR (session Sonnet, wt-4), fullsuite p13 (LANE=2; e2e may fail on stale steps until REGR
  lands), perfrun owner1 (LANE=3, true release; result run3/perf/owner1.{json,txt}; compare with perf/final.txt).
  Then: gate 1, gate 4, fullsuite again, update report + PROGRESS.md, clear target-port-run/target-* not in use.
- 07:00 fullsuite p13 on 04e3e36: fmt, clippy, nextest 1739 passed / 13 skipped, doc OK; e2e FAIL at a stale step (mode pill
  click position) -> REGR fixes steps. perfrun owner1 (04e3e36, true release, median of 3): UI RSS 46.7 / 50.7 / 61.3 / 50.0
  / 45.3 MB (idle / long-chat / tiles-20 / stream / drag; before the owner round 44.8 / 49.3 / 59.7 / 48.5 / 43.3); start-up
  216 / 152 / 141 / 143 / 156 ms; daemon 7.5 / 8.7 MB; frame p50 0.14 / 0.10 / 0.27 / 0.12 / 0.13 ms. So removing the
  placeholder bars and the zoom steps cost about 2 MB.
- claude2 hit its 5-hour limit 06:58: VERIFY1 (wt-1) resumes by itself at 08:42 (run-retry). REGR (session Sonnet, wt-4)
  running. Deleted target-port-run/target-2 and target-3 (lanes idle; recreate on demand).
- 07:40 MERGED TIPS 813f207 (page tooltips, model button + effort, "editing" status, branch texts). App-only text list for
  the owner: docs/status/app-only-text.md (composer status line = app-only; nothing removed; owner strikes).
  LOOK-C2 started (session Opus, wt-2): look rows left by LOOK-C: 30 (collapsed tools as inline wrench), 66 (diff syntax
  highlight in permission card), 69 / 81 (inline edit mark, inline progress note), turn-time line spacing, tool row marks.
  Running: REGR (session Sonnet, wt-4). VERIFY1 (c2, wt-1) resumes 08:42.
- 08:24 MERGED REGR ece0be3: e2e + row steps updated (e2e passes to "push"; rows 147-148 PASS / 15-16 FAIL / 41 NA), and
  the crumb fix cherry-picked from VERIFY1's lane (acc125f: title + caret overlap, switcher did not open = regression from
  LOOK-P). REGR2 started (session Sonnet, wt-4): rest of e2e, 16 failing rows, settle M1/M3 (waiting / stopped text gone
  from the head?) and C7 (dot trail short) against the page, fix the app where it regressed.
  Running: LOOK-C2 (session Opus, wt-2), REGR2 (session Sonnet, wt-4). VERIFY1 (c2, wt-1) resumes 08:42.
  When all three land: fullsuite (must be all green incl. e2e) on final main, update report + PROGRESS.md, hand-test.md.
- 10:15 MERGED LOOK-C2 df60556 (inline wrenches, inline notes, diff colours, tab shading), REGR2 10fc440 (e2e passes every
  stage; rows 161 PASS / 2 FAIL (C7 dot trail, C15 drag of a derived chat's tab) / 41 NA; row outputs
  run3/func/rows-owner-{cp,m,vs}), VERIFY1 e39e4b1 (picture-level fixes; pairs run3/shots/verify1/). fullsuite p14 running
  (LANE=1) on e39e4b1. LAST (session Sonnet, wt-4): apply run3/owner/verify1-slash-rows.patch, settle C15 and C7.
  Then: fill @END@ @LANES@ @HEAD2@ @SUITE2@ @REGR@ in the report, PROGRESS.md record, delete target-1 / target-4.
- 11:00 OWNER FIX ROUND CLOSED. MERGED LAST 03a0407 (dot stream regression fixed, slash rows 29 px, C15 step). fullsuite p15
  on 03a0407: ALL GREEN (fmt, clippy, nextest 1759 passed / 13 skipped, doc, E2E_OK). Report top section + PROGRESS.md
  record written. Lane build folders deleted (target-port-run/target-1..4); worktrees wt-1..5 kept (all at or behind main).
  Waiting for the owner: hand test (docs/status/hand-test.md), 12 decisions (report), app-only text list
  (docs/status/app-only-text.md, -hub.md). Nothing running. Nothing pushed.
