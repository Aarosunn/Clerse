# Overnight run 3: report (2026-12-19, finished late evening)

Base tag: `pre-overnight-run` (`05d3e59`). Final HEAD: `code ed0d1f6 (docs after it)`. Contact sheet: `target-port-run/run3/sheet/index.html` (39 paired states: 39 matches, 0 mismatches after Batch FIX; 18 single-sided).

## Ported (`docs/plans/parity.md`)

| Lane | Done | Part | Differs | Missing | Total |
|---|---:|---:|---:|---:|---:|
| P · Protocol + daemon | 22 | 1 | 1 | 0 | 24 |
| C · Canvas | 37 | 1 | 0 | 0 | 38 |
| M · Chat window | 70 | 1 | 1 | 0 | 72 |
| V · Views | 32 | 0 | 0 | 0 | 32 |
| S · Settings, Hub, menus | 36 | 2 | 0 | 0 | 38 |
| **All** | **197** | **5** | **2** | **0** | **204** |

Still `part` (5) or `differs` (2):
- `P23` (part): Claude only; no Antigravity or Codex usage (decided for v0).
- `C38` (part): vertical scrollbar pill drags and lit track pages; no horizontal bar, paging jumps instead of smooth scroll.
- `M37` (part): all four rejection labels and `you: "text"` show live; deny reason is not stored on the tool call so after restart it reads `"denied"`.
- `S7` (part): 170 ms Hub fade-in done; `parity.md` lists 140 ms fade-out unwired (addressed in Batch FIX `f76e8e1`).
- `S35` (part): Claude Usage page and fold done; no other providers (decided for v0).
- `P16` (differs): app cycles Ask / Auto / Plan / Bypass; page cycles Auto / Plan / Bypass (kept by decision).
- `M50` (differs): branch tiles keep the close-branch button with undo; page hides it (kept by decision).

## Numbers (`scripts/perf.sh`, true release build, median of 3)

Final = `bf31456` (`target-port-run/run3/perf/final.txt`; two builder lanes were running, so timings are a little noisy).

| Measure | Baseline (`c9209e4`) | Final | Target | Met |
|---|---|---|---|---|
| UI memory idle / long-chat / tiles-20 / stream / drag | 285 / 336 / 303 / 305 / 287 MB | 45 / 49 / 60 / 48 / 43 MB | one fifth (57 / 67 / 61 / 61 / 57) | yes, tiles-20 just |
| Start-up | 743 / 673 / 649 / 650 / 648 ms | 196 / 199 / 205 / 192 / 216 ms | 2.5x faster | yes, 3.0x to 3.8x |
| Daemon memory idle / stream | 11.5 / 13.2 MB | 8.2 / 9.0 MB | lighter | yes |
| Render time per frame p50 | 0.18 / 0.13 / 0.41 / 0.14 / 0.15 ms | 0.19 / 0.12 / 0.32 / 0.13 / 0.16 ms | 2.5x faster | **no**, about the same (already under half a millisecond) |

Other measured gains: daemon CPU for an 800-delta turn 33 -> 10 ms, 21 -> 3 threads, no database row per streamed token (ADR 0021); stream CPU per UI frame 26.7 -> 13.8 ms (fast profile). A thread that dropped unused program pages (it showed 18-35 MB) was removed after review: it could corrupt memory and freed no real RAM.

## Functional acceptance (added by the owner during the run)

All through the real window, headless, each session with a 10 s memory / crash sampler.

