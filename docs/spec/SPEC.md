# Clerse spec

Wire contract: `PROTOCOL.md`. Messages between chats: `MESSAGES.md`. Five chats on a canvas: `CANVAS.md`. Repos of a chat: `REPOS.md`. Terminals: `TERMINAL.md`. Why a rule changed: `DECISIONS.md` (ADRs). Changing a §4 decision needs an ADR entry there.

## 1. What Clerse is and is not

A canvas control plane for coding agents, Claude Code first, Codex beside it and Antigravity with the basics: a local Rust daemon owns a branchable conversation DAG in SQLite and drives the official `claude`, `codex` and `agy` CLIs under the user's own login; a GPUI client draws it. It has terminals of the user's own on its canvas (designed, `TERMINAL.md`), but does not replace a terminal program. Not: a new agent harness, a web chat product, or a holder of anyone's credentials (§4.6, §10).

## 2. Principles

- Own the data: the DAG lives in our SQLite; Claude's JSONL transcripts are a disposable resume cache.
- Drive the CLI, do not reimplement it.
- Boring IPC: a Unix socket, newline-delimited JSON; no gRPC, protobuf or broker.
- The UI is a replaceable client: the daemon has no UI dependency; the UI reaches it only through the socket.
- Everything should be doable from the keyboard in the end; that work is deferred, so for now features only need to work with the mouse, and key gaps are not bugs (owner, 2026-12-20).
- Deferred is not forgotten: each idea in §9 keeps a seam.

## 4. Key decisions

**4.1 Drive `claude -p`, not the Agent SDK.** The SDKs wrap the same CLI; `--input-format stream-json --output-format stream-json` is the whole wire protocol. Consumer OAuth is restricted for SDK use in third-party products. We own the session graph; the CLI executes the turns it is sent. The one it starts by itself is interrupted, except when it brings the report of an agent of its own, or while one works in the background (ADR 0009). A finished turn's process may stay parked for the next turn from its node (ADR 0009); a new process goes on in the chat's own session, and what leaves the chat's line gets a copy (`--fork-session`, ADR 0045). AskUserQuestion needs no hook: it is an ordinary permission request (ADR 0001).

**4.2 Own the message DAG in SQLite.** It is the source of truth. A chat and its Claude session are one conversation, so the terminal can go on with it (ADR 0045); what is said there is read into the DAG before the next message goes out, and only one of the two may write at a time. A fork is one new row with `parent_id`; the CLI's own fork copies the whole transcript. Sent nodes are never rewritten (ADR 0005; a retry stands beside the old turn and takes its place, ADR 0024); display edits, hide, dock and layout are stored beside them (ADR 0017-0020). Cost: prompt assembly and context trimming are ours; today that happens when a session cannot be resumed, or when a chat goes on with another account: the chain is replayed as text, at most 300,000 bytes of it, and the chat says how many older messages were left out (ADR 0025).

**4.3 Clerse makes no worktrees.** Branching copies history, not files: branches and chats of a workspace share its directory. The edit row warns "also edited in <branch>". Agents may make copies themselves; Clerse shows them, offers their diff and a merge, and deletes merged ones (ADR 0044, designed). Per-node worktrees stay optional and need an ADR (§9).

**4.4 The permission bridge is mandatory.** Headless `-p` auto-denies a tool needing approval unless `--permission-prompt-tool stdio` is used; without the bridge Clerse is a demo. Exceptions, each by ADR: a btw gets no approvals (ADR 0007); a window the user puts in Auto or Bypass reaches the CLI as such (ADR 0023; Auto is the default); "always allow" rules persist until removed (ADR 0012).

**4.5 GPUI from day one.** gpui 0.3.0 with our patches (`crates/vendor/gpui-0.3/CLERSE.md`; ADR 0048, before it 0.2.2) and our own canvas layer, no canvas library (ADR 0002); custom canvas maths stays in the pure `layout` and `route` modules and the zoom element.

**4.6 CLI-only, single-user, local-only.** No auth, cloud sync or server; each user runs their own daemon, CLI and login. If released, keep this; never a credential middleman. The daemon has two doors, each with a key: one for the window, one with a few actions for agents (ADR 0040). They are no sandbox against a hostile program of the same user.

**4.7 No Code Mode, no memory pager** (§9). **Chats can work together, within limits** (`MESSAGES.md`, ADR 0041, 0042; designed): any chat can write to any other through one inbox per chat; it approves nothing, and after 10 messages without the user it pauses and asks him. Built today: a chat can start agents on any account, at most 3 at once in one chat and 10 in all (ADR 0042); each gets one task and gives one answer (ADR 0031). Agents start no agents. The `--tools` allowlist leaves out the CLI's own agent-bus, scheduling and worktree tools (ADR 0010).

