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

Project picker: real yazi via `--cwd-file` (decided 2026-11-30, see ../archive/V0.md); later inside the Clerse terminal.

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
- Notes (2026-12-02, owner): v0.1 notes are Claude-made only (btw "Pin to View"), read-only, no personal
  edits. Add drawer "Note" stays off. Later: user-written / editable notes (needs a multi-line editor in a
  View tab).

## History control (2026-11-29, owner ideas; nothing decided, needs an ADR: it touches the claude driver)
Clerse owns the history (SQLite), so it can clean, edit and rewind what Claude sees. Experiments and verified
facts: [archive/plans/transcript-rewrite-experiment.md](../archive/plans/transcript-rewrite-experiment.md). Run them before building.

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

- Results (run 6, 2026-11-30; details `docs/archive/plans/transcript-rewrite-experiment.md` and `run6/exp/` (run-notes backup ~/Backups/clerse/run-notes-2026-12-07.tar.zst)):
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
  (`docs/archive/plans/backend-run5-ports.md` item 3) if sends should go to different chats at once.

## Prefix and token savings (2026-11-30 discussion; nothing built, test after Clerse is in daily use)
Measured (details: docs/archive/plans/transcript-rewrite-experiment.md):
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

## Speed and memory of the claude processes (2026-12-01 discussion; nothing built)
Measured on this machine: `claude` 2.1.333 is a native Bun binary (414 MB, shared between processes; `--version`
27 ms). A fresh `-p` process holds ~150-180 MB private memory, a long session up to ~400 MB; each session also starts
its own MCP children (playwright-mcp ~41 MB, claude-mem client ~39 MB). zram is already on. Startup cost is init
(settings, plugins, hooks, MCP), not the runtime. Owner keeps full customization (no stripped flags).
- Keep one live process per active chat (stream-json input) so init is paid once; idle kill after ~30-60 min,
  `--resume` on the next message (cache is still warm within the 1 h subscription TTL; 5 min only in overage).
- Cap live processes (e.g. 4, close the longest idle); warm on composer focus; one spare process for new chats/btws.
- Optional: cgroup (`systemd-run --user --scope -p MemoryHigh=...`) + `nice` for background chats.
- Shared MCP servers over HTTP (helped by the MCP 2026-07-28 stateless spec): saves ~40-80 MB per session; not for
  stateful ones (one shared playwright browser clashes between chats; cwd-based project detection).
- Playwright CLI instead of MCP for dev sessions: no per-session MCP server, screenshots go to files (fewer image
  tokens). Browser memory is the same. Low-RAM browsers: Lightpanda has no rendering (out for UI review); Obscura
  (own renderer, ~30 MB claimed) worth one side-by-side screenshot test vs Chromium. Close leftover browsers.
- Ruled out: CRIU snapshots, fork servers, many sessions in one process (inside the black box), calling the API
  directly (CLAUDE.md hard rule).
- Prompt cache facts: per-prefix entries, each hit resets that entry's timer, no published LRU/capacity, per model,
  20-block lookback. A >1 h idle chat pays a full cache write on its next turn.

## Quota scheduler (2026-12-01 idea, owner; nothing built)
Use quota that would expire unused. `claude` already reports it: `rate_limit_event` has `five_hour` and `seven_day`
utilization + `resetsAt` (in our fixtures). Codex usage the same way where its protocol reports it.
- Idle = no Clerse turn running and no `~/.claude/projects` session written for N min.
- Rule: window resets soon and is light -> run the next job from a queue the owner fills (reviews, evals, test
  sweeps, experiments), each in its own worktree; notify (`notify-send` + Hub inbox card) when done.
- Refresh stale numbers with one tiny haiku turn before deciding; keep a weekly floor (never past ~80%).
- No auto-approve (hard rule): jobs run with tools pre-approved per job, or pause in the inbox.
- Owner wants Codex Plus and Neon used as fully as possible (not used outside Clerse).

## Self-improvement loop, eval-gated (2026-12-01 idea, owner; extends "Self-improving Clerse")
Hermes-style learning (write/refine skills from experience) but robust and reviewable:
propose one change (skill, CLAUDE.md rule, prompt, setting) -> fixed eval set from real past chats, split train /
held-out test -> baseline vs candidate, several runs each (variance) -> score quality, tokens/cost, time, prompt
count -> keep only if it beats baseline on test by more than noise with no regressions -> owner reviews a diff + score
chart in the Hub; nothing goes live without a yes -> every accepted change is a commit (revertable). Check-based
grading (tests, rubric), proposer never sees the test set, cost per completed task, re-check old wins after model
updates. Eval runs are what the quota scheduler spends spare quota on; results show as Views; candidates are branches.

