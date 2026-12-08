# Cleanup run: clean slate before the Rust port (plan, 2026-12-07)

> Archived 2026-12-08: done (run record in docs/status/PROGRESS.md). Its "Context for the port" list feeds the port plan.

Owner-approved plan. One session runs it **hands-off, start to end**: no questions to the owner unless something
is impossible or would lose work. The owner sees one final summary artifact (step 12). The Rust port (autonomous overnight runs) is
planned **after** this cleanup, in a separate session.

Folder comparison page (today vs proposed, plus a Core map tab): https://claude.ai/artifact/3GrUJkAkF5Xomep9CEE3Ta
(slug `1268ebdc-3400-4ab9-b8ea-4ecc28af1085`; generator in the session scratchpad, not needed).

## Rules for the run

- Commit on `main`, one commit per step, Conventional Commit messages. No push.
- Gate after every step that touches Rust: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo fmt --check`. Never weaken a test, lint or assertion to pass; if a test only covers deleted Read mode, delete it
  with the feature and say so in the commit.
- Deletions stay recoverable: tracked files are deleted in commits (git history keeps them); untracked files are backed
  up first (step 1). `.playwright-mcp/` contents and `target/` build output need no backup.
- Clearly outdated things: delete on your own judgment. Unsure: archive (`docs/archive/`), don't delete.
- Do not touch: `artifact/before.html`, `before-menu.css`, `before-menu.js` (frozen Before screen);
  `docs/POST-V0.md` (has uncommitted edits from another session: leave them unstaged, don't commit them).
- Artifact publishing (Clerse Artifact, slug `6845c3a4-91e3-4d35-a306-6faa45b79f5b`, live version at plan time
  `1796699224-3f75`): before each publish check the live version with get_artifact; if it moved (another session),
  3-way merge (`git merge-file -p mine base theirs`) before publishing. Compare files with `sha256sum` or
  `rtk proxy diff` (the hooked `diff` can falsely say "identical").
- Browser checks: Playwright MCP on `http://localhost:8731`. A `python3 -m http.server 8731` runs today from
  `target/run-notes/presentation/deck`; after step 2 restart it from `artifact/`. The page's launch splash eats keys
  for about 10 s after load: wait ~10.5 s and call `window.ClerseMenu?.close?.()` before testing. Check console errors.
- One-line JS in the preview: no mid-line `//` comments, use `/* */`.
- Each finished batch: a Fable subagent reviews the diff before the commit.
- **No dangerous commands** (they can stop an autonomous run at a permission prompt or safety check):
  - Never: `sudo`, `git push`, `git reset --hard`, `git clean`, `git checkout -- .`, force flags (`-f`, `--force`,
    `-D`), `rm -rf`, `chmod`/`chown`, anything outside `~/Dev/Projects/Clerse` except writing the backup in
    `~/Backups/clerse/`, piping downloads into a shell, killing processes you did not start.
  - Tracked files: `git rm` / `git mv`. Untracked files and folders: `gio trash <exact path>` (goes to the desktop
    trash, recoverable), one explicit path per call, never a glob that could reach outside the repo.
  - Branches: `git branch -d` for merged ones only. Unmerged ones: `git tag archive/<name> <name>` and leave the branch;
    list them in the summary with the one command to delete them.
  - Build output: `cargo clean` only.
  - Background servers: start them with the tool's background option; stop only the ones this run started.

## Models

| Work | Model | Effort |
|---|---|---|
| Coordinator (this session) | Opus 5.5 | high |
| Mechanical: backup, moves, branch deletes, tracking, `cargo clean` | Haiku | medium |
| Reading: inventories, locating dead code, audits | Sonnet | medium |
| Implementing: Rust deletes and moves | Sonnet | medium |
| Implementing: large or risky edits (artifact dead code, audit fixes) | Opus | medium |
| Batch review (diff before each commit) | Fable | medium |

## Steps

| # | Step | Model |
|---|---|---|
| 1 | Back up `target/run-notes` to `~/Backups/clerse/run-notes-2026-12-07.tar.zst` (verify it lists) | Haiku |
| 2 | Move `target/run-notes/presentation/deck/` to `artifact/` (tracked); drop the 10 unused files; publish from `artifact/` | Haiku |
| 3 | Move `target/run-notes/live-progress.md` to `docs/notes/live-progress.md`; update memories that name the old paths | Haiku |
| 4 | Strip the artifact's dead code; check every screen in the browser; publish | Sonnet finds, Opus edits |
| 5 | Delete Read mode from the Rust UI | Sonnet |
| 6 | Reshape code into the new layout (moves only, no behaviour change) | Sonnet |
| 7 | Audit every doc, design file and image: keep / update / archive / delete | Sonnet |
| 8 | Apply the audit | Opus |
| 9 | Track `design/icons/`, `docs/plans/core-architecture.md`, `docs/plans/v0.1-slim.md`, this file | Haiku |
| 10 | Delete leftovers: rest of `target/run-notes` and `.playwright-mcp/*` (gio trash), merged branches, then `cargo clean` | Haiku |
| 11 | Full over-engineering audit of the repo (Rust + artifact), then apply the fixes | Sonnet audits, Opus fixes |
| 12 | Update `CLAUDE.md`, `README.md` paths, memories; run record in `docs/PROGRESS.md`; publish the summary artifact | Sonnet |

