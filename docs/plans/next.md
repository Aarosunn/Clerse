# Next

What is left to build or decide, checked against the code on 2026-12-20. Owner questions are in `docs/status/UNSETTLED.md`
and are not repeated here. Remove a line when it is done.

## Before the v0.1.0 tag
Clean-UI pass in the real app (headless screenshots), tag `v0.1.0`, push.

Redo `README.md` and every image in `docs/media/` completely before any major release (owner, 2026-12-20). All six
images date from 2026-12-04, before the redesign: the screenshot still shows the removed Section and Tidy buttons,
the Parked and Context columns and Read mode.
Confirmed 2026-12-21: do all of it before the tag, not now. `dev/packaging/clerse.desktop` still says "Keyboard-driven"; fix it in the same pass.

Cuts: C1 (left hover radial) and C6 (btw history with turn-into-branch and pin) stay, owner 2026-12-05 and 2026-12-07.
C7 (a btw's tick on the chat's task list) stays too, owner 2026-12-05; what the Plan card does with a btw's other task
changes is open in `docs/status/UNSETTLED.md`. A cut goes out of code, protocol and
`PROTOCOL.md` together with one ADR, after a tag.

Decided, not built (owner, 2026-12-21; ADR 0023): two permission modes, Auto (default) and Bypass. Ask and Plan (and `/plan`, `ctrl-l`) are removed; the artifact's pill already has no Ask and still shows Plan and `/plan`. The ADR lists what to remove. Not checked: that Auto works on every account and model.

Owner, 2026-12-21: the next port batch includes the new subagents design (`docs/artifact/preview/previews.html:890`), as drawn: a chip in the chat's header (red when an agent is stuck or needs you), a list on the left, and a clicked agent opens as its own read-only window beside the chat. Artifact first, then the app. The message box to an agent needs its own research first (how a message reaches a running agent is open).

Open items:
- Driver seam: no `Driver` trait exists; `drivers/claude/` is the only driver. Add the trait now, or with the second
  agent (smaller diff now)? Spec §9 says with the second driver.
- Idle `claude -p` processes: the owner chose 1 hour unused and a 4 GB budget (2026-12-05, held); the code has 10 minutes
  and at most 3 (`crates/clerse-daemon/src/execution/pool.rs:27`). The cache after a fork: unchecked.
- Idea, untested (owner, 2026-12-21): keep one bare `claude -p` per model and effort (system prompt, tools, CLAUDE.md, nothing else) and fork each new agent or branch from it with `--resume --fork-session`, so it starts on a cache read (0.1x) instead of writing about 25k tokens (1.25x). It needs an identical start of prompt (same model, effort, tools list, folder; ADR 0010) and a live cache: 5 minutes by default, refreshed on each use, or the 1-hour option at 2x write cost. Test (real tier, Haiku, ledger row): fork twice from one base, compare `cache_read` and `cache_creation` on the second. Also answers "the cache after a fork: unchecked" below.
- `/compact` is pass-through. No fixture has a `compact_boundary`; record one first (real run, ledger row).
- The cache cue ("Next message re-reads the chat") shows after a model or effort pick. Does an effort change really
  lose the cache? Untested.
- Owner's UI gripe about moving chat and Views windows: deferred.
- Idea, not decided (owner, 2026-12-21): make Bash tool calls easy to read and follow. Today the tool row shows only the first line of
  the command (`crates/clerse-ui/src/derive/items.rs:409`) and ignores the `description` Claude sends with every Bash call.
  Plan: (1) show that description as the headline, the command beneath it; (2) format the command with the `tree-sitter-bash`
  crate (Rust, tolerates half-written commands): one step per line for `|`, `&&`, `;`, command name emphasized, flags dim,
  long heredocs folded to "heredoc, N lines" and opened on click; colours from `hub/live/shell.rs`. A pure function in
  `clerse-ui/src/derive/`, unit-tested. Later, only if wanted: classify (read, write, delete, network, install) and flag
  `rm -rf`, `curl | sh`, `sudo`, `eval`, writes outside the repo; display only, never blocks or auto-allows; `sh -c`, `eval`
  and `$(…)` are shown as "can't summarize", never "safe". No AI summary unless the description proves wrong or missing.
  Not tried: building `tree-sitter-bash` in this workspace. Skipped on purpose: shfmt (Go), bashlex (Python), ShellCheck
  (spawned Haskell binary), Oils.

