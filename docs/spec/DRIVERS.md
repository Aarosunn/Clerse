# Drivers: Claude Code, Codex and Antigravity

Research and proposal of 2026-12-21: what must change so that a chat can run on another account or another agent CLI. The v0.2.0 run built most of it since.

**Where it stands (2026-12-22).** The table says what Claude and Codex do now. Sections 1 to 5 are the proposal as it was written: "Today" there means 2026-12-21, before the run. Where the proposal and the code differ, the code and its ADR win.

- Built: the driver interface (`Session` in `crates/clerse-daemon/src/drivers/mod.rs`, which also says how to add a CLI), accounts (ADR 0025), Codex chats (ADR 0029), Antigravity chats, basics only (ADR 0035, which says what a real turn has proven), agents and background shells as records (ADR 0026), `spawn_agent` (ADR 0031), usage per account (ADR 0033).
- Recorded with the real CLIs: Codex in `dev/fixtures/codex/` (its `README.md` says what each file shows and what is missing), Claude's interrupt, own turns and forwarded agents in `dev/fixtures/claude/`, agy's start, one turn and the end without quota in `dev/fixtures/agy/`.
- What the recordings showed differently from the text below: Codex saves a folder it opens as trusted in the user's config; it asks questions in normal mode as an `agentMessage` with `questions`, and the turn then ends; `gpt-6-luna` keeps no plan list; its interrupt leaves a running command alive in the background; an ephemeral fork needs `excludeTurns: true`. A running Claude takes an interrupt, another mode and another model without a restart, sends its thinking as text only with `--thinking-display summarized`, and starts a paid turn by itself when a background shell ends.

