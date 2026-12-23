# v0.2.0 run: port the frozen artifact, make it fast, add drivers

Status: **approved by the owner, 2026-12-21; running.** State: `docs/status/overnight-run-state.md`. General rules: `autonomous-runs.md`. Where the two differ, this file wins.
Runs from approval to **2026-12-24 08:00**, then stops. Nothing runs 24-28 December.

## Goal
Clerse v0.2.0 is good enough to build Clerse in Clerse: everything in the frozen artifact, the same feel, far faster than
v0.1.0, Codex as a second agent, and a repo that is smaller and clearer than before.

Sources, first wins: this file, `docs/artifact/versions/ux/` (frozen at `a26b063f`), ADRs, `docs/spec/DRIVERS.md`, SPEC.
Drop order if time runs out: Antigravity base, competitor comparison, `spawn_agent`. Never parity, speed or reliability.

## Owner decisions (2026-12-21)
- The run changes protocol, schema, dependencies and gpui patches without waiting. Each decision is logged (ADR or state file).
- Dependencies: well known, maintained, compatible licence, pinned, checked for advisories. New `unsafe` needs a reason and an
  xhigh review. Zed's editor crates are GPL: take techniques, never code.
- No data to keep from v0.1.0: no migration from it. Versioned migrations and backups start with v0.2.0.
- Keyboard control stays out. No `git push`. Bypass mode for this session and the claude2 builders.
- Real Claude tests: a fresh $50 from the start of this run. Codex: short runs on the owner's plan. Antigravity: its quota is
  low, so at most 3 prompts, on Gemini Hydrogen (Low).
- Machine is quiet 02:00-08:00 (owner, 2026-12-22; was 01:00). Performance is measured only then, with no builder running.

## Phases
| # | Phase | When (Dec) | Done when |
|---|---|---|---|
| 0 | Set up | 21 night | State file, tag `pre-v020-run`, watchdog on, old worktrees checked, rows below split into testable rows |
| 1 | Foundations (F) | 21 night - 22 morning | F1-F6 merged, full suite green |
| 2 | Features (P) and drivers (D) | 22 | Every P and D row merged with its proof |
| 3 | First benchmark | 23, 02:00-04:00 | v0.1.0 and new build measured back to back |
| 4 | Feel (V), speed (S), hardening (H) | 23 | Targets met or floor proven; every finding fixed or listed |
| 5 | Cleanup (C) | 23 evening | Whole-repo review applied, full suite green; strict senior review after Lauren Tan (owner, 22 Dec 23:14): no comment that excuses code, each excused fault fixed or listed in UNSETTLED.md, a test keeps such comments out |
| 6 | Final numbers and evidence (E) | 24, 02:00-08:00 | Evidence page ready, state file `status: DONE` |

## Work
One builder per row. "Needs" is what must be merged first. Files are the main ones, to keep builders apart.

### F: foundations
| Row | What | Files | Needs |
|---|---|---|---|
| F1 | Protocol and schema in one go: accounts, tool `kind`, optional cost and context categories, thinking, child chats, shells, Views windows and stacks, two permission modes, stored deny reason, version call (`DRIVERS.md` §5) | `clerse-protocol`, `daemon/data` | - |
| F2 | Driver trait and capabilities; Claude moved behind it with no behaviour change, fixture tests stay green | `daemon/drivers`, `control`, `execution` | F1 |
| F3 | Section layout as pure code: column under the chat, own widths, fit, push-only-neighbours, landing box from the same function as the drop | `ui/canvas` | - |
| F4 | One window engine for chat, branch, agent and shell windows | `ui/chat`, `ui/derive` | - |
| F5 | Render base: a pan or drag moves finished windows instead of laying them out again; per-frame counters for the merge gate | `vendor/gpui`, `ui/app` | - |
| F6 | Motion base: one place for the artifact's durations and curves, reduced motion included | `ui/theme` | - |

