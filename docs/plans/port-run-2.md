# Port run 2: the canvas (part C) (plan, 2026-12-08; owner rulings in, waiting for the owner's go)

One long hands-off overnight run, part C of `docs/plans/port-run.md` (night 1 did B and H; record in
`docs/status/PROGRESS.md` "Port run, night 1"). The owner is away: no questions. The owner reviews in the morning
from one artifact page (pictures first) plus the run record. Expect the night to end inside C: the state file and
the morning page make any stop point reviewable, and the next night continues from the state file.

Revised after a Neon xhigh review of the first draft (verdict rework: 6 blockers, 8 majors, 2 minors; all taken,
`target-port-run/logs/R-PLAN2.agy.json`).

## Sources (in this order when they disagree)
Same as night 1 (`port-run.md` "Sources"): the artifact's live page (`artifact/index.html`, `menu.js`, `menu.css`;
whatever is designed there is ported as designed), then V010-SPEC "2026-12-07 tour decisions", `v0.1-slim.md`, the
rest of V010-SPEC; then `docs/plans/port-gap-map.md` (written before night 1: rows for the canvas still hold, Hub
rows are done). Preview-only helpers are never ported. New for run 2: `docs/plans/component-map.md` (written by C0)
says which theme component draws each artifact element.

## Owner decisions carried over (night 1, still in force)
- Backend changes are free (protocol, driver, bridge, schema); best code quality, not the smallest diff. Protocol
  change: type → test → PROTOCOL.md. SPEC §4 change: an ADR, written, not waited on.
- Hard safety rules from CLAUDE.md stay. Real tier: never a real Bypass turn, never a real `/clear` that deletes
  files. Real `claude` runs only by the coordinator (never an external builder), Haiku by default, $50 total
  (spent $0.68), every run in the ledger.
- Permission modes: four, Ask / Auto / Plan / Bypass → CLI `manual` / `auto` / `plan` / `bypassPermissions`; the
  window owns its mode; default Ask; ADR superseding 0006 (`port-run.md` "Calls made while planning").
