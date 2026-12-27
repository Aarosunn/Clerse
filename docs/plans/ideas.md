# Ideas

Nothing here is decided, except where "Worked-out notes" says so. Changing a SPEC decision needs an ADR. One line per
idea, as a reminder: the full text is in git history at commit `ffd95fd1` (`docs/plans/post-v0.md`,
`docs/plans/decision-change-test.md`). Ideas already built were dropped, last after v0.2.0 (2026-12-23). Check the app
before building from any line. What is left to do is in `docs/status/v030-list.md`.

## Workspace
- Terminal and editor: an "open my terminal here" key, a run panel (saved commands, logs, send a crash log to a chat), a
  terminal as a canvas window, Neovim in it. SPEC says Clerse is not a terminal multiplexer; a daemon that runs
  commands reopens ADR 0003.
- Edges: editable notes and a side-chat list on the left; an artifacts "space" (diffs, output, files, tiled) on the right.
- Subagents: queue a message to a running one (no known way in `claude -p`); progress as steps ("2/5") from a prompt
  rule. The agent's text is there to read since v0.2.0 (`--forward-subagent-text`, ADR 0026); the rule is not tried.
- Canvas: tabs below a minimum tile size, a new window splitting the focused tile, sections without a chat,
  window-size variants. (View cards move between sections since v0.2.0, ADR 0030.)
- Queue prompts while Claude is idle (today only a busy chat queues); chat-to-chat messages drawn as a View on a line.
- From v0: fallback tool row, long-output tail, plan auto-update beyond the task list. A plan approval card only if Plan
  mode comes back (removed, ADR 0023).
- Mouse paths for key-only actions (Hub `d d`, Hub answers): check when keyboard work starts.

## History control (touches the driver: needs an ADR)
- Clean the history (redundant tool calls, unused skills and MCP) only at a cache miss, so it costs nothing extra;
  branches fork one cleaned base session.
- Rewind code with the CLI's file checkpointing (Edit and Write only; Bash needs a git snapshot per turn).
- Clean before compact, steer or veto auto-compaction with a `PreCompact` hook; owner pins that the compact prompt
  quotes.
- Project primer: one curated session new chats fork (warm cache). Primed clear: a new chat forking it with one
  first message from code (pins, description, plan items, changed files), no model turn.
- Cache view: cache read and written per turn, flag an unexpected miss. A "from turn N" header on branch windows.
- Edit session files (cut a derailed middle, graft turns, import chats, redact): undocumented format; transform,
  never author.

## Layer benefits
- Parallel attempts of one prompt on 2-3 branches; a loop and stall flag (owner picks: kill, nudge, rewind); the
  project's check command run after "done"; a rule suggested after repeated allows; one audit log; cost per branch
  and subagent; a link when a prompt resembles one in another chat.
- Recipes with gates in code (reproduce, fix, checks, review); run one N times and show the pass rate.
- Change an early decision and redo only what depended on it (test written 2026-12-10, not run). Arm A tells Claude;
  arm B adds a script-made list of dependent later steps and files from the recorded tool calls. One scratch repo, 10
  steps, "money is a decimal" becomes "whole cents"; Haiku, 5 runs per arm, stop at $2. Drop if B does not halve A's
  misses, costs over 10% more, or under half its list is right. Prior art saved little: REVISE (arXiv 2609.00643) about
  13% recomputation; LLM dependency search (arXiv 2611.35443) cost about 102k tokens to save 2k.

## Tokens and processes
- Per-project profiles of skills, plugins, MCP and tools chosen at chat start; shortened skill descriptions and MCP
  text; a short `--system-prompt`; a missing skill appended mid-chat as a message (cache-safe). Score each on our tasks.
- Warm a process on composer focus, keep a spare for new chats, `nice` for background chats (a memory and time limit for
  idle processes is built, ADR 0009), shared HTTP MCP servers, Playwright CLI instead of MCP. Ruled out: CRIU, fork servers, many sessions in one process, the API.
- Outside evidence (posts, not controlled studies): Pi runs under 1k prompt tokens and 4-5 tools; more tools can lower
  agent performance (Microsoft Research "tool-space interference"; RAG-MCP 13.6% to 43.1%).
- Guessed usage savings (clear per task, cheaper model, trimmed tool output, rewind): unmeasured. Measure first.

## Worktrees
- Lazy worktree: a branch shares the folder until its first edit, then gets a `git worktree`. Needs an ADR (SPEC §4.3)
  and a bridge guard for edits outside the branch's folder (see Measured). Catch Bash edits with `git status` per turn.

