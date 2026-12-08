# Clerse — v0 Spec

> Source of truth for v0 scope. Deviations are recorded in `docs/decisions/`.

## 1. What Clerse Is

Clerse is a keyboard-driven, canvas-native control plane for Claude Code — and eventually other agent harnesses — that replaces the linear chat scroll with a spatial, branchable conversation graph, while keeping the actual agent engine (Claude Code) untouched and running locally under the user's own login.

It is not:

- A new agent harness or model wrapper

- A terminal multiplexer (that was an earlier direction; dropped)

- A web chat product (that's T3 Chat's lane, not ours)

- A worktree isolation tool (deferred; possibly reintroduced per-node later)

It is:

- A UI + orchestration layer that drives the official claude CLI

- A local-first, single-binary Rust daemon + a replaceable UI client

- A foundation for later additions: infinite canvas, memory backends, Code Mode, multi-harness support

- Built by an AI-heavy workflow, with C++ ports of hot paths done slowly for learning, not for the released product

Core user promise

- "I open one window, see my whole project's conversation tree on a canvas, branch anywhere with one keystroke, approve tools without leaving the canvas, and never lose context to a linear scroll again."

## 2. Design Philosophy

These are the constraints that shaped every decision below. If a future choice conflicts with these, the philosophy wins.

- Keyboard-first, Neovim-adjacent. Modal interactions, single-key actions, no mouse required for the daily loop. Mouse is a bonus, never a requirement.

- Own the data. The message DAG lives in our SQLite. Claude's JSONL transcripts are treated as a disposable cache and resume mechanism, never as source of truth.

- Drive the CLI, don't reimplement it. The agent loop is Anthropic's. Our value is the interface and the branching primitive, not a copy of their engine.

- Boring, stable IPC. A Unix socket with newline-delimited JSON. No gRPC, no protobuf, no message broker.

- Replaceable UI. The UI is a client. The C++/Quickshell rebuild later is a client swap, never a core rewrite.

- Deferred ≠ forgotten. Worktree isolation, memory paging, Code Mode, A2A messaging, and plugin hosting are all planned — but each has a clear seam in v0 so it can be added without rearchitecting.

- Learn by porting. Specific hot paths (context pager, graph traversal, scheduler) get reimplemented in C++ in a personal fork for skill development. The released product stays Rust.

- Daily-driver fast. Every architecture decision is judged by "does this get a usable tool into my hands sooner?"

## 3. Inspiration Matrix