### Step details

**2. Artifact move.** The artifact is every screen of the one published page (Deck, Clerse, Animation, Tour, Preview,
plus the frozen Before), not just a deck. Its 20 published files: `before-menu.css before-menu.js before.html
bench-data.js codex-icon.jpg deck.css deck.js demo.css demo.js harness2-page1.png icon-antigravity.svg icon-claude.svg
icon-codex.svg index.html menu.css menu.js previews.html ref-t3code.png switcher.js tour.html`. Also keep
`make-bench-data.py` (generates `bench-data.js`). Drop (referenced nowhere): `inspo-ccusage.jpg inspo-ctop1.jpg
inspo-monitor.jpg inspo-raycast2.jpg inspo-shadcn.jpg inspo-vercel1.jpg inspo-yours.jpg tour0.png tour3.png tour5.png`.
The artifact link does not change.

**3. Paths to update.** Memories naming `run-notes` or `presentation/deck`: `artifact-scope.md`,
`btw-history-popup-restore.md`, `drain-queue.md`, `no-side-replies.md`, `overnight-port-run.md`,
`side-chat-workflow.md`, `structure-ok-early.md`, `tour-format.md` (in
`~/.claude/projects/-home-aaron-Dev-Projects-Clerse/memory/`). Docs naming `run-notes`: `docs/plans/*`, `HUMAN.md`,
`POST-V0.md` (leave its uncommitted edits alone; only fix paths if the file is otherwise clean), `PROGRESS.md`.
`live-progress.md` is the active side-chat queue log: move, never delete.

**4. Artifact dead code** (decided 2026-12-07: delete parked post-v0 code).
- Read mode (cut): `[data-postv0]` rail Canvas/Reader group, `r`/`c` handling remnants, the Read panel code, Guide
  Read demos, tour demos that drive read mode.
- Antigravity task (cut): `agy` code paths, Add-menu row, `demo-agy` Guide demo, AGY styles. Keep `icon-antigravity.svg`
  only if the Deck screen still uses it.
- Anything only reachable through `[data-postv0]`; then drop the `[data-postv0]` rule if nothing uses it.
- Guide text naming removed keys or features. The Guide and demos stay (dev-side helpers), only their stale parts go.
- The subagent directory stays (read only, decided). The typed `demo subagents` message stays.
- After: every screen loads with no console errors; Tour opens on Decided; canvas basics work (send, branch, btw,
  Views, full screen, subagent strip, undo).

**5. Read mode in Rust** (about 3.8k lines): `crates/clerse-ui/src/reader/`, `src/views/reader/`,
`src/views/workbench/read_mode.rs`, `src/reader_fixtures.rs`, plus every caller, key binding and test.

**6. New layout** (moves and file splits only). Core areas from `docs/plans/core-architecture.md`.
- `clerse-protocol/src/lib.rs` (1.9k) → `messages.rs`, `events.rs`, `paths.rs`, `lib.rs` re-exports.
- `clerse-daemon/src/`: `store.rs` → `data/store.rs` (+ `data/` home for config); `permissions.rs` → `control/`;
  `live.rs` → `execution/pool.rs`; `ipc.rs` → `comm/socket.rs`; `claude.rs` (2.2k) → `drivers/claude/`
  (`command.rs`, `parser.rs`, `turn.rs`, `mod.rs`); `aside.rs` → `features/btw.rs`; `plan.rs`, `view.rs` (→ `views.rs`),
  `context.rs`, `chat.rs` → `features/`. `lib.rs`, `main.rs`, `bin/` stay.
- `clerse-ui/src/` feature folders: `app/` (main, client, route, ui_state, prefs, rename, chrome, switcher, stats,
  views mod, workbench glue: clicks, routing, held, sync, overlays, rename, mod, tests), `canvas/` (camera, canvas, fit,
  layout, placement, scene, select, arrange, glide, chats, save), `chat/` (input, stream, queue, items, live, attach,
  composer, window/), `views/` (windows), `btw/`, `popups/` (radial, views list = old collection), `hub/` (old `menu/`,
  `menu_live/` → `hub/live/`, `views/menu/` → `hub/view/`, picker, `menu_live.rs` → `hub/live.rs`), `state/`,
  `derive/`, `markdown/`, `viewer/`, `keys`, `undo` stay. `fixtures/` → `tests/fixtures/ui/`, `menu_fixtures/` →
  `tests/fixtures/menu/` (keep them reachable for the theme gallery / dev screens if they use them).
- Adjust names where the real code disagrees with this map; the map is a guide, the compiler and readability decide.
- `clerse-theme` and its gallery stay (owner: keep the gallery, use it where useful). `clerse-tape` stays.