## Providers, quota, accounts
- Built in v0.2.0: Codex and Antigravity (basics) as drivers, several accounts with their usage side by side, a chat that
  goes on with another account (the old chat goes along as text), agents on any Claude or Codex account
  (`spawn_agent`). ADR 0025, 0029, 0031, 0033, 0035.
- More agents over ACP (JSON-RPC over stdio; permission requests map onto our bridge), handed whole tasks, never used as
  a raw model proxy. How to add one: `docs/spec/DRIVERS.md` §8.
- A council scoring a change before merge.
- Vision proxy: another provider's model looks at a page and returns a text report; a screenshot costs Claude about
  1.5k tokens, a report a few hundred.
- Overflow order when a limit is reached: main provider, then other providers, a second account of the same provider only when the owner picks it. Switching automatically
  between two accounts of one provider is likely against Anthropic's terms; unchecked.
- Quota scheduler: `rate_limit_event` carries `five_hour` and `seven_day` utilization and `resetsAt`. When a window
  resets soon and is light and Clerse is idle, run the next job from an owner-filled queue (reviews, evals, sweeps)
  in its own worktree; keep a weekly floor of about 80%; jobs pre-approved per job or paused in the inbox.
- Eval-gated self-improvement: propose one change (skill, rule, prompt), score baseline vs candidate on a held-out set
  of real chats, keep it only if it beats noise, owner reviews a diff, each accepted change a revertable commit.
  A plainer version on Clerse's own code logs counts and timings only and never touches permission rules or `CLAUDE.md`.
- An always-on personal agent addon (memory, skills, cron, chat gateway, inbox), inspired by Hermes Agent.

## Architecture and release
- Small core, features as addons: tiers config, skills, MCP, read-only socket clients, out-of-process addons with a
  capability manifest. No in-process scripting. Core hygiene: per-chat subscriptions, event cursor resume, memory budgets
  with a failing test. (The version handshake is built: `daemon.version`, ADR 0027.)
- UI customization: zero-config defaults, a settings UI mirrored by a TOML file, which-key; "Meta Clerse" writes
  customizations from plain language, with preview and a revertable commit.
- Multiplayer with no server: merge = keep all messages, dedupe by id (needs ULIDs and an ADR); static snapshot, git
  sync, Tailscale, then iroh.
- Mac (Cmd keys, Homebrew cask, notarized dmg); Windows (named-pipe or localhost transport behind the same protocol);
  `.deb`, AppImage, Flatpak. CI on GitHub Actions and CD with `cargo-dist` (no `.github/` yet).
- Measure start time and idle memory against other agent UIs before quoting numbers.
- Roadmap areas with no design: search and import old chats, worktree view with merge queue, diff comments, saved
  workflows, scheduled agents, code graph, chats without a project, plugin host, Code Mode.

## Measured
Facts that cost money or time. Run 6 was claude 2.1.332, about $7; its raw data is in a local backup.
- Run 6, 2026-11-30: continuing from a pasted, cleaned transcript was never better than native `--resume
  --fork-session` and cost more (Sonnet $0.115 vs $0.055 per continuation; `/compact` $0.141). A cleaner that pastes
  must keep about 4 KB of each tool output's tail; 300-char tails lost a value that lived only in a tool result.
- Run 6: a base session plus `--resume <base> --fork-session` per branch reads about 100% of the shared prefix from
  cache; pasting it per branch reads 0%.
- Run 6: rewind (`CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=1`, `--rewind-files <uuid>`) restores Edit and Write
  changes, a new file deleted and an overwritten one restored, not Bash.
- Run 6: a `PreCompact` hook exiting 2 blocks auto compaction silently (no `compact_boundary`, context keeps growing);
  stdout on exit 0 reaches the summary. Forced with the undocumented `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=1`.
- Run 6: a reflink copy of `.target/` is instant on btrfs (`/tmp` is tmpfs and fails); then the 5 own crates rebuild
  (absolute paths in fingerprints). First release build 565 s, first debug 41 s, a 1-line edit 4 s (daemon) or 12 s
  (protocol).
- Run 6: `claude -p --resume <id> --fork-session` finds a session by id from any cwd, also a git worktree. After a
  move a fork still edited the OLD folder's file by its absolute path from history, with no denial; one prompt line
  naming the new folder fixed it.
- Run 6: a real first-call prefix was 39.4k tokens vs about 20k stripped (`--setting-sources project
  --strict-mcp-config`): skills catalogue about 30k chars, hook output about 13k, MCP text about 11k, deferred-tool
  names about 6k. Stripped: system prompt about 3.5k, built-in tools about 8.3k, environment about 4.5k. Changing tools
  or the system prompt mid-chat loses the cache; appending does not.
