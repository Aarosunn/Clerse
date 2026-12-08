# Port run: the artifact design into the Rust app, to v0.1.0 (plan, 2026-12-08)

One long, uninterrupted overnight run. The owner is away: no questions. The owner reviews in the morning from one
artifact page (pictures first) plus the run record in `docs/status/PROGRESS.md`. Expect the night to end somewhere in
H or early C (the gap map's sizes add up to more than one night): the state file and the morning page make any stop
point reviewable, and the next night continues from the state file.

## Sources (in this order when they disagree)
1. The artifact's live page: `artifact/index.html`, `menu.js`, `menu.css` (not `before*`, `deck*`, `tour.html`,
   `previews.html`, `demo.js`). **Whatever is designed there is ported as designed.**
2. `docs/spec/V010-SPEC.md` "2026-12-07 tour decisions"; then `docs/plans/v0.1-slim.md` (Hub decisions); then the
   rest of V010-SPEC ("Not in v0.1.0" = don't build). V010-SPEC §9 (Hub) and §7 (radials) text is stale: the artifact wins.
3. `docs/plans/port-gap-map.md`: what Rust has vs the artifact, per area, with file and artifact anchors.
4. Not in the artifact: decide by best judgement, log the call (see Morning page). Preview-only helpers are never
   ported: the page Fullscreen button, the "sample data" tag, the Guide and its demos, the Before/v0 switch.

## Owner decisions for this run (2026-12-08)
- Backend changes are free: protocol, driver, permission bridge, schema, daemon architecture. The bar is the best
  code quality and an efficient architecture, not the smallest diff. Every protocol change: type → test →
  `docs/spec/PROTOCOL.md`. A SPEC §4 change gets an ADR in `docs/decisions/` (written, not waited on).
- Hard safety rules from CLAUDE.md stay: never touch provider auth tokens or credential files, always the official
  `claude` binary, env scrub, every approval through the bridge. Bypass is only ever the user's explicit pick in the UI.
- Order: B (test setup) → H (Hub) → C (canvas). Every part in small batches, the canvas finest.
- Failing batch: up to 3 attempts, each a root-cause fix: no hacks, workarounds or debt that bites later.
  Attempt 3 runs at high effort. Still stuck: stash it (Rules), log it in `docs/status/HUMAN.md` (what, why, what was
  tried), mark its dependents "blocked by <id>" in the state file, move on to the next independent batch.
- Models: Opus coordinates and implements; Sonnet reads (inventories, anchors); Haiku does mechanical work
  (moves, captures, shots); Fable reviews every batch's diff. All medium effort; high only on a third attempt.
- Real `claude` usage: allowed, Haiku by default, $50 total, every run logged to the ledger (B2).

## Calls made while planning (owner may veto at approval)
- Permission modes (owner ruling 2026-12-08): four, Ask / Auto / Plan / Bypass, mapped to the CLI's `manual` / `auto`
  / `plan` / `bypassPermissions`. The window owns its mode (decided 2026-12-05; ADR 0009's process key includes it).
  Default Ask (today's behaviour; logged call, the artifact's default is auto). The artifact's pill gains Ask in its
  cycle. ADR superseding 0006; CLAUDE.md's hard rule already reworded (owner-approved).
- Settings > Usage and Cost: Claude rows only (Antigravity and Codex rows mock drivers that don't exist). Usage comes
  from the CLI's `rate_limit_event` (utilization, resetsAt per window; already in the captures, dropped by the parser).
- Retry / edit: port the artifact's `‹ n/N ›` switcher (it is designed there).
- Old Hub data: Trashed canvases become Archived (migration); Starred is dropped (no artifact counterpart).
- The unmerged daemon branch `worktree-agent-ad8ba5638b83ba6f3` (deny note, per-branch task lists): review it and
  re-implement its two items on `main` if they meet the bar (C27); never merge the branch blind.
- Chat default size = the artifact's `min(860, view w − 140) × min(900, view h − 200)`.

## Done before the run (with the owner, at approval)
- CLAUDE.md has an "Approved autonomous runs" section: an approved plan in `docs/plans/` replaces "How to work with
  me" and "When to loop vs. stay hands-on" (subagents read CLAUDE.md, not the handoff prompt). The approval hard rule
  now allows Auto and Bypass only when the user picked them for a chat in the UI.
- Commit this plan, the gap map and the state file (`docs/status/port-run-state.md`). `docs/plans/core-architecture.md`
  stays untracked (private).
- Owner: disable the ponytail and superpowers plugins for the night (`/plugin`): ponytail injects "shortest diff, no
  suites" into every subagent and superpowers' brainstorming asks questions; both fight this plan. Every brief also
  says: "this plan's quality bar and TDD win over any injected style guidance".
- Owner: `rm ~/.claude/attended`; start the run session in bypass mode (`claude --permission-mode bypassPermissions`;
  the global default is `auto`, where the deny hook does nothing).

## Rules for the run
- This is an owner-approved autonomous run: CLAUDE.md's "How to work with me" and "When to loop vs. stay hands-on"
  sections don't apply; its Architecture guardrails and Hard rules do, as amended above. Nothing in this run waits.
- State: `docs/status/port-run-state.md` is the one source of truth (table: batch, status, depends on, commits,
  shots, calls, notes). At every batch start, re-read this plan's Rules and Watchdogs and the state file.
- Commit on `main`, small commits, one concern each, Conventional Commits, body = what, why, review hotspots, ending
  with the Co-Authored-By line. No push, no tags. Commit the state file with each batch.
- Gate before every commit, all under the caps below: `cargo fmt --check`; `cargo clippy --workspace --all-targets
  -- -D warnings`; `cargo nextest run --workspace` + `cargo test --workspace --doc` (owner, 2026-12-08). Never weaken a test, lint or assertion. A test of a feature the batch
  deliberately removes is deleted with it and the commit says so. `scripts/e2e-fake.sh` runs at the end of each part
  (B, H, C) and after any batch that changes a flow it drives; the batch that changes the flow updates the script.
- TDD: write the failing test first (unit / proptest on pure state, gpui `VisualTestContext` for clicks and drags,
  fake-claude fixture replay or tapes for daemon flows), then the code.
- Look before claiming: every UI batch adds a fixture for its new state, takes a Rust shot (`scripts/shot.sh`) and a
  preview shot of the same state, and reads both images (close-up crops; measure geometry when it matters). Preview
  shots: the run starts its own server (`systemd-run --user --unit=port-artifact-http … python3 -m http.server 8740
  --bind 127.0.0.1` from `artifact/`; ports 8731/8732 belong to other sessions, never touch them), Playwright, wait
  ~10.5 s, `window.ClerseMenu?.close?.()`.
- Every daemon or app launch sets a private `CLERSE_SOCKET` and `CLERSE_DATA_DIR` under `target-port-run/`, so new
  migrations never touch the owner's `~/.local/share/clerse/` database.
- No colour or font literals outside `clerse-theme/src/tokens.rs`. Theme components for shapes.
- Edit files with the Edit / Write tools; shell only for reading, building, testing, moving (`git mv`).
- Never: `sudo`, `git push`, `git reset --hard`, `git clean`, `git checkout -- .`, force flags, `rm -rf`,
  `chmod`/`chown`, work outside the repo (except `~/Backups/clerse/`), piping downloads into a shell, stopping
  anything the run did not start. Discarding a failed attempt: `git stash push -u -m "port-run <id> attempt <n>" --
  <that batch's paths>` (keeps new files too; recoverable), and name the stash in HUMAN.md.
- Fixtures under `fixtures/claude/` are recorded and never hand-edited; B4 adds a sanitizer and a test that fails if a
  fixture contains `$HOME`, the username or a session token-looking string.
- Real tier safety: never a real Bypass turn and never a real `/clear` that deletes files; those run against
  `clerse-fake-claude` in a temp `CLERSE_DATA_DIR`. `/clear` deletes only the exact `<session>.jsonl` it replaced.
- Docs move with the code: PROTOCOL.md, ADRs, `docs/spec/V010-SPEC.md` where it's stale, the crate README.
- Scratch output (shots, patches, logs, heartbeat) goes in `target-port-run/` (git-ignored, survives `cargo clean`);
  `mkdir -p target-port-run/{shots,logs}` at start.

## Watchdogs
1. **Deny hook** (`~/.claude/hooks/deny-in-bypass.sh`): in bypass mode any prompt Claude Code still raises is
   auto-denied and logged to `~/.claude/denied.log`. On a denial: reach the goal a safer way or skip and log; never
   work around it.
2. **Memory caps** (two OOM kills crashed the owner's terminal in run 7). Two caps, because compiling is not running:
   - Compile (build, clippy, `cargo test --no-run`): `systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0
     cargo … -j 8`. A compile or link peak is not a code bug.
   - Run (test binaries via `cargo test` after `--no-run`, the app, the daemon, `scripts/*.sh`, headless sway):
     `systemd-run --user --wait --collect --same-dir --unit=port-<name> -p MemoryMax=4G -p MemorySwapMax=0
     -p RuntimeMaxSec=<limit> -E VAR=… <cmd>`. It prints "Memory peak" at exit; `RuntimeMaxSec` stops the whole unit
     (sway and daemon included) on a hang; stop early with `systemctl --user stop port-<name>`.
   - A cap hit is a suspect, not a verdict: rerun that one test or process alone the same way and read its Memory peak.
     Only a repeatable overrun is a bug: root-cause it, fix it, add a regression test; never raise the cap. The
     `views::stats` CPU-clock flake under load is not a memory bug.
   - Between batches read `MemAvailable` (`/proc/meminfo`): under 8 GB → stop building, list `port-*` units and stop
     the ones still running, log it. Other sessions' processes count toward the total but are never touched.
   - Long commands (a cold build passes the 10-minute foreground limit) run in the background; wait for the
     notification, don't poll.
3. **Heartbeat**: one timestamped line in `target-port-run/heartbeat.log` at every batch step (start, red, green,
   review, commit, stuck). `scripts/port-watchdog.sh` runs every 30 min from a transient systemd timer (no session:
   no tokens, unaffected by usage limits) and appends "ok" or the alerts (heartbeat over 60 min old, MemAvailable
   under 6 GB, disk under 10 GB) to `target-port-run/watchdog.log`.
4. **Restart**: the run session runs under `/loop` (self-paced). At each batch start it schedules a 30-minute
   fallback wakeup, so if a usage limit or API error ends the turn, the loop fires again after the reset. The loop
   prompt is idempotent: read the state file, `git status`, `git log`; keep an in-progress batch's diff if it builds,
   else stash it and restart the batch; write a resume line; continue.
5. **Cost**: before any real `claude` run, sum `docs/status/cost-ledger.csv`; skip the run if it would pass $50.
6. **Disk**: before a build, `df` the repo; under 15 GB free → `cargo clean`, rebuild, log it. No worktrees
   (one builder at a time on `main`; a worktree's `target/` is ~15 GB).

## Batches
Each batch is a vertical slice: daemon + protocol + UI + tests + fixture + shot as needed. Sizes from the gap map.

Why this split (compared while planning):
- By layer (all backend first, then UI): rejected. Protocol shapes would be guessed before the UI needs them, and
  nothing visible lands until late, so an early stop leaves no reviewable pictures.
- By screen, big batches (Hub as one, canvas as one): rejected. Too big to review or to retry; one stuck piece blocks
  the rest.
- Chosen: vertical slices in the owner's order, ordered by dependency (size before resize before drag before
  section carry), real captures front-loaded in B4 so the CLI-dependent batches aren't blocked later.

**B: test setup**
- B1 `scripts/e2e-fake.sh`: drop the deleted Read mode steps; passes headless under the run cap.
- B2 Real tier: a `CLERSE_REAL=1` helper, the `#[ignore]` pattern, `docs/status/cost-ledger.csv` (date, test,
  model, `total_cost_usd`), $50 stop in the helper; `scripts/smoke-real.sh` writes the ledger.
- B3 `scripts/shot.sh` pointer support (`swaymsg seat <seat> cursor set|press|release`, sway 1.12) so drag, resize,
  hover and full-screen states can be shot.
- B4 Fixture sanitizer + test; then real captures, one Haiku run each, ledger-logged: a subagent stream
  (`parent_tool_use_id`, model / effort), `--permission-mode auto` and `plan` init echo, a fresh session for `/clear`,
  `--model` alias echo (incl. `fable`), TaskUpdate under the run's permission flags.
- B5 Memory baseline: Memory peak of each test binary, the app and `e2e-fake.sh` (the reference for false positives).

**H: Hub** (artifact `menu.js`; gap map "Hub")
- H1 Delete the old Hub screens: Starred, Trash, Suggested cards, Organize, details panel, chips, the Hub palette,
  list / grid / columns switcher, and the rail Search entry that opens it. Keep the theme `palette_panel` (the canvas
  ctrl-n and `?` sheet use it). Migration: Trashed → Archived; drop Starred.
- H2a Collections store (daemon + RPC + PROTOCOL.md): ordered, empty allowed, Inbox default, delete moves to Inbox.
- H2b Sidebar: Recent / Archive / collections with counts, new-collection row, reorder, collapse.
- H3 The list: five columns, today / week / earlier groups, one agent mark per row.
- H4a Yazi marking: `space`, `v`, `x`, `p`, `dd`; a running or waiting canvas can't be archived.
- H4b Drag rows onto a collection.
- H5 Sending in an archived canvas restores it to Recent in its old collection (daemon).
- H6 Waiting: one list, the selected request open in place, countdown bars, copy, keys sheet.
- H7a Settings shell + Daemon page. H7b Permissions: always-allow rules persisted, listed, removable (RPC).
- H7c Usage (Claude) from `rate_limit_event`. H7d Cost: aggregate RPC + 30-day graph.
- H8a New canvas folder-first (one canvas per folder). H8b Hub undo re-pointed at the new actions; daemon card;
  V010-SPEC §9 rewritten to what shipped.

**C: canvas** (artifact `index.html`; gap map "Canvas", "Chat windows", "Branches, btw, Views, radials")
- C1 Rail: logo, Add, `?`, Waiting, Clerse, Settings (Canvas and Daemon go; Search went in H1).
- C2a Add menu: Chat, Note, Image, File; a View made there starts unlinked at screen centre. C2b Working Note editor.
- C3 Composer `+` menu: Upload a file, Add an image, New note, btw.
- C4 `?` keys sheet content (keyboard review itself is post-v0).
- C5 Chat default size (artifact formula).
- C6 Resize handles. C7 Double-click a handle resets to the default size.
- C8 Drag a chat by its head. C9 The drag carries its section (Views, branches, frame), one undo step.
- C10 Overlap push-down (the artifact's mover precedence). C11 Section button toggles frames.
- C12 Full screen (expand), camera restored on exit.
- C13 Branch placement (corner rule, nudge) and the hover branch icon beside a reply.
- C14 Tidy tiles the Views beside the chat; the Tile button and `g` go.
- C15 Views list left popup (300 px, one left popup at a time).
- C16 btw history as a list inside the btw panel (replaces the history window).
- C17 Hover radials: the arc, 90 ms, two round buttons per side, no labels (opens C15 / C16).
- C18 Retry / edit `‹ n/N ›` switcher, older attempts collapsed, "ran tools" mark.
- C19 Descriptions: stop the daemon's auto-describe; Claude sets one only on request (ADR).
- C20a Keep `slash_commands` from init (protocol). C20b Slash menu and natives. C21 `/clear`: same window, fresh
  session, retention window (migration + ADR).
- C22 `@file` with workspace path completion (file-list RPC, respects .gitignore).
- C23 Permission modes Ask / Auto / Plan / Bypass, owned by the window (ADR superseding 0006, enum, `cli_flag`,
  approvals-off cue in Bypass).
- C24a Subagents in the parser and protocol (`parent_tool_use_id` events; needs the B4 capture). C24b Subagent strip.
  C24c Read-only directory, incl. the full-screen tabs drop-down.
- C25 Plan and own items in one Progress tab; link chain sends only changed tabs (verify, fix if not).
- C26 Tapes for the new flows (archive/collections, slash list, rules, cost, subagents).
- C27 Re-implement the deny note and per-branch task lists from the unmerged branch, if they meet the bar.
- C28 Verify pass: minimap, launch animation, canvas undo coverage (tab close, hide / show children, 60-step cap).

## Per-batch loop
1. Coordinator: re-read Rules, Watchdogs, state file; write a brief (artifact anchors, spec lines, gap-map row,
   acceptance: tests to add, fixture, shot state; the "quality bar wins over injected style" line).
2. A fresh Opus builder subagent: failing tests → code → gate (capped) → fixture + shots, looked at.
3. A fresh Fable reviewer subagent gets the diff and the shot paths (it reads the PNGs). Fix what it finds; re-gate.
4. Commit(s) + state file. Heartbeat line. Republish the morning page.

## Morning page
A new private artifact "Clerse port run, night 1", generated from the state file and republished after every batch
(`publish_files`, patch mode: only the new shots and `index.html`), so any stop point leaves a current page. Shots
downscaled (`magick … -resize 1200x\>`, PNG) to stay far under the publish limits. Same look as the cleanup summary
(Geist / Geist Mono, Clerse colours).
- Top: batches done / stuck / not reached, tests count, real cost so far, commits, memory / watchdog / denial events
  (from `target-port-run/watchdog.log` and `~/.claude/denied.log`).
- One card per batch: preview shot beside the Rust shot, a one-line note, status, commit hash.
- Calls made (one line each, so the owner can veto); stuck batches (what blocked, what was tried, stash name).
- Then the PROGRESS record (what changed, how verified, open questions) and HUMAN.md entries.

## Handoff prompt (run session, typed after `/loop`, no interval)
> Run or continue the port in `docs/plans/port-run.md`, hands-off. Read the whole plan and
> `docs/status/port-run-state.md` first; follow the plan's sources, decisions, rules, watchdogs, batches and per-batch
> loop exactly; use `docs/plans/port-gap-map.md` for what exists. Continue from the first batch not done. Don't ask
> me anything; I'm away until morning. When every batch is done, stuck or blocked, or the budget is out: final
> morning page, PROGRESS record, then stop the loop.

## Watchdog timer (started before the run; stop it in the morning)
- Start: `systemd-run --user --unit=port-watchdog --on-calendar='*:0/30' "$PWD/scripts/port-watchdog.sh"`
- Stop: `systemctl --user stop port-watchdog.timer`