**What is built for Claude and Codex** (§ = the proposal's section below)

| § | Feature | Now |
|---|---|---|
| 4.1 | Text, thinking | Both stream and are kept in the reply (`content.thinking`, ADR 0025). The app does not show the thinking yet |
| 4.1 | Tool rows, diffs | Every tool call has a `kind` and the UI draws by it; an edit can hold several files |
| 4.1 | Live command output | Codex; Claude sends it at the end |
| 4.2 | Questions, plan | Both. A Codex question in normal mode ends the turn; the answer is the next message |
| 4.3 | Permissions | Auto and Bypass only; Bypass holds for the CLI it was picked for (ADR 0023). Codex Auto = sandbox, and you get a card when something has to leave it (ADR 0029). "Always allow" is per CLI |
| 4.4 | Stop | The CLI's own stop; the process is killed only if it does not answer (Claude 3 s, Codex 6 s) |
| 4.4 | Steer | Not offered. Used once: to pass on the words of a deny to Codex |
| 4.5 | Retry, edit, branch | A fork at the right point; if that fails, the history as text |
| 4.5 | Another account in a chat | The history as text, at most 300,000 bytes, with one line per tool call. The chat says how many older messages did not fit |
| 4.5 | `/compact` | Claude: sent as text. Codex: its own call. Antigravity: not available |
| 4.6 | Slash commands, skills | Claude's own list. Codex: only Clerse's commands and `/compact`; its skills are not listed |
| 4.6 | Instruction files | No notice when a folder has only `CLAUDE.md` and the chat runs on Codex |
| 4.6 | Attachments | Text and images on both |
| 4.7 | Side question | Both, without approvals, on the account of the newest message; on Codex read-only and without MCP servers |
| 4.7 | Agents, `spawn_agent` | Both (ADR 0026, 0031) |
| 4.7 | Background commands | Both, with output and Stop (ADR 0026, 0029) |
| 4.8 | Models and efforts | Per account (`account.list`). Both come from the CLI: Claude is asked when somebody looks (ADR 0025), Codex says them once a chat opens. Another model or effort starts a new Claude process |
| 4.8 | Limits, context | Per account, asked for when somebody looks (ADR 0033). Codex gives totals only |
| 4.8 | Cost | Claude in dollars; Codex: unknown, tokens only |
| 4.8 | Process pool | Claude: one process per chat or branch; Codex: one per account. Idle ones share 4096 MB for at most 3600 s |

**How to read the marks.** **[V]** = verified: read in the installed CLI's own output, its official docs, or our code. **[U]** = unverified when this was written; the test is named (T1, T2...). No prompt had been sent to any model then, so **[V] means "documented or declared", not "seen running"**; §6 says which tests ran since.

| CLI | Version (from `--version`) | How Clerse would drive it |
|---|---|---|
| Claude Code | 2.1.354 (our fixtures: 2.1.332-2.1.339) | `claude -p`, stream-json, as today |
| Codex | 0.179.0-alpha.5.1, at `/usr/lib/chatgpt/resources/codex` | `codex app-server`: JSON messages over stdin/stdout |
| Antigravity | 1.6.0, `/usr/bin/agy` | `agy acp`: same idea, using the open Agent Client Protocol (ACP) |

Words used here: a **driver** is the code that talks to one CLI. An **account** is one sign-in of that CLI. A **native session** is the CLI's own saved conversation (Codex calls it a thread). A **turn** is one message and everything the agent does until it stops.

## 1. Conclusions

**All three can be driven properly.** Codex and agy each have an interactive interface that streams text, asks for permission and accepts a stop. Their simpler one-shot modes do not work for us: `codex exec` and `agy -p` cannot show a permission card [V: [Codex non-interactive](https://learn.chatgpt.com/docs/non-interactive-mode.md), [agy headless](https://antigravity.google/docs/cli/headless)].

**Free (it is ours, no driver involved).** Hub, canvas, sections, Views, notes, collections, undo, archive, chain links, `@` files, chat titles, the queue tray, hiding and editing replies, and the branch drawing.

**Easy (the CLI gives it, we translate).** Text, thinking, tool rows, diffs, stop, plan (Codex), limits, model list, images, skills, `/compact`.

**Hard.**
1. **Permissions mean different things.** Claude asks per tool. Codex and agy run commands inside a sandbox and ask mostly when a command must leave it. The same card, and the same "always allow", then carry more risk (§4.3).
2. **Switching a chat to another driver loses detail.** We replay the history as plain text: tool calls as one line each, without their output, and attached text cut (§4.5).
3. **The process pool assumes one process per chat.** Codex and agy hold many chats in one process, so killing the process to stop one chat would stop the others (§4.8).
4. **`spawn_agent` "returns at once"** leaves a question: how does the parent get the answer? (§4.7)

**Impossible or missing today.**
- Dollar cost: Codex sends tokens only [V]. agy may send a cost; the protocol makes it optional [U, T7].
- Context breakdown by category: only Claude. The others give used and maximum [V for Codex; agy by protocol].
- Bypass on agy without a flag that our hard rules ban (§4.3).
- Live view inside agy's *native* subagents: the 1.6.0 binary does not contain ACP's `subagent_update` message, so very likely absent [U, T8]. `spawn_agent` avoids this.

**Order.** Codex came first, then agy. Why: Its protocol can be printed as types from the binary, and plan, steer, fork, limits and subagent threads are all declared in it. Bypass is a normal setting. agy has more unknowns: T7, T8, T9 and the Bypass problem. For agy first: Google's terms allow this use in plain words, and an ACP driver could serve other agents later. Against Codex: its help calls `app-server` "[experimental]", and the installed binary is an alpha that ships with the desktop app.

**Terms of use.**
- **agy**: wrapping the unmodified CLI in another UI through ACP is explicitly allowed. Reusing its sign-in tokens is forbidden [V: [terms](https://antigravity.google/terms), [FAQ](https://antigravity.google/docs/faq)].
- **Claude**: users may sign in to the unmodified binary with their own subscription [V: [legal page](https://code.claude.com/docs/en/legal-and-compliance.md)]. Nothing found about using two accounts side by side for more quota [U]; `docs/plans/ideas.md` already warns against automatic switching.
- **Codex**: the docs present app-server as the way to build rich clients [V: [app-server](https://learn.chatgpt.com/docs/app-server.md)]. No sentence found that allows or forbids a ChatGPT plan inside a third-party app [U].

**One conflict to know about.** The request names four modes (Ask/Plan/Auto/Bypass). **ADR 0023 (built) keeps only Auto and Bypass**, and the artifact's mode pill shows only those two. This document follows the ADR and also lists how Ask and Plan would map, in case they return.

## 2. Capability table

"Text" = we would send the command as normal message text.

| Feature | Claude (today) | Codex app-server | agy acp |
|---|---|---|---|
| Streaming text | yes | yes | yes |
| Thinking | sent; we drop it | yes (summary) | yes |
| Tool rows, live output | yes / no live output | yes / yes | yes / yes |
| File diffs | hunks | unified diff | old + new text |
| Permission cards | yes | yes | yes |
| Deny with a reason | yes | no field; send text after | no field; send text after |
| Auto | yes | yes, two ways | yes, needs OS sandbox |
| Bypass | yes | yes | only by a banned flag |
| Ask / Plan (removed, ADR 0023) | yes / yes | read-only sandbox / experimental | `default` / `plan` |
| Change mode or model without restart | [U, T3] | yes, per turn | yes |
| Questions with options | yes | experimental; maybe Plan only [U, T5] | yes, as forms |
| Plan checklist | TaskCreate / TaskUpdate | full list each time | [U, T7] |
| Stop, keep the session | stop yes, session not kept yet | yes | yes |
| Message mid-turn (steer) | CLI queues it; unused | yes | yes |
| Fork at an older point | yes, message | yes, turn | yes, turn, vendor field |
| `/compact` | text | method | text [U]; refused by Clerse (ADR 0035) |
| Context used / breakdown | yes / yes | yes / no | yes / no |
| Slash command list | yes | no (skills only) | yes |
| Skills | yes | yes, own list | yes |
| MCP servers | yes | yes | yes |
| Instruction file | CLAUDE.md | AGENTS.md | AGENTS.md, GEMINI.md |
| Images / PDF | yes / yes | yes / no input type | yes / yes |
| Limits | 5 h, week | windows, any length | `agy usage --json` |
| Cost in dollars | yes | no | [U, T7] |
| Native subagents | full text, whole messages (a flag) | real child threads, deltas | hidden [U, T8] |
| Resume after restart | yes | yes | yes |
| Many sessions per process | no | yes | yes |
| Second account | `CLAUDE_CONFIG_DIR` | `CODEX_HOME` | [U, T10] |

Sources, unless a section says otherwise. Codex: `codex app-server generate-ts --out DIR --experimental` plus the app-server docs. agy: `agy acp --help`, `agy changelog`, [ACP page](https://antigravity.google/docs/cli/acp), [ACP v1 spec](https://agentclientprotocol.com/protocol/v1/prompt-turn.md). Claude: our code and `claude --help`.

## 3. The driver interface

**Idea.** The turn code stops reading Claude's lines. It receives a small set of neutral events and sends a small set of commands. Each driver translates. Codex and agy need two layers: a *connection* (one process, one account) that holds many *sessions*. Claude's connection simply holds one session.

```rust
// Sketch, not final Rust.
trait Driver {                              // one per CLI
    fn connect(&self, account: &Account) -> Connection;
    fn probe(&self, account: &Account) -> Probe; // models, efforts, limits, signed in?
}
enum Command {
    Open(OpenHow),       // New | Resume(id) | Fork { id, at: ResumePoint }
    Send(Vec<Input>),    // text, image, pdf, skill
    Steer(Vec<Input>), Interrupt, Compact, Close,
    Answer(AskId, Reply),     // allow, deny, or answers to a question
    Set { model, effort, mode },
}
enum DriverEvent {
    Opened { native_id, model },
    Text(String), Thinking(String),
    ToolStart { id, kind, name, input }, ToolOutput { id, text },
    ToolEnd { id, ok, output, patch },
    Ask(Permission | Question), AskGone(AskId),
    Plan(Vec<Step>),          // always the whole list
    Context { used, max, categories: Option<..> },
    Limits(Vec<Window>), Commands(Vec<SlashCommand>),
    Child { child_id, event },          // a native subagent
    ResumeAt(ResumePoint),              // where a fork may start
    TurnEnd { reason, tokens, cost: Option<f64> },
    Unknown,                            // ignored, never fatal
}
struct Capabilities {
    thinking, steer, questions, live_settings, plan, images, pdf: bool,
    modes: Vec<Mode>, stop: Native | KillProcess,
    fork: Message | Turn | None, compact: Method | Text | None,
    context: Full | TotalsOnly, cost: bool,
    native_agents: None | Summary | Full, host_tools: Mcp | Dynamic,
}
```

`kind` is one of command, edit, read, search, web, agent, question, other. The UI draws by `kind` and prints `name`.

**Checked against all three:**

| Command / event | Claude | Codex | agy |
|---|---|---|---|
| Open | `--resume`, `--fork-session`, `--resume-session-at` | `thread/start`, `resume`, `fork` | `session/new`, `resume`, `fork` |
| Send | stdin user line | `turn/start` | `session/prompt` |
| Steer | user line mid-turn [U, T3] | `turn/steer` | a second `session/prompt` |
| Interrupt | control request (ADR 0009) | `turn/interrupt` | `session/cancel` |
| Answer | `control_response` line | JSON reply to the request | JSON reply to the request |
| Set | restart with new flags | fields on `turn/start` | `session/set_config_option` |
| Text | `stream_event` | `item/agentMessage/delta` | `agent_message_chunk` |
| ToolStart / End | `tool_use` / `tool_result` | `item/started` / `item/completed` | `tool_call` / `tool_call_update` |
| ResumeAt | message uuid | turn id | `messageId` |
| TurnEnd | `result` | `turn/completed` | the reply to `session/prompt` |

What it does not hide: Codex and agy can ask twice for one tool call, so an ask needs its own id, not the tool's id. A Codex file approval carries no diff; the driver must keep the diff from the earlier `item/started` [V].

The trait arrived with Codex: `Session` and `AnySession` in `drivers/mod.rs`, events in `drivers/event.rs`.

## 4. Changes per feature

"Today" pointers are under `crates/clerse-daemon/src/` unless they start with `crates/` or `docs/`.

### 4.1 Talking: text, thinking, tools, diffs

**Streaming text.** *Today:* `parse_block_delta` (`drivers/claude/parser.rs`) becomes `assistant_delta`. *Change:* the new drivers send the same event. Protocol and UI: nothing.

**Thinking.** *Today:* not parsed; `CliEvent` (`drivers/claude/parser.rs`) has no thinking event. *Codex:* `item/reasoning/summaryTextDelta`, and raw `textDelta` where the model supports it. *agy:* `agent_thought_chunk`. *Change:* new event `thinking_delta`, and one collapsed row in the UI. If a driver sends none, there is no row.

**Tool rows.** *Today:* the UI recognises Claude's names ("Bash", "Edit"...) in `crates/clerse-ui/src/derive/items.rs` and `derive/windows.rs`. This is the main place where the UI is tied to Claude. *Codex:* typed items: `commandExecution`, `fileChange`, `mcpToolCall`, `webSearch`. *agy:* `tool_call` with a `kind` (read, edit, execute, search, fetch, other). *Change:* add `kind` to tool events and match on it; for old rows without it, derive it from the name. Unknown kinds use the existing plain row.

**Diffs.** *Today:* `patch_hunks` (`drivers/claude/parser.rs`) reads Claude's ready-made hunks. *Codex:* a unified diff per file; one item may hold several files. *agy:* path, old text, new text; we compute the hunks. *Change:* each driver produces our `PatchHunk`, and one tool row must accept several files.

**Command output while running.** Codex streams it (`item/commandExecution/outputDelta`). agy updates the tool call. Claude sends it at the end. *Change:* optional `tool_output` event; without it the row waits, as today.

### 4.2 Questions and plan

**Questions to the user.** *Today:* `AskUserQuestion` arrives as a permission request (`is_interactive`, `control/permissions.rs`). *Codex:* `item/tool/requestUserInput`: 1-3 questions with options. It is experimental, and the switch for using it in normal mode is "under development", off [V: `codex features list`]. *agy:* `elicitation/create` forms, if we announce support at start. *Change:* a neutral `Question` ask. *Without it:* the agent asks in plain text and the user replies normally.

**Plan checklist.** *Today:* built from TaskCreate and TaskUpdate (`features/plan.rs`). *Codex:* `turn/plan/updated` sends the whole list with the same three states. *agy:* ACP has a `plan` update that also sends the whole list; whether agy uses it is unknown [U, T7]. *Change:* the driver sends the whole list, and Claude's driver does its own merging. *Without it:* the plan box stays hidden.

### 4.3 Permissions

*Today:* every request goes through `on_request` (`control/permissions.rs`) and `respond`. `allow_line` and `deny_line` write Claude's own format. *Change for all:* move those two into the driver, so that the bridge only decides allow or deny.

| Mode | Claude | Codex | agy |
|---|---|---|---|
| **Auto** | `auto`: a classifier approves safe actions | sandbox `workspace-write` + approval `on-request` | mode `auto` |
| **Bypass** | `bypassPermissions` | `danger-full-access` + `never` | only `--dangerously-skip-permissions` |
| Ask (removed) | `manual` | `read-only` + `on-request` | `default` |
| Plan (removed) | `plan` | `collaborationMode: plan`, experimental | `plan` |

Details that matter:
- **Codex Auto has two forms.** (a) Commands run freely inside the sandbox, and leaving it shows *you* a card. (b) `approvalsReviewer: "auto_review"`: a second model decides instead. (b) is closer to Claude's Auto; (a) is more predictable and keeps every approval in our bridge. Recommendation: (a).
- **agy Auto** needs the OS sandbox and a personal account; otherwise agy uses `default` [V: [modes](https://antigravity.google/docs/cli/modes)]. The daemon must read back the mode and show the real one. It must also set the mode on every session, because the user's own agy settings would otherwise leak in.
- **agy `default` is not a strict Ask**: commands inside its sandbox may run without a card [V: [permissions](https://antigravity.google/docs/permissions)]. Allow rules saved in agy's own settings also apply without a card.
- **agy Bypass.** Its only route is a process flag that the hard rules ban by name. Options: no Bypass on agy; an ADR that allows this flag only when the user picks Bypass; or the bridge answers "allow" itself (against ADR 0013). Recommendation: leave Bypass out at first.
- **"Always allow" is dangerous if copied.** Rules are stored as (project, tool name) (ADR 0012). On Claude, "always allow Bash" skips a card. On Codex, a card in Auto usually means "leave the sandbox"; on agy, that its own safety check did not clear a command outside the sandbox. The same rule would approve *every* such case. Rules must include the driver. Always answer "once" to the CLI and keep the memory on our side.
- **Codex project trust.** `thread/start` can save the folder as trusted in the user's Codex config. The switch that prevents it is documented in the Codex repo but absent from the schema of the installed version [V]. What it writes in our case: [U, T4].

### 4.4 During a turn: stop, queue, steer

**Stop.** *Today:* the CLI's own interrupt, and after 3 s the process group is killed (`Session::interrupt`, ADR 0009); a stopped session is kept. *Codex:* `turn/interrupt`; the thread stays usable. *agy:* `session/cancel`, which also stops its subagents and background tasks. *Change:* use the native stop. Kill the process only if it does not answer in a few seconds, and then mark every other chat in that process as interrupted.

**Queue.** *Today:* ours. Enter while busy adds to the tray, and it is sent when the turn ends. *Change:* nothing. Codex has its own experimental queue; do not use it, or there would be two sources of truth.

**Steer (send now, mid-turn).** *Codex:* `turn/steer` needs the current turn id and may refuse (`activeTurnNotSteerable`). *agy:* a second prompt while the first runs. *Claude:* the docs describe queued mid-turn messages; the exact behaviour over our stdin is [U, T3]. *Change:* none needed now. If wanted later, add a "send now" action on a queued message, shown only with the `steer` capability. The DAG must then store a user message *inside* a turn, which it cannot do today.

### 4.5 History: retry, edit, branch, switch, clear, compact

**Retry and edit.** *Today:* `resend_turn` (`execution/start.rs`) makes a sibling and resumes at the parent's saved uuid. The new turn takes the old one's place in the window and `turn.restore` swaps them back (ADR 0024). *Codex:* `thread/fork` with `lastTurnId` or `beforeTurnId`. *agy:* `session/fork` with the vendor field `_meta.jetbrains.air.fork.messageId`, which cuts after the whole turn [V: changelog 1.5.28]. *Change:* store a neutral resume point per reply. *If the fork fails:* start fresh and replay from the DAG, as today. Files on disk are never rolled back by any of them.

**Branches.** Ours, with the same fork call. A turn still in progress cannot be the fork point on Codex [V]; agy: [U, T9].

**Switching account or driver in a chat.** `plan_resume` (`execution/history.rs`) resumes only on the account that made the session; otherwise the chain goes as text, with one short line per tool call ("[tool] edited src/a.rs"), or the new agent would not know what was done. It is trimmed to one budget that fits every model (ADR 0025).

Switching back later can resume the old native session, but it lacks the turns made elsewhere. The simple, correct rule: always replay after a switch. A replay costs a full uncached read; the artifact's cache hint in the picker already shows this.

**/clear.** *Today:* ours: a new session and a new epoch (`features/clear.rs`, ADR 0015). *Change:* nothing for the chat. The 7-day cleanup only knows Claude's default transcript folder, so it must use the account's folder. For the others, Codex has `thread/delete` and agy has `agy conversations clean`; skip both at first.

**/compact.** *Today:* sent as text. *Codex:* `thread/compact/start`. *agy:* it lists a command of that name, but nobody has seen it work over ACP, so it is not offered and the daemon refuses it. *Change:* the driver decides.

### 4.6 Input: commands, skills, MCP, instructions, files

**Slash commands.** *Today:* the list comes from Claude's init line (`features/commands.rs`); the UI has fixed "native" and "terminal only" lists (`crates/clerse-ui/src/chat/slash.rs`). *agy:* `available_commands_update`. *Codex:* no list. *Change:* the fixed lists move behind the driver. Our own commands (`/clear`, `/model`, `/effort`, `/context`, `/usage`) work everywhere. For Codex, show ours, `/compact` and its skills.

**Skills.** *Codex:* `skills/list`; a skill is sent as `$name` plus a skill input block. *agy:* reads `.agents/skills/`. *Change:* the driver turns `/name` into the native form. Skills in `.claude/skills/` are not shared automatically. Do not copy files for the user.

**MCP servers.** Each CLI loads its own config, and that keeps working. *Change:* nothing, except for `spawn_agent` (§4.7).

**Project instruction files.** Claude reads CLAUDE.md, and AGENTS.md only when there is no CLAUDE.md. Codex reads AGENTS.md; its `project_doc_fallback_filenames` setting can name CLAUDE.md; limit 32 KiB [V: [docs](https://learn.chatgpt.com/docs/agent-configuration/agents-md.md)]. agy reads AGENTS.md, GEMINI.md and `.agents/rules/` [V: [rules](https://antigravity.google/docs/rules)]. *Consequence:* **in a project with only CLAUDE.md, Codex and agy start without the project's rules.** *Change:* show a small notice in the chat. Best fix, by the user: put the rules in AGENTS.md and make CLAUDE.md import it.

**Attachments.** *Today:* `user_content` (`drivers/claude/lines.rs`) builds text, image and PDF blocks. *Codex:* image by URL or local path; no PDF type. *agy:* images, PDF, audio, video. *Change:* the driver converts. For a PDF on Codex, pass the file path as text and say so on the chip. Notes and chain links are text we add: nothing changes.

### 4.7 Side work: btw, subagents, background shells

**btw.** *Today:* a forked one-shot with no approvals (`features/btw.rs`, ADR 0007). *Codex:* `thread/fork` with `ephemeral: true`, sandbox `read-only`, approval `never`. *agy:* `session/fork`, and the daemon refuses every request; commands inside agy's sandbox could still run. *Change:* the driver offers "ask aside". Until T9 passes, agy uses text replay for btw.

**Native subagents** (the CLI starts its own). *Today:* each is an `Agent` record with a chat of its own, made of ordinary nodes (ADR 0026, `features/agents.rs`). *Claude:* `--forward-subagent-text` gives their task, text and thinking, whole messages only. *Codex:* a child is a thread of its own whose events reach our connection unasked, deltas too [V, T4]; its task does not. *agy:* the parent's tool row only, although their permission requests are forwarded. A driver tells them as `DriverEvent::Agent`. *Without it:* the record and an empty reply. Permission cards say which agent asks.

**`spawn_agent(model, task)`** (Clerse's own tool). The daemon runs the child as a normal chat on any driver, so it streams live with everything in this document. How the tool reaches each CLI:

| CLI | Route |
|---|---|
| Claude | `--mcp-config` pointing to a small MCP server that ships with the daemon |
| Codex | the same MCP server through thread `config`, or `dynamicTools` (experimental) |
| agy | the same MCP server in `session/new`; mark it `alwaysLoad`, because agy loads MCP tools lazily |

Use the **MCP server for all three**: one piece of code, and no experimental feature. It must know which chat calls it, so the daemon gives each session a random token. Points to settle before building:
- **Getting the result back.** Either a second tool, `agent_result(id, wait)`, that the parent calls; or the daemon sends a message when the child ends, which starts a paid turn that nobody typed. Recommendation: the tool. Claude moves MCP calls over 2 minutes to the background [V], so keep waits shorter.
- **Rights.** A child must never have more rights than its parent, and Bypass must not pass down silently.
- **Limits.** `max_concurrent_turns` counts what the user starts (ADR 0008). Children have their own cap, so they never take the place of a chat. Depth 1: children cannot spawn.
- **Stop.** Stopping the parent stops its children.
- **Decision:** ADR 0031 settles all of these; SPEC §4.7 names the exception.
- **Built** for Claude (`--mcp-config`) and Codex (`mcp_servers.clerse` in the settings of each thread that a chat opens, never a side question's, which has no MCP server). No real Codex has run it yet. Not yet for agy.
- The artifact disables "message a running agent". With daemon-owned children it becomes a normal queued message.

**Background shells.** *Today:* the driver tells them (`DriverEvent::Background`), a process with one is not idle, and the Claude driver interrupts a turn the CLI starts by itself, but when an agent has ended, or while one works in the background, it tells it as a reply (`DriverEvent::Woken`, ADR 0009). *Codex:* `thread/backgroundTerminals/list` and `terminate`, experimental. *agy:* the turn stays open until ordinary background tasks finish, and later output can arrive after the turn.

### 4.8 Model, usage, cost, titles, resume, pool

**Claude's models (since 2026-12-22).** The CLI lists them with their effort levels when asked with the control request `initialize` (ADR 0025).

**Model and effort picker.** *Today:* the model is a free string (`check_model`, `execution/start/checks.rs`); effort is a fixed list (`crates/clerse-protocol/src/records.rs`). *Codex:* `model/list` gives models with their effort levels. *agy:* session options `model` and `thought_level`. *Change:* an entry = driver + account + model + its efforts, as the artifact draws it. Effort becomes a string chosen from the model's list: the Codex catalogue already has `ultra` and `persistent` [V: `codex debug models --bundled`]. The artifact's four levels for Codex and agy are sample data. If the list cannot be read, show the last saved one.

**Usage limits.** *Today:* `features/usage.rs` stores one record under `usage.claude`. *Codex:* `account/rateLimits/read` and `updated`; percent 0-100, reset time in **seconds**; ours is 0-1 and milliseconds. *agy:* `agy usage --json`, with weekly and 5-hour limits per model group; it sends no push, so it is read when somebody looks (ADR 0035). *Change:* one record per account with a list of named windows. If missing, show "no data", never 0 %.

**Cost.** *Codex:* tokens only. *Change:* cost becomes "unknown" (null) instead of 0, so that totals are not silently wrong. Show tokens for those chats. On a subscription, dollars are an estimate anyway.

**Context meter.** *Today:* `features/context.rs` asks Claude for categories. *Codex:* `thread/tokenUsage/updated`, with the window size. *agy:* `usage_update` with used and size. *Change:* categories become optional, and the popup then shows one bar.

**Session titles.** Ours, cut from the first message (`features/describe.rs`). Nothing changes; ignore the CLIs' titles. "Describe" is a one-shot on the chat's own driver.

**Resume after a crash.** The DAG survives; each driver resumes by saved id. If the id is gone, replay. A turn that was running is marked interrupted, as today. Read the saved history from our DAG, not from `session/load`, which would send it all again.

**Errors.** Codex sends typed errors (limit reached, overloaded, context full, signed out). Map them to our end reasons. For "signed out", show the command to run in a terminal. Clerse never handles a login.

**Process pool.** *Today:* one parked process per chat (`Key`, `execution/pool.rs`), up to 3, for 600 s. *Change:* the pool counts *connections* for Codex and agy: one process per account, closed when no chat used it for the idle time. Memory per process: [U, T11]. A crash of a shared process ends several turns at once, and each chat must say so. If that hurts, agy has `--process-per-session`.

**Environment.** `scrub_env` (`drivers/process.rs`) removes Claude's keys. Each driver needs its own list so that the user's own login is used: Codex `OPENAI_API_KEY`, `CODEX_ACCESS_TOKEN`; agy `GEMINI_API_KEY`, `GOOGLE_API_KEY` [names seen in docs or binary; full lists U]. The daemon sets `CLAUDE_CONFIG_DIR` or `CODEX_HOME` from the account and never opens those folders.

## 5. Protocol and database changes

**Protocol** (type, then test, then PROTOCOL.md, then review):

| Change | Why |
|---|---|
| `TurnOptions` gets `account_id`; `effort` becomes a string | picker entry |
| New `account.list` with driver, name, capabilities, models | picker, hiding features |
| Tool events get `kind`; `patch` may cover several files | rows without Claude names |
| New `thinking_delta`, `tool_output` | new content |
| `ClaudeUsage` becomes `AccountUsage { account_id, windows }` | limits per account |
| `cost` and context categories become optional | Codex, agy |
| Permission request gets `driver` and optional `agent_id` | right label on the card |
| `AllowRule` gets `driver` | §4.3 |
| Child chats: `parent_node_id`, `tool_call_id` | `spawn_agent` windows |

**Database** (all of it is in the one schema of v0.2.0, `crates/clerse-daemon/migrations/0001_v0.2.0.sql`, ADR 0027; names there win):

| Table | Change |
|---|---|
| `accounts` (new) | id, driver, name, binary path, config folder path. **No secrets.** Row 1 = today's Claude |
| `nodes`, `asides` | add `account_id`, default 1. Keep the columns `claude_session_id` and `last_message_uuid`, but treat them as "native session" and "resume point"; rename later |
| `allow_rules` | add `driver`, default `claude` |
| `replaced_sessions` | add `account_id`, so cleanup looks in the right folder |
| `agents` (new) | child chat root, parent node, tool call id, status |
| `settings` | `usage.claude` becomes `usage.<account id>` |

**Steps, each small enough to review.** (1) `accounts` + `CLAUDE_CONFIG_DIR` + usage per account: this alone gives Claude 2. (2) `spawn_agent` with both Claude accounts. (3) Tool `kind`, optional cost and context. (4) The trait, with Claude moved behind it and no behaviour change; all fixture tests stay green. (5) The next driver: text and tools, then permissions, then the rest.

**Tests.** Record real sessions as fixtures per CLI version and add a fake server for each protocol, like `clerse-fake-claude`. Print the Codex schema again after each update and compare it: it is an alpha.

## 6. Open tests

Run on 2026-12-21: T1, T3, T4, T5, T6, T11 for Codex and agy without a prompt, and of T2 the usage half (`agy models` has no `--output-format` flag). Their results are in the list at the top, the recordings and the ADRs. T7 in part on 2026-12-22 with agy 1.6.0: a turn with an edit and two commands sent a title (`session_info_update`), no `plan` and no cost, but it was not asked for a plan. **Open: a plan (T7), T8, T9** (agy's quota is used up), and agy's half of T10. T1, T2 and T10 (first half) send no prompt but use the sign-in; the others spend quota. Claude runs must go through `dev/scripts/real/claude-capped.sh` (arguments: binary, dollar cap, process limit, run folder) and be added to `docs/status/cost-ledger.csv`.

Helper for the two JSON servers. It keeps the input open so that you can paste one line at a time:

```bash
CODEX=/usr/lib/chatgpt/resources/codex
D=$(mktemp -d); mkfifo $D/in
$CODEX app-server < $D/in > $D/out 2> $D/err &   # or: agy acp < $D/in ...
exec 3> $D/in;  say() { print -r -- "$1" >&3; }  # zsh; read replies with: tail -f $D/out
# Codex start:
say '{"id":0,"method":"initialize","params":{"clientInfo":{"name":"clerse","title":"Clerse","version":"0.1"},"capabilities":{"experimentalApi":true}}}'
say '{"method":"initialized"}'
# agy start:
say '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":1,"clientInfo":{"name":"clerse","version":"0.1"},"clientCapabilities":{"elicitation":{"form":{}},"subagents":{}}}}'
say '{"jsonrpc":"2.0","id":1,"method":"session/new","params":{"cwd":"/tmp/drv","mcpServers":[]}}'
```

Use an empty git repo at `/tmp/drv`. Replace `TID` / `SID` with the id from the reply.

| # | Question | Exact command |
|---|---|---|
| T1 | Codex: which models and limits does this account see? | `say '{"id":1,"method":"model/list","params":{}}'` then `say '{"id":2,"method":"account/rateLimits/read"}'` |
| T2 | agy: the same | `agy models; agy usage --json` |
| T3 | Claude: interrupt, change mode or steer without a restart? The JSON form is a guess from the Agent SDK | `(echo '{"type":"user","message":{"role":"user","content":"Count slowly to 200"}}'; sleep 4; echo '{"type":"control_request","request_id":"1","request":{"subtype":"interrupt"}}'; sleep 5) \| bash dev/scripts/real/claude-capped.sh ~/.local/bin/claude 0.10 1 $(mktemp -d) -p --model haiku --input-format stream-json --output-format stream-json --verbose`. Repeat with `{"subtype":"set_permission_mode","mode":"auto"}`, and with a second user line instead |
| T4 | Codex: approvals, child-thread events, trust side effect | `say '{"id":3,"method":"thread/start","params":{"cwd":"/tmp/drv","model":"gpt-6-luna","sandbox":"workspace-write","approvalPolicy":"on-request"}}'` then `say '{"id":4,"method":"turn/start","params":{"threadId":"TID","input":[{"type":"text","text":"Start one subagent that lists the files here. Then run: touch /var/tmp/drv-x"}]}}'`. For trust, ask the owner whether a new project entry appeared in the Codex config |
| T5 | Codex: questions in normal mode? | as T4, text `"Ask me one multiple-choice question with your question tool, then stop"` |
| T6 | Codex: fork at a turn, and an ephemeral btw | `say '{"id":5,"method":"thread/fork","params":{"threadId":"TID","lastTurnId":"TURN","ephemeral":true,"sandbox":"read-only","approvalPolicy":"never"}}'` |
| T7 | agy: does it send plan, cost and a title? | `say '{"jsonrpc":"2.0","id":2,"method":"session/prompt","params":{"sessionId":"SID","prompt":[{"type":"text","text":"Make a 3-step plan, then create a.txt and b.txt"}]}}'` and look for `"plan"`, `"cost"`, `session_info_update` |
| T8 | agy: anything live from native subagents? | as T7, text `"Use a subagent to list the files here"` |
| T9 | agy: fork at a message, also during a turn | `say '{"jsonrpc":"2.0","id":3,"method":"session/fork","params":{"sessionId":"SID","cwd":"/tmp/drv","mcpServers":[],"_meta":{"jetbrains":{"air":{"fork":{"messageId":"MID"}}}}}}'` (the nesting of `_meta` is a guess) |
| T10 | Second account | Claude: `CLAUDE_CONFIG_DIR=$HOME/.claude-2 claude auth status`, then a T3-style run. agy: `agy acp --gemini-dir /tmp/agy2` and check whether it asks for a sign-in |
| T11 | Memory per process | during T4 and T7: `ps -o rss,cmd -C codex,agy,claude` |

## 7. Decisions for the owner

Built as recommended, unless the row says otherwise: 1, 3, 4, 6, 7, 8 (ADR 0023, 0025, 0029, 0031), 10, 12. Row 11: thinking is received and kept, the row is not drawn yet.

| # | Question | Recommendation |
|---|---|---|
| 1 | Codex or agy first? | Codex (§1), after T4 passes |
| 2 | Does a switched chat stay in the same window? | Yes, with a thin divider line "now on Codex" (built without the line) |
| 3 | Modes: is ADR 0023 (Auto and Bypass only) final for all drivers? | Yes; it is also the simplest mapping |
| 4 | Codex Auto: you approve sandbox exits, or a second model does? | You do |
| 5 | Bypass on agy: leave out, or an ADR for the banned flag? | Leave out at first |
| 6 | "Always allow" per driver? | Yes; never carry a rule over |
| 7 | How does the parent get a child's result? | A second tool; no automatic paid turn |
| 8 | Child limits: how many at once, and which mode? | 3 at once, depth 1, never above the parent's mode |
| 9 | `spawn_agent` against SPEC §4.7 "no agent bus" | Settled: ADR 0031 |
| 10 | Cost for Codex and agy | Tokens only; no price table to maintain |
| 11 | Show thinking? | Yes, one collapsed row, for all drivers |
| 12 | Enter during a turn: queue (today) or steer? | Keep queue; "send now" later |
| 13 | Which Codex binary? | A normal stable install, not the desktop app's alpha; a path setting per driver |
| 14 | Instruction files | AGENTS.md as the main file, imported by CLAUDE.md |

**Biggest risk:** permissions. The same card and the same button mean "run this tool" on Claude and often "leave the sandbox" on the others. Get decisions 4-6 right before the first non-Claude turn runs in a real project.

**Second risk:** change. Two of the three interfaces move fast, and one is an alpha. Fixtures per version, the "unknown messages are ignored" rule and a visible CLI version in Settings keep a break small and easy to find.