### P: parity with the artifact (source = `ux` commit)
| Row | What | Source | Needs |
|---|---|---|---|
| P1 | One outlined landing box for every drag; Esc puts it back | `33bc2450` `e95d970d` | F3 |
| P2 | Windows stack below the chat, which stays top left; section fits after a move; opening never widens a section with room; an edge moves only its neighbours; hand-set widths survive a restart | `929654a0` `fb16aa8d` `739c03a7` `9cabaf69` `af8cd654` | F3 |
| P3 | Any number of Views windows; minimise to a round symbol; stack as tabs; cards move between sections; card and window light each other; no View opens by itself; section fold removed | `d6955306` `2dede661` `54469958` `032831b8` `ab1d5941` `a1c22335` | F1 F3 |
| P4 | A branch is a full chat with its own turns; explicit branches; retry and edit replace, undo restores; `1/2` counts branches only; a new branch keeps model, account, effort and mode; pull a message out | `f15b4215` `ca47b089` `0803a06a` `caeade72` `281a06fc` | F1 F4 |
| P5 | Agents: header chip (red when stuck or asking), left list, one tabbed window per chat, open all, minimise one | `a0cb9f24` `c696bb93` `3b4e917f` `9e268abb` `e82aec0b` | F4 |
| P6 | Background shells: fourth fan button, list, tabbed window, Tell Claude | `acdf4f5e` `a26b063f` | F1 F4 |
| P7 | Composer: accounts in the picker, effort by model, Auto and Bypass only (ADR 0023), picture thumbnails, picker never cut off | `174f0323` `e46645c6` `5fc18a02` | F1 F2 |
| P8 | Rename inside the header and in the chat's own tab; true full screen at any zoom; "Edited 3 files" unfolds; Waiting keeps its selection; view glides back after a left popup | `5654f539` `3064c138` `3293a513` `f823207d` `eb612550` `631eef7a` | F4 |
| P9 | `/clear` keeps every window in place | `36a66998` | P2 P4 |
| P10 | Hub and Settings: agent marks, usage per account, the logo that is missing in the app | `174f0323`, `UNSETTLED.md` | F1 |
| P11 | Decided earlier, not built: find `claude` outside `PATH`; back up before a migration; refuse newer data; notice an old daemon; 4 GB / 1 hour idle process budget; the six known bugs in `UNSETTLED.md`; a repo's own `.claude/settings.json`: ask once per folder, remember it, "no" still loads its `CLAUDE.md` (`next.md` v0.2.0 c) | `next.md` | F1 |

### D: drivers (`DRIVERS.md`; its §7 recommendations are the defaults)
| Row | What | Needs |
|---|---|---|
| D1 | Codex through `codex app-server`: schema exported and pinned, version check, fake server, text, tools, diffs, stop, resume, fork | F2 |
| D2 | Codex permissions, questions, plan, limits, models. "Always allow" is per driver and never copied | D1 |
| D3 | ACP base with a fake agent, `agy acp` as its first user. No Bypass on it | F2 |
| D4 | Second Claude account | F2 |
| D5 | Move a chat to another agent or account: replay with one line per tool call, trimmed to the new model | D1 D4 |
| D6 | `spawn_agent`: agents on any model, as the artifact shows. ADR first (SPEC §4.7); 3 at once, depth 1, never more rights than the parent | D1 P5 |

### S: speed and memory
Every merge passes a cheap gate from F5: redraws, layouts and allocations per scenario must not rise. Phase 4 goes further.

| Metric (`perf.sh`, release) | v0.1.0 | Goal |
|---|---|---|
| CPU per frame, 5 scenarios | 8-29 ms | 0.8-2.9 ms |
| Gap between frames, p95 | 32-68 ms | 8.3 ms (your 120 Hz display) |
| Load at today's smoothness | 20 tiles, 400 messages, 1 stream | 200 tiles, 4,000 messages, 10 streams |
| Start to first frame | 192-216 ms | 20 ms |
| UI memory added by 20 tiles | 15 MB | 1.5 MB |
| UI memory, idle | 44 MB | lowest provable floor |
| Daemon memory | 8-9 MB | under 4 MB, flat at 100 chats |

