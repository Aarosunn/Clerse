# Overnight run 3 state (plan: docs/plans/overnight-run.md)

status: RUNNING
phase: 2 (port)
session: de4f86aa-4d48-4241-91ee-e067307e7965 (target-port-run/run3/session-id)
rollback tag: pre-overnight-run = 05d3e59 (set 02:17)
worktrees: target-port-run/wt-1..4 (branches run3-1..4, target-1..4 seeded); watchdog timer run-watchdog started
briefs: target-port-run/run3/BRIEF.md (common, prepend to each batch brief) + target-port-run/run3/briefs/

## In flight
(batch, account, worktree, started; briefs in target-port-run/run3/briefs/<batch>.md; agy/c2 logs in target-port-run/logs/<batch>.*)
- L4b DONE on run3-4 (V2-V11 V14 V16 V27 V30); merge with main conflicts in 5 files: a Sonnet subagent resolves it and then builds V12 (06:06); then `gate 4`. After that: LEFT batch (brief written: target-port-run/run3/briefs/LEFT.md) on claude2 sonnet in wt-2 via run-retry, session review 1 + full suite, then phase 3.
- lane 2 idle (session at 50% of its 5-hour window at 05:22: no new session builders before claude2/agy reset at 06:52)
- lane 1 idle. LEFTOVERS batch (start when L2b, L3c-2, L4b have merged, any lane): C8 wire `cam_fit_keep` into glide.rs fit_section · C15 new section 120 below (layout.rs next_top uses 80) · C16 dim = clay tab #2F221E / ink #8F8076 instead of opacity 0.55 (chat/window/draw.rs) · C38 pill drag + track-click paging (needs each window's ScrollHandle) · M5 Views window name + rename field in the section tab · check `p` on a branch tile of a folded section (may dock an invisible tile) · M50/branch delete button stays (decided) · plus what L4b reports as not done
- PHASE 3 list so far: `a_key_or_a_press_skips_the_splash` sleeps on the real clock and fails under load (fix the cause: injected clock) · L2a's `views_column` minimised flag is always false now · clerse-ui dev-deps on clerse-daemon (C33 test): check it does not break the UI/daemon guardrail (dev-dependency only)
- lane 3 idle
- claude2 is back at 06:52. Phases 3-5 follow the port; session review 1 at the end of phase 2.
- session subagents have no pid file: target-port-run/logs/session-subagents.pid holds a 90-minute sleep so the watchdog does not resume a live session; empty it when they end. After a watchdog resume the subagents are gone: check each worktree's git status / log and restart the batch from its brief.
- merge: target-port-run/run3/gate <n> "<message>" (merges main into the lane, builds, tests diff crates, merges to main)

## Merged
(batch, commit, rows)
- parity list: docs/plans/parity.md, 204 rows (61 done, 46 part, 38 part?, 48 missing, 11 differs)
- L1a (Neon), e08e82d, P7 P8 P9 P10 P12 P13 P14 P15 P18. Gate: 1426 passed, 13 skipped.
- L3a (Helium), 2e2846a, M14 M16 M18 M19 M24(row only) M34 M35 M37(part) M40 M46; left helpers without wiring for M9 M36 M38 M60 M61 M63 M68 M70 (redone in L3b). Gate: 1085 passed.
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

## Spend
(real-test spend by account; account usage readings)
- 03:19: claude2 5-hour window used up (resets 06:52). agy Gemini 5-hour 35% left (resets 06:51), weekly 83% left. This session: new 5-hour window from 03:20, week 42% used.

## Agent efficiency notes
(what was cut from briefs and why)
- Trial L1a: Helium 6.4 min, 1 commit, 908 lines, attempt.promote only clears resend_of. Neon 22 min, 8 commits, 1319 lines, handles promoting attempt 1. Neon kept for agy builds (quality first); Helium's wt-5 result dropped. Helium stays on the L3a batch it already started.
- This session's 5-hour window was at 67% at 02:40: orchestrator reads stats and tails only, never full diffs.