## 5. Architecture

**Processes.** `clerse` (GPUI) talks over one Unix socket (NDJSON; requests, responses and events share it) to `clerse-daemon`, which spawns one `claude -p` child per live Claude turn; the Codex chats of one account share one `codex app-server` process (ADR 0029), the Antigravity chats of one account one `agy acp` process (ADR 0035). The UI starts the daemon beside itself when no socket answers; the daemon outlives the window. One small process beside the daemon ends the CLIs if it dies without doing so (`clerse-daemon guard`, ADR 0009). Designed, not built: `clerse-shells`, one small process for each data folder, holds the shells of the user's terminals. It hangs on neither the app nor the daemon, so they outlive both; only the daemon talks to it (`TERMINAL.md`, ADR 0050). Paths: `clerse_protocol::{socket_path, data_dir}`. Ids are SQLite integers, times unix-ms UTC.

**Daemon areas** (`crates/clerse-daemon/src`): `data` (SQLite, WAL; one fresh schema for v0.2.0 and versioned migrations from there, with a backup first, ADR 0027); `control` (permission bridge); `execution` (starts turns, runs them, pool of parked sessions); `communication` (socket server, and a second socket for the tools a chat's CLI gets from us); `drivers` (the `Session` trait in `mod.rs`; `claude`: command builder, stream-json parser; `codex`: `codex app-server`; `acp`: Antigravity, `agy acp`; `rpc`: the JSON-RPC part the last two share); `features` (one module per user-visible feature: btw, chat, plan, views, ...).

**Crates.** `clerse-protocol` (serde types and paths; its only I/O is the socket's key file); `clerse-daemon` (plus the stand-in CLIs `clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp`); `clerse-ui` (bin `clerse`, theme in `clerse-ui/theme`); `dev/clerse-tape`; `crates/vendor/gpui-0.3`.

**Data flow.** A send makes the daemon store the user node, spawn or reuse a process and write the prompt to its stdin. The parser turns stream-json lines into typed events; the daemon updates the node (text is kept in memory and saved every 5 s while it comes, at block end, tool call and turn end), logs events except text deltas (ADR 0021) and broadcasts them. A request for approval (`can_use_tool` from Claude, an approval request from Codex or Antigravity) becomes a pending permission; the answer goes back to that process. The UI applies events; after a restart or a dropped queue it re-lists with `node.list`. A node left streaming by a crash becomes `error` at start.

**Turns.** One turn per window (a chat, or a branch of it), at most `global/max_concurrent_turns` (default 10) in all, branches counted; over either, `busy`, never queued (ADR 0008). Agents a chat starts have their own caps, `global/max_agents_per_chat` (default 3) and `global/max_agents` for all chats (default 10; ADR 0031, 0042). Idle processes are parked while they use at most `global/live_memory_mb` together (default 4096, longest unused killed first), each for `global/live_idle_secs` (default 3600; ADR 0009). One that runs a command or an agent in the background is not idle. The app has no control for the two limits.

## 7. How the app works today

A workspace is a daemon project (a folder; the Hub calls it a canvas). Designed, not built: messages, schedules, at most 5 chats on a canvas, of any folder (`MESSAGES.md`). A chat is a root chain; a window is a chat or a branch.

**Canvas and sections.** Each workspace has its own canvas; the daemon stores camera and layout (`canvas.get/set`, geometry validated only, ADR 0018). Each chat is a section: the chat window top left, with tiles of its open branches and any number of Views windows beside or under it (ADR 0028). Sections never overlap; drag the title to move, edges to resize, gutters to change sizes. Zoom 0.2-2 (ctrl-wheel); pan by wheel or middle, space or shift drag. Bottom bar: zoom and Focus (only this chat); minimap. Full screen shows one chat and nothing else, at 80% zoom; it is not stored. Rail: logo and Clerse (Hub), Add (Chat, View), `?`, Waiting, Settings. Crumb: workspace (Hub) / chat title (chat switcher) / branch. `clerse` opens the canvas of the folder it is started in (or of `clerse <folder>`), new or known; from the home folder or `/`, as the app menu starts it, the Hub (ADR 0034).

**Chats.** A new chat goes below the previous chat's tree. Title: first message, then a short auto title; a rename wins. The description is written by the user, or by the chat's agent on request (`chat.describe`, ADR 0014); only a new branch gets one by itself, from its first message. Closing a chat (only with 2+) takes it off the canvas, no confirm; it keeps running and reopens with `u` or from the Hub. `/clear` starts a fresh session in the window and detaches its branches as chats (ADR 0015). Your message has retry, edit, copy, branch. A retry or an edit replaces the turn and all after it; undo brings the old one back, but not files on disk (ADR 0024). Replies can be hidden or edited for display only (ADR 0019).

**Branches.** Branching from a message (`b`) makes a draft under it, tiled in the chat's section. A branch is a full chat window; folding docks it onto its message's `n/N` switcher, which counts branches only, not retries (ADR 0020, 0024). Branch and btw deletes are soft and undoable. A new branch keeps its chat's permission mode, unless it runs on another CLI: then it starts in Auto.

**Changed by commands.** In a git repository a reply that ran a command or an agent also has a row with the files written during it that no row of an edit that was made names, "Maybe changed by commands" when another turn ran beside it; they count for "also edited in".

**Accounts and models.** Each message goes to one account (a login of Claude, Codex or Antigravity), model and effort, picked with `ctrl-m` or under the text box (ADR 0006, 0025). The first Claude account is there from the start; more are added in Settings > Usage by the settings folder of a login made in a terminal. Codex and Antigravity appear when the daemon finds a `codex` or an `agy` at its start (ADR 0029, 0035). Each CLI names its own models: Claude is asked when a picker opens or the limits are asked for, at most once a day per build, Codex and Antigravity when a picker or a chat opens, once per start of the daemon, which keeps the last lists; older models it still takes are not in the picker, but a chat on one shows its name (ADR 0025). A session belongs to its account: after a change of account the chat so far goes along as text, shortened to a fixed size. Whenever a new session is told the chat that way, also on the same account, a quiet line says how many older messages were left out. When a login is missing, the reply fails and names the command that signs it in; Clerse never runs it.

**Antigravity** has the basics only: text, thinking, tools, cards, questions, Stop, and the agent tools (ADR 0031, 0040). What it lacks (side questions, descriptions, images, Bypass) is dim or refused with the reason (ADR 0035).

**A folder's own settings.** If a workspace's folder brings Claude hooks, MCP servers, allow rules, variables or skills with rights of their own, the first message waits for the user's answer: use them or leave them out. The card shows them whole, the values of variables too (of headers only the names). Links are followed; one that cannot be followed for sure is on the card as such. It is asked again when one of the files changes; Settings > Permissions lists the answers (ADR 0032). Antigravity has a question and an answer of its own, about the files it reads by itself: "Start anyway" or "Not now", since Clerse cannot leave them out (ADR 0035). Codex is not asked about.

**Views.** A View is one card with one item: diff, file, output, note, image, progress, list or figure (ADR 0017). Clicking a tool row opens its View (a command's row first opens to its steps in place; "output" there opens the View; a step that can do harm has a mark, on the closed row too, which decides nothing: no mark does not mean safe; the pointer on a part of the command says what it does, when Clerse knows it, and a click on one offers a btw with the question filled in, not sent; a permission card's command does the same, and neither the words nor the offer cover an answer button); nothing opens by itself. Cards tile in the chat's Views windows or stand loose; closed ones stay in the Views list. Windows that share a place are tabs; a minimised one is a round symbol at its section's top right. One thing has the colour: the selected chat or branch, whose bar, send button and section have the colours of its agent (its cards then have a brick header) or the Views window of the card pressed last. The greys of a chat's window belong to its agent, selected or not. The daemon stores them (ADR 0011). A View linked to a chat goes along with its next message when it is new or changed; when the chat is told again as text and a linked View does not fit or cannot be read, the reply names it and it goes with the next message. No button sets the link: a card dropped into another chat's section is linked to that chat, a loose card is unlinked (ADR 0030).

**Figures.** A `ui` block of a reply, of the answer to a side question, or of a note is drawn in its place by `clerse-genui`, from a fixed set of kinds, and forms while it streams. One that cannot be drawn shows as code; copy gives its text. A `Walkthrough` shows one of its frames at a time, turned with two buttons; which one is not stored. Dragged out of the reply it is a View with a text of its own, and stands in the reply again when that is closed (ADR 0011). Chats and side questions are told of figures in one text (`features/figures.md`); Settings switches that and the drawing off.

**Side questions (btw).** From `+` or the left radial: a panel left of the chat. The question runs in a separate short session on the account of the newest message, with no approvals (ADR 0007), at most 2 at once; nothing enters the chat. It forks that account's last finished session; if there is none, it gets the chat as text. Not with Antigravity. History per chat: pin as note, turn into branch (resumes the btw's session), delete with undo. One can be about a `figure` View: its text then goes with the question, and an answer with a figure that can be drawn changes the card, as one step to undo (ADR 0011).

**Plan, agents, background commands.** The Plan card is built from Claude's `TaskCreate`/`TaskUpdate` or from Codex's list of steps (agents' tasks skipped; one plan per branch, ADR 0010) and pins to a progress View. A chip in the head of a chat or branch lists the agents its replies started; a row opens the agent as a tab of one agents window, a tile beside its chat or branch. It is read only: its text box is off. The CLI's own agents and those a chat starts with `spawn_agent` (ADR 0031) look the same; the latter always run in Auto and go on after the reply that started them, until they are done, Stop in the chat, or its end (deleted, cleared, wiped; ADR 0042). A button on the left radial lists the commands a chat left running, in a window of the same kind: their output, Stop, and "Tell Claude" for one that ended. Closing that window ends nothing; Settings > Daemon lists every running one (ADR 0026).

**Permissions.** A request is a card in its chat window: `y` allow once, `a` always allow (Claude: this tool in this workspace; Codex: what the card says, ADR 0029; Antigravity: not offered, ADR 0035), `n` deny, `d` defer (= deny), `r` deny with a reason (not on a question), `1-9` answer a question, its last row with a text of one's own. A question that takes several answers has tick boxes: `1-9` or Space ticks, Enter or "done" sends. When several wait, a click answers the card it is on, and the keys answer the one card drawn with lit keys, in the selected chat. If that chat does not wait, the first press answers nothing and goes to the oldest card. Esc never answers a card: `n` says no. If the card goes away while one types, the text goes on in the chat's box. Timeout 60 s by default (Settings: 10-120), then deny and continue, or deny and stop (ADR 0012). A question waits until it is answered; with "Don't wait" in Settings the agent is told after the timeout that the user is away, and decides itself (ADR 0037). "Always" is a stored rule for one CLI, never for questions, and an `ask` rule in Claude's settings, a hook or its safety check still asks (ADR 0012); some requests can only be allowed once, or only denied. Each window has a mode, Auto (default) or Bypass: a click on the pill switches, only the user sets it (ADR 0023). Bypass holds for the CLI it was picked for: a message to another CLI puts the window back in Auto. The pill's tip says what Auto means with each CLI; a login of Antigravity without its Auto shows "ask". After a switch to Auto the chat names the commands that still run with the rights of Bypass. Waiting lists pending requests of every workspace, each with since when it waits, and the agents that wait for the answer about a folder's settings.

**Links.** A click on a link in an answer or a btw shows its whole address, with hidden characters spelled out; only Open gives it to the system. A path offers only Copy.

**Composer.** Enter sends (while a file for this box is still being read, it leaves the message in the box and the status line says so), Shift+Enter newline; Enter while busy, or while the last send is not yet answered, queues (queued messages go as one, a queued `/` command as a turn of its own); what is typed or queued and not sent is there again after the app ends, and a start sends nothing (ADR 0036); stop button or `ctrl-c` stops. Up/Down walk sent messages. `ctrl-shift-m`, or the small button over selected words, turns text into a formula and a formula back into text; a second press takes it back. `/` lists `/clear`, `/compact` (not with Antigravity), the chat's commands and skills, then Clerse's own (`/model`, `/effort`, `/context`, `/usage`, `/resume`, which lists the folder's Claude Code sessions and opens the picked one as a chat (`session.list`, `session.open`), and with Claude `/terminal`, which copies the line of `session.line`); terminal-only ones say so; other text is sent as typed. `@` lists files; `+` uploads, adds an image, new note, btw; paste and drop attach. `ctrl-m` model picker; `ctrl-g` context meter.

**Daemon stopped.** When the daemon stopped or could not start, the canvas and the Hub say why and offer "Try again"; an older daemon that still writes replies offers "Restart now" (ADR 0027).

**Hub.** `tab`, the logo or Clerse opens it; Esc never leaves it. Sidebar: New, Recent, Archive, collections (Inbox first, undeletable), Waiting, Canvas, daemon card. The list shows canvases newest first with a waiting/running pill; `/` filters names. Keys: `j k`, `↵`, `space` mark, `v` range, `x` cut, `p` paste into a collection, `d d` archive (running or waiting refuse), `[` sidebar, `ctrl-h`/`ctrl-l` sidebar/list; rows drag onto a collection. New asks for a name in the sidebar and `project.create`s a blank project, which opens at once; without a name it is "Project 1". `ctrl-o` picks a folder (yazi in `$TERMINAL`, else the system dialog; never our own) and `project.add`s it, one canvas per folder. Opening an archived canvas does not restore it; sending in it does. No palette, Trash or star.

**Settings.** Daemon (status, paths, running background commands), Permissions (timeout and its action, whether questions wait, always-allowed list, answers about folders' own settings), Usage (accounts and their limits, asked for while the page is open, ADR 0033), Cost (30 days, by canvas, chat and model), Replies (figures on or off), Rules (per project, where new rules and skills go, and why a repo got no link).

**Keys.** Canvas: `j k` messages; `h l`, arrows, shift+`hjkl` pan; `+` or `=`, `-`, `0` zoom; `g g`/`G` first/last; `↵`/`i` composer; `b` branch; `e` rename, `E` description; `a` Views list; `o` the message's Views; `shift-p` pin the next file a reply used as a View, or close them when all are; `ctrl-u` the `+` menu; `B` side question, `ctrl-b` its history; `X` hide or show a window's branches and Views; `m` map, `z` focus, `p` fold the window; `[ ]` chats; `ctrl-n` type a workspace path, `ctrl-o` pick a folder; `ctrl-c` stop; `tab` Hub; `?` sheet (lists only some). No letter fires while a text field has focus. Radials, drags and the rail have no key.

**Undo.** `u`/`ctrl-r`, 60 steps, per surface, never on Claude's work. Canvas: close chat, View or branch, delete btw, moves, resizes. Hub: canvas and collection moves, archive, deleted collections, removed allow rules. Text fields keep their own `ctrl-z`.

## 9. Not built (Phase 2 and later)

Do not build until asked; keep the seam.
- Worktree per branch: the driver takes a cwd per spawn; needs an ADR (§4.3) and a bridge guard for edits outside the folder.
- Memory backends: the prompt-assembly step in `execution/history.rs`.
- Code Mode: the `--tools` constant in `drivers/claude/command.rs`.
- Antigravity (Gemini) runs chats, basics only (`drivers/acp`, ADR 0035); its own subagents, side questions, images, shells, plan list and command list are not built, nor a typed answer in one of its forms. Another CLI: the steps are in DRIVERS.md §8.
- Remote control, messages into a running reply, a question answered by a copy of a chat: not planned with `MESSAGES.md`.
- Plugin host: new protocol methods only; nothing reserved.
- Other clients (Quickshell/C++, web) and a Windows transport: the socket protocol is the only contract.
- Thinking in the chat: the daemon sends and keeps it, the app does not draw it.
- Read mode (cut, in git history), messaging a subagent, a branch line following a scrolled-away message, the Hub's Files and Columns views, fallback tool row, long-output tail, plan approval card, plan auto-update.

## 10. Rules for Claude accounts

Allowed:
- A personal, local wrapper around your own `claude` CLI, on your machine, under your own subscription login.
- Reading and writing your own `~/.claude` config.
- Registering your own HTTP hook to receive Claude events.
- Distributing Clerse as source where each user runs their own CLI under their own login.

A folder's own Claude settings (hooks, MCP servers, allow rules, variables) are used only after the user said so, once per folder and again when one of the files changes; agents too (ADR 0032). Antigravity does not start in a folder with files it reads by itself until the user said so (ADR 0035).

A CLI's process inherits no variable that carries or picks another login (ADR 0025); for Claude that includes `ANTHROPIC_CUSTOM_HEADERS`, not `ANTHROPIC_BASE_URL`.

Not allowed:
- Third-party subscription routing: routing several users' Pro/Max credentials through your servers.
- Client identity spoofing: impersonating the Claude Code binary to bill SDK calls to a subscription (a deliberate bypass, breakable at any time). Clerse sends `CLAUDE_CODE_ENTRYPOINT=clerse`, never `cli`.
- Modifying the Claude Code binary or removing its authentication methods.
- "Sign in with Claude" routing users' accounts through your backend.

## 11. Known limits

- Chats and branches of a workspace edit one directory and can collide (§4.3); "always allow" holds for the workspace, so it also covers its other chats.
- Background commands keep their CLI process, and end with it when it fails or the daemon stops; the task list is per chat, not per branch.
- A crash loses at most the last 5 s of streaming text, a power cut also what came since the last send or end of a reply or side question (ADR 0021); a change of a saved prompt also asks for the sync of the log (ADR 0039); soft-deleted branches and btws are never purged.
- Cost in dollars is Claude only (Codex and Antigravity tell tokens at most).
- Unix socket: Linux and macOS only. After an update the app stops an older daemon once it is idle, or when the user says so (ADR 0027).