## Directory layout (proposed 2026-12-21; owner deferred the decision, as with the subagent architecture pick)
Repos stay clean; Clerse keeps its files under `~/.clerse/` (`clerse.db`, `CLAUDE.md`, `settings.json`,
`projects/<proj>/{CLAUDE.md,settings.json,notes/}`, `meta/CLAUDE.md`; `CLERSE_DATA_DIR` already moves the DB). `claude` runs
with the repo as cwd (layout B) and gets `--append-system-prompt-file` and `--settings` on every spawn. Tested with real
Haiku runs (ledger rows `dirtest*`; scripts not kept). Cwd = Clerse folder plus `--add-dir <repo>` (layout A) is worse: plain
`git status` fails, no git context, nested `CLAUDE.md`, repo hooks and deny rules lost. A symlinked cwd resolves to the real path.
- B traps: Claude edits or creates the repo's `CLAUDE.md` (add a rule line and a `--settings` deny); always-allow can write
  `repo/.claude/settings.local.json` (answer with destination `session`); rule edits skip old chats (snapshot,
  `--system-prompt-snapshot off` changes the cache prefix); no Clerse skills (`--add-dir <rules folder>` works); auto-memory is
  keyed to the repo path.
- Any layout: Auto mode sends no requests to the bridge and wrote outside the working dirs (bears on ADR 0023's Auto
  default); the repo's `permissions.allow` is dropped until the workspace is trusted (trusted case untested).
- Agents: `meta` is a normal chat with its own prompt, cwd `~/.clerse/meta/`, acting only through core actions (decided
  2026-12-07); `clersedev` is a normal project on the Clerse source repo. Developing Clerse in Clerse needs a stable
  installed copy outside the repo; old daemon survives a rebuild (v0.2.0 d).
- Untested: `claudeMdExcludes` to ignore a repo's `CLAUDE.md`; a trusted workspace.

## Known gaps in the app
- A written deny reason is shown live ("denied with a reply", `you: "text"`) but not stored with the tool call, so after
  a restart it reads "denied" (`crates/clerse-ui/src/derive/items.rs` `rejection_stat`, reasons held in memory in
  `state/daemon.rs`). Fix: store the reason in `ToolPermission` (protocol change).

## v0.2.0
Owner decisions of 2026-12-10, in this order. (e), the `clerse` entrypoint label, is done.

**(a) Back up the database before a migration.** Not built. When `PRAGMA user_version` is below
`MIGRATIONS.len()` (`crates/clerse-daemon/src/data/store.rs`), copy `clerse.db` first with the SQLite online backup (so
`-wal` content is in it) to `clerse.db.v<old user_version>.bak`, then migrate. Nothing to migrate: no copy. A failed copy
stops the start with a clear error.
- Test: a DB made with `MIGRATIONS[..n]` opened by the full daemon leaves a backup with `user_version` n and the same
  rows; an up-to-date DB makes no backup; an unwritable folder fails the start and leaves the DB at n.

**(b) Refuse a database newer than the daemon.** Not built: `migrate` skips everything when `user_version` is larger
than `MIGRATIONS.len()`, and the old daemon runs on an unknown schema. Instead refuse to open, exit, and have the app
say "this data was upgraded by a newer Clerse (schema N, this version knows M); install that version or restore your
copy". How the message reaches the app (an error on the socket, or the app reading the exit) is part of the design; a
protocol change if needed.
- Test: `user_version = MIGRATIONS.len() + 1` fails to open with that error and leaves the file unchanged; a fake-claude
  end-to-end run with such a DB shows the message in a headless screenshot.

**(c) A repo's own `.claude/settings.json`: owner still chooses.** Under `claude -p` its hooks run with no permission
card (real test 2026-12-10). `--setting-sources user` stops them. Option 1: ask once per folder, "yes" remembered,
"no" runs with `--setting-sources user`. Option 2: always pass `--setting-sources user`.
Checked 2026-12-21 (real Haiku run, ledger row): under `--setting-sources user` the project's `CLAUDE.md` does NOT reach
Claude and the repo's hooks do not run; `--settings <file>` hooks and `--append-system-prompt-file` text do work. So
option 2 silently drops the project's instructions and needs that flag (or `--add-dir` with
`CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD=1`) to bring them back. It loads under `project`, `user,project`,
`project,local` and the default (real runs 2026-11-30).
- Test: one real Haiku run per setting (ledger row) with a marker in a scratch repo's `CLAUDE.md` and a marker hook in
  its `.claude/settings.json`; record which markers appear and keep the captures as fixtures. Then fake-claude driver
  tests that the chosen flags are on the command line (option 1: the answer is stored per folder and asked once).

