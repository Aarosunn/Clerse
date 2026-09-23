# Clerse — Product Requirements & Build Plan

> Personal, highly customizable desktop control surface for coding agents (Claude Code, Codex, more later).
> Built for one user (me). Also a deliberate practice substrate for context, harness, loop and graph engineering, MCP, skills, and multi-agent orchestration.

Status: v0.2 · Owner: me · Timeline: Sep 22 – Nov 2, 2026 (MVP). Future scope in §13 constrains MVP architecture. Agent working rules: `CLAUDE.md`.

---

## 1. Why

- Agent CLIs are powerful but linear, siloed, and hard to customize. Each has its own config, memory, and session store.
- I want one surface where agents run side by side on my own subscriptions, conversations branch on a canvas, file changes are reviewable in place, agents share memory, and my own workflows (tutoring, LeetCode, etc.) get purpose-built UIs.
- Customizability in the spirit of Linux, Neovim, and Pi: small core, everything is a command, config is plain text, every setting is discoverable by asking.

**Learning goals (as important as the product):**
1. Prepare for AI-assisted interview rounds.
2. Be far more productive while understanding everything, without being the bottleneck.
3. Learn faster and understand unfamiliar code, including agent-written Rust.
4. Build the skills of the new era of development: context engineering, skills/MCP, browser use, loop/graph/harness engineering, multi-agent orchestration.

Not blindly accepting generated code is a core requirement: accept-everything is fast but teaches nothing and leaves me unable to debug. Productivity and understanding together is the goal.

## 2. Goals / Non-goals

**Goals (MVP)**
1. Run Claude Code and Codex from one app, using my existing local logins.
2. Infinite canvas: sessions as nodes, branch from any turn, hook context from multiple nodes into a new question.
3. Per-session git worktrees with live diffs attributed to turns; accept/reject from the canvas.
4. Shared memory across harnesses via Clerse's MCP server.
5. Skill apps: skills get custom UI panels (first: Trellis tutor, Settings).
6. Queryable settings: ask about settings/keybindings, get a node with explanations and live controls.
7. Cheap decision layer (Jev) in shadow mode for routing and triage.