v0.1.0 numbers are from 2026-12-20, headless, and are measured again in phase 3. **A full 10x on idle UI memory is not
possible:** the GPU driver and system libraries alone took about 13 MB. Start-up may hit a GPU floor too. Where a floor stops
us, the report shows what it consists of. A metric is finished after three different ideas in a row gain under 3% each.

First ideas, biggest known cost first: move cached windows on a pan (about 35% of that profile is repeated layout); build only
visible rows of long replies, code and diffs; free frame buffers after a peak; join text deltas per frame; parse off the UI
thread; load a chat by page; index system fonts after the first frame; drop parsed text of far-away chats. Research first:
Zed and gpui upstream, whatever is public on Discord's Phoenix, and user complaints about Orca and T3 Code.

### V, H, C, E
- **V, feel:** the same scripted action recorded in the artifact and the app, frames side by side. Timing, curve, spacing, colour.
- **H, hardening:** kill the daemon, the CLI or the app mid-turn; broken and huge CLI output; full disk; 8-hour soak split over
  the nights; fuzzed parsers. Security: two independent xhigh reviewers on the socket, permission bridge, child environment,
  hostile repos and driver logins. A finding counts only with a failing test. Then real Clerse tasks done inside Clerse.
- **C, cleanup:** dead code, duplicates, files over 1,000 lines with more than one job, stale docs. No behaviour change, so
  tests stay as they are. README and `docs/media/` redone. A before/after table: lines, files, dependencies, build time.
- **E, evidence:** one private page: numbers against v0.1.0 (and Orca and T3 Code if measured), parity table with a picture or
  short clip per row, calls made, what is unfinished. Readable in 10 minutes.

## Who does what
| Work | Runs on |
|---|---|
| Orchestration, merges | this session, Opus 5.6 high |
| Most builders | Opus 5.6 medium, claude2 first, this session's subagents beside it |
| F1, F2, F3, F5, D2, D6, permissions, security, final review | xhigh subagent for the design or the review |
| Captures, fixtures, renames, moves | Sonnet 5.6 |

- claude2 reports a **Pro** plan. On 2026-12-21 at about 22:00 it had 32% of its week left, renewing 22 December 03:00: spend
  that tonight, then the new week. When it is out, this session takes the batch and claude2 rejoins after its reset.
- A review runs on the other account than the build. Only risky rows get one; the rest have the gate.
- An agent starts only for a row that is ready, with one deliverable, and never repeats a check the gate runs.

## Machine
- Up to 12 builders and 4 reviewers or designers (owner, 2026-12-22: twice as much work that does not compile; before, 6 and 2). **At most 4 compiles**, low
  priority, by available memory: 4 with 12 GB, 3 with 10, 2 with 8, else 1. A compile is stopped after 20 minutes. Release
  builds use a quick profile, except the final measurements. Builders write first, then check only their own crate. The full suite runs once per phase.
- A worktree with a build folder per builder, as far as the disk allows: new builds pause under 25 GB of free disk; finished build folders go first.
- When main moves during a gate, only the crates both sides can affect are checked again. A shared test broken on main holds every gate until it is fixed.
- Large rows (F2, D1, P4-P6) are merged part by part.
- The watchdog (`dev/scripts/runs/watchdog.sh`, every 5 minutes) resumes this session, flags builders silent for 45 minutes,
  pauses builds when disk or memory is low, and does nothing after the end time in the state file.

## On approval, before the first builder
1. `CLAUDE.md`: the $50 cap counts from this run; `docs/status/cost-ledger.csv` gets a marker row. The real-test wrapper is
   limited to 100 processes of $0.50.
2. Write `docs/status/overnight-run-state.md` with `until: 2026-12-24 08:00`, tag, start the watchdog and the sleep inhibitor.
3. Leave the `genui` branch (13 commits not on `main`) and the uncommitted files in `wt-R` and `wt-rel` alone.