## Multi-provider: Codex + Gemini via ACP (2026-12-01 discussion, owner choices; nothing built)
Owner decisions: Claude Code stays the main engine; every Codex path uses **Luna** (ChatGPT Plus); every Gemini path
uses **Gemini 4 Neon** (Google AI Pro, student plan).
**Correction 2026-12-03:** `agy` 1.5.21 on this account offers only **Gemini 4 Hydrogen** (Low/Medium/High/XHigh); Neon is
rejected by `agy models` and `agy -p --model`. Read "Neon" below as "the Gemini model agy offers" (today: Hydrogen). The
12.8% vs 39% figure was for Neon, not re-checked for Hydrogen.
- Drive agents through **ACP** (Agent Client Protocol, Zed's open standard: JSON-RPC over stdio, sessions, streamed
  updates, permission requests -> maps onto our permission bridge). The ACP Registry lists Codex, Copilot, OpenCode,
  Gemini CLI, Claude Code (adapter) and more. Keep the native `claude -p` driver for Claude (fork-session,
  rate_limit_event, task tools, fixtures).
- Gemini: Google's official `antigravity-acp` binary, own Google sign-in, runs headless (Antigravity app not open);
  it is the Antigravity harness, so Neon keeps its harness boost (12.8% bare vs 39% in Antigravity on one benchmark).
  This is how T3 Code does it. Updated Antigravity terms (Dec 1, 2026, announced by Varun Mohan) explicitly permit the
  unmodified harness through supported interfaces: a third-party UI over ACP, calling it as a tool or subagent from
  another harness, the CLI in headless mode, custom agents/MCP/skills/hooks/plugins. So every plan here is allowed:
  Neon chats, `delegate_task`, council, vision proxy, scheduled/idle jobs, eval runs, search, emulated resume.
  Rule to keep: hand AGY whole tasks; don't use it as a raw model proxy (single completions feeding Clerse's own
  loop -> use the Gemini API). Violations only suspend AGY access (appeal path), not the Google account.
  AGY 2.0 also has its own Scheduled Tasks (cron) and Remote Agents (Google-hosted; not on free/AI Plus).
  Gemini CLI no longer serves AI Pro accounts (since 2026-06-18). Fallback: AI Pro's $10/month Cloud credits for the Gemini API (needs $5 prepay;
  unclear for the student plan).
- Codex: `codex app-server` (JSON-RPC threads/turns/approvals) or the ACP adapter. Roles: overflow when Claude's 5 h
  window runs hot (side work moves to Luna, main chats stay on Claude), subagent roles (reviewer, tests, bounded
  refactors) shown as badged branches, quota spreading with the scheduler. Plus limits are tight: overflow and second
  opinion, not a second main engine. Image generation works (counts 3-5x toward limits).
