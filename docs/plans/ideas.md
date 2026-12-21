# Ideas

Nothing here is decided. Changing a SPEC decision needs an ADR. One line per idea, as a reminder: the full text is in
git history at commit `ffd95fd1` (`docs/plans/post-v0.md`, `docs/plans/decision-change-test.md`). Ideas already built
were dropped. Check the app before building from any line.

## Workspace
- Terminal and editor: an "open my terminal here" key, a run panel (saved commands, logs, send a crash log to a chat), a
  terminal as a canvas window, Neovim in it. SPEC says Clerse is not a terminal multiplexer; a daemon that runs
  commands reopens ADR 0003.
- Edges: editable notes and a side-chat list on the left; an artifacts "space" (diffs, output, files, tiled) on the right.
- Subagents: queue a message to a running one (no known way in `claude -p`); progress as steps ("2/5") from a prompt
  rule, read with `--forward-subagent-text` (needs a live test).
- Canvas: tabs below a minimum tile size, a new window splitting the focused tile, dragging a window into another
  section, sections without a chat, window-size variants.
- Queue prompts while Claude is idle (today only a busy chat queues); chat-to-chat messages drawn as a View on a line.
- From v0: fallback tool row, long-output tail, plan approval card, plan auto-update beyond the task list.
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
- Warm a process on composer focus, keep a spare for new chats, memory limits and `nice` for background chats, shared
  HTTP MCP servers, Playwright CLI instead of MCP. Ruled out: CRIU, fork servers, many sessions in one process, the API.
- Outside evidence (posts, not controlled studies): Pi runs under 1k prompt tokens and 4-5 tools; more tools can lower
  agent performance (Microsoft Research "tool-space interference"; RAG-MCP 13.6% to 43.1%).
- Guessed usage savings (clear per task, cheaper model, trimmed tool output, rewind): unmeasured. Measure first.

## Worktrees
- Lazy worktree: a branch shares the folder until its first edit, then gets a `git worktree`. Needs an ADR (SPEC §4.3)
  and a bridge guard for edits outside the branch's folder (see Measured). Catch Bash edits with `git status` per turn.

## Providers, quota, accounts
- Other agents over ACP (JSON-RPC over stdio; permission requests map onto our bridge): Codex via `codex app-server`,
  Gemini via the Antigravity ACP binary (hand it whole tasks, never use it as a raw model proxy). Claude stays native.
  Step 0: a universal store (`provider` and `provider_session_id`, shared content blocks, unknown pieces kept raw).
- A `delegate_task` tool between providers' chats; a council scoring a change before merge; resume across providers by
  starting a new session with the cleaned old chat as context (one cold read; never a forged session file).
- Vision proxy: another provider's model looks at a page and returns a text report; a screenshot costs Claude about
  1.5k tokens, a report a few hundred.
- Usage per provider and per account side by side (`CLAUDE_CONFIG_DIR` per account). Overflow order: main provider,
  then other providers, a second account of the same provider only when the owner picks it. Switching automatically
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
  capability manifest. No in-process scripting. Core hygiene: per-frame delta batching, per-chat subscriptions, a
  version handshake, event cursor resume, memory budgets with a failing test.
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
  `--setting-sources user` stops them.
- 2026-12-11: `claude -p` reports `sdk-cli`, which drained the 5-hour limit about 2.5x faster per token than the
  interactive CLI (community reports 1.6x to 3x; T3 Code's own label measured 0.92x to 0.96x). With label `clerse` the
  rate equalled the CLI's. Anthropic has published nothing. Sources: claude-code issues #97074 and #107106, t3code
  issue #24649 and PR #28410.