Each source contributes a pattern, not code. Fork patterns, not repos.
| Source | What we take | What we leave |
|---|---|---|
| T3 Code | BYOA via driving installed CLI + user's config; contracts-first provider abstraction; explicit "we don't resell tokens" stance | Electron/TypeScript stack; full app feature set |
| Orca | Worktree-per-task mental model (deferred to Phase 2); Design Mode concept — clicking UI elements as agent context | Worktree-first mandate for v0; heavy ADE scope |
| cmux | Multiplexer persistence mental model; socket + CLI programmable control surface; notification-ring UX; Ghostty core for terminal efficiency | GPL license; Swift/AppKit; macOS-only; full terminal multiplexer role |
| Herdr Desktop | Structured agent state (idle/working/blocked/done) as first-class data rather than screen scraping; single Rust binary; plugin boundary; socket API | TUI-first presentation; full preset catalog |
| Ghostex | Agent-to-agent Coordinators pattern (deferred); Live HTML Pages for rich replies; GPUI + Ghostty terminal efficiency | Full workspace feature scope; daemon complexity; premature coordinator machinery |
| Claude web UI | Inline HTML visualizations and artifacts; branch previews | Linear chat layout (that's exactly what we replace) |
| Neovim | Modal UX, single-key bindings, leader-key philosophy, status-line minimalism | Terminal-only constraint (we have a GPU canvas) |
| T3 Chat | Conversation branching as a first-class primitive | BYOK chat model (wrong product for us) |
| HarnessRouter / corral / TigerHarness | Multi-harness backend abstraction patterns (for Phase 2+ cross-harness support) | Running 31 harnesses today |
| LangDAG / llm-canvas / branchy-chat | DAG-as-source-of-truth pattern for conversation storage; canvas rendering of DAGs | Full implementations; our DAG schema is custom |
| Paneflow | GPUI + alacritty_terminal proof that GPU-native agent workspaces ship today; JSON-RPC control plane pattern | Terminal-emulator-first scope |
| gpui-shell | Evidence that AI can generate a Hyprland-integrated GPUI codebase | Full shell scope |
| Why we don't fork any of them |

- License clash — cmux is GPL and macOS/Swift. Contaminates permissive release.

- Runtime impedance — mixing Electron (T3/Orca) with Rust (Herdr) contradicts "lightweight."

- Debloat cost — stripping 4 codebases and reconciling abstractions is more work than a small clean core.

- Learning value — pattern-lifting forces us to understand why each pattern exists; forking hides that.

## 4. Key Decisions & Rationale

These are the load-bearing decisions. Revisit only with strong evidence.
### 4.1 Drive claude -p, not the Agent SDK

- SDKs are CLI wrappers anyway; --input-format stream-json --output-format stream-json is the full wire protocol.

- Consumer OAuth is explicitly restricted for SDK use in third-party products. The CLI is Claude Code itself, so subscription usage stays intact for personal use.

- Keeps provider stateless: we own the session graph, the CLI executes the turns it is sent (v0.1: it may keep a session process alive, ADR 0009).

- SDK is not forbidden — it's just not needed and adds an unnecessary abstraction layer over the same binary.

### 4.2 Own the message DAG in SQLite

- Claude Code fork = full transcript copy (~90% duplication in practice; one measured case: 7 forks, 23.1 MB, 20.7 MB duplicated).

- Our fork = new row with parent_id pointing to the fork point. Zero duplication.

- Enables fork-anywhere (any message, not just session boundary), cross-provider branches later, and full-text/branch search.

- Cost: we must handle context-window trimming and prompt assembly ourselves. Accept it.

### 4.3 No worktrees in v0

- User has stated low priority for worktree isolation right now.

- Fork branches conversation history, not filesystem state — two branches share the working directory.

- Acceptable for personal daily-driver use; documented as a known limitation.

- Phase 2 adds per-node worktrees as an option, not a mandatory primitive.

### 4.4 Permission bridge is mandatory, not optional

- Headless -p auto-denies any tool call needing approval unless --permission-prompt-tool stdio is used.

- Without the bridge, Clerse is not a daily driver — it's a demo.

- This is the single most important v0 correctness requirement.

### 4.5 Ratatui-then-GPUI, or GPUI-from-day-one?

- Final call: GPUI from day one, minimal. The user has explicitly asked for GPUI foundations in v0.

- Ratatui is faster to prototype but the canvas requirement makes TUI a dead end.

- Mitigation: build the simplest possible GPUI window that satisfies v0 acceptance criteria, using a canvas library — do not roll custom canvas math.

### 4.6 CLI-only, single-user, local-only in v0

- No auth, no cloud sync, no server component.

- Each user runs their own daemon, their own CLI, their own login.

- If released later: keep this model. Never become a middleman for user credentials — that is the explicitly prohibited "third-party subscription routing" pattern.

### 4.7 No Code Mode, no memory pager, no A2A bus in v0

- All valuable, all deferred. Each gets a Phase 2+ section below with the seam it plugs into.

- Code Mode language choice deferred: Lua (best sandbox story) vs JS-on-QuickJS-on-WASM (best LLM familiarity). Executor trait designed later, not now.

## 5. Architecture
### 5.1 High-level shape
```text
```

┌──────────────────────┐          Unix socket           ┌──────────────────────┐
│  Clerse UI           │ ◄──────── NDJSON ──────────►  │  Clerse daemon       │
│  (GPUI client)       │                                │  (Rust binary)       │
│  • canvas            │                                │  • store (SQLite)    │
│  • branch tree       │                                │  • claude driver     │
│  • permission modal  │                                │  • permission bridge │
│  • settings panel    │                                │  • ipc server        │
└──────────────────────┘                                └──────────┬───────────┘
  - │
  - ▼
  - ┌──────────────────────┐
  - │  claude CLI (child)  │
  - │  stream-json in/out  │
  - └──────────────────────┘

Future clients (C++/Quickshell, web, mobile) connect to the same socket. The daemon has no UI dependencies.
### 5.2 Daemon modules (v0)

store

- rusqlite with bundled feature (SQLite compiled in, no system dep).

- Tables:

  - projects(id INTEGER PK, path TEXT UNIQUE, name TEXT, created_at INTEGER)

  - nodes(id INTEGER PK, project_id INTEGER, parent_id INTEGER NULL, role TEXT, content_json TEXT, claude_session_id TEXT NULL, x REAL, y REAL, created_at INTEGER)

  - events(id INTEGER PK, node_id INTEGER, kind TEXT, payload_json TEXT, created_at INTEGER) — for replay and debugging

  - settings(scope TEXT, key TEXT, value_json TEXT, PRIMARY KEY(scope, key))

- WAL mode for concurrent reads during writes.

- Migration strategy: versioned .sql files applied at startup.

claude

- Spawns claude -p --input-format stream-json --output-format stream-json --permission-prompt-tool stdio --resume <sid>? per turn.

- One process per active turn; an idle process may be kept for the next turn from its node (v0.1, ADR 0009).

- Parses NDJSON lines into typed events:

  - assistant_delta { text }

  - tool_use { id, name, input }

  - control_request { request_id, tool_name, input, decision_reason }

  - result { text, cost, session_id, usage }

  - error { message }

- Emits these to the UI over the socket; also persists events rows for replay.

- Captures session_id from result and stores it on the node.

permissions

- Owns the control-request lifecycle.

- On control_request, creates a pending entry with a deadline (default 60s, configurable up to 120s+).

- Waits for UI decision or timeout (deny on timeout, matching Claude's behavior).

- Writes {"behavior":"allow","updatedInput":{...}} or {"behavior":"deny","message":"..."} back to CLI stdin.

- AskUserQuestion intercepted via a PreToolUse hook that returns {"updatedInput":{"answer":...},"permissionDecision":"allow"}.

ipc

- tokio Unix listener, NDJSON framing.

- Verbs (v0):

  - project.list → Project[]

  - project.add(path) → Project

  - branch.create(parent_id) → Node (new empty node with no content, ready for a prompt)

  - turn.send(node_id, prompt) → stream of events

  - node.list(project_id) → Node[] with tree ordering

  - events.subscribe(project_id) → long-lived stream

  - permission.respond(request_id, decision, updated_input?) → Ok

  - settings.get(scope, key) / settings.set(scope, key, value)

- Every request has {id, method, params}; responses are {id, result} or {id, error}; events are {event, ...} with no id.

- This protocol is the contract. C++/Quickshell, web, or any future client speaks exactly this.

### 5.3 Why one binary, four modules

- Single process = no distributed-systems debugging in v0.

- Module boundaries are enforced by Rust's module system and clear trait seams, not network boundaries.

- If a module ever needs to move out of process (e.g., heavy memory pager in Phase 2), it moves behind the same IPC shape.

## 6. v0 MVP — Definition of Done

You can open one GPUI window, see your project's conversation tree on a canvas, create a branch with a single keystroke from any node, send a prompt, watch it stream into a new card, approve or deny a permission request with a single key, and restart the daemon without losing state.

That's it. Nothing else ships in v0.

**v0.1.0 (first usable version):** the whole v0 preview in the GPUI app on real daemon data: workspaces with their own
canvas, multiple chats (two can run at once, ADR 0008), undo (`u` / `ctrl+r`), Views, btw, branching, hover radials,
Read mode (cut 2026-12-07, see V010-SPEC), Hub, Plan card. The definition and its feature list are in `docs/V010-SPEC.md`; where it and this section
disagree, it wins.
### 6.1 Acceptance criteria (checklist)


- [ ] Daemon starts, opens socket, answers project.list with [].

- [ ] Add a project by path; it appears in project.list.

- [ ] turn.send on a root node spawns claude -p, streams assistant_delta events, persists the completed node.

- [ ] branch.create on a completed node creates a child; sending from it produces a second, independent branch.

- [ ] Restart daemon: tree and content still present.

- [ ] A tool call that needs approval produces a control_request; the UI shows a modal; y allows and the turn continues; n denies and the turn ends gracefully.

- [ ] GPUI window: left sidebar (projects + tree), center canvas (nodes + edges), bottom input, permission modal overlay.

- [ ] Keyboard only: j/k navigate nodes, f forks, Enter focuses input, Esc returns to normal mode, y/n/a/d in permission modal.

### 6.2 Explicitly out of scope for v0 (and v0.1.0)

- Worktree isolation

- Memory backend swapping or pager

- Code Mode executor

- Multi-agent bus

- Plugin host

- Settings UI beyond raw settings.get/set IPC

- Minimap, multi-select, box selection

- C++ / Quickshell client

- Public release polish (installer, docs, telemetry opt-in)

- Not in v0.1.0 either (`docs/V010-SPEC.md`): subagent directory (a subagent is one Agent tool row); any terminal;
  a branch line that tracks a scrolled-away message; chat-to-chat messages, image-usage cutting, OpenCode Go models;
  the Hub's Files and Columns views; the "Deferred from v0" list in `docs/archive/V0.md`

## 7. GPUI UI Plan (v0)
### 7.1 Foundation: use a canvas library, not custom math

- Primary candidate: bezel-canvas — JSON Canvas data model, pure Rust core with no GPUI dependency in the model layer, CanvasView handles painting and panning, Kinds trait for custom node rendering, Change events for edits (accept/reject at app layer).

- Alternative: gpui-flow — React-Flow-inspired, includes minimap and viewport culling, more batteries included, more opinionated.

- Alternative: gpui-node-graph — production-oriented, keyboard editing hooks, fit-view.

v0 decision: pick bezel-canvas first for its clean separation and JSON Canvas compatibility (future interoperability with Obsidian/other tools). Swap to gpui-flow if bezel's node rendering proves too limited.
### 7.2 Layout
```text
```

┌───────────────────────┬────────────────────────────────────────────────┐
│ Projects              │                                                │
│ ─────────             │            Infinite canvas                     │
│ • project-a           │                                                │
│   ├─ node 1           │   ┌───┐    ┌───┐    ┌───┐                      │
│   ├─ node 2 ◄─ sel    │   │ n1│───►│ n2│───►│ n4│                      │
│   │  └─ node 3 ◄─ br  │   └───┘    └───┘    └───┘                      │
│ • project-b           │                └───►┌───┐                      │
│                       │                     │ n3│ ◄── forked from n2   │
│                       │                     └───┘                      │
├───────────────────────┴────────────────────────────────────────────────┤
│ > _  [normal mode]  [branch: main]  [model: claude-sonnet]              │
└────────────────────────────────────────────────────────────────────────┘

- Left sidebar — project list, branch tree (indent by parent_id), selection highlighted.

- Center canvas — nodes and edges; selected node highlighted; pan with h/j/k/l (or arrows), zoom with +/-.

- Bottom status/input line — mode indicator, active branch, model, prompt input.

- Modal overlay — permission requests, interceptors, settings.

### 7.3 Keybindings (v0)
SPEC keys win over the mockups. Every key hint visible in a mockup is listed, with what we do about it. Source column: SPEC, v0 (kept from the first UI), handoff (mockups), or an ADR 0004 decision.

| Key | Where | Action | Source / conflict |
|---|---|---|---|
| j / k | canvas, normal | next / previous node in tree order | SPEC. The window owning the node is the selected window |
| h / l, arrows | canvas | pan | SPEC |
| + / - / 0 | canvas | zoom in / out / reset | SPEC; `0` is v0 |
| f | canvas | fork from the selected message (`branch.create`) | SPEC. **Conflict:** palette mockup shows `ctrl b` for "Branch from this message"; we show `f` there |
| Enter / i | canvas | focus the selected window's composer | SPEC; `i` is v0 |
| Enter / Esc | insert | send / back to normal | SPEC |
| Up / Down | insert | older / newer message sent in this session (one list for the app, not persisted); Down past the newest restores the draft being typed | owner's preview (run 3). The input is one line, so the arrows have no other meaning there; they never pan the canvas while typing |
| g g / G | canvas | first / last node | SPEC. **Conflict:** palette mockup shows `g b` for "Open branch map": not bound (it would shadow `g g`'s prefix handling; the action stays palette-only) |
| y / n / a / d | visible request card | allow / deny / always / defer | SPEC. **Conflict:** mockups label options 1 / 2 / 3 (and 4 in the inbox). We show y / a / n keycaps. `d` (defer; v0 = deny with a fixed message) works but has no button, as in the mockup |
| : and ctrl-k | canvas, menu | command palette | SPEC has `:`; mockups show `ctrl k`. Both open it |
| / | composer, empty | the mockup says "press / for commands". Typed text beginning with `/` is sent to claude unchanged (slash commands pass through). No command list exists (daemon drops it); listed in §7.7 |
| ctrl-c | canvas | cancel the running turn | v0 |
| ctrl-n | canvas, menu | add project by path | v0; §6.1 needs it. Not in the mockups |
| [ / ] | canvas | previous / next project | v0; in neither source. Kept until the menu replaces it, then removed |
| ? | canvas | key help | v0; in neither source. Kept as a plain overlay |
| m | canvas | minimap show / hide | handoff |
| z | canvas | focus stage on / off | canvas-5 bottom bar |
| o | canvas | open / close the selected message's attachment | **Decision** (ADR 0004 D7): handoff says margin icons open attachment windows, no key shown; `o` matches menu-3's "o show in thread" family |
| p | canvas | park / unpark the selected window (fold to its tab) | palette mockup ("Park branch … p") |
| r / c | canvas, menu | Reader / Canvas | menu mockups ("c Canvas", "r Reader"). Used for the rail switch too. **Cut 2026-12-07** (Read mode removed) |
| tab | canvas | open the menu (and back) | **Decision** (ADR 0004 D7): no key in the sources for leaving the canvas |
| ctrl-m | palette | "Switch model for this branch" | mockup hint; opens the model field (global setting, see §7.7) |
| ctrl-u | canvas, Reader (cut) | composer attach menu (`+`): Attach a file, Add a note, Side question | **Decision** (mouse pass): no key in the sources. Rows are disabled, "not available yet" (no backend, §7.7). While a composer popover (this or ctrl-m's model picker) is open it owns the keys: j / k or arrows move, ↵ chooses, esc closes |
| a | palette | "Browse files and attach" | mockup hint; no backend: listed as inert in §7.7, not bound, so it cannot collide with allow-always |
| tab (in palette) | palette | "more options" | mockup hint; inert, not bound |
| h l j k, space, v, y, p, m, /, i, ↵ | menu | out/in, move, mark, range, yank, paste, move, filter, details, open | handoff. Menu `y` / `p` / `m` are menu-only; request keys never act in the menu (§7.7) |
| 1 2 3 4 | inbox | **Conflict:** mockup decides with digits. We use y / a / n, and `N` for "Deny and tell Claude why" (ADR 0004 D8) |
| j k, h l, esc | settings sheet | move, change, close | misc-7 |

Multi-key bindings follow GPUI's chord syntax ("g g", "ctrl-enter").
### 7.4 State tree (GPUI)
```text
```

AppState (Entity)
├── ProjectList (Entity)     ← subscriptions to project.list
├── CanvasState (Entity)     ← wraps bezel-canvas Canvas
├── Selection (Entity)       ← selected node id, focus state
├── InputBuffer (Entity)     ← current prompt, mode
├── PermissionQueue (Entity) ← pending control_requests
└── Settings (Entity)        ← cached settings, hot-reload on events

Everything the UI shows comes from node.list + events.subscribe. The UI never calls claude directly. Streaming updates arrive as events and mutate CanvasState / InputBuffer via cx.notify().
### 7.5 Node rendering (v0)

- Card: dark background, subtle border, monospace text, first ~3 lines of content (prompt or response) with ellipsis.

- Selection: accent-colored border, 2px, plus a small ▸ in the corner.

- Streaming: live text append with a subtle cursor block; the node body updates via events.

- Fork marker: a small circle glyph ◯ on the right edge of nodes that have children.

- Edges: simple straight lines (Bézier curves are polish, deferred). Thickness 1px; highlighted on hover or selection-adjacent.

- Custom GPUI element: use div() with a custom canvas element only for edges, to keep v0 simple. Full Element trait implementation deferred.

### 7.6 What's mocked in the concept design (not built in v0)

- Minimap

- Bird's-eye fit-to-view

- Rich artifact previews (Claude web-style inline HTML)

- Multi-select and box-select

- Node search

- Drag-to-reposition (v0: nodes are auto-laid-out in a simple grid by depth; positions persisted in nodes.x/y when repositioning is added)

- Antigravity task, Read mode, Files/Columns views: cut 2026-12-07 (V010-SPEC)

### 7.7 How the UI maps to the protocol
The handoff-based UI (ADR 0004) draws its screens from the protocol as built. This is the mapping and what the mockups show that the backend cannot yet supply.

Nothing below needs a protocol change.

| UI thing | Comes from |
|---|---|
| Workspace (one canvas) | `Project` (`project.list`, `project.add`) |
| Thread window | a chain of nodes from a **head** to a leaf. Heads: every root, every fork head (below), and any child that is neither a fork head nor its parent's lowest-id non-fork child. A chain continues through the lowest-id child that is not a fork head, except that a retried or edited message (`content.resend_of`, ADR 0005) is replaced in the chain by its newest attempt |
| Fork heads | the node ids `branch.create` returned for `f`, stored per project with `settings.set` (scope `project:<id>`, key `ui.fork_heads`; existing verb, free-form keys). Needed because a draft made by `f` on a leaf is that node's only child and would otherwise read as a continuation; and a later Continue adds a higher-id child that would read as the branch. Forks made by another client fall back to the lowest-id rule |
| Window title | first line of the thread's first user prompt, truncated (the daemon has no titles) |
| Tab meta ("4 min ago", "writing") | `created_at` of the last node; `status == streaming` → "writing" |
| Tab dot | pending permission in the thread → waiting; streaming → running; error → word "failed"; else idle |
| Messages | user node → user bubble; assistant node → text + tool lines from `content.tools` |
| Margin attachment icons | `content.tools`: Edit/Write/MultiEdit → diff, Bash → terminal, Read → file |
| Attachment window | built from the tool call's `input` (+ `result`); opens beside the thread; UI-only state |
| Attachment line | assistant message's icon → its attachment window |
| Branch line | the message a thread forked from (its parent node, in another window) → the top of the new window |
| Sections | derived: Main thread (the chain from the first root), Branches (other threads), Changes (open attachments) |
| Full composer | selected window only. Enter always continues: `turn.send` on the thread's last assistant node, or on the draft itself when the thread ends in a draft. There is no Continue / Branch switch in the composer (removed 2026-11: it was a label that changed nothing); branching is `f` on a selected message = `branch.create` under the selected assistant message, then `turn.send` on the draft. Branching from a user message is not offered: the daemon would chain user→user and lose resume, so `f` on a user message forks from its parent reply (v0 `send_target` rule kept). Empty project: `branch.create` with no parent, then send (v0 `queued_prompt` kept) |
| Busy | one turn runs at a time per chat, a few chats at once (ADR 0008). A send while busy gets `busy`; the text goes back into the composer and the status line says so (v0 `on_send_failed` kept) |
| Cancel | `ctrl-c` → `turn.cancel` (v0) |
| AskUserQuestion | a `control_request` with `tool_name == "AskUserQuestion"`: same inline card, options listed, j/k + Enter choose (v0 logic kept); answered with `allow` + `updated_input.answers` |
| Mode tag | `Model.mode` (normal / insert) |
| Model picker | `settings.get/set global/model` (the daemon already reads it) |
| Inline permission card | `control_request` → card in the thread that owns `node_id`; `permission.respond`; countdown from `deadline_ms`. Options: Allow once (`allow`), Always allow *tool* (`allow_always`: the whole tool, this project, until the daemon restarts — labelled with the tool name, e.g. "Always allow Bash", never a command name as in the mockup's "clippy"), Deny (`deny`) |
| Which request the keys answer | only a card that is on screen: a request for the current project selects its thread window and enters request mode (after the `ModalGuard` grace period; never while typing). Requests for other projects only raise the inbox badge; they are answered after switching project, or in the inbox (menu). y/n/a/d do nothing in the menu, palette or settings |
| Inbox badge | count of pending requests (`events.subscribe` returns all projects') |
| Daemon indicator | socket connected or not |
| Reader view (cut 2026-12-07) | same scene, one thread as a column, attachments in side columns |
| Menu: workspaces table | `project.list` + one `node.list` per project (thread counts, last active, status) |
| Menu: thread tree, preview | `node.list` |
| Menu: files of a workspace (cut 2026-12-07, Files view) | tool calls across the project's nodes |
| Permission inbox: pending | `events.subscribe` result + `control_request` events |

#### Missing from the backend (fixture-backed where a screen shows it; no protocol invented)

| Screen element | Verb or field it would need |
|---|---|
| Context items (PDF, file tree, notes, "btw" side chats) | `context.list/add`, a notes store, side-thread flag on nodes |
| Parked threads, sections, window positions | none strictly: UI state can live in `settings.set` (free-form scope/key). ADR 0004 D6 |
| Thread titles and "merged / done / idle" states | `node.rename` or a `title`/`state` field |
| Context meter (11.8k) | `usage` is on the live `result` event only; not persisted on the node. Shown after a turn, hidden after restart |
| Collections, Starred, Archive, Trash, Recent | `collection.*`, flags on `Project` |
| Agent column (Claude Code / Codex CLI) | a provider field (SPEC §9.4, Phase 2); we show "Claude Code" for all |
| Live-session chip ("4 live"), Running across workspaces | the daemon runs one turn per chat, 2 chats at once by default (ADR 0008); cross-project events are permission and workspace-list only |
| Decision history, per-tool timeouts, allow rules | `permission.history`, `permission.rules.*`; settings keys exist only for `permission_timeout_secs` and `model` |
| Slash-command list, model list | `system:init` data the daemon drops today. The model picker shows the current `global/model` value and edits it as text; the setting is global, not per branch as the palette mockup words it |
| "Deny and tell Claude why" | exists: `permission.respond` `deny` + `message`. Built in the inbox detail (menu) |
| Composer `+` (attach), rail New and Search, bottom-bar Section and Tidy | no backend and no behaviour in the SPEC. Drawn as in the mockups; Tidy re-runs the auto layout; the others are inert and listed here |
| Window `–` and `⤢` | UI state only: fold to tab (park) and focus stage |
| Branch names ("main", "per-tool") | none in the daemon. "main" for the first root's chain, else the thread title |
| Several threads "writing" at once | one turn per chat, several chats at once (ADR 0008) |
| Terminal footer (exit code, duration, Rerun) | `ToolCall.result` is text only. Footer shows what is known (error or ok); Rerun is fixture-only |
| Tool position inside the reply text | tools are a list beside the text, not interleaved. Tool lines are drawn after the text |
| Diff line numbers | Edit input has old/new strings, no line numbers. Real diffs number from 1; fixture diffs use the mockup's |
| Settings sheet: toggles, timeout action, per-tool timeouts, allow rules, "settings.toml" footer | only `global/permission_timeout_secs` (daemon clamps 1–86400, not the mockup's 10–120) and `global/model` exist. Those two are live; the rest is fixture-only. `global/claude_bin` exists and is never shown or editable |
| Abandoned drafts | no `node.delete`; an unsent fork leaves an empty draft window that can be parked |

## 8. Build Order (week-by-week mental model, not a schedule commitment)

- Socket + daemon skeleton

  - tokio Unix listener, project.list returns [], socat test passes.

  - GPUI window opens, connects, shows "0 projects."

- SQLite store + project.add

  - rusqlite bundled, migration runner.

  - UI: Ctrl-N opens a small input to add a project path; list updates.

- Claude driver + turn.send (streaming)

  - Spawn claude -p with stream-json; parse lines; push assistant_delta events.

  - UI: input box appends streaming text to a placeholder node card.

- Node persistence + restart survival

  - Completed turn writes nodes row; node.list returns tree.

  - Restart daemon: tree is intact, cards are placed on canvas.

- Fork primitive

  - branch.create inserts new node with parent_id = selected node.

  - turn.send on the new node walks ancestors into the prompt, spawns CLI with correct --resume or full prompt replay.

  - UI: f visibly creates a child node; two branches can continue independently.

- Permission bridge

  - --permission-prompt-tool stdio; parse control_request; UI modal; permission.respond writes the decision.

  - Verify: a bash tool call can be allowed and denied cleanly.

- Polish the loop

  - Keybindings complete (j/k/f/Enter/Esc/y/n/a).

  - Streaming node card animation.

  - Canvas auto-layout (grid by depth, spacing = 240px × 160px).

  - Status line shows branch name and model.

Ship v0 when step 7 works and you have used it for at least three real sessions.
## 9. Phase 2+ Roadmap (Seams Only — Do Not Build Yet)

Each of these is deferred, but v0 has a seam so it can be added later without rearchitecting. Do not implement until v0 is your daily driver.
### 9.1 Worktree-per-node isolation

- Seam: nodes.worktree_path column reserved; turn.send gains optional isolation: worktree param.

- Implementation: shell out to git worktree add; pass --cwd to claude -p. Later upgrade to gitoxide behind CXX if performance demands.

- Motivation: branches currently share a working directory — file edits from two branches collide.

### 9.2 Memory backend abstraction

- Seam: MemoryBackend trait (write, search, get, delete, snapshot, restore, conflict_policy).

- Motivation: memo backend swapping; A/B testing memory in the same session; explicit stale-memory flagging.

- Reference patterns: Mem0, Letta, Zep as backends; ThoughtDAG's stale-node replay; STALE/MINTEval for evaluation design.

- UI: canvas overlay shows which nodes are affected by stale memory; replay button per stale node.

### 9.3 Code Mode executor

- Seam: CodeModeExecutor trait with run(script) -> Result<Value>; sandbox implementation plugged in.

- Language choice deferred: Lua (best sandbox + memory footprint, ~13 KB per process) vs JS-on-QuickJS-on-WASM (best LLM generation reliability, ~1–30 MB per isolate).

- Motivation: collapse many tool definitions into one code tool; enable loops, conditions, composition in one turn.

- Reference: Cloudflare Code Mode; modebox (Rust host + QuickJS-on-wasmtime + snapshot/restore); tactus / onetool for Lua-based agent runtimes.

### 9.4 Multi-harness provider abstraction

- Seam: AgentProvider trait already implicit in claude module; formalize to spawn, send, stream_events, resume, fork.

- Harnesses to add: Codex CLI, OpenCode, Pi, Gemini CLI.

- Reference implementations to study (not fork): HarnessRouter, corral, TigerHarness, Agenter, Tiger's backend protocol.

- Motivation: no vendor lock-in; each user picks their preferred engine.

### 9.5 Agent-to-agent communication bus

- Seam: events table already supports arbitrary kinds; add a2a.message kind and ipc.a2a.send verb.

- Motivation: cross-provider A2A; coordinators pattern from Ghostex; peer-to-peer teams that Claude Code hasn't shipped as a stable feature.

- Reference: A2A protocol; Ghostex Coordinators pattern.

### 9.6 Plugin host (WASM + sidecar)

- Seam: ipc verbs are namespaced (plugin.<name>.<method>); plugins register via a manifest.

- Motivation: pane types, notification channels, workflow steps, custom provider adapters as extensions — not core features.

- Implementation: WASM (wasmtime) for sandboxed tools; sidecar processes with JSON-RPC for heavier extensions.

### 9.7 C++ / Quickshell client

- Seam: the socket protocol. Nothing else needed.

- Motivation: personal use on Hyprland with Quickshell-native UI; slower pace than the Rust MVP so it doesn't delay usability.

- Learning goal: practice reading Rust code, then port hot paths to C++ in a personal fork (never in the released product).

### 9.8 Personal C++ hot-path ports (learning, not release)

- Candidates: context pager, graph traversal, worktree scheduler.

- Method: CXX bridge (cxx crate) for zero-overhead Rust↔C++.

- Why: skill development in a foreign codebase, controlled A/B experiments against the Rust baseline.

- Rule: personal fork only — the released Clerse stays Rust for portability and build simplicity.

## 10. Compliance & Policy Notes
### 10.1 What's allowed

- Personal, local wrapper around your own claude CLI on your own machine, using your own subscription login.

- Reading/writing your own ~/.claude config.

- Registering your own HTTP hook to receive Claude events.

- Distributing Clerse as source where each user runs their own local CLI under their own login.

### 10.2 What's not allowed

- Third-party subscription routing — routing multiple users' Pro/Max credentials through your servers.

- Client identity spoofing — packages that impersonate the Claude Code binary to bill SDK calls to a subscription (@lumifai/harness-model-claude-oauth and similar). Explicitly a "deliberate bypass," breakable at any time, not viable for a released product.

- Modifying the Claude Code binary or removing its authentication methods.

- "Sign in with Claude" in your app routing users' accounts through your backend.

### 10.3 Headless behavior caveats (design around, don't fight)

- Permission prompts auto-denied without --permission-prompt-tool stdio → mandatory bridge.

- AskUserQuestion unavailable → PreToolUse hook interception.

- Background subagents deny MCP tools → route MCP-dependent work through foreground subagents, or pre-approve specific tools.

- No live Bash output streaming → show "running" state; stream result on completion.

- Multi-turn sessions: v0.1 keeps a finished turn's process parked and writes the next message to it (ADR 0009); otherwise it spawns with --resume --resume-session-at.

- Whitespace-only prompts rejected → validate in UI.

- 256M chars/line limit on stream-json input → never send raw file contents as prompts; use @file references.

## 11. Risks & Open Questions
### 11.1 Known risks

- GPUI is pre-1.0 — API churn, thin docs. Mitigate by keeping UI logic thin and the canvas library choice swappable.

- Claude CLI headless behavior can shift — Anthropic controls the wire protocol. Mitigate by parsing defensively and versioning the parser.

- Permission bridge timeout tuning — 60s default may be too short for some workflows. Configurable; document the trade-off.

- Concurrent turns in v0 are serialized — one at a time. Users wanting parallelism will need Phase 2 worktree isolation or at least multi-session process management.

- No worktree isolation in v0 means file collisions between branches — documented limitation; users learn to switch branches deliberately.

### 11.2 Open questions (resolve by v0.5)

- Persistent session process vs. per-turn spawn — which has lower latency and better UX? Measure both.

- bezel-canvas vs. gpui-flow — decide after building one node card with each.

- Node auto-layout algorithm — depth-layered grid is a placeholder; try force-directed vs. tree layout later.

- Where does the settings UI live — modal, sidebar panel, or separate window? Neovim suggests modal; canvas suggests sidebar.

- How much of Claude web's artifact visualizations can be reused — HTML-in-sandboxed-webview is the likely answer, but GPUI's webview support is young.

- Name — Clerse is a working title with SEO overlap with Cline. Decide before publicizing.

## 12. Learning Goals (Personal, Not Product)

This project is also a learning vehicle. Explicit goals, separate from shipping:

- Read a Rust codebase fluently by living in one you built with AI assistance.

- Understand the ownership/lifetime model in practice — especially around async PTY streams (Phase 2) and long-lived event subscriptions.

- Port hot paths to C++ to internalize the differences: RAII vs. borrow checker, manual memory vs. arena, template metaprogramming vs. traits.

- Study the memory-efficiency gap between Rust and V8/Node by benchmarking the same pager logic in both.

- Learn the git worktree isolation problem deeply when Phase 2 lands — both the CLI and gitoxide paths.

- Learn agentic orchestration theory — harness abstraction, Code Mode, memory paging, A2A — by using these patterns as reference, not by forking their implementations.

The learning path is: build v0 with heavy AI assistance → read the AI's Rust → identify one hot path → port it to C++ in a personal fork → compare → repeat. Each cycle deepens the Rust reading skill and the C++ porting skill without jeopardizing the released product.
## 13. Reference Directory

Quick index for docs, code, and prior art worth reading during the build.

Claude Code CLI

- claude --help, --input-format stream-json, --output-format stream-json, --permission-prompt-tool stdio, --resume, --fork-session

- Hooks: UserPromptSubmit, PreToolUse, PostToolUse, Stop, Notification

Storage / DAG patterns

- LangDAG (Go, DAG conversation store)

- llm-canvas (branching canvas, local-first)

- branchy-chat (tree-stored messages with branch routing)

- Pydantic AI community fork_session design

GPUI / canvas

- GPUI (Zed editor framework)

- bezel-canvas (JSON Canvas + GPUI)

- gpui-flow (React-Flow-inspired)

- gpui-node-graph

- gpui-de (GPUI starter with Wayland/X11 bindings)

- gpui-shell (Hyprland GPUI shell, largely AI-generated)

- Paneflow (GPUI + alacritty_terminal, JSON-RPC control plane)

- gpui-kit-cpp (C++20 port of GPUI architecture — for later)

Terminal / PTY (Phase 2 if reintroduced)

- portable-pty (from WezTerm)

- alacritty_terminal (VT state machine)

- libghostty-vt (pure C ABI, MIT, embedded VT parser)

- Herdr (Rust terminal multiplexer for coding agents, socket API, plugin system)

Multi-harness abstraction

- HarnessRouter (31 harnesses, Unified Harness Protocol)

- corral (subscription CLI abstraction with warm session pool)

- TigerHarness (Claude/Codex/SDK backends behind one trait)

- Agenter (CodingBackend protocol)

- OpenCode (75+ LLM providers, provider/policy separation)

Memory (Phase 2)

- MemGPT, Mem0, Letta, Zep, Cognee (backends)

- L1-Pager, virtual-context, KVMem (context paging)

- STALE, MINTEval, Memora/FAMA (evaluation benchmarks)

- ThoughtDAG (stale-node replay pattern)

- memtrust, memory-arena (eval harnesses)

Code Mode (Phase 2)

- Cloudflare Code Mode

- modebox (Rust host + QuickJS-on-wasmtime + snapshot/restore)

- tactus, onetool (Lua-sandboxed agent runtimes)

- Wippy (Lua runtime rationale, 13 KB per process)

Branching UX prior art

- ThoughtDAG (infinite canvas for branching conversations)

- CodexTree (chat-as-tree)

- Trellis, opencode-context-tree (git-style session trees)

Compliance

- Anthropic Commercial Terms (third-party subscription routing prohibition)

- Anthropic docs on Agent SDK auth and OAuth restriction

- Community reports on CLI OAuth behavior for individual use

## 14. Closing Note

Clerse's competitive advantage is not any single feature. It is the combination of:

- Ownership of the message DAG (no vendor fork bloat, fork-anywhere, cross-provider future)

- CLI-level integration (subscription-safe, feature-complete, vendor-replaceable)

- Keyboard-first UX (Neovim-adjacent, not just "keyboard accessible")

- A clear seam architecture (every deferred feature has a slot)

- A daily-driver bias (ship the boring loop, polish the canvas later)

The MVP is small on purpose. If it works and you use it every day for a week, you will know exactly what v0.5 should be — and the answer will probably not be what this document predicts. That's fine. Ship v0, use it, revise this document, ship v0.5.

> v0.1 note (run 6): the four lines on one-process-per-turn / persistent processes / daemon-wide busy (sections 4.1, 5.2, 10.3 area) were edited to match ADR 0008 and ADR 0009. Nothing else in this file changed.