- `delegate_task`-style tool so a Claude chat can hand work to a Codex/Neon chat; council skill on top (several
  providers score a change before merge, as in Theo's tstack).
- Step 0, before any driver: universal store. Rename `nodes.claude_session_id` -> `provider` + `provider_session_id`;
  a shared content-block set (text, thinking, tool_call, tool_result, image, file) each driver maps into; unknown
  pieces stored raw.
- Emulated resume across providers: clean the old chat from our tree (drop thinking, summarize big tool output, keep
  changed files and decisions), start a new session on the other provider with it as context, mark the old session
  stale and link them. Costs one cold full read. Not a forged native session file (undocumented formats, thinking
  blocks bound to their model).
- Not used: Antigravity driven through tmux screen-scraping (brittle; ACP or headless `agy` instead).
Sources: https://agentclientprotocol.com/registry · https://zed.dev/blog/acp-registry ·
https://discuss.ai.google.dev/t/tos-clarification-is-t3-code-official-antigravity-acp-agent-permitted-under-the-antigravity-terms-of-service/192027 ·
https://github.com/t3dotgg/tstack · https://enjoy.dev/blog/google-ai-subscription-other-apps/ ·
https://developers.googleblog.com/an-important-update-transitioning-gemini-cli-to-antigravity-cli/ ·
Google Antigravity Additional Terms of Service (updated Dec 1, 2026) · https://antigravity.google/docs/features.md

## Neon vision proxy (2026-12-01 idea, owner; nothing built)
Neon does the looking, Claude does the thinking. Neon gets **`playwright-cli`**.
1. Claude calls a tool, e.g. `look(goal, url)`.
2. A Neon session (Antigravity harness over ACP) opens the page with playwright-cli, clicks, screenshots, crops.
3. Neon returns a structured text report (checklist answers, positions, colours, mismatches) + screenshot paths.
4. Claude sends instructions back; Neon edits / takes the next step and reports again.
5. Diagrams and mockups the same way (Nano Banana or HTML/SVG drawn by Neon, Claude reviews the description).
Why: a screenshot costs Claude ~1.5k tokens of the best quota; a report is a few hundred, paid from the Gemini plan.
Also covers "cut image usage". Risks: descriptions lose detail (checklists; Claude can ask for the real image),
Neon may describe things that aren't there (paths let anyone check), an extra hop of latency, Gemini's vision lead
untested on our UI (compare once against Claude's own view). Build after the ACP driver; tools exposed to Claude via
MCP. Search (Neon + Codex results merged by URL) to be discussed later.

## Several subscriptions (2026-12-01 discussion; nothing built)
Owner has Claude Max, Claude Pro, Gemini AI Pro (student) and ChatGPT Plus (not all will last) and wants their value
used. Overflow order: Claude Max (main) -> Codex Luna / Gemini Neon (other providers, clean) -> Claude Pro only when
the owner picks it per workspace or chat. No automatic switch between two accounts of the same provider when one is
full (account rotation: likely against Anthropic's terms; not yet checked). Mechanism if
used: `CLAUDE_CONFIG_DIR=<dir>` per account (separate login, the official binary handles it, no tokens touched).
Clerse shows each account's 5 h / weekly usage side by side; at most a prompt "Max is full, Pro has 70%" for the
owner to decide.

## Hermes, Clermy and personal agents (2026-12-01 discussion, owner direction; nothing built)
- Hermes Agent (Nous Research): rebuild its core traits in Clerse as **Clermy** (Clerse + Hermes): an always-on
  addon with memory, skills, cron, a chat gateway (Telegram/email) and an inbox. Hermes itself can still join later
  as one more agent driver. Its learning loop inspired "Self-improvement loop, eval-gated".
- Personal agents (all launched fall 2026, no public APIs found): Claude Duet (Anthropic, proactive, connectors,
  invited US Pro/Max, shares Claude limits), Meta Muse (Muse Spark, cloud VM, shops/emails/books), Instinct (startup,
  SMS/email, $35/mo, perpetual data-license terms -> skip). They can only meet Clerse through shared channels
  (email, calendar, messages); maybe a custom MCP connector for Duet (unverified). Plan: one-way, Clerse posts
  results to the owner's channels, the agents read them. Never automate their apps.

## Architecture: core + drivers + addons (2026-12-01 discussion, owner direction; nothing built)
Goal: a small, readable core that changes little after v1; new features arrive as addons. Performance is not the
main issue (DB and socket are microseconds; turns are seconds of model time); the goals are functionality, few bugs,
a responsive UI, concise features, a smaller codebase (abstractions over from-scratch code, but few dependencies).

**Core areas**
| Area | Parts |
|---|---|
| DATA | Store: DAG (adjacency list in SQLite) + config (settings, layouts, keymaps as versioned files) |
| CONTROL | Permissions: tool approvals, addon capabilities, audit log |
| EXECUTION | Actions (named commands, chains, key/event bindings) · Workflows (steps, gates, retries, `delegate_task`) · Scheduler (queue, quota windows, caps, timed jobs) |
| COMMUNICATION | Socket API (versioned, only way in) · Events (one feed + message bus) · UI data |
| UI | GPUI client: theme tokens, layout slots, palette, which-key |
| DRIVERS | claude -p (native) · ACP: Codex Luna, AGY Neon, pi, DeepSeek dsh, Hermes |
Build order: actions + events -> workflows + ACP driver -> addons.

**Crates (future)**: clerse-protocol (contract) · clerse-daemon (DATA, CONTROL, EXECUTION, COMMUNICATION as
modules) · clerse-drivers (new; per-provider deps) · clerse-ui + clerse-theme · clerse-tape (dev tool). Split a crate
only for a process boundary, heavy deps, or a contract addons build against.

**Core notes (hygiene, not speed)**
- Store: stop saving `assistant_delta` rows (node row + in-memory `live_text` already hold the text; a debug switch
  if replay timing is wanted); index `nodes(parent_id)`; `prepare_cached`; one recursive query for `ancestors()`;
  `cache_size` cap. No graph DB (tree-shaped, small, simple queries; embedded graph DBs are immature). If links grow:
  an `edges(src, dst, kind)` table, then a derived graph index only if multi-hop queries get slow. No SQLite fork.
- Socket: batch deltas per frame (~16 ms), serialize once, diffs not whole nodes, per-chat subscriptions, version
  handshake. Keep NDJSON (socat, tapes); no binary format.
- Events: durable (saved) vs live-only (deltas, progress); cursor resume (`since <id>`); filters; slow consumers lag,
  never block; retention; messages are durable events + nodes. No external broker.
- UI data: addons send data in a small fixed component set (text, list, card, table, form, progress, chart, button,
  image path) into declared slots; theme tokens only; buttons name actions; diffs by id; virtualized lists; one
  update per frame per addon; a stuck addon goes stale, never freezes the UI.
- Memory: the claude processes dominate (150-400 MB each + MCP children); see "Speed and memory". Set budgets for
  Clerse itself (e.g. daemon < 30 MB, UI < 200 MB) with a test that fails past them.

**Extensions**
- Three kinds: agents Clerse drives (drivers, ACP first: each brings its own plugin ecosystem), embedded tools
  (neovim via `nvim --embed`, terminal, run panel), Clerse addons (out-of-process socket clients, manifest with
  capabilities, off until enabled, first-party addons in the repo, no distros).
- Tiers, lowest that works: 0 config · 1 skills/prompts/CLAUDE.md · 2 MCP · 3 read-only socket clients · 4 full
  addons (write/spawn). No in-process scripting (Lua/WASM) unless out-of-process proves too slow.
- Plugin systems compared (best to copy first): Claude Code (subprocess hooks + MCP, any language) > Hermes
  (broad registry, off until enabled, optional host process) > pi (best event list, in-process TS) > DeepSeek dsh
  (everything is a plugin, unstable) > OpenCode > omp > Goose (MCP only). Lessons: Neovim distro churn, VS Code's
  shared extension host, Zed/Figma sandboxes with small APIs, Helix's zero-config defaults.
- Most POST-V0 features are workflows (checks after done, parallel attempts/council, recipes with gates,
  improvement loop) or watchers (loop/stall flag, approval suggestions, progress predictor), plus MCP tools (vision
  proxy, search). Core-only: store, permission bridge, drivers, scheduler, queue, emulated resume, message bus, UI
  slots.

**UI customization without Neovim's gatekeeping**
Zero-config defaults; settings UI with live preview mirrored 1:1 by a TOML file (no setting without UI); palette
shows every action + key, which-key after a pause; reset/undo everywhere; presets (Simple / Power) instead of
distros. Levels: theme -> keymap -> layout slots -> addon panels (UI data) -> source. Neovim-level power comes from
**composition** (layout tree of built-in components, chained actions bound to keys/events), stored as data.
**Meta Clerse** writes customizations from plain language: preview, accept, commit (revertable); source-level
patches kept as small branches it rebases and tests on each update. Same safety rules as "Self-improving Clerse".

**Size (2026-12-01, quick grep count, no blanks/comments)**: ~40k lines Rust product code (ui 23.6k, theme 9.8k,
daemon 5.1k, protocol 0.8k, tape 0.8k), ~20k Rust tests. Guess after cleanup, same features: ~28k (ui ~15k,
theme ~7k, daemon core ~3.2k, drivers ~1.4k, protocol ~0.8k, tape ~0.6k), -30%; the UI is ~8-9k of the cut.
A real audit (ponytail-audit + review) comes first; well post-v0.

**Performance guesses (unmeasured; app layer, idle, one chat)**: Clerse target ~150 MB / ~0.3 s start vs VS Code
~600 MB / 2 s, T3 Code ~400 MB / 1.5 s, Zed ~200 MB / 0.4 s, OpenCode ~170 MB / 0.7 s, pi ~110 MB / 0.5 s. Gaps
shrink once the agent process is counted. Measure all six once before quoting any of this.

## Keyboard review (2026-12-02, owner)
Keybindings are not reviewed for v0.1.0; the tour is mouse-only. Post-v0 work: review the key remap and help
sheet, and add mouse paths for what is key-only today (Hub trash `dd` / undo, Hub inbox answers + undo within the
hold, canvas undo / redo buttons beyond the palette, next / previous chat).

## Distribution: Linux, Mac, Windows (2026-12-05 discussion, owner; nothing built, nothing tested on Mac/Windows)
Goal: Clerse runs everywhere. Order: Linux first, then Mac, then Windows.
- **Linux distros need no refactoring.** Same two binaries (`clerse`, `clerse-daemon`) plus a `.desktop` file and icon;
  only the package recipe differs. apt: `cargo-deb` `.deb` hosted on GitHub Releases (skip the official Debian
  archive). Arch/paru: AUR `PKGBUILD` (`clerse-git` or `clerse-bin`, ~20 lines). Fedora: `cargo-generate-rpm` or COPR.
  Anything else: AppImage or Flatpak. Cheapest order: AUR (testable now), `.deb` + AppImage from CI, Flatpak on demand.
- **Per-package checks, not code changes**: list system libs as dependencies (Vulkan, Wayland/X11, fonts; names differ
  per distro). The UI already starts the daemon, so no systemd unit needed. `claude` CLI is the user's own install:
  document it as a requirement, not a dependency.
- **Mac**: probably small code change (keymap Cmd vs Ctrl, paths). Homebrew cask + signed, notarized `.dmg`
  (needs a paid Apple developer account). GPUI is most mature there.
- **Windows**: real work is IPC. The daemon uses a Unix socket; add a named-pipe or localhost-TCP transport behind the
  same protocol, contained in `clerse-protocol` and the daemon (the UI only talks the protocol). Also check how
  `claude` is installed and how its Bash tool works there. MSI or winget/scoop; unsigned builds hit SmartScreen.
- **Portability checks (all OSes)**: leftover `/` separators, the `$XDG_RUNTIME_DIR` assumption, pinned GPUI version
  (Linux/Windows backends are newer: expect rendering, font and IME bugs), key defaults.

## CI/CD (2026-12-05 discussion, owner; nothing built, repo workflows not checked)
- **CI (every push/PR, GitHub Actions)**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace` (uses `clerse-fake-claude` + fixtures, no quota, never real `claude`). Cache with
  `Swatinem/rust-cache`. Linux only at first; add Mac and Windows to the matrix after the portability work. GPUI may
  need system libs on the runner; the first run shows which.
- **CD (tag `vX.Y.Z`)**: `cargo-dist` or a small matrix job builds release binaries, packages tarball + `.deb` +
  AppImage + checksums, creates a GitHub Release. AUR `PKGBUILD` points at the release tarball (bump step updates
  version + checksum). No secrets needed beyond `GITHUB_TOKEN` until Mac/Windows signing.
- **Later**: nightly from `main`, Dependabot or `cargo-audit`, a job that publishes the preview artifact.
- **PRs**: solo, keep committing on `main` (small commits, one concern each). Use PRs only for risky or large changes
  (Rust port of the Hub, Windows IPC). Switch to PR-only with branch protection when the first outside contributor shows up.

## Agent integration development: preview to Rust port workflow (2026-12-05 discussion, owner; nothing built)
A light pipeline, inspired by CI/CD, so decisions are not lost between the preview and the Rust app:
1. **Plan** (side chat): decisions held until the owner says "queue".
2. **Queue**: Inbox entry in `docs/status/live-progress.md`; source of truth for decisions.
3. **Build** (main chat): change the preview, publish; freeze a settled screen (snapshot like `before.html`).
4. **Port spec**: per frozen screen, one short checklist in `docs/plans/` (behavior/key, preview file it comes from,
   Rust file to change). The preview is the spec, so nothing is re-decided during the port.
5. **Port**: one screen at a time, small commits on `main`.
6. **Verify (the gate)**: `cargo test` + clippy + fmt green, plus a Rust screenshot next to the preview; the owner
   checks taste and disputes only.
7. **Done**: tick the screen in the checklist, add a run record to `PROGRESS.md`.
- First port: the Hub (fully decided). Hold the checklist template until the canvas is decided so it covers both.
- Skipped on purpose: automated screenshot diffing preview vs Rust (heavy; manual side-by-side for now).