**(d) The app does not notice an old daemon after an update.** Not built: no version call; the daemon stops only on
SIGINT/SIGTERM, so after a package update the old one keeps running (`pkill -x clerse-daemon`). Add a version call (or
the version in the first response); on a mismatch the app asks the old daemon to stop, or tells the user how, and starts
the new one. Protocol change: type, test, `PROTOCOL.md`, owner review.
- Test: a socket test that the call returns `CARGO_PKG_VERSION`; a UI client test with a fake daemon answering an
  older version: the app shows the mismatch and does not keep working against it.

**(e) Entrypoint label.** Done; the why is in the comment on `ENTRYPOINT` in
`crates/clerse-daemon/src/drivers/claude/command.rs`, the README and SPEC §10. Open, not blocking: ask on claude-code
issue #107106 whether a `clerse` label is fine.

**Follow-up (from review).** `delete_transcript_in` in `crates/clerse-daemon/src/features/clear.rs` checks, then
unlinks by path: a theoretical TOCTOU window if `<root>/<key>` is swapped in between. Replace with `unlinkat` relative to
an opened dir fd (`O_NOFOLLOW | O_DIRECTORY`) once a safe wrapper (`rustix` or `nix`) is adopted.

## Primer, the figure engine (later)
Owner, 2026-12-21: a future Rust engine for live figures in the chat, named Primer (crate `clerse-primer`); one drawing is a
"figure". It grows out of the proof of concept `dev/genui` (branch `genui`, not merged), which already parses, lays out, forms
and paints figures from a `ui` block in Claude's reply.

Decided: a figure forms in the chat and is dragged into the Views window or loose on the canvas like any View card (no click to
keep, no one-line link). One block is one card, so its parts must belong together.

Approved (owner, 2026-12-21): look and speed of the three redrawn diagrams, `6a-bst`, `7a-adder` and `7b-lowpass` in
`dev/genui/samples/`. Waiting: add them to the Clerse Artifact as demos with the rest of the flow (forms in the chat, drag out as
a card, btw changes it in place). The artifact is frozen for a port; start only when the owner says so.

Proposed in discussion, not decided or built:
- Claude writes short text naming parts, how they connect and what drives them; never coordinates, timings or code.
  Text -> model -> layout -> motion -> GPUI; clicks, drags and scrubbing go back into the model.
- Building blocks: parts (block, tray, gate, token), joints (sits on, slides, hinges, linked), behaviors (spring, flow, queue,
  stack, snap), drivers (click, drag, slider, steps, solver). Start with about 6 parts, 4 joints, 5 behaviors and a list of
  allowed pairs; anything else is drawn without motion.
- Pseudo-physics decides how things move, never what is true: numbers and end states come from the model. The same text always
  gives the same result (no free-running simulation), so figures can be replayed, scrubbed, tested and morphed.
- Exact solvers (logic, trees, circuits) drive the same parts; steps Claude wrote are marked as not computed.
- btw edits the figure's text and the card morphs in place, with undo; the card keeps its sliders and step. btw cannot edit
  Views today.
- Two looks: flat by default, isometric thin lines for things with real layers.
- Order: click the full adder's inputs and edit it through btw; then a rate limiter, a cache and a CPU pipeline from one set of
  blocks (special code for one of them means the set is wrong); then isometric figures.
- References, both MIT: `github.com/lucasmarkes/hairline` (closest look, small spring engine) and
  `github.com/wheresryan22/anatomy` (numbers and motion from one model; no general physics engine; too slow for live chat).

## After v0.2.0: try gpui 0.3.0 (owner, 2026-12-21)
We stay on our patched 0.2.2 for v0.2.0 and copy only small upstream improvements. After the release, one trial branch: port our changes
(`crates/vendor/gpui/CLERSE.md`) to 0.3.0 (2026-12-09; wgpu instead of blade, layout and measured text kept between frames), then compare
frame time, memory and start-up with `perf.sh`. Move only if it is at least as fast and as light as ours.

## Keyboard (deferred)
Owner, 2026-12-20: full keyboard control is planned but deferred; features only need to work with the mouse, and a key
gap is not a bug. When it starts:
- Close a chat by key (only the button and `u` to reopen exist); a New chat key (see UNSETTLED).
- Esc stops the turn (today only `ctrl-c` and the stop button do).
- Focus a View window from the keyboard (`a` and `o` open lists only).
- The `?` sheet lists only some keys; radials, drags and the rail have none.
- Review the key remap and the help sheet as a whole.