| Pass | Result |
|---|---|
| Unit and integration suite, final `main` | fmt, clippy `-D warnings`, 1678 tests passed (13 real-tier tests skipped by design), doc tests: all green on `ca731ae` |
| End-to-end script, fake Claude (`scripts/e2e-fake.sh`, 97 checks) | green on `ca731ae` (56 shots) |
| End-to-end script, real Claude (`scripts/live-e2e-real.sh`) | green twice (`run3/func/e2e-real-2`, `-3`) |
| 26 daemon scenarios, real Claude (`scripts/real-run3.py`) | 26 / 26 PASS on the final build (`run3/real/results-final.md`, `s26.log`) |
| Row-by-row, fake Claude (`scripts/live-rows.sh`, 204 parity rows) | 156 PASS, 7 FAIL, 41 not automatable headless (`run3/func/rows-fake-final`). The 7: S4, S31, V7 (Esc does not restore a Hub / Settings / Views screen: app or step, not settled), C15, C16, C37 (two-chat canvas rows: step positions), S2, S24 (pass alone, fail in the long session). A recheck lane was still on these when the run closed |
| Row-by-row, real Claude | 121 PASS, 2 FAIL (S4, S31: a Hub / Settings screen not restored by Esc; same on fake), 81 not automatable on real (about 40 need canned replies) (`run3/func/rows-real-final2`, `rows-real-19`) |
| Break-it, real Claude, release build (`scripts/live-break.sh`, 18 cases, 4 sessions x 27 min) | 16 cases PASS every round; 0 crashes, 0 hung turns, 0 lost messages, 0 leftover `claude` processes. `stop_midstream` and `fold_streaming` failed for harness reasons (session process cap used up; fake and real sessions mixed in one chat) and pass on fake Claude |
| Heavy content on release (400-turn thread, zoom / resize / fold while streaming) | a frame within 1.1 s of input in 12 of 12 runs (debug builds lag badly: 16-48 s) |
| Final code review (Gemini Neon, read-only) | 7 findings, all fixed (`018cc27`) |
| Memory over a session (sampler) | leaks found and fixed (`bf31456`); a 57-minute fake session before the fix of those paths stayed at 44 -> 48 MB; no real-Claude soak was repeated after the fixes |

Bugs this found that the 1,600 unit tests had not (all fixed, each with a test):
- Stop / ctrl+c did nothing while a permission card waited. Typing over a waiting card answered it instead of queuing; a queued message could be lost.
- A drag released outside the window was neither saved nor undoable. Zoom limits were 25-300% instead of 20-200%; `%` went to 90%.
- Reopening the only chat left it off screen; the empty "New chat" window could not move or fold.
- A reply drew all its text above its tool rows whatever the order (now in the order it happened: protocol `text_offset`).
- A reply's hover buttons vanished when the pointer moved onto them, and appeared on the wrong reply after a retry.
- A failed command did not open its output; one margin icon opened every View of the reply; fan order.
- A resumed turn showed a cost of $0.0000 (real Claude only). The Hub did not show a canvas added elsewhere.
- The `/` list took 259 ms to open with the real CLI's 125+ commands (7.7 s on a debug build); now 77 ms.
- Memory leaks: +22 MB per 100 drags, +16 MB per 100 zoom steps, +251 MB per 100 long replies (now 0, 0, +106 = the live thread). Caches bounded.
- From the review: Esc in the text box declined a waiting question; a long reply could stay blank after a scroll jump; text after a tool pulled a scrolled-up reader back down; side-chat text was lost on daemon shutdown.

## Calls made

