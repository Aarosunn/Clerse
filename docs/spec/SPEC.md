# Clerse spec

Wire contract: `PROTOCOL.md`. Why a rule changed: `DECISIONS.md` (ADRs). Changing a §4 decision needs an ADR entry there.

## 1. What Clerse is and is not

A canvas control plane for coding agents, Claude Code first and Codex beside it: a local Rust daemon owns a branchable conversation DAG in SQLite and drives the official `claude` and `codex` CLIs under the user's own login; a GPUI client draws it. Not: a new agent harness, a terminal, a web chat product, a worktree isolation tool (§4.3), or a holder of anyone's credentials (§4.6, §10).

## 2. Principles

- Own the data: the DAG lives in our SQLite; Claude's JSONL transcripts are a disposable resume cache.
- Drive the CLI, do not reimplement it.
- Boring IPC: a Unix socket, newline-delimited JSON; no gRPC, protobuf or broker.
- The UI is a replaceable client: the daemon has no UI dependency; the UI reaches it only through the socket.
- Everything should be doable from the keyboard in the end; that work is deferred, so for now features only need to work with the mouse, and key gaps are not bugs (owner, 2026-12-20).
- Deferred is not forgotten: each idea in §9 keeps a seam.

## 4. Key decisions

**4.1 Drive `claude -p`, not the Agent SDK.** The SDKs wrap the same CLI; `--input-format stream-json --output-format stream-json` is the whole wire protocol. Consumer OAuth is restricted for SDK use in third-party products. We own the session graph; the CLI executes the turns it is sent. A finished turn's process may stay parked for the next turn from its node (ADR 0009); every spawn forks (`--fork-session`). AskUserQuestion needs no hook: it is an ordinary permission request (ADR 0001).

**4.2 Own the message DAG in SQLite.** A fork is one new row with `parent_id`; the CLI's own fork copies the whole transcript. Sent nodes are never rewritten (ADR 0005; a retry stands beside the old turn and takes its place, ADR 0024); display edits, hide, dock and layout are stored beside them (ADR 0017-0020). Cost: prompt assembly and context trimming are ours; today that only happens when a session cannot be resumed and the chain is replayed as text, untrimmed.

**4.3 No worktrees.** Branching copies history, not files: branches and chats of a workspace share its directory. The edit row warns "also edited in <branch>". Per-node worktrees stay optional and need an ADR (§9).

**4.4 The permission bridge is mandatory.** Headless `-p` auto-denies a tool needing approval unless `--permission-prompt-tool stdio` is used; without the bridge Clerse is a demo. Exceptions, each by ADR: a btw gets no approvals (ADR 0007); a window the user puts in Auto or Bypass reaches the CLI as such (ADR 0023; Auto is the default); "always allow" rules persist until removed (ADR 0012).

**4.5 GPUI from day one.** gpui 0.2.2 with our small patches (`crates/vendor/gpui/CLERSE.md`) and our own canvas layer, no canvas library (ADR 0002); custom canvas maths stays in the pure `layout` and `route` modules and the zoom element.

**4.6 CLI-only, single-user, local-only.** No auth, cloud sync or server; each user runs their own daemon, CLI and login. If released, keep this; never a credential middleman. Any process of the same user can call the socket (ADR 0003).

**4.7 No Code Mode, memory pager or agent bus** (§9). One exception (ADR 0031): a chat can start up to 3 agents on any account; each gets one task and gives one answer, and they never talk to each other. The `--tools` allowlist leaves out agent-bus, scheduling and worktree tools (ADR 0010).

## 5. Architecture

**Processes.** `clerse` (GPUI) talks over one Unix socket (NDJSON; requests, responses and events share it) to `clerse-daemon`, which spawns one `claude -p` child per live Claude turn; the Codex chats of one account share one `codex app-server` process (ADR 0029). The UI starts the daemon beside itself when no socket answers; the daemon outlives the window. Paths: `clerse_protocol::{socket_path, data_dir}`. Ids are SQLite integers, times unix-ms UTC.