**Non-goals for the MVP (but the architecture must keep them possible; see §13)**
- Multi-user, cloud sync, a public release, signed installers.
- macOS/Windows as daily-driver platforms (they must build and pass tests in CI, nothing more).
- A Clerse remote/mobile client (use each harness's built-in remote control meanwhile).
- More than two harnesses.
- Agent-to-agent mailboxes.
- Scheduled tasks (stretch only).
- Pretty visuals before working mechanics.

## 3. Hard constraints (the rules themselves are in CLAUDE.md)

- **Auth stays with the official CLIs.** Tools that ran their own OAuth flow were blocked by Anthropic in 2026; tools that spawn the official CLI (T3 Code, Conductor) kept working.
- **Controlled child environment.** API-key env vars silently override a stored login, so a stray key would bill the wrong account. `CLAUDE_CONFIG_DIR` per profile keeps personal and work accounts separate.
- **Swappable billing path.** Anthropic's plan to move Agent SDK / `claude -p` usage off subscriptions was paused, not cancelled. Claude must be able to run via headless CLI, Agent SDK sidecar, PTY, or API key.
- **Safety settings are user-only.** If an agent (or text it read) could change its own permissions, every other safeguard is moot.
- **Secrets in the OS keychain.** `clerse.toml` is meant to be shared and versioned like a dotfile.

## 4. Principles

1. **One source of truth per concept.** Event schema, settings, and commands are declared once in Rust; TS types are generated.
2. **Everything is a command.** Every action has a command ID. Keybindings map chords → command IDs. The agent, palette, and keys all call commands.
3. **Config is plain text.** `clerse.toml` is authoritative; UI edits write it; hand edits hot-reload.
4. **Evidence over activity.** Every agent run leaves a structured record (what it did, checks, open questions). Review evidence, not transcripts.
5. **Loop where a check can judge; stay hands-on where only I can.** Autonomous loops are safe when "done" is cheap, automatic, and trustworthy (tests, lint, compile). Where "done" is a judgment call (design, requirements) or where I need to understand the code to debug it later, I stay in the loop. Graphs keep me in control by fixing the route and making my review a required step. Working rules: CLAUDE.md.
6. **Thin Rust core, rich TS UI.** Rust owns processes, files, storage, and schemas. TS owns canvas, panels, and UX.
7. **Harness-agnostic by construction.** Adding a harness = writing one adapter.
8. **Headless core, many clients.** All logic lives in `clerse-core`, which knows nothing about Tauri or any UI. Clients (desktop now; web, mobile, another machine later) talk to it through one transport-neutral API of commands + event stream.
9. **Platform-neutral from day one.** Linux is the dev machine; macOS and Windows must build and pass tests in CI. No hard-coded paths, shells, or path separators.
10. **App data is plain data.** Skill-app state (tasks, progress, attempts) is readable and writable without any agent session, through documented schemas.

## 5. Architecture

```
┌──────────────────────── Frontend (React + TS) ────────────────────────┐
│ Canvas (React Flow) · Transcript · Diff overlay · App panels          │
│ Command palette · Settings node · Usage panel                          │
└───────────────▲──────────────────────────────────────────────────────┘
                │ Client API (commands + event stream, typed)
                │ Transport: Tauri IPC now │ WebSocket later (same messages)
┌───────────────┴──────── clerse-core (Rust, no Tauri dependency) ──────┐
│ Process supervisor (tokio) ── Harness adapters                         │
│   ├─ codex:  `codex app-server` JSON-RPC over stdio                     │
│   ├─ claude: `claude -p --output-format stream-json` (SDK sidecar opt.) │
│   └─ replay: fake adapter replaying recorded fixtures (dev/test)        │
│ Event normalizer → append-only event log (SQLite; raw + normalized)    │
│ Worktree manager (git) · File watcher (notify) · Checkpoints           │
│ Registries: settings · commands · keybindings · node types · apps      │
│ App data stores · Memory store · Config loader (layered) · Keychain    │
│ Usage/cost tracker · Jev client (HTTP; shadow mode + decision ledger)  │
└───────────────▲───────────────────────────────────────────────────────┘
                │ Local socket (Unix socket / Windows named pipe), local-only
┌───────────────┴──────────────────────────────────┐
│ clerse-mcp (Rust, thin bridge; one server)       │
│ tools: memory · settings · app data (app_get/…)  │
└───────────────▲──────────────────────────────────┘
                │ stdio MCP (each harness launches its own copy)
          claude / codex sessions
```

**Deployment shapes (same core, different hosts):**
- MVP: `clerse-core` embedded in the Tauri process; frontend uses the Client API over Tauri IPC. `clerse-mcp` reaches the core over a local socket (only processes on this machine can connect).
- Later: `clersed` daemon (core + WebSocket server) on the laptop or an always-on box; desktop, web, and mobile clients connect to it. Requires pairing, auth, and TLS before any non-localhost exposure.

### Tech stack
- Desktop: Tauri 2 (thin shell over `clerse-core`)
- Rust: tokio, serde/serde_json, schemars (JSON Schema export), rusqlite (or sqlx), notify, portable-pty, ts-rs (or tauri-specta, only in the shell crate), keyring, directories (platform paths)
- Frontend: React + TypeScript + Vite, React Flow (canvas), xterm.js (optional raw terminal view)
- MCP server: Rust (`rmcp`, official Rust SDK), one server `clerse-mcp`. Fallback: TypeScript on Bun if `rmcp` falls short (checked Week 5)
- JS tooling: Bun (package manager + scripts; dev/build only, the frontend doesn't run on it)
- Dev OS: Linux. CI: Linux + macOS + Windows (GitHub Actions matrix)

## 6. Core data model

### Normalized events (declared in Rust, TS generated)

```rust
struct Event {
    id: Uuid,
    session_id: SessionId,
    turn_id: Option<TurnId>,
    ts: DateTime<Utc>,
    harness: Harness,          // Claude | Codex | Replay
    kind: EventKind,
    raw: serde_json::Value,    // original harness payload, always kept
    schema_version: u16,
}

enum EventKind {
    SessionStarted { harness_session_id: String, cwd: PathBuf, profile: ProfileId },
    TurnStarted { prompt: String, context_bundle: Option<BundleId> },
    MessageDelta { text: String },
    MessageComplete { text: String },
    ToolCall { call_id: String, name: String, input: Value },
    ToolResult { call_id: String, output: Value, is_error: bool },
    FileEdit { path: PathBuf, change: FileChange },
    PermissionRequest { request_id: String, tool: String, input: Value },
    PermissionResolved { request_id: String, allowed: bool },
    CheckResult { command: String, passed: bool, summary: String },
    Usage { input_tokens: u64, output_tokens: u64, cost_usd: Option<f64> },
    TurnComplete { checkpoint: Option<GitSha> },
    Error { message: String, recoverable: bool },
    SessionEnded { reason: String },
}
```

### Key entities
- **Profile**: account identity (e.g. `personal`, `work`) → `CLAUDE_CONFIG_DIR`, codex home, allowed env.
- **Session**: one harness conversation. Owns a worktree. Stores `harness_session_id`. **The harness owns the transcript; Clerse stores normalized events + pointers.**
- **Turn**: prompt → response cycle inside a session. May end with a git checkpoint.
- **Branch**: edge from (session, turn) → new session. Same-harness = real fork; cross-harness = new session seeded with a context bundle (UI must show the difference).
- **Context bundle**: selected nodes → summaries + files + diffs, with token estimate shown before send. Node summaries cached.
- **Node**: canvas element. Types: session (expandable to turns), quick-question, app panel, settings, diff.

## 7. Key decisions (defaults — revisit only with reason)

| # | Decision | Default |
|---|---|---|
| D1 | Transcript source of truth | Harness owns it; Clerse keeps normalized + raw event log and harness session ID. Import sessions started outside Clerse. |
| D2 | Canvas node granularity | Node = session, expandable to turns. Branches are edges between sessions. |
| D3 | Branching files | Auto-commit a git checkpoint after every turn that edits files. Branch = new worktree from that checkpoint. |
| D4 | Claude adapter | Start with headless `claude -p` stream-json from Rust. Add Agent SDK sidecar only if permission callbacks / forking require it. |
| D5 | Adapter drift | Store raw events, pin CLI versions, contract tests against recorded fixtures. |
| D6 | Generated config files | Only write inside marked regions (`<!-- clerse:begin --> … <!-- clerse:end -->`) or separate imported files. Never clobber hand-written text. |
| D7 | Memory trust | Every memory entry records provenance (session, harness, source). Only the user marks entries trusted. Show what was recalled per turn. |
| D8 | Config layering | defaults < user (`clerse.toml`) < profile < project (`.clerse/`) < session. UI shows which layer set each value. |
| D9 | Core/UI boundary | `clerse-core` has no Tauri or UI dependency. Every capability is a command in the Client API; the frontend never reaches the core any other way. |
| D10 | Schemas | Rust types are the source; generate TypeScript (ts-rs/specta) and JSON Schema (schemars) so future non-TS clients (e.g. Kotlin) can codegen. |
| D11 | Platform paths & binaries | Use `directories` crate for data/config paths; resolve `claude`/`codex` per platform (Windows `.cmd` shims, WSL) via one resolver module; never shell out through a hard-coded shell. |
| D12 | Identifiers & time | UUIDv7 IDs, UTC timestamps, and an `updated_at` on every mutable record, so future sync (last-write-wins or CRDT) is possible without migration pain. |
| D13 | App data | Each skill app owns its state in its own tables/files with a JSON Schema, accessed via app tools and the Client API — never only through an agent transcript. |
| D14 | Skill app shape | Skill app = skill (procedure) + manifest (data schema, commands, settings) + UI panel. The core owns app data; agents use generic validated tools (`app_get` / `app_update`) through `clerse-mcp`. No per-app MCP servers. MCP Apps compatibility is future scope. |

## 8. Features & acceptance criteria

**F1 Harness adapters**
- Codex and Claude sessions start, stream, resume after restart, and surface permission requests as UI prompts.
- Replay adapter drives the whole UI from a fixture file with zero quota use.
- Per-session profile selection; child env scrubbed per §3.

**F2 Canvas**
- Sessions render as nodes; expand to turns.
- Branch from any turn (respecting D3). Quick-question node from hooked context.
- All canvas actions are commands with default keybindings.

**F3 Worktrees & diffs**
- One worktree per session; live diffs attributed to the turn that produced them; accept/reject/merge from canvas.
- Per-session check command (tests/lint) → pass/fail badge on node.
- Worktree cleanup command; warn on disk usage.

**F4 Shared memory (memory tools in `clerse-mcp`)**
- Tools: `remember`, `recall`, `summarize`, `list`, `forget`. Markdown + SQLite storage.
- `clerse-mcp` registered with both harnesses. Fact saved from Claude is recallable from Codex.
- Provenance + trust flag per D7.

**F5 Settings, commands, keybindings (settings tools in `clerse-mcp`)**
- Registry entry per setting: key, type, default, allowed values, description, scope, related, affects, `safety: bool`.
- Tools: `search_settings`, `explain`, `preview_change`, `apply_change`, `revert`, `list_keybindings`, `find_conflicts`.
- Asking "how do I make X" opens a settings node: relevant settings, current values, source layer, suggested values, live controls, undo history.
- Safety settings are view/explain-only for agents.

**F6 Skill apps (per D14)**
- An app manifest registers a data schema, commands, keybindings, settings, and a panel (node type). Panels render in canvas nodes.
- Agents read/write app data only through `app_get` / `app_update` in `clerse-mcp`, validated against the app's schema.
- Settings node is built on this system (dogfood). Trellis is the second app: skill + progress schema + mastery map + MCQ card.

**F7 Config compiler**
- One source (`clerse.toml` + `.clerse/`) → CLAUDE.md, AGENTS.md, MCP configs for each harness, respecting D6.

**F8 Jev decision layer (shadow mode)**
- Decisions: model/effort routing at task/branch start (never mid-conversation, to preserve prompt cache), skill routing, update urgency triage, settings lookup.
- Ledger records decision, confidence, and actual outcome. No decision is acted on in MVP.

**F9 Observability**
- Usage and cost per profile and session. Structured run record per turn (actions, checks, uncertainties).

## 9. Repo layout (proposed)

```
clerse/
├─ CLAUDE.md                  # lean agent rules (links here)
├─ AGENTS.md                  # same rules for Codex (generated region later)
├─ Cargo.toml                 # Rust workspace
├─ crates/
│  ├─ clerse-core/            # ALL logic; no tauri dependency
│  │  └─ src/
│  │     ├─ api/              # Client API: commands, event stream, transport trait
│  │     ├─ supervisor/       # process lifecycle, concurrency limits
│  │     ├─ adapters/         # codex.rs, claude.rs, replay.rs, resolve.rs (binary lookup)
│  │     ├─ events/           # schema, normalizer, event log
│  │     ├─ registry/         # settings, commands, keybindings
│  │     ├─ config/           # layered loader, hot reload
│  │     ├─ apps/             # app manifests + app data stores
│  │     ├─ git/              # worktrees, checkpoints
│  │     ├─ watch/            # file watcher
│  │     └─ store/            # SQLite
│  ├─ clerse-desktop/         # Tauri shell: window, Tauri IPC transport → clerse-core
│  ├─ clerse-schema/          # generates TS + JSON Schema into /schema
│  ├─ clerse-mcp/             # MCP server: thin bridge to core over local socket
│  └─ clersed/                # (later) daemon: core + WebSocket transport
├─ schema/                    # generated JSON Schema (committed)
├─ ui/                        # React frontend (package.json, Vite/TS config live here)
│  └─ src/  canvas/  panels/  transcript/  diff/  palette/  bindings/ (generated)
├─ apps/                      # skill apps: skill + manifest + panel (e.g. trellis/)
├─ fixtures/                  # recorded harness streams for replay + contract tests
└─ docs/
   ├─ PRD.md                 # this file
   ├─ decisions/              # ADRs (one per decision change)
   └─ notes/                  # e.g. t3code-adapters.md
```

## 10. Six-week plan

End every week with a 30-minute harness retro: any mistake an agent made twice becomes a CLAUDE.md rule, hook, or test.

Week 1 · Sep 22–28
- [ ] Spec: this PRD, lean CLAUDE.md/AGENTS.md, `docs/notes/t3code-adapters.md` (how T3 Code drives Claude/Codex)
- [ ] Core: Cargo workspace (`clerse-core` with no Tauri dep, thin `clerse-desktop` Tauri shell); Client API + transport trait with Tauri IPC impl
- [ ] Core: event, settings, command registries; generated TS types + JSON Schema
- [ ] Harness: replay adapter + fixture format; raw + normalized event log (UUIDv7, UTC)
- [ ] Harness: Codex app-server adapter, prompt streams into transcript

Week 2 · Sep 29–Oct 5
- [ ] Harness: Claude adapter (headless stream-json; SDK sidecar only if needed); per-platform binary resolver
- [ ] Core: SQLite persistence, session resume, permission prompts, session import from CLI stores
- [ ] Supervisor: process cleanup on crash/exit, per-profile concurrency limits
- [ ] Accounts: profiles (`CLAUDE_CONFIG_DIR`, scrubbed env), API-key fallback via keychain
- [ ] CI: GitHub Actions build + test on Linux, macOS, Windows
- [ ] Spike: does Claude Code Remote Control work with Clerse-launched (headless vs PTY) sessions? Record result in `docs/notes/`

Week 3 · Oct 6–12
- [ ] Canvas: session nodes expandable to turns, branch edges (cut polish if behind)
- [ ] Canvas: context hooking → quick-question node, token estimate before send
- [ ] Commands: all canvas actions via command registry, default keybindings, palette

Week 4 · Oct 13–19
- [ ] Git: worktree per session, per-turn checkpoints, branch-from-checkpoint
- [ ] Diffs: file watcher, live diffs attributed to turns, accept/reject/merge
- [ ] Verification: per-session check command, pass/fail badge

Week 5 · Oct 20–26
- [ ] Spike (30 min, first): can `rmcp` do what `clerse-mcp` needs? If not, fall back to TypeScript on Bun
- [ ] MCP: `clerse-mcp` (Rust) + core local socket; memory tools with provenance + trust, registered with both harnesses
- [ ] Apps: app manifest + `app_get` / `app_update` tools; panels in canvas nodes
- [ ] Settings node (first app): search, explain, source layer, edit, undo; safety settings user-only
- [ ] Trellis app panel; config compiler with marked regions

Week 6 · Oct 27–Nov 2
- [ ] Jev: shadow-mode routing, skill routing, triage, settings lookup + decision ledger
- [ ] Observability: usage/cost per profile and session; run records
- [ ] Hardening: crash recovery, orphan cleanup, CLI version pinning + contract tests
- [ ] Ship: README, 5-minute demo, "how I built this with agents" write-up
- [ ] Resume, personal site, GitHub: update
- [ ] Stretch: scheduled tasks, LeetCode app

**MVP demo (definition of done):** branch a Claude conversation, hook three nodes into a Codex quick question, review both agents' diffs and merge, run a Trellis session that remembers progress, ask "what's bound to Ctrl-B and how do I change it" and change it from the settings node. All in ~5 minutes.

## 11. Risks

| Risk | Mitigation |
|---|---|
| Canvas scope creep | Timebox Week 3; mechanics before visuals |
| Claude integration/policy changes | All Claude code behind one trait; headless / SDK / PTY / API key swappable by config |
| CLI output format drift | Raw event storage, pinned versions, fixture contract tests |
| Async Rust complexity | Keep supervisor small; heaviest review focus; integration tests with replay adapter |
| Memory prompt-injection spread | Provenance, trust flags, per-turn recall visibility |
| Quota burn during dev | Replay adapter is the default in dev and tests |
| Tauri/UI coupling blocks daemon/mobile later | D9: core has no Tauri dep; enforced by workspace structure and CI |
| Linux-only assumptions | D11 + three-OS CI matrix from Week 2 |

## 12. Open questions

- React Flow vs tldraw for the canvas (decide by end of Week 1 with a 1-hour spike each).
- rusqlite vs sqlx.
- ts-rs vs tauri-specta (specta must stay in the shell crate only if chosen).
- Jev pricing/limits for personal use; confirm API access before Week 6.

## 13. Future scope (not in MVP — but MVP must not block it)

Each item lists what must be true in the MVP so it stays cheap later.

**F-1 · macOS and Windows desktop product**
- Later: signed/notarized builds (Apple Developer account, Windows signing), Tauri updater, installers via `tauri-action`.
- MVP guardrails: three-OS CI; D11 path/binary rules; `keyring` for secrets; no Linux-only APIs outside `#[cfg]`-gated modules with stubs for other OSes.

**F-2 · Headless daemon (`clersed`) on an always-on machine**
- Later: core runs on a home server/VPS so sessions, scheduled tasks, and memory survive the laptop sleeping; desktop connects remotely.
- MVP guardrails: D9; all Client API messages serializable (serde) and transport-agnostic; no in-process shortcuts (e.g. passing Rust handles or closures to the UI).

**F-3 · Remote and mobile clients**
- Interim: use Claude Code Remote Control (`claude remote-control` / `/rc`) and Codex remote-control for emergencies. These mirror one harness session only; the computer must be on and awake.
- Later: a Clerse client (web or mobile) showing all sessions, accounts, pending approvals, and triaged alerts. Requires device pairing, auth, TLS/tunnel (e.g. Tailscale); exposing agent control remotely = remote code execution surface.
- MVP guardrails: permission requests are first-class events with IDs resolvable from any client; D9/D10.

**F-4 · Mobile companion for non-AI app data (Kotlin / Compose Multiplatform, or a PWA first)**
- Later: view and edit skill-app data (todo lists, Trellis progress, LeetCode stats) without any agent; agent actions only via remote control in emergencies.
- MVP guardrails: D10 JSON Schema export (Kotlin codegen), D12 IDs/timestamps for future sync, D13 app data independent of agents.
- Open: local-first sync (SQLite copy + last-write-wins, or CRDT such as Automerge) vs always-on server.

**F-5 · Distributable product**
- Later: other users install Clerse. Provider subscription policy is volatile; API keys and multiple providers become first-class, not fallbacks. Never bundle agent CLIs; users install and log in themselves. Choose a license early.
- MVP guardrails: billing path swappable per session (§3); no assumptions that there is exactly one user or one machine in stored data.

**F-6 · More harnesses, agent mailboxes, scheduled tasks, Jev acting (not just shadow)**
- MVP guardrails: adapter trait covers Codex, Claude, and Replay cleanly (a third real harness should be one new file); scheduled runs will reuse headless session start; Jev decisions already logged in a ledger with outcomes.

**F-7 · Skill apps as MCP Apps**
- Later: expose apps as MCP Apps so their panels work in other MCP clients (Claude Desktop, etc.).
- MVP guardrails: D14 keeps app data, schema, and panel separate, so an MCP App wrapper can be added per app without changing the core.
