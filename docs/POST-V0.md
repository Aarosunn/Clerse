# Post-v0 ideas

Notes from design discussions (2026-11). Nothing here is decided or scheduled; changing a SPEC decision needs an ADR.

## Homogeneous workspace
Goal: run commands, dev servers and an editor without leaving Clerse. Each step is useful alone.
1. "Open my terminal here" key (small, could be v0).
2. Run panel: saved commands per project, start/stop/restart, live logs, send a crash log to a chat.
3. Real terminal as a canvas window (e.g. alacritty_terminal).
4. Neovim inside that terminal.
5. Native Neovim view (`nvim --embed`), only if 4 feels poor.

Open: focus switching between two modal apps; daemon running commands means revisiting socket trust (ADR 0003).
SPEC currently says Clerse is not a terminal multiplexer.

Project picker: real yazi via `--cwd-file` (decided 2026-11-30, see V0.md); later inside the Clerse terminal.

## Window edges
- Left (hover radial): notes (editable, persistent: key info, progress lists) and side chats (list, organise, start).
- Right (hover radial): branch (to be discussed) and artifacts. Artifacts opens a "space" holding the session's
  context (diffs, output, generated files, terminal below the current chat), tiled like Hyprland; resizing later.
- Top: subagent directory with tabs to view and queue messages; expands upward with eye sprite and progress.
- Overlaps the preview's Viewer window; reconcile before building.
- Unknown: no known way to message a running subagent in `claude -p`.

## Subagent progress
- Subagent lists milestones and reports "progress 2/5: ..." (rule added via `--agents` or a start hook).
- Daemon reads it with `--forward-subagent-text` (today these lines are dropped in `claude.rs`). Needs a live test.
- Show steps, not percent. Fallback: working sprite plus tool call count.
- Calibrate from local history. Later: small supervised model (average baseline, then gradient-boosted trees),
  kept only if it beats the baseline. Reinforcement learning does not fit progress prediction.
- Cheap now: keep timestamps and counts so the data exists.

## Self-improving Clerse
An ordinary Clerse project on Clerse's own code with read access to local usage data:
log, report, propose on a branch, scheduled report. Owner approves every change; it never edits permission rules,
the permission bridge or CLAUDE.md on its own. Log counts and timings only. Test against `clerse-fake-claude`
and a separate data folder.

## Side questions (btw)
- Every btw is saved automatically when answered; closing only hides it. Nothing from a btw goes into the chat.
- Footer is one button, "Pin to viewer" (editable note tab).
- Later: left-radial history of past btw's: re-view, delete, and branch from one (turn a btw into a branch).

## Preview not touched yet
- Different chats do not work in the preview: Add > Chat opens an empty copy of the main window (Lorem reply only);
  switching, per-chat history and per-chat Viewers/links are not built. Revisit with branching.

## Scope update (2026-11-29, owner)
- "v0" now means the **UI preview**. Porting to the Rust app and the backend changes that support it come after.
- MOVED INTO v0 (preview): window edges (left radial: notes + side chats; right radial: branch + artifacts space;
  top: subagent directory; btw history) and multiple chats (switching, per-chat history, per-chat Viewers/links).
- Context breakdown UI is already built in the preview. Subagent progress shown with fake data in the preview.
- Still post-v0: run panel, real terminal, Neovim, meta Clerse.
- SPEC section 6 still describes v0 as the app; reconcile it when the port starts.