- Rename limit stays 80 (code), not guide text's 32.
- Chain button visible and inert; daemon link data kept.
- Right radial and branch handle removed now that the message branch button exists.
- Branch close/delete button with undo kept (page hides it).
- Permission modes stay Ask / Auto / Plan / Bypass (page has three).
- Fonts stay Geist (the UX page itself uses Geist; Source Serif / DM Sans is demo-only).
- Hiding a reply goes on the `u` undo stack.
- "Fold": chat windows fold to a 32 px strip; section branches dock onto their message version switcher.
- Usage and Cost are Claude-only; empty providers hidden.
- Existing keys stay; only keys named in parity rows added.
- Section and Tidy buttons removed with the section layout; `relax` stays.
- Integrated GPU stays the default (`CLERSE_GPU` override; loads only the screen GPU's Vulkan driver).
- Process: one protocol-record owner per lane; merge commits per batch (no squash).
- The daemon no longer writes an event row per streamed token (ADR 0021); a crash mid-block loses only that block's unsaved text (checked with real Claude, scenario 26).
- Canvas zoom is drawn in steps (5% up to 100%, 10% above) to bound the text caches; saved zoom stays exact.
- Real tests ran on the main account from 21:38 while the second account was out of quota (owner's go).

## For the owner to decide

1. **Zoom steps:** zoom glides now move in 5% steps and a fit can be drawn up to 2.5 points off (bar says 46%, canvas at 45%). If it looks rough, the alternative is continuous zoom with a cache that evicts.
2. **Icon column beside a reply:** not on the UX page; kept, now one icon opens one View.
3. **`/pl` + Enter** picks a skill named `plugin...` over `/plan` when the real CLI lists one (list order).
4. **Section dragged past the window edge** stops with 140 px reachable (row C18); the page lets it follow the pointer.
5. **Integrated GPU by default** (`CLERSE_GPU` overrides): in headless sway the Intel-only path tore frames; a real display was not checked.
6. **Frame-time target missed:** the remaining cost is laying out every visible window on each pan frame (about 35% of a 20-tile frame); worth a batch only if panning 20 tiles feels slow to you.

## Failed or reverted

Reverted: the page-trim thread (OPT-A's memory change), removed after the review. (Trial L1a Helium output in `wt-5` was dropped before merge in favour of Neon; `full-p3` E2E failed as expected before the E2E batch merged.)

## Spend and account usage

- Real Claude spend, run 3 (conservative ledger: a killed process counts its full $0.50 cap): second account about $9.50 of its $80 cap; main account about $12.90 of its $50 cap. Ledger: `docs/status/cost-ledger.csv`.
- Builder accounts: the second account hit its 5-hour limit at least twice (03:10, 19:26); agy Gemini's 5-hour window was drained twice by `high`-effort lanes and its week is at about 21%; agy's Claude pool lost half its week to one 50-minute Sonnet lane and was not used again.

## Guided checklist (owner judgement)

Open the app:
- Normal (starts daemon automatically): `cargo build && target/debug/clerse` (or `cargo build --release && target/release/clerse`).
- Without Claude quota (fake CLI): `CLERSE_CLAUDE_BIN=target/debug/clerse-fake-claude cargo run -p clerse-daemon` in one terminal, then `target/debug/clerse` in another.

Check in order:
1. **Drag and motion feel:** open a chat with a branch tile and a Views window. Drag the section tab to move the section; drag a branch tile header (6 px+) over another tile and drop on the brick landing box; drag a View card out of the Views window (loose) and drop it back in; drag the main chat tab past the section middle to flip sides.
2. **Glide timings:** fold/unfold a section and the Views window (260 ms); double-click a gutter or section edge to reset layout (360 ms); send a first message in a new chat (420 ms composer glide); toggle Expand (`⤢`, 320 ms camera glide).
3. **Integrated-GPU default (`CLERSE_GPU`):** pan, zoom and drag on default launch (uses only the screen GPU's Vulkan driver). Compare with `CLERSE_GPU=any target/debug/clerse` (or `nvidia` / `amd` / `intel`) if you want to weigh discrete GPU feel against RAM and start-up.
4. **Branch delete button kept:** click `×` on a branch tile header in a section, then press `u` to confirm undo restores it.
5. **Zoom steps:** hold `+` / `-` and use Fit: does the stepped zoom look acceptable (decision 1)?
6. **Dim look:** open two chats on one canvas, click one and check the other recedes to clay colours; click **Focus** in the bottom bar and check all other windows fade to 0.18.

## Not checked

- A real display: everything visual ran in headless sway (frame tearing with the Intel-only driver was seen there only).
- A long human session: the longest automated sessions were 27 to 57 minutes.
- 41 parity rows cannot be driven headless (animation timings, system file picker, OS drag and drop, wheel scrolling): they rest on unit tests and the contact sheet.
- The contact sheet was not regenerated after the afternoon's fixes (reply order, hover spacing, zoom steps move a few states by some pixels).
- gpui 0.2.2 panics if the compositor sends key modifiers before a keymap (seen twice, only when the test harness relaunched the app).
