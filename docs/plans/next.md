# Next

What is left to build or decide beside the v0.2.0 run (`v020-run.md`), checked against the code on 2026-12-22. Owner questions are in `docs/status/UNSETTLED.md`
and are not repeated here. Remove a line when it is done.

## Before the v0.2.0 tag
Redo every image in `docs/media/` completely before any major release (owner, 2026-12-20; confirmed 2026-12-21: before the
tag, not now). All six date from 2026-12-04, before the redesign: the screenshot still shows the removed Section and Tidy
buttons, the Parked and Context columns and Read mode; only `problem.gif` is still right. With new ones, the captions in
`README.md` that call them old change too, and its `____` get the measured numbers. Then the version number
(`version` in the root `Cargo.toml`, still 0.1.0, and `Cargo.lock`; the package takes it from there), tag, push.

In the commit that is tagged, freeze the schema: in `crates/clerse-daemon/src/data/store/shape.rs` set each `None` of
`RELEASED` (one per file in `migrations/`) to `Some(0)`, run `cargo test -p clerse-daemon a_released_migration`, and put in
the numbers it names. From then on those files are never edited, a change of the schema is a new migration; each later
release does the same for its new ones.

Cuts: C1 (left hover radial) and C6 (btw history with turn-into-branch and pin) stay, owner 2026-12-05 and 2026-12-07.
C7 (a btw's tick on the chat's task list) stays too, owner 2026-12-05; what the Plan card does with a btw's other task
changes is open in `docs/status/UNSETTLED.md`. A cut goes out of code, protocol and
`PROTOCOL.md` together with one ADR, after a tag.

Not checked: that Auto, the default mode (ADR 0023), works on every account and model. Only Antigravity tells the daemon when
a login has no Auto (`auto_asks`).

The message box to an agent needs its own research first: how a message reaches a running agent is open.

Open items:
- The idle budget (4 GB, 1 hour) can only be changed over the socket (`global/live_memory_mb`, `global/live_idle_secs`); Settings has no row for it.
- Antigravity has the basics only (ADR 0035). Not built: side questions and descriptions, images, agents, background commands,
  a plan list, its command list, `/compact`, typed answers in its forms. What a real turn still has to show is listed in
  `docs/spec/DRIVERS.md` §9.
- The daemon sends and keeps the agent's thinking; the app does not show it.
- Idea, untested (owner, 2026-12-21): keep one bare `claude -p` per model and effort (system prompt, tools, CLAUDE.md, nothing else) and fork each new agent or branch from it with `--resume --fork-session`, so it starts on a cache read (0.1x) instead of writing about 25k tokens (1.25x). It needs an identical start of prompt (same model, effort, tools list, folder; ADR 0010) and a live cache: 5 minutes by default, refreshed on each use, or the 1-hour option at 2x write cost. Test (real tier, Haiku, ledger row): fork twice from one base, compare `cache_read` and `cache_creation` on the second. Also answers whether the cache survives a fork: unchecked.
- `/compact` goes to Claude as text (Codex has a call for it). With Antigravity it is refused: agy lists a command of that name, but what it does over `agy acp` was never seen. No fixture has a `compact_boundary`; record one first (real run, ledger row).
- The cache cue ("Next message re-reads the chat") shows after a model or effort pick. Does an effort change really
  lose the cache? Untested.
- Owner's UI gripe about moving chat and Views windows: deferred.
- Idea, not decided (owner, 2026-12-21): make Bash tool calls easy to read and follow. Today the tool row shows only the first line of
  the command and ignores the `description` Claude sends with every Bash call (the permission card shows it).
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
  installed copy outside the repo.
- Untested: `claudeMdExcludes` to ignore a repo's `CLAUDE.md`; a trusted workspace.

## Small open points
- Not blocking: ask on claude-code issue #107106 whether the `clerse` entrypoint label is fine (why it is there: `ENTRYPOINT` in
  `crates/clerse-daemon/src/drivers/claude/command.rs`, SPEC §10).
- `delete_transcript_in` in `crates/clerse-daemon/src/features/clear.rs` checks, then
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

## Selecting text in chats with the mouse (deferred by the owner, 2026-12-22)
Not in v0.2.0: the owner decides after using it for a while. v0.1.0 did not have it either; the design page has it from the browser.
Today text is copied with a message's copy button. The small version, if wanted (about 900 lines with tests, four steps):
- Drag inside one message; double click takes a word, triple click a paragraph.
- Ctrl+C copies plain text; with nothing selected it stops the reply as before. A click or Esc clears.
- Selecting over several messages is a second step.