## Deferred from v0 (2026-11-29, owner)
Add as soon as real use runs into them.
- Fallback tool row (plain row for tools without their own design, e.g. web or MCP tools).
- Long or still-running command output (tail, "N more lines", exit code, live lines).
- Plan approval card for plan mode.
- Plan auto-update (read Claude's todo list, then per-item checks, then a cheap model judge).

## History control (2026-11-29, owner ideas; nothing decided, needs an ADR: it touches the claude driver)
Clerse owns the history (SQLite), so it can clean, edit and rewind what Claude sees. Experiments and verified
facts: [plans/transcript-rewrite-experiment.md](plans/transcript-rewrite-experiment.md). Run them before building.

- **Cleaning at a cache miss.** Drop redundant tool calls, status lines, unused skills/MCP. Show the change in the
  UI at once; send the cleaned history only when a cache miss is due anyway (idle past the cache time, model
  switch, compaction), so it costs nothing extra.
- **Two ways to send it.** Paste into a fresh session (official inputs only) or transform the session file
  (keeps tool structure; undocumented format: transform, never author; self-test per `claude` version; fall back).
- **Branches.** Clean from the first cold point down: shared part still warm = clean only the branch's own turns.
  Clean once, store, reuse the identical text. Likely shape: one cleaned base session, branches fork it.
- **Editing a reply.** UI shows the edit with an "edited" tag; the correction rides on the next real message;
  the cleaned history carries it at the next miss. No separate "no reply" turn.
- **Rewind.** Editing an earlier message = fork (conversation only). Code rewind: `claude -p` can restore
  Edit-tool changes (off by default, one env var); shell changes need a git snapshot per turn.
- **Clean before compact.** Clerse watches context size and cleans below Claude's auto-compact point; if still
  too big, compact the cleaned version with our instructions. Full history stays in Clerse; lost detail can be
  re-sent.
- **Pins.** Owner pins a message or passage (agent may suggest, owner approves). The compact prompt is written
  in code: template + pinned text quoted + chat description. After compaction, check the summary and re-send
  any missing pin. Keep pins short. Later, maybe: Claude marks `PIN:` lines (driver change, needs review).
- **Session-file editing would also allow:** cut out a derailed middle, graft turns between branches, import
  chats (Claude web, other agents), stubs for stale tool output, our own in-place summaries, redaction.
- **Project primer.** One curated session per project (stable docs, architecture, conventions) that new chats
  fork, so they start oriented on a warm cache. Works with plain forks. Rebuild when its files change; keep it small.
- **Cache view.** Show cache read / written per turn; flag a miss where a hit was expected (same model, inside
  the cache time).
- **Branch window.** Shows only its own turns under a "from turn N" header that jumps to the parent; the context
  meter still counts inherited history. Forked session files are full copies on disk: clean up old ones later.
- **Primed clear.** Clearing a chat = a new chat that forks the project primer and gets one first message
  written in code: pins quoted, chat description, open plan items, files changed so far. No model turn, no
  exploring. Unlike compact there is no model summary: it carries only pins and facts Clerse tracks.

## Layer benefits (2026-11-29; ideas, nothing decided)
Clerse controls every prompt in, every event out, every approval and the process itself.
- **Parallel attempts:** same prompt on 2-3 branches (differ by approach, effort or model), compare, keep one.
  For hard calls only; code attempts need a worktree each; another model shares no cache.
- **Loop / stall flag:** repeated failing command, edit-revert ping-pong, re-reading, hung command, subagent that
  never returns. Never auto-kill; owner picks: kill the hung command, stop + nudge, rewind to before the loop and
  retry with a hint (usually best), or clear and restart (last resort).
- **Checks after "done":** Clerse runs the project's check command itself; green/red on the turn; only trimmed
  failures go back; skip if Claude already ran them after its last edit. Opt-in per project.
- **Approvals:** suggest a rule after repeated allows (never automatic); one searchable audit log.
- **Scheduling:** start queued turns when a usage limit resets; cap concurrent chats; stagger sends so two
  branches do not both miss the cache.
- **Cost per branch and subagent.**
- **"Already answered":** a new prompt similar to one in another chat shows a link first. Needs search; low priority.

## Repeatable results (2026-11-29)
The model cannot be made deterministic; the results can be made repeatable. Model proposes, Clerse code decides.
1. Same inputs: primer, pins, cleaned history, pinned model / effort / skills / MCP per workspace.
2. Recipes: steps live in Clerse (e.g. reproduce -> fix -> checks -> review); Claude works inside a step.
3. Gates in code: a step ends only when its check passes; fixed retry / stop behaviour.
4. Code, not the model, wherever code can decide (compact prompt, pins, cleaning rules).
5. Measure: run a recipe N times, show the pass rate; re-run after changing a prompt or skill.
Build first: recipes with gates.

## Roadmap lists (2026-11-29 discussion; estimates are guesses, nothing measured)
Goal (owner): do everything in Clerse; never open Claude web, desktop or Code directly.

**Feature areas (non-v0)**
| Area | Features |
|---|---|
| Quickshell workspace | Owner's own client on Super binds (Hyprland submap); open plain terminals, Neovim, browser as tiled windows; web / mobile clients later |
| Dev workspace | Terminal key, run panel, real terminal, Neovim |
| Parallel agents | Worktree per branch, long-lived `claude` process per chat, agent-to-agent messages, subagent progress |
| Worktree view | Card per worktree (agent, branch, +/-, status), overlap warning, compare, merge queue, cleanup, usage each |
| Other agents | Codex CLI, OpenCode, Pi, Gemini CLI; agent handoff |
| Finding old work | Search all chats (text first, meaning search, then RAG), titles + descriptions per chat and canvas section, import Claude Code and Claude web chats (export file only) |
| Context | Context picker (start a chat from chosen messages), pin / exclude / compress per branch |
| Review and control | Comment on diffs, compare / merge branches, checkpoints, second-agent review, saved workflows, scheduled agents |
| Output views | Web-style HTML artifacts, click UI elements as context |
| Memory and meta | Swappable memory backend, stale flags, meta Clerse |
| Code graph | tree-sitter map in SQLite: files Claude touched light up, impact view, click node as context; start with changed functions + callers |
| Canvas | Infinite canvas, better auto-layout, several workspaces on one canvas (default: own canvas), Obsidian-compatible format |
| Extending | Plugins, Code Mode (agent scripts its tool calls), per-workspace skill / MCP toggles with token cost |
| Claude web parity | Chats without a project, connectors, skills, web research, scheduled runs |
| Project side | Final name, Windows support, C++ learning ports (own RTK-like output trimmer) |

**Usage: rough share saved (not additive)**
Clear per task 20-40% · cheaper model where fine, incl. Haiku `Explore` override 15-35% · Code Mode 10-30% ·
trim tool output 5-20% · code graph 5-20% · rewind instead of correcting 5-15% · Ponytail ~10% · lower effort 0-15% ·
cache keep-warm -5 to 15% · memory -5 to 15% · RAG -5 to 10% · disable unused MCP / skills 2-10% ·
earlier autocompact -5 to 10% · Concise style 2-8%.
Can hurt: early autocompact (skip), output trimming without a raw fallback, keep-warm if you do not return, stale
memory, bad RAG matches, too-weak model. Safe: rewind, disabling unused MCP / skills, Concise.
Measure first (ccusage, then Clerse's own cache meter); change one thing at a time.

**Speed**
- Biggest: less waiting on the owner (pings, "needs you" queue), clear task + plan first, fast checks.
- Then: parallel independent tasks (costs usage), approved allow rules, queue / btw during long runs, fewer tool
  round trips, per-chat model / effort.
- External: language server plugin, one `check` command per project, auto-format hooks, short project map in
  `CLAUDE.md`, `ast-grep`, shared dependency cache, `ntfy` pings. Rust: `mold`, `cargo-nextest`, `sccache`, `bacon`.
- Clerse's own: new `claude` process every turn; daemon rewrote the whole message per streamed chunk (check if fixed).
- Cache: same model and tool set per chat, reply inside the cache time, stable `CLAUDE.md`.

**Multiplayer (no server; each person runs their own daemon and login)**
- Messages never change: merge = keep all, dedupe by id. A CRDT (Loro / Automerge) only for titles, notes, layout.
- Needs globally unique ids (ULIDs) and a SPEC §4.6 change: ADR.
- Cheapest first: static HTML snapshot -> git sync -> Tailscale -> iroh peer-to-peer. No hosted server.
- Git sync: private chat-only GitHub repo made with the owner's `gh`; push after each turn, fetch on a timer,
  `ntfy` doorbell for near-live; one file per message; secret scan before push; share off by default.
- iroh: one code path for same network (local discovery) and remote (hole punching, relay fallback); show the route.
- Audience idea: hackathon teams. Catches: everyone needs a Claude plan, venue Wi-Fi may block peers (relay
  fallback), no Windows yet.
- iroh free plan: public relays, rate-limited (shared across all users), no uptime guarantee. Direct links skip it.
- Others (cloud-hosted, unverified): Multipeer, Agor, Murmell, Conductor, AQ, Zed Delta (beta). Edge: no server.

## Branch files and worktrees (2026-11-30 discussion; phase 2, nothing built)
- Overwrite detection is Clerse's own: the daemon sees every Edit/Write (and subagent edits) in the stream and the
  permission bridge; Bash edits are caught by comparing `git status` before and after each turn. v0 = warning only
  ("also edited in <branch>" on the edit row + a mark on the branch tab), fake data in the preview.
- Lazy worktree: a branch shares the main folder until its first edit, then gets its own `git worktree`. Clerse logic,
  not a git feature. Skip sparse checkout (repo files are 12 MB) and overlay folders (special mounts).
- Build output is the cost (`target/` here is 25 GB). Disk is btrfs: copy `target/` with `cp --reflink` (copy-on-write,
  instant, no extra space). sccache caches downloaded libraries across folders, not our own crates (incremental) or
  linking; owner may install it now for the main chat's worktree builders.
- Experiments (local, no quota):
  - Copy-on-write `target/`: reflink-copy it into a new worktree, `cargo build`, count which crates recompile
    (Cargo stores absolute paths, so our own crates may rebuild).
  - Resume from another folder: does `claude -p --resume <id> --fork-session` find the session when run from a new
    worktree folder (sessions are stored per folder)? Decides whether a branch can move into a worktree mid-life.

- Results (run 6, 2026-11-30; details `docs/plans/transcript-rewrite-experiment.md` and `target/run-notes/run6/exp/`):
  - Copy-on-write `target/`: reflink copy is instant and free (same btrfs; /tmp is tmpfs and fails). Build after: 530
    dependency crates fresh, all 5 own crates recompile (absolute paths in fingerprints), 44 s debug. Worth it.
  - Resume from another folder works (session found by id, any cwd, also from a git worktree); the fork's file lands
    in the calling folder's project dir. So a branch can move into a worktree mid-life.
  - Risk found: after the move, a fork still edited the OLD folder's file by its absolute path from history, with no
    denial. One prompt line naming the new folder fixed it; the permission bridge needs a guard for edits outside the
    branch's folder. Needs an ADR (changes SPEC §4.3 "fork shares the working directory").
  - Rewind (`CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=1`, `--rewind-files <uuid>`) also undoes Write (new file
    deleted, overwritten file restored); run from a fork it undid both turns' edits. Bash changes are not covered.
  - `PreCompact` fires on the auto trigger (`trigger:"auto"`, forced with `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=1`, an
    undocumented knob). Blocking or adding instructions on auto: not verified.
  - Finishing pass: on auto, a `PreCompact` hook that exits 2 blocks compaction silently (no `compact_boundary`,
    turns still succeed, context keeps growing); instructions printed on stdout (exit 0) reach the summary (a planted
    code word survived). So Clerse can steer or veto auto-compaction with a hook.
  - Reflink worktree, extended: first release build 565 s, first debug 41 s, then a 1-line edit 4 s (daemon) / 12 s
    (protocol). The one first build is the whole extra cost of a new worktree.
  - Persistent sessions (branch v0.1, haiku, trivial turns): a live process answers chained turns in 2.54 s vs 4.19 s
    when spawning per turn (about 1.65 s, 40% faster); turn 1 is 4.5-5.1 s either way.

## Pre-queued messages (2026-11-30 idea, owner; nothing built)
- Queue messages even when Claude is idle, not only during a turn: write several prompts ahead, they wait in the
  queue tray instead of sending.
- Send one by clicking it; clicking them fast in a row sends them in that order (each click queues the send if a
  turn is running, so the order holds).
- Builds on the run 4 queue tray (sends during a turn are held, sent on Done). Backend: none for idle queueing
  (UI-held); fast multi-send relies on the existing hold-until-Done, or on concurrent turns per chat
  (`docs/plans/backend-run5-ports.md` item 3) if sends should go to different chats at once.

## Prefix and token savings (2026-11-30 discussion; nothing built, test after Clerse is in daily use)
Measured (details: docs/plans/transcript-rewrite-experiment.md):
- Owner's real first-call prefix 39.4k tokens vs ≈20k stripped (`--setting-sources project --strict-mcp-config`; repo
  CLAUDE.md still loads). Extra = skills catalogue (~30k chars of names+descriptions), session-start hook output
  (~13k), MCP server text (~11k), deferred-tool names (~6k). Lazy loading is per item, but the catalogue is paid always.
- Stripped breakdown: system prompt ≈3.5k, built-in tools ≈8.3k, environment block ≈4.5k. Realistic floor ≈12-15k
  without touching the system prompt.
- Changing tools / system prompt mid-chat loses the cache; appending at the end does not.
Ideas (owner, to test later with self-improving tests once Clerse is used daily):
- Per-project profiles: Clerse picks skills / plugins / MCP / tools at chat start; Claude picks within them.
- Missing skill mid-chat: append its full text (+ its folder path) as a message (cache-safe); fallback = fork with a
  new profile (one cache miss).
- Shortened copies of skill descriptions, MCP instructions, hook output instead of dropping them; test that Claude
  still picks the right skill.
- Count tool use per project/global in the daemon; profile = core tools + tools used in the last N chats; re-add a
  trimmed tool at the next fork or cache miss; one prompt line saying more tools exist.
- Short custom system prompt (`--system-prompt`) vs default, scored on our tasks.
- Seamless compaction: small icon "compacted X→Y" on the turn, PreCompact hook keeps pins/plan, branch back from the
  turn before to recover full context (Clerse's DAG keeps everything).
- Untested: a history with calls to a tool no longer in the list; whether the CLI can load a chosen skill subset.
Outside evidence (blogs/vendor posts, not controlled studies): Pi (Mario Zechner) runs a <1k-token system prompt and
4-5 tools; reports that halving prompts lost nothing on Terminal-Bench; Microsoft Research "tool-space interference"
(more tools can lower performance; OpenAI advises <20 tools); RAG-MCP tool selection 13.6% all tools → 43.1% narrowed;
ComplexMCP: success drops with distractor tools. Sources:
https://www.mariozechner.at/posts/2025-11-30-pi-coding-agent/ · https://lucumr.pocoo.org/2026/1/31/pi/ ·
https://c-daniele.github.io/en/posts/2026-05-18-coding-harness-comparison/ ·
https://www.microsoft.com/en-us/research/video/tool-space-interference-an-emerging-problem-for-llm-agents/ ·
https://arxiv.org/pdf/2605.10787 · https://dev.to/tridaai/too-many-tools-hurt-agents-5bii

## Chat-to-chat messages as Views (idea, 2026-11-30, not decided)
A message from chat A to chat B drawn as a small View on a line A -> B (text, status: sent / delivered / answered);
the reply returns on the same line. Many messages fold into a chip with a count on the line. Needs a SPEC change
("multi-agent bus" is out of scope). Could share one design with subagent messaging (mailbox vs relay).