**Daemon areas** (`crates/clerse-daemon/src`): `data` (SQLite, WAL; one fresh schema for v0.2.0 and versioned migrations from there, with a backup first, ADR 0027); `control` (permission bridge); `execution` (starts turns, runs them, pool of parked sessions); `communication` (socket server, and a second socket for the tools a chat's CLI gets from us); `drivers` (the `Session` trait in `mod.rs`; `claude`: command builder, stream-json parser; `codex`: `codex app-server`; `acp`: Antigravity, built and tested against a fake agent but not connected; `rpc`: the JSON-RPC part the last two share); `features` (one module per user-visible feature: btw, chat, plan, views, ...).

**Crates.** `clerse-protocol` (serde types and paths, no I/O); `clerse-daemon` (plus the stand-in CLIs `clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp`); `clerse-ui` (bin `clerse`, theme in `clerse-ui/theme`); `dev/clerse-tape`; `crates/vendor/gpui`.

**Data flow.** A send makes the daemon store the user node, spawn or reuse a process and write the prompt to its stdin. The parser turns stream-json lines into typed events; the daemon updates the node (text is kept in memory and saved at block end, tool call and turn end), logs events except text deltas (ADR 0021) and broadcasts them. A `can_use_tool` request becomes a pending permission; the answer goes back to that process. The UI applies events; after a restart or a dropped queue it re-lists with `node.list`. A node left streaming by a crash becomes `error` at start.

**Turns.** One turn per window (a chat, or a branch of it), at most `global/max_concurrent_turns` (default 2) in all, branches counted; over either, `busy`, never queued (ADR 0008). Agents a chat starts have their own cap, `global/max_agents` (default 3, ADR 0031). Idle processes are parked while they use at most `global/live_memory_mb` together (default 4096, longest unused killed first), each for `global/live_idle_secs` (default 3600; ADR 0009).

## 7. How the app works today

A workspace is a daemon project (a folder; the Hub calls it a canvas). A chat is a root chain; a window is a chat or a branch.

**Canvas and sections.** Each workspace has its own canvas; the daemon stores camera and layout (`canvas.get/set`, geometry validated only, ADR 0018). Each chat is a section: the chat window top left, with tiles of its open branches and any number of Views windows beside or under it (ADR 0028). Sections never overlap; drag the title to move, edges to resize, gutters to change sizes. Zoom 0.2-2 (ctrl-wheel); pan by wheel or middle, space or shift drag. Bottom bar: Focus (dims other chats), zoom; minimap; full screen per chat. Rail: logo and Clerse (Hub), Add (Chat, View), `?`, Waiting, Settings. Crumb: workspace (Hub) / chat title (chat switcher) / branch. `clerse` opens the canvas of the folder it is started in (or of `clerse <folder>`), new or known; from the home folder or `/`, as the app menu starts it, the Hub (ADR 0034).

**Chats.** A new chat goes below the previous chat's tree. Title: first message, then a short auto title; a rename wins. The description is written by the user, or by Claude on request (`chat.describe`, ADR 0014); only a new branch gets one by itself, from its first message. Closing a chat (only with 2+) takes it off the canvas, no confirm; it keeps running and reopens with `u` or from the Hub. `/clear` starts a fresh session in the window and detaches its branches as chats (ADR 0015). Your message has retry, edit, copy, branch; retry and edit make sibling attempts shown as one message with an `n/N` switcher (ADR 0005, 0016). Replies can be hidden or edited for display only (ADR 0019).

**Branches.** Branching from a message (`b`) makes a draft under it, tiled in the chat's section. A branch is a full chat window; folding docks it onto its message's switcher (ADR 0020). A retry or an edit is no branch: it replaces the turn, and undo brings the old one back (ADR 0024). Branch and btw deletes are soft and undoable. A new branch keeps its chat's permission mode.

**Views.** A View is one card with one item: diff, file, output, note, image, progress or list (ADR 0017). Clicking a tool row opens its View; nothing opens by itself. Cards tile in the chat's Views windows or stand loose; closed ones stay in the Views list. Windows that share a place are tabs; a minimised one is a round symbol at its section's top right. One thing has the colour: the selected chat or branch (its cards then have a brick header) or the Views window of the card pressed last. The daemon stores them (ADR 0011). The chain button is inert, but the daemon still appends linked Views to a message when new or changed.

**Side questions (btw).** From `+` or the left radial: a panel left of the chat. The question runs in a separate short `claude` forking the chat's last finished session, with no approvals (ADR 0007), at most 2 at once; nothing enters the chat. History per chat: pin as note, turn into branch (resumes the btw's session), delete with undo.

**Plan and subagents.** The Plan card is built from `TaskCreate`/`TaskUpdate` (in the `--tools` allowlist; subagent tasks skipped; one plan per branch, ADR 0010) and pins to a progress View. A chip in the head of a chat or branch lists the agents its replies started; a row opens the agent as a tab of one agents window, a tile beside its chat or branch. It is read only: its text box is off (`SendMessage` is not in `--tools`; a finished agent cannot be resumed, the driver always forks).

**Permissions.** A request is a card in its chat window: `y` allow once, `a` always allow this tool in this workspace, `n` deny, `d` defer (= deny), `r` deny with a reason (Bash), `1-9` answer a question. Timeout 60 s by default (Settings: 10-120), then deny and continue, or deny and stop (ADR 0012). "Always" is a stored rule, never for questions. Each window has a mode, Auto (default) or Bypass: a click on the pill switches, only the user sets it, a new branch keeps its chat's (ADR 0023). Waiting lists pending requests of every workspace.