**7–8. Docs and design audit.** Known state at plan time:
- `design/` mockups (2026-11-27) predate the artifact, which is now the design source. Unreferenced:
  `canvas-3-sections-board`, `menu-2-columns`, `menu-3-files`, `misc-5-command-palette`, `reading-1-scrolling-sides`.
  Several show cut features (reading-*, Columns, Files). `crates/clerse-theme/src/tokens.rs` cites colours sampled from
  `canvas-1-workbench.png` and `menu-4-organize.png`, and `design/HANDOFF.md` is the token source: keep those, or move
  the sampled values into the token comments before deleting the image.
- `docs/V0.md` (replaced by `V010-SPEC.md`) → archive. `docs/preview/waiting.html` (old snapshot) → delete.
- Plans: `audit-backend.md`, `audit-ui.md`, `transcript-rewrite-experiment.md` (unreferenced), finished
  `backend-attach-btw.md`, `backend-context-mode-model.md`, `backend-retry-timing.md`, `backend-run5-ports.md` →
  archive. Keep active: `core-architecture.md`, `v0.1-slim.md`, `subagent-messaging.md`, this file.
- `docs/media/`: README clips. `app-read-mode.png` shows cut Read mode: drop it and its README line. Clips that show the
  old UI stay, listed in the summary for re-recording after the port.
- `docs/Harness2.pdf` is ignored (owner's local copy): leave it.
- Also check `SPEC.md`, `HUMAN.md`, `PROGRESS.md`, `PROTOCOL.md`, `POST-V0.md` for sections about cut features; mark
  them cut rather than deleting decisions.

**10. Branches.** Merged into main, delete with `git branch -d`: `v0.1` (main is 2 ahead, 0 behind),
`worktree-agent-a37fa1d97523acc1f`, `worktree-agent-a96f04058c704b7ba`, `worktree-agent-acf065a506b93a191`.
Not merged, tag `archive/<name>` and leave for the owner: `worktree-agent-a1bc4f93c3abc1b92`,
`worktree-agent-a8624ea41ea100a96`, `worktree-agent-a9dc9f46b75d5de8f`, `worktree-agent-ad8ba5638b83ba6f3`. `.claude/worktrees/` is empty. `target/run-notes`
(255 MB): old preview snapshots (run3–run7, port5, agy-preview, promo, A, base, cards, shots-*), ~56 loose logs,
screenshots and test scripts, `presentation/` (deck moved in step 2, `RUN-TONIGHT.md`, bench, batches). `cargo clean`
frees ~30 GB.

**11. Over-engineering audit.** Whole repo: Rust crates and the artifact's JS/CSS. Find what to delete, simplify or
replace with std/native: duplicated helpers, abstractions with one user, dead flags, unused deps (`cargo machete` or
manual), dev-only code in release paths. Apply the clear wins; list judgment calls in the summary. Behaviour must not
change; tests prove it.

**12. Docs and record.** `CLAUDE.md`: new paths (`artifact/`, crate layout), and the run rules decided for the port:
real `claude` usage allowed, capped at $50 total; two test tiers (below). `README.md`: paths, dropped image.
`docs/PROGRESS.md`: run record (what changed, how verified, open questions). Memories: update
`overnight-port-run.md` (cleanup done) and any stale path.

**Final summary = a new artifact page** (publish_files, private), titled "Clerse cleanup summary". Quick to review,
concise, no essays. Read the claude-artifacts guide (pages + design topics) before writing it; reuse the look of the
folder page (Geist / Geist Mono, Clerse colours, light and dark). Contents, in this order:
- Top line: done or not, checks green y/n, commits made, MB/GB freed, lines removed.
- Steps: one row each (step, status, commit hash, one short note).
- Deleted / archived / moved: grouped lists, collapsible (`<details>`), one line per item with a 3–6 word reason.
- Judgment calls: one line each, what was decided and why, so the owner can veto.
- Left for later: README clips to re-record, open items for the port plan.
- Links: the Clerse Artifact, the folder page, the backup path.
In chat, give only the summary page link plus at most 3 lines.

## Context for the port (next, not this run)

- Goal: implement the artifact design into the GPUI app + Rust daemon to v0.1.0 (`docs/V010-SPEC.md`, its
  "2026-12-07 tour decisions" section wins), in feature batches, strict TDD, headless checks for edge cases.
- Tests: free tier on every commit (unit + `proptest` on pure state, `clerse-fake-claude` fixture replay, tape-driven
  UI, `scripts/e2e-fake.sh` headless sway screenshots); real tier opt-in per batch (`#[ignore]` + `CLERSE_REAL=1`,
  `scripts/smoke-real.sh`), Haiku by default, each test logs `total_cost_usd` to a ledger, stop at $50; real runs also
  record new fixtures (subagents, task tools, question, model/effort).
- Still open for the port plan: core-code changes overnight (protocol, driver, permission bridge, Auto/Bypass ADR
  superseding 0006) as proposals vs a pre-approved list; the `v0.1-slim.md` cut table; batch order; failure policy;
  models (per `model-budget` memory).