- 2026-12-01: `claude` 2.1.333 is a 414 MB shared Bun binary (`--version` 27 ms). A fresh `-p` process holds about
  150-180 MB private memory, a long session up to about 400 MB, plus its own MCP children (about 40 MB each).
- 2026-11-30, persistent sessions (Haiku, trivial turns): a live process answers chained turns in 2.54 s vs 4.19 s
  spawning per turn; turn 1 is 4.5-5.1 s either way.
- Prompt cache: per-prefix entries, each hit resets its timer, per model, 20-block lookback, no published capacity.
  A chat idle past the cache time pays a full cache write on its next turn.
- 2026-12-10: under `claude -p`, hooks from a repo's `.claude/settings.json` run with no permission card;
  `--setting-sources user` stops them. Since v0.2.0 Clerse asks once per folder (ADR 0032).
- 2026-12-11: `claude -p` reports `sdk-cli`, which drained the 5-hour limit about 2.5x faster per token than the
  interactive CLI (community reports 1.6x to 3x; T3 Code's own label measured 0.92x to 0.96x). With label `clerse` the
  rate equalled the CLI's. Anthropic has published nothing. Sources: claude-code issues #97074 and #107106, t3code
  issue #24649 and PR #28410.

## Worked-out notes
Longer than a line, because something was tried, decided or planned. `docs/status/v030-list.md` points here.

### Directory layout
Proposed 2026-12-21; the owner put the decision off (decision 28 of the list). Repos stay clean: Clerse keeps its files under
`~/.clerse/` (`clerse.db`, `CLAUDE.md`, `settings.json`, `projects/<proj>/{CLAUDE.md,settings.json,notes/}`, `meta/CLAUDE.md`).
`CLERSE_DATA_DIR` already moves the database; v0.2.0 calls it `canvas.db`. Tried with real Haiku runs (ledger rows `dirtest*`; scripts not kept):
- **Layout B, the better one:** `claude` runs with the repo as its folder and gets `--append-system-prompt-file` and `--settings` at
  every start.
- **Layout A:** the Clerse folder as its folder, plus `--add-dir <repo>`. Worse: plain `git status` fails, no git context, a nested
  `CLAUDE.md`, the repo's hooks and deny rules lost. A folder that is a symlink resolves to the real path.
- **Traps of B:** Claude edits or creates the repo's `CLAUDE.md` (add a rule line and a deny in `--settings`). "Always allow" can write
  `repo/.claude/settings.local.json` (answer with destination `session`). Changed rules do not reach old chats (they have a snapshot;
  `--system-prompt-snapshot off` changes the start of the prompt, which the cache needs). No Clerse skills (`--add-dir <rules folder>`
  works). Claude's own memory hangs on the repo's path.
- **In any layout:** Auto sends no requests to the bridge and wrote outside the working folders (matters for Auto as the default,
  ADR 0023). The repo's `permissions.allow` is dropped until the workspace is trusted; the trusted case was not tried.
- **Agents:** `meta` is a normal chat with its own prompt in `~/.clerse/meta/` that acts only through core actions (decided 2026-12-07).
  `clersedev` is a normal project on Clerse's source. Building Clerse in Clerse needs a stable installed copy outside the repo.
- **Not tried:** `claudeMdExcludes` to ignore a repo's `CLAUDE.md`; a trusted workspace.

### Primer
Owner, 2026-12-21: a later Rust engine for live figures in the chat, named Primer (crate `clerse-primer`). One drawing is a "figure".
It grows out of the trial `dev/genui` (on main since 2026-12-23; its engine is the crate `crates/clerse-genui` since 2026-12-26), which already reads, lays out, forms and paints figures from a
`ui` block in Claude's reply.

**Decided:** a figure forms in the chat and is dragged into a Views window or loose onto the canvas like any View card (no click to keep,
no one-line link). One block is one card, so its parts must belong together.

**Approved (owner, 2026-12-21):** look and speed of the three redrawn diagrams `6a-bst`, `7a-adder` and `7b-lowpass` in
`dev/genui/samples/`. Since 2026-12-23 they
are in the Clerse Artifact (v3) with the rest of the flow: they form in the chat, are dragged out as a card and changed in place by a
side question. Primer itself starts only when the owner says so.

**Proposed, not decided or built:**
- Claude writes short text that names parts, how they connect and what drives them; never coordinates, timings or code.
  Text -> model -> layout -> motion -> GPUI. Clicks, drags and scrubbing go back into the model.
- Building blocks: parts (block, tray, gate, token), joints (sits on, slides, hinges, linked), behaviours (spring, flow, queue, stack,
  snap), drivers (click, drag, slider, steps, solver). Start with about 6 parts, 4 joints, 5 behaviours and a list of allowed pairs;
  anything else is drawn without motion.
- Pseudo-physics decides how things move, never what is true: numbers and end states come from the model. The same text always gives the
  same result (no free-running simulation), so figures can be replayed, scrubbed, tested and morphed.
- Exact solvers (logic, trees, circuits) drive the same parts. Steps that Claude wrote are marked as not computed.
- A side question edits the figure's text and the card morphs in place, with undo; the card keeps its sliders and step. Side questions
  cannot edit Views today.
- Two looks: flat by default, isometric thin lines for things with real layers.
- Order: click the full adder's inputs and edit it through a side question; then a rate limiter, a cache and a CPU pipeline from one set
  of blocks (special code for one of them means the set is wrong); then isometric figures.
- References, both MIT: `github.com/lucasmarkes/hairline` (closest look, small spring engine) and `github.com/wheresryan22/anatomy`
  (numbers and motion from one model; no general physics engine; too slow for live chat).

### Selecting text
Put off by the owner on 2026-12-22: he decides after using v0.2.0 for a while. v0.1.0 did not have it either; the design page has it from
the browser. Today text is copied with a message's copy button. The small version, about 900 lines with tests, in four steps:
- Drag inside one message; double click takes a word, triple click a paragraph.
- Ctrl+C copies plain text; with nothing selected it stops the reply as before. A click or Esc clears.
- Selecting over several messages is a second step.

### Bash rows
Idea, not decided (owner, 2026-12-21): make Bash calls easy to read and follow. Today the row shows only the first line of the command and
leaves out the `description` that Claude sends with every call; the permission card shows it.
1. Show that description as the headline, the command beneath it.
2. Format the command with the crate `tree-sitter-bash` (Rust, accepts half-written commands): one step per line for `|`, `&&`, `;`; the
   command's name stands out, flags are dim; a long heredoc folds to "heredoc, N lines" and opens on a click. Colours from
   `crates/clerse-ui/src/hub/live/shell.rs`. A pure function in `crates/clerse-ui/src/derive/`, with unit tests.
3. Later, only if wanted: sort commands (read, write, delete, network, install) and mark `rm -rf`, `curl | sh`, `sudo`, `eval` and writes
   outside the repo. Display only: it never blocks or allows anything. `sh -c`, `eval` and `$(...)` read "can't summarize", never "safe".

No summary by a model unless the description proves wrong or missing. Not tried: building `tree-sitter-bash` in this workspace. Left out on
purpose: shfmt (Go), bashlex (Python), ShellCheck (a Haskell program to start), Oils.

### Trying gpui 0.3.0
Owner, 2026-12-21: v0.2.0 stays on our patched 0.2.2 and takes over only small improvements. After the release, one trial branch: port our
changes (`crates/vendor/gpui/CLERSE.md`) to 0.3.0 (of 2026-12-09; wgpu instead of blade, layout and measured text kept between frames),
then compare frame time, memory and start-up with `dev/scripts/tools/perf.sh`. Move only if it is at least as fast and as light as ours.

### Keyboard
Owner, 2026-12-20: full keyboard control is planned but put off. Features only need to work with the mouse, and a missing key is no fault.
When it starts:
- A key to close a chat (only the button exists, and `u` to open it again) and one for New chat (`ctrl-n` adds a project).
- With two permission cards open in one chat `y` answers the oldest, or the one clicked last (`front` in
  `crates/clerse-ui/src/state/mod.rs`). Is that the right one?
- Esc stops the reply (today only `ctrl-c` and the stop button do).
- Reach a Views window with the keyboard (`a` and `o` open lists only).
- The `?` sheet lists only some keys; the round buttons, drags and the rail have none.
- Look at all keys and the help sheet together.

### Warm base session
Owner's idea, 2026-12-21, not tried: keep one bare `claude -p` session for each model and effort (system prompt, tools, `CLAUDE.md`, nothing
else) and fork each new agent or branch from it with `--resume --fork-session`. It then starts by reading the cache (0.1x) instead of
writing about 25k tokens (1.25x).
- It needs the same start of the prompt (model, effort, list of tools, folder; ADR 0010) and a cache that is still alive: 5 minutes, made
  new by each use, or the 1-hour kind at twice the price for writing.
- Test (real, Haiku, one ledger row): fork twice from one base and compare `cache_read` and `cache_creation` of the second. The runs of
  2026-11-30 (Measured) read about 100% of a shared start from the cache; new for this test are the bare base and its cost.