**Composer.** Enter sends, Shift+Enter newline; Enter while busy queues; stop button or `ctrl-c` stops. Up/Down walk sent messages. `/` lists `/clear`, the chat's commands and Clerse's own (`/model`, `/effort`, `/context`, `/usage`); terminal-only ones say so; other text goes to Claude as typed. `@` lists files; `+` uploads, adds an image, new note, btw; paste and drop attach. `ctrl-m` model and effort per turn (ADR 0006); `ctrl-g` context meter.

**Hub.** `tab`, the logo or Clerse opens it; Esc never leaves it. Sidebar: New, Recent, Archive, collections (Inbox first, undeletable), Waiting, Canvas, daemon card. The list shows canvases newest first with a waiting/running pill; `/` filters names. Keys: `j k`, `↵`, `space` mark, `v` range, `x` cut, `p` paste into a collection, `d d` archive (running or waiting refuse), `[` sidebar, `ctrl-h`/`ctrl-l` sidebar/list; rows drag onto a collection. New picks a folder (yazi in `$TERMINAL`, else the system dialog; never our own) and `project.add`s it, one canvas per folder. Opening an archived canvas does not restore it; sending in it does. No palette, Trash or star.

**Settings.** Daemon (status, paths), Permissions (timeout and its action, model, always-allowed list), Usage (each account's limits), Cost (30 days).

**Keys.** Canvas: `j k` messages; `h l`, arrows, shift+`hjkl` pan; `+` or `=`, `-`, `0` zoom; `g g`/`G` first/last; `↵`/`i` composer; `b` branch; `e` rename, `E` description; `a` Views list; `o` the message's Views; `shift-p` pin the files a reply used; `ctrl-u` the `+` menu; `B` side question, `ctrl-b` its history; `X` hide or show a window's branches and Views; `m` map, `z` focus, `p` fold the window; `[ ]` chats; `ctrl-n` type a workspace path, `ctrl-o` pick a folder; `ctrl-c` stop; `tab` Hub; `?` sheet (lists only some). No letter fires while a text field has focus. Radials, drags and the rail have no key.

**Undo.** `u`/`ctrl-r`, 60 steps, per surface, never on Claude's work. Canvas: close chat, View or branch, delete btw, moves, resizes. Hub: canvas and collection moves, archive, deleted collections, removed allow rules. Text fields keep their own `ctrl-z`.

## 9. Not built (Phase 2 and later)

Do not build until asked; keep the seam.
- Worktree per branch: the driver takes a cwd per spawn; needs an ADR (§4.3) and a bridge guard for edits outside the folder.
- Memory backends: the prompt-assembly step in `execution/history.rs`.
- Code Mode: the `--tools` constant in `drivers/claude/command.rs`.
- Antigravity (Gemini): its driver (`drivers/acp`) is built below the `Session` trait and not connected to the turns. Another CLI: the steps are in the doc of `drivers/mod.rs`.
- Agent-to-agent and chat-to-chat messages (a chat's own agents answer it once, ADR 0031): the `events` table takes any kind.
- Plugin host: new protocol methods only; nothing reserved.
- Other clients (Quickshell/C++, web) and a Windows transport: the socket protocol is the only contract.
- Terminal, Read mode (cut, in git history), messaging a subagent, a branch line following a scrolled-away message, the Hub's Files and Columns views, other providers' usage, fallback tool row, long-output tail, plan approval card, plan auto-update.

## 10. Rules for Claude accounts

Allowed:
- A personal, local wrapper around your own `claude` CLI, on your machine, under your own subscription login.
- Reading and writing your own `~/.claude` config.
- Registering your own HTTP hook to receive Claude events.
- Distributing Clerse as source where each user runs their own CLI under their own login.

A folder's own Claude settings (hooks, MCP servers, allow rules) are used only after the user said so, once per folder and again when one of the files changes; agents too (ADR 0032).

Not allowed:
- Third-party subscription routing: routing several users' Pro/Max credentials through your servers.
- Client identity spoofing: impersonating the Claude Code binary to bill SDK calls to a subscription (a deliberate bypass, breakable at any time). Clerse sends `CLAUDE_CODE_ENTRYPOINT=clerse`, never `cli`.
- Modifying the Claude Code binary or removing its authentication methods.
- "Sign in with Claude" routing users' accounts through your backend.

## 11. Known limits

- Chats and branches of a workspace edit one directory and can collide (§4.3); "always allow" is per workspace and tool, so it also covers its other chats.
- Background shells keep their process, and end with it when it fails or the daemon stops; the task list is per chat, not per branch.
- A crash loses streaming text since the last save; soft-deleted branches and btws are never purged.
- A multi-select question takes one answer; Cost in dollars is Claude only (Codex tells tokens).
- Unix socket: Linux and macOS only. After an update the app stops an older daemon once it is idle, or when the user says so (ADR 0027).