- Retry / edit: port the artifact's `‹ n/N ›` switcher. Chat default size: `min(860, view w − 140) × min(900, view
  h − 200)`. The unmerged deny-note / per-branch-task branch is re-implemented, never merged blind (C27).
- Failing batch: up to 3 root-cause attempts (the third at high effort), then revert (Rules), HUMAN.md, dependents
  "blocked by <id>", move on. One test per behaviour at the lowest layer.

## Owner decisions for run 2 (2026-12-08)
- Three lanes (see Lanes). C0 shared components first, before the lanes split.
- Accounts: external first. Builders and reviewers run on claude2 (`run-c2`, Sonnet / Opus) and Gemini Neon
  (`run-agy`, Gemini only, never Claude models on agy). This session coordinates. When both external accounts are
  out, this session takes over with Sonnet (small batches) and Opus (heavy batches) subagents, never Fable (the
  Fable quota stays for the final review; takeover may eat into the weekly limit: accepted).
- Quota windows decide routing: Gemini's 5-hour window resets 01:00Z (20:00 EST) and every 5 hours after; claude2 has
  its own 5-hour limit. A Neon review costs about 3% of the window, a Neon build much more. Before launching on an
  account, read its last `LIMIT <account>` line in `logs/watch.log`; a limited account gets no new work until its reset.
- Bypass for the external helpers, with their deny lists and the watcher (night 1 setup).
- One Fable review of all of part C at the end; per-group reviews by the other model family.

## Owner rulings for run 2 designs (2026-12-08; a builder must not redesign these overnight)
- **C19 descriptions on request.** The daemon's auto `agent_describe` goes; "Let Claude write it" runs a
  one-shot aside turn (the btw command path, no tools, the chat's model) over the chat that returns one sentence,
  stored with `by: agent` through a new `chat.describe` RPC. No describe tool, so `--tools` and ADR 0010's cache
  prefix stay unchanged (ADR 0014). A describe tool in the main turn was rejected (it breaks the cache prefix).
- **C21 `/clear`.** The daemon evicts the chat's live process and starts the next turn without
  `--resume` (a new session id), instead of sending a literal `/clear` (B4: in-process, resets the CLI's per-turn
  cost). A `session_epoch` per chat (migration 0021): older messages stay in the window above a "cleared" divider and
  are no longer sent as context. The replaced transcript is deleted after a 7-day retention window by a
  daemon sweep at start and hourly. Deletion path rules below (Safety).

## Calls made while planning (owner may veto at approval)
- **Builders commit in their own lane.** Night 1 builders left a diff and a second agent split it into patches
  (H8b-split, Hfix-split), then every intermediate tree was checked again. Run 2: the builder commits as it goes
  (one concern each). Deny list: `git add` and `git commit` allowed (`git commit --amend` refused, a watcher HIGH
  kill); reset, rebase, checkout, restore, stash, branch, push stay refused; reviewers (`READONLY=1`, agy `read`)
  keep add / commit refused. `git merge main` is allowed for lane sync (Lanes).
- **No red commits.** A failing test is committed together with the code that makes it pass (TDD stays in the
  working tree). Per-commit gate includes the touched crates' tests (Rules).
- **A stuck or bad batch is reverted, never reset:** the coordinator records `refs/port-safe/<name>` in the state
  row at launch and, if the batch fails its third attempt or a review says rework, runs `git revert --no-edit
  <port-safe>..HEAD` in that lane (one revert commit per commit) and logs it. History stays; nothing is forced.
- **Gate in tiers** (night 1 ran the full suite 3–4× per batch, see Rules).
- **Reuse night 1's worktrees** `target-port-run/wt-B` (branch `lane-b`) and `wt-C` (`lane-c`) and their target dirs
  `target-B` / `target-C` (incremental builds; both branches are merged into main): `git merge --ff-only main` in
  each at the start. Their `target` entries are symlinks: cargo always gets `CARGO_TARGET_DIR`, `cargo clean` runs
  with it, never through the symlink.
- **Preview shots by script, not the Playwright MCP** (it was locked by other sessions on night 1): a new
  `target-port-run/bin/preview-canvas.cjs` (steps: keys, click, hover, drag, wait, shot) that finds
  `playwright-core` itself, so helpers can take them too.
- **Reserved numbers** (night 1 lanes collided at 0019 / 0020): migrations 0021 `/clear` epoch (C21d), 0022 deny note
  (C27); per-branch task lists use none (they live in the CLI's task dir, see C27). ADRs: 0013 permission modes
  (C23d), 0014 descriptions on request (C19d), 0015 `/clear` (C21d), 0016 retry / edit attempts as one message
  (C18, supersedes the branch-window part of ADR 0005); C27 amends ADR 0010 in place if it changes the task tools.
- **Night-1 calls folded into C:** (1) plan-turn flag on `PermissionRequest` → C23d. (4) undo matched by call
  equality → C28, mandatory: `crates/clerse-ui/src/undo.rs` is shared by the Hub and the canvas, so `in_flight`
  is keyed by the client request id (`app/client.rs` assigns one; `chat/live.rs` drops it today). The reopened chat
  that shows its top instead of its tail (PROGRESS, night 1 B1) → C28. The other night-1 calls stay in HUMAN.md.

## Safety (C21, C23, C27, real tier)
- **`/clear` deletion path.** CLI transcripts live under `~/.claude/projects/<cwd key>/`, not `CLERSE_DATA_DIR`. The
  daemon takes the transcripts root from `CLERSE_TRANSCRIPTS_DIR` (default: the CLI's own location); every test sets
  it to a temp dir, and a test helper refuses to run a `/clear` test without it. Deleting checks: the file name is
  exactly `<uuid>.jsonl` for the session this chat replaced; the canonical parent equals the canonical
  `<root>/<cwd key>`; no symlink is followed (`symlink_metadata`); anything else is logged and kept. Never a real
  `/clear` that deletes: real-tier only checks the fresh session id.
- **C23d invariants, each with a test:** the btw / aside command stays exactly as today (its fixed mode and prompt
  flags, see `aside_command` in `drivers/claude/command.rs`); `--dangerously-skip-permissions`, `acceptEdits` and
  `dontAsk` never appear in any command; Bypass and Auto reach the CLI only from a mode the user picked for that
  window; a branch or fork starts in Ask whatever its parent's mode (a Bypass parent never leaks into a fork); plan
  mode records the model the CLI actually answered with (B4: plan answered on Sonnet with `--model haiku`).
- **C27 bar:** the deny note and per-branch task lists are re-implemented only if each has tests at the lowest layer,
  meets the guardrails (no in-process UI shortcut, protocol documented) and fits the artifact; task files are written
  under `CLERSE_TASKS_DIR` (default the CLI's task dir), a temp dir in every test. Otherwise list it in HUMAN.md.
- **Watcher:** an external builder's command that sets `CLERSE_REAL` or calls `scripts/claude-capped.sh` is a HIGH
  kill (night 1 only warned).

## Done before the run (coordinator, at approval; each change tested)
- Owner: delete `target-port-run/target-t1`, `target-port-run/tmp/`, `target-port-run/wt-H2b-t1*` (frees ~7.5 GB;
  24 GB free today; the run itself never deletes directories). Same plugin and bypass setup as night 1
  (`port-run.md` "Done before the run").
- Commit this plan, `docs/status/port-run-2-state.md` (batch table from Batches, one row per lane, `refs/port-safe`
  column), a redirect line in `docs/status/port-run-state.md` ("part C continues in port-run-2-state.md"), and the
  HUMAN.md cleanup line (keep wt-B / wt-C / target-B / target-C for run 2).
- Repo scripts (one commit, gate + e2e): `scripts/shot.sh` and `scripts/e2e-fake.sh` use
  `${CARGO_TARGET_DIR:-$root/target}` for binaries and e2e's build uses `${E2E_JOBS:-8}` for `-j` (shot.sh does not
  build), so a worktree
  lane runs them with its own target dir and `-j 4`.
- Helpers in `target-port-run/bin/` (git-ignored, tested with throwaway prompts like night 1):
  - `run-c2`, `run-agy`: `CARGO_TARGET_DIR` for wt-C as for wt-B; `git add` / `git commit` allowed for builders,
    refused for reviewers; `run-c2` takes `EFFORT=<level>` (`--effort`) for third attempts.
  - `run-retry`: writes its pid to `logs/<name>.retry.pid`; LIMIT / RETRY / GAVEUP lines carry the account
    (`LIMIT c2 <name>: …`); before resuming it checks `logs/<name>.superseded` and exits (logging `SUPERSEDED`) if
    present. Takeover or moving a batch = touch `logs/<name>.superseded`, kill the retry pid, then start the new
    builder.
  - `watch-agents.py`: `git commit --amend`, `CLERSE_REAL`, `claude-capped.sh` added to HIGH.
  - `cap-build`: a `flock` slot cap: at most 2 compiles at once, 1 when MemAvailable < 12 GB (waits for a slot).
  - `preview-canvas.cjs` (above).
- Prompt and lane files: `EXTERNAL-PREFIX.md` (commits allowed, no red commits, gate tiers), `REVIEW-PREFIX.md`
  (design source = `artifact/index.html` for the canvas, not `menu.js`), `BRIEF-COMMON.md` (gate tiers, component
  map, preview script instead of Playwright MCP, colour note, `CLERSE_TRANSCRIPTS_DIR` / `CLERSE_TASKS_DIR`),
  `LANE-B.md` (daemon + composer lane: `crates/clerse-daemon`, protocol, `chat/input.rs`, `chat/composer.rs`,
  `app/ui_state.rs` attach rows) and `LANE-C.md` (rail, menus, `popups/`, `btw/`, theme popups).
- Morning page: `target-port-run/page-2/` (copy of `page/` with `build.py` reading `port-run-2-state.md`, base
  commit and start time as arguments, status counted with `startswith("done")`, title "night 2", plus lane status
  and account usage sections), never overwriting night 1's `page/`. New private artifact "Clerse port run, night 2".
- Start the helpers (below), check a test line reaches `logs/watch.log`, smoke-test `run-c2` and `run-agy` once each.

## Helpers: start and stop
Start (from the repo root):
- Watchdog timer: `systemd-run --user --unit=port-watchdog --on-calendar='*:0/30' "$PWD/scripts/port-watchdog.sh"`
- Preview server: `systemd-run --user --unit=port-artifact-http --working-directory="$PWD/artifact" python3 -m
  http.server 8740 --bind 127.0.0.1` (ports 8731 / 8732 belong to other sessions).
- Sleep inhibitor: `systemd-run --user --unit=port-inhibit systemd-inhibit --what=idle:sleep --who=port-run
  --why="overnight port run" sleep 14h`. If the owner moves or suspends the machine, the lanes pause; on resume the
  coordinator logs it, restarts the inhibitor, and checks every lane's process is still alive (night 1 lost time here).
- Watcher: `python3 -I target-port-run/bin/watch-agents.py >> target-port-run/logs/watch.log 2>&1 & echo $! >
  target-port-run/logs/watcher.pid`.
- Coordinator Monitor: `tail -n0 -F target-port-run/logs/watch.log | grep --line-buffered -E
  'KILLED|ALERT|DONE|STALL|LIMIT|RETRY|GAVEUP|SUPERSEDED'`, re-armed every 30 minutes.
Stop (finish step, after the morning page and PROGRESS record):
- `kill $(cat target-port-run/logs/watcher.pid)`; `systemctl --user stop port-watchdog.timer port-artifact-http
  port-inhibit`; `systemctl --user reset-failed 'port-*'`.
- TaskStop every Monitor and any subagent still listed (night 1 left one "waiting on 2 shells"); check no `run-c2`,
  `run-agy` or `run-retry` process is left (`pgrep -af 'run-(c2|agy|retry)'`); ScheduleWakeup stop.
- HUMAN.md cleanup line says which helpers are stopped and what scratch is safe to delete.

## Rules for the run
Night 1's "Rules for the run" and "Watchdogs" (`port-run.md`) apply, with these changes:
- **Gate tiers.**
  - Each commit: `cargo fmt --check`, `cap-build cargo clippy --workspace --all-targets -- -D warnings`, and
    `cargo nextest run -p <each crate the commit touches>` (no red commits).
  - Each batch, once, at its last commit: the full `cargo nextest run --workspace` + `cargo test --workspace --doc`.
    The builder runs it; the coordinator does not repeat it unless the numbers are missing or a merge changed the
    tree since.
  - Each merge of a lane into main: the full suite once on the merged tree.
  - `scripts/e2e-fake.sh` (it drives the canvas: add project, prompt, card, branch, View drag at fixed screen
    coordinates, plan, btw, close / reopen): at the end of part C, after each merge into main, and in every batch
    that changes what it drives. Batches that must run and update it: C5 (chat width moves the View head the script
    hovers), C6–C10 (their pointer steps, below), C13 (branch placement), C23 (mode pill), C12 (full screen).
- **Reuse before writing.** Every UI brief points at `docs/plans/component-map.md`. Search `clerse-theme`
  (components, shapes, gallery) first. A new shape or component goes in `clerse-theme` with a gallery entry, never in
  a feature folder. Copying a component across lanes is a review finding.
- **Shared files** (edits small and additive: new match arms, new items at the end; the brief names which of these
  the batch may touch): `app/workbench/{mod,routing,overlays,clicks,sync}.rs`, `app/ui_state.rs`,
  `state/{keys,mod}.rs`, `fixtures/mod.rs`, `chat/window/{mod,draw,body}.rs`, `canvas/scene.rs`, `derive/*`,
  `tests/derive_scene.rs`, `clerse-theme/src/tokens.rs`, protocol `records.rs` / `messages.rs` / `events.rs`,
  `docs/spec/PROTOCOL.md` and `docs/spec/V010-SPEC.md` (each lane edits only its own section).
- **Tapes ship with their batch:** a batch that adds a daemon flow the UI shows adds its tape. Night 1's unbuilt Hub
  tapes (archive / collections, rules, cost) are batch C26h in lane C.
- **Memory and disk:** lane A `-j 8`, lanes B and C `-j 4` (`cap-build`'s slot cap holds the total). Before a build:
  lane A needs MemAvailable ≥ 8 GB, lanes B / C ≥ 6 GB (wait 60 s, up to 20 min, then pause the lane and log it).
  Disk under 15 GB free → pause lane C and `CARGO_TARGET_DIR=target-port-run/target-C cargo clean`; under 15 GB
  again → pause lane B the same way. Lane A never pauses for disk while another lane can.
- Never `rm -rf` (the coordinator slipped once on night 1; a nonexistent dir, no harm).
- **Restart** (night 1 Watchdog 4): the loop prompt is idempotent. On each firing: read the state file, `git status`
  and `git log` in every lane, `pgrep -af 'run-(c2|agy|retry)'`; a batch with a live builder or a waiting retry is
  left alone; a batch with neither: keep its commits if the batch gate passes on them, else revert to its
  `refs/port-safe` (above) and restart it; write a resume line; continue.
- **One builder per tree.** Before any takeover, move or relaunch: touch `logs/<name>.superseded`, kill its
  `run-retry` pid and its builder pid, check `pgrep` shows none, then start the new builder. Hand back to an external
  account only at a batch boundary.
- **Resume notes:** at every lane boundary (a batch committed, a merge, a takeover or hand-back) the coordinator
  writes a short RESUME NOTE in the state file log: what each lane is doing, which external session is running or
  waiting (name, session id, resume time), what to do on its DONE, and the finish steps.
- **Heartbeat lines** carry the lane: `$(date '+%F %T') A:<batch> <step>` (B:, C:, X: for the coordinator).
- **Preview colours:** Chrome screenshots render the artifact's dark backgrounds a few steps off the CSS values
  (night 1: `#151110` / `#1D1918` in the PNG for `--app:#131211` / `--card:#1b1a19`; accents like brick `#C9553F`
  match). Compare colours against `artifact/menu.css` / `index.html` values and `tokens.rs`, never against preview
  pixels; compare geometry, layout and text against the shots.

## Lanes
| Lane | Where | Work | Builder (first choice → fallback) |
|---|---|---|---|
| A | `main` (repo root, `target/`) | C0, geometry C5 → C14, then the tail | claude2 Opus → Neon high → this session |
| B | `wt-B` (`lane-b`, `target-B`) | daemon + protocol, then composer UI | Neon high → claude2 Opus → this session |
| C | `wt-C` (`lane-c`, `target-C`) | rail, menus, popups, radials, Hub tapes | claude2 Sonnet → Neon high → this session |

Why three (compared while planning):
- One lane: no merges, but about 34 batches in a row; slowest.
- Two lanes: the second lane carries daemon + its UI + the non-geometry UI (~21 batches) and ends after lane A.
- Three: lane A's geometry chain (~10 heavy batches, one after another) sets the finish time either way; B and C
  fit beside it. Night 1's three lanes collided because they shared the Hub's files; these are split by file, and
  batches that need another lane's files wait for its merge (the order below).
- Fallback: MemAvailable or disk low, or claude2 out with Neon busy → lane C pauses first, then B; A keeps going.

Merges (no rebase: builders cannot rebase, and night 1 synced by merge): at each of its batch boundaries a B or C
lane runs `git merge main` when `main` is clean (its builder resolves conflicts and commits the merge in its
worktree; the batch gate runs on the result); at a lane-A boundary the coordinator runs `git merge --no-ff lane-b`
(or `lane-c`) on `main`, then the merged-tree suite. Before each merge into main the coordinator greps the incoming
diff for duplicate functions / components against `main` and reads the shared files' hunks.

## Batches
Each batch is a vertical slice (daemon + protocol + UI + tests + fixture + shot as needed). Gap-map rows give sizes
and anchors. "after X" = starts only once X is merged into main and the lane has merged main.

**C0 shared components (lane A, before B and C start)**
- `docs/plans/component-map.md`: each artifact canvas element (by `index.html` anchor) → the existing `clerse-theme`
  component, or "new in C0", or "new in <batch>".
- New in `clerse-theme`, each with a gallery entry and pure geometry tests: the left popup shell (300 px, one open at
  a time; C15, C16), the round icon button + arc layout (C17), drag / resize hit zones and cursors (C6, C8), one
  suggestion list that bulges out of the composer (C20b, C22), the `‹ n/N ›` pill (C18), the approvals-off cue
  (C23u). No visible change in the app yet, so no shots beyond the gallery.

**Lane A: canvas geometry** (one after another)
- C5 chat default size (artifact formula; updates e2e's View coordinates). C6 resize handles. C7 double-click a handle
  resets the size.
- C8 drag a chat by its head. C9 the drag carries its section (Views, branches, frame), one undo step.
- C10 overlap push-down (the artifact's mover precedence). C11 Section button toggles frames.
- `scripts/e2e-fake.sh` pointer steps (each checks the saved `canvas.set` values exactly, like night 1's View drag):
  C6 "resize a chat by its corner handle"; C7 "double-click the handle, size back to the default"; C8 "drag a chat by
  its head"; C9 "the drag moved its branch and View by the same delta"; C10 "a chat dropped onto another pushes it
  down".
- C12 full screen (expand; camera restored on exit); hides hover radials and left popups while expanded (artifact
  `!box.before`, `index.html:3218`; C17 builds on it, C28 verifies).
- C13 branch placement (corner rule, nudge) + hover branch icon.
- C14 Tidy tiles the Views beside the chat; `g` goes. The Tile button is removed by C15 (its file), not here.

**Lane B: daemon + protocol, then composer UI**
- Daemon group, then a review before any UI half: C20a `slash_commands` from init + C24a subagents in the parser and
  protocol (one batch: both change `parser.rs`); C19d descriptions on request (ADR 0014, owner ruling);
  C22d file-list RPC (respects .gitignore); C23d permission modes (ADR 0013, Safety invariants, plan-turn flag on
  `PermissionRequest`); C21d `/clear` (migration 0021, ADR 0015, Safety deletion path); C25d link chain sends only
  changed tabs (verify against the daemon, fix if not).
- Composer UI, in this order: C23u mode pill (four modes) + approvals-off cue → C20b slash menu + natives (`/plan`
  uses C23's modes) → C21u `/clear` in the window (divider) → C22u `@file` completion (both in `chat/input.rs`) →
  C3 composer `+` menu (Upload a file, Add an image, New note, btw; after C2b, which makes New note work).
- C19u description edit / "Let Claude write it" and C24b subagent strip edit `chat/window/*`: they run after C11 and
  C12 merge (C24b sits above the section frame, artifact `agTop`, and quiets on expand, `C.agQuiet`).

**Lane C: UI outside the canvas layout**
- C1 rail (logo, Add, `?`, Waiting, Clerse, Settings). C2a Add menu (Chat, Note, Image, File; a View made there starts
  unlinked at screen centre; an image tab draws the image, not text: HUMAN.md item) → C2b Working Note editor.
  C4 `?` keys sheet content.
- C15 Views list left popup (removes the Tile button) → C16 btw history as a list in the btw panel → C17 hover
  radials (arc, 90 ms, two round buttons per side, no labels; opens C15 / C16; after C12, hidden in full screen).
- C25u Progress tab: plan + own items in one tab.
- C26h tapes for night 1's Hub flows (archive / collections, rules, cost).

**Tail (lane A, after B and C are merged)**
- C18 retry / edit switcher (ADR 0016; shares `derive/windows.rs` with C13). C24c subagent directory + full-screen
  tabs drop-down (after C12, C24b). C27 deny note (0022) and per-branch task lists, if they meet the Safety bar.
  C28 verify and fix pass: `Undo::in_flight` keyed by request id (Hub and canvas), a reopened chat opens at its tail,
  minimap, launch animation, canvas undo coverage (tab close, hide / show children, 60-step cap), radials and left
  popups hidden in full screen.
- End of C: merged-tree gate, `scripts/e2e-fake.sh`, the Fable review of all of C, one fix batch, then finish.

## Per-batch loop
1. Coordinator: re-read Rules and the state file; write the brief (artifact anchors, spec lines, gap-map row,
   component-map rows, the shared files it may touch, acceptance: tests, fixture, shot state, e2e yes/no, reserved
   migration / ADR numbers). Prompt = `EXTERNAL-PREFIX.md` + `BRIEF-COMMON.md` pointer + brief. Record
   `refs/port-safe/<name>` in the state row.
2. Builder (lane's account, via `run-retry`): tests and code together per commit (no red commits) → batch gate →
   fixture + shots, looked at. Report = the BRIEF-COMMON report format.
3. Review per group, by the other model family (Neon xhigh read-only for claude2's work, claude2 Opus read-only for
   Neon's): groups = C0 · C5–C7 · C8–C10 · C11–C14 · lane B daemon group (C20a+C24a … C25d, right after C25d,
   before any UI half) · lane B composer UI · C19u + C24b · C1–C4 · C15–C17 + C25u + C26h · the tail. A fix batch is
   checked by the coordinator reading its diff; it gets its own review only if it is larger than ~300 changed lines
   or touches the bridge, the driver, a migration or a deletion path.
4. State file row (commits, shots, calls) + heartbeat line + resume note. Republish the morning page.

## Watchdogs
Night 1's set: deny hook, memory caps (`cap-build` with its slot cap / `cap-run`), heartbeat + `port-watchdog.timer`,
`/loop` with a 30-minute fallback wakeup, cost check before any real run, disk check before a build. Plus:
`watch-agents.py` (KILLED / ALERT / STALL, written to `logs/watch.log`) and the launchers' DONE / LIMIT / RETRY /
GAVEUP / SUPERSEDED lines, watched by a Monitor the coordinator re-arms every 30 minutes.

## Morning page
`target-port-run/page-2/`, artifact "Clerse port run, night 2": top figures, one card per batch (preview beside
Rust), lane status, account usage (claude2 spend, Neon quota events), calls made, reverted / stuck batches, then the
PROGRESS record and HUMAN.md entries.

## Handoff prompt (run session, typed after `/loop`, no interval)
> Run or continue the port in `docs/plans/port-run-2.md`, hands-off. Read the whole plan and
> `docs/status/port-run-2-state.md` first; follow the plan's sources, decisions, safety, rules, lanes, batches and
> per-batch loop exactly; use `docs/plans/port-gap-map.md` and `docs/plans/component-map.md` for what exists.
> Continue from the first batch not done in each lane. Don't ask me anything; I'm away until morning. When every
> batch is done, stuck or blocked, or the budget is out: final morning page, PROGRESS record, HUMAN.md entries, stop
> the helpers, then stop the loop.

## Open for the owner before the run
- C19 and C21: ruled (recommended designs accepted, 7-day retention).
- Veto any call (builder commits, no red commits, revert instead of reset, gate tiers, worktree reuse, reserved
  numbers, night-1 calls folded into C23d / C28).
- Then the coordinator does "Done before the run" (about an hour, tested) and the run starts.
