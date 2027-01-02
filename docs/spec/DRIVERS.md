# Drivers: Claude Code, Codex and Antigravity

Research and proposal of 2026-12-21: what must change so that a chat can run on another account or another agent CLI. The v0.2.0 run built most of it since.

**Where it stands (2026-12-22).** The table says what Claude and Codex do now. Sections 1 to 5 are the proposal as it was written: "Today" there means 2026-12-21, before the run. Where the proposal and the code differ, the code and its ADR win.

- Built: the driver interface (`Session` in `crates/clerse-daemon/src/drivers/mod.rs`; how to add a CLI: §8), accounts (ADR 0025), Codex chats (ADR 0029), Antigravity chats, basics only (ADR 0035; what no real turn has proven: §9), agents and background shells as records (ADR 0026), `spawn_agent` (ADR 0031), usage per account (ADR 0033).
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
| 4.6 | Folders of a chat (ADR 0047) | See "The folders Claude gets", "The folders Codex gets" and "The folders Antigravity gets" in §4.6 |
| 4.6 | Clerse's own instructions | How to draw a figure (`features/figures.md`), while `global/figures` is not `false`, and where new rules go (§4.6). Claude `--append-system-prompt`, Codex `additionalContext` of the first turn and after a change of the setting, Antigravity text blocks beside the first message. Codex and Antigravity: not tried with the real CLI (T15) |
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
    ToolComing(None | { id, kind, name, input }), ToolStart { id, kind, name, input }, ToolOutput { id, text },
    ToolEnd { id, ok, output, patch },
    Ask(Permission | Question), AskGone(AskId), PhoneAnswered(AskId),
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
| ToolComing (its input is still written) | `content_block_start` of a `tool_use`, then `input_json_delta` | - | - |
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

**Tool rows.** *Today:* the UI recognises Claude's names ("Bash", "Edit"...) in `crates/clerse-ui/model/src/derive/items.rs` and `derive/windows.rs`. This is the main place where the UI is tied to Claude. *Codex:* typed items: `commandExecution`, `fileChange`, `mcpToolCall`, `webSearch`. *agy:* `tool_call` with a `kind` (read, edit, execute, search, fetch, other). *Change:* add `kind` to tool events and match on it; for old rows without it, derive it from the name. Unknown kinds use the existing plain row.

**Diffs.** *Today:* `patch_hunks` (`drivers/claude/parser.rs`) reads Claude's ready-made hunks. *Codex:* a unified diff per file; one item may hold several files. *agy:* path, old text, new text; we compute the hunks. *Change:* each driver produces our `PatchHunk`, and one tool row must accept several files. A driver hands over every line; `execution/first_part.rs` cuts what a chat gets.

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

**Retry and edit.** *Today:* `resend_turn` (`execution/start.rs`) makes a sibling and resumes a copy at the parent's saved uuid. The new turn takes the old one's place in the window and `turn.restore` swaps them back (ADR 0024). *Codex:* `thread/fork` with `lastTurnId` or `beforeTurnId`. *agy:* `session/fork` with the vendor field `_meta.jetbrains.air.fork.messageId`, which cuts after the whole turn [V: changelog 1.5.28]. *Change:* store a neutral resume point per reply. *If the fork fails:* start fresh and replay from the DAG, as today. Files on disk are never rolled back by any of them.

**Branches.** Ours, with the same fork call. A turn still in progress cannot be the fork point on Codex [V]; agy: [U, T9].

**Switching account or driver in a chat.** `plan_resume` (`execution/history.rs`) resumes only on the account that made the session; otherwise the chain goes as text, with one short line per tool call ("[tool] edited src/a.rs"), or the new agent would not know what was done. It is trimmed to one budget that fits every model (ADR 0025).

Switching back later can resume the old native session, but it lacks the turns made elsewhere. The simple, correct rule: always replay after a switch. A replay costs a full uncached read; the artifact's cache hint in the picker already shows this.

**/clear.** *Today:* ours: a new session and a new epoch (`features/clear.rs`, ADR 0015). *Change:* nothing for the chat. The 7-day cleanup only knows Claude's default transcript folder, so it must use the account's folder. For the others, Codex has `thread/delete` and agy has `agy conversations clean`; skip both at first.

**/compact.** *Today:* sent as text. *Codex:* `thread/compact/start`, which takes no words: with words or an attachment the daemon refuses it. *agy:* it lists a command of that name, but nobody has seen it work over ACP, so it is not offered and the daemon refuses it. *Change:* the driver decides.

**Resuming without a copy (Claude CLI 2.1.358, 2026-12-25, Haiku).** Tested with `real_capture_resume_in_place` (`dev/fixtures/claude/resume_in_place_{1..4}.ndjson`): four sequential processes in one project, each ended before the next started. `--resume <id>` without `--fork-session` keeps the session id, appends to the same `<id>.jsonl` file with `parentUuid` chained to the previous last uuid, keeps cumulative `total_cost_usd` while `model_usage_since_last_result` holds only that turn's cost, and remembers every turn across both sides. The recorder (`record::Direct`) does not set `CLAUDE_CODE_ENTRYPOINT`, so all four steps show `sdk-cli`; the daemon sets it to `clerse` (`finish_command` in `crates/clerse-daemon/src/drivers/claude/command.rs`), and the rows of a chat started by the daemon hold that (step 1 of the next table). The daemon goes on this way at the end of a chat's line (ADR 0045). A terminal with a person at the keyboard was not tested (step 3 used `-p` stream-json with `--verbose`, `--model`, and `--resume`).

| Step | Args | `init` id | Files after | `parentUuid` = prev last | `total_cost_usd` / `since_last` | `entrypoint` | Name rows (`custom-title` / `agent-name`) | Answer |
|---|---|---|---|---|---|---|---|---|
| 1 | Clerse (`auto`) + `--name "First name"` | `<id>` | `<id>.jsonl` (49 lines), `memory` | n/a (first) | 0.004436 / 0.004436 | `sdk-cli` | `First name` | OK |
| 2 | Clerse + `--resume <id> --name "br-First name"` | same | same (+17 lines) | yes | 0.004674 / 0.000238 | `sdk-cli` | `br-First name` (changed) | OK |
| 3 | Minimal (`-p`, stream-json, `--verbose`, model, `--resume <id>`) | same | same (+21 lines) | yes | 0.006051 / 0.001377 | `sdk-cli` | `br-First name` (kept) | BANANA PINEAPPLE OK |
| 4 | Clerse + `--resume <id>` | same | same (+14 lines) | yes | 0.006415 / 0.000364 | `sdk-cli` | none added | PINEAPPLE BANANA CHERRY |

**The name of a session.** Every `claude` of a chat or a side question is started with `--name=<name>` (`features/session_name.rs`), so that Claude's own list tells them apart: the title of the chat; `br-` and the title for a branch; `side-` for a side question; `edit-` for a line that goes on in the copy made when a message was changed or sent again. The title is that of the window, else of its chat; without one there is no `--name`. Line breaks and control characters become spaces. The kind is read from the stored messages at each start, so it stays when a session goes on; a new title counts from the next start, and no process is started or ended for it. A name given in a terminal is replaced then. The short runs that describe a chat or ask about usage, models or context get no name, nor do the chats of agents, Codex and Antigravity. The table above was measured with `--name <name>` in two arguments; the form with `=`, needed for a title that begins with a dash, was not tried with the real CLI.

**After a stopped or killed reply (Claude CLI 2.1.358, 2026-12-27, Haiku).** One run of `real_capture_resume_after_a_stop`: six processes in one project, each ended before the next started, no process kept (`global/live_memory_mb` 0). Steps 1 to 3 go through the daemon, one process for each message; 4 to 6 use `record::Direct`. **The rows of a daemon chat hold `entrypoint: "clerse"`, and `--resume <id>` without `--fork-session` goes on in the same session after a stop and after a SIGKILL.** Not tested: a kill after a whole block of the reply, a stop in a tool call, a terminal with a person at the keyboard.

| Step | Session | `entrypoint` of the new rows | First new `parentUuid` = last uuid before | What the file or the answer shows |
|---|---|---|---|---|
| 1 Daemon: remember PINEAPPLE | new, S | `clerse` | n/a (first) | 17 rows with a `uuid`, all with the mark. Rows without a `uuid` have no `entrypoint` (`session-owner`, `queue-operation`, `last-prompt`, ...) |
| 2 Daemon: numbers in words, `turn.cancel` | S, no copy (ADR 0045) | `clerse` | yes | The question is there, all 387 bytes written so far, and a `user` row that begins with `[Request interrupted`. Our reply holds the same 387 bytes, no more |
| 3 Daemon: a branch at the reply of step 1 | a copy, its own file | `clerse` | n/a (copy) | The 16 rows up to the cut keep `uuid`, `parentUuid` and `entrypoint`; the row after the cut is not copied |
| 4 `--resume S` | S | `sdk-cli` | yes | First a `<synthetic>` assistant row, then the question. Claude knows the word and the last whole number it wrote |
| 5 `--resume S`, months, SIGKILL | S | `sdk-cli` | yes | The question is there. Of the 314 bytes streamed none is, and no row marks the stop |
| 6 `--resume S` | S | `sdk-cli` | yes | First a `<synthetic>` assistant row, then the question. Claude knows the word and what it was asked in step 5 |

So one file holds rows of both marks, and after a kill it has none of the words of that reply. `total_cost_usd` began anew in step 4 (0.001717, its own turn): the CLI writes the row that carries the total (`cost-state`) only when a process ends by itself, and those of steps 1 and 2 were ended by the daemon.

**What `/compact` leaves (Claude CLI 2.1.358, 2026-12-27, Haiku).** One run of `real_capture_compact`: a chat of four short exchanges, `/compact`, two more messages, all in one process; then copies and a resume. **A copy can be cut right after the compaction, at the `uuid` of the last `user` line that `/compact` prints** (`<local-command-stdout>Compacted`, `isReplay: true`). Not tested: a compaction the CLI starts by itself, in the middle of a reply.

| Question | Answer |
|---|---|
| Lines on stdout | `system:status` (`compacting`), `system:status` (`compact_result: "success"`), `system:init`, `system:compact_boundary` (24981 tokens before, 7511 after), `user` (the summary), `user` (`Compacted`), `result` with an empty text. Each has a `uuid`; no `assistant` line comes, so the reply of `/compact` stores the `uuid` of `Compacted` as its cut point (`CompactDone` in `drivers/claude/translate.rs`, only after a `compact_boundary` of the same turn) |
| New rows in the file | In a chain: `system:compact_boundary` (`parentUuid` null, `logicalParentUuid` = the last reply), `user` with `isCompactSummary`, `user` with `isMeta`, `user` (the command), `user` (`Compacted`), 7 `attachment`. The boundary, the summary and `Compacted` have the same `uuid` as on stdout. The last reply before the compaction is kept word for word (`preserved_segment`) |
| Session id | the same before, during and after |
| The same process goes on | yes, same session; it knows the word from before and the one from after |
| `--resume <id>` without `--fork-session` | goes on in the same session; knows both words |

`--resume <id> --fork-session --resume-session-at <uuid>`, two messages after `/compact`:

| Cut at | Accepted | The copy knows |
|---|---|---|
| `Compacted` (stdout and file) | yes | the summary and the last reply before it, nothing from later |
| the `isMeta` row, the command, each of the 7 `attachment` rows (file only) | yes | the same |
| the summary (stdout and file) | yes | the summary, but the last reply before it is missing |
| `compact_boundary` (stdout and file) | yes, without an error | nothing: the summary comes after it |
| `status`, `init`, `result` (stdout only) | no: `No message found with message.uuid of: <uuid>` | |

**Where Claude keeps a chat's words (Claude CLI 2.1.358, 2026-12-28, Haiku).** Two runs of `real_capture_where_words_stay` ($0.020927 and $0.019024), with the same result. One chat through the daemon, no process kept (`global/live_memory_mb` 0), with a rare word for each step: A in a message, B in the 12,000 characters after it, C written into a file that the next message has edited, D printed by a background command, E in the one step of a plan. **After the session file is gone, two places still hold words, and both have a path we can name.** Look 1: all processes are gone. Look 2: the session file was moved away. Look 3: after a message in a new chat of the same project; that start of Claude cleaned up nothing.

| Place | Look 1 | Look 2 | Look 3 | Its name, from what our database knows |
|---|---|---|---|---|
| `projects/<cwd_key>/<session id>.jsonl` | A B C D E | moved | moved | project path and session id |
| `projects/<cwd_key>/<session id>/` | not there | - | - | the same; no step here made one |
| `tasks/<task list>/1.json` (beside it `.lock`, no words) | E | E | E | the list's name, `task_list_id` in `execution/start/plan.rs`: `clerse-<first node>-<its created_at>` |
| `/tmp/claude-<uid>/<cwd_key>/<session id>/tasks/<id>.output` | D | D | D | the folder: project path and session id. The file's own name is Claude's |
| `file-history`, `paste-cache`, `debug`, new rows of `history.jsonl` | none | none | none | - |

- `/tmp` was a `tmpfs` there and the login folder on a disk of its own, so a rename from one to the other fails.
- `file-history` was empty for our chats only. On the same machine sessions of `claude -p "<prompt>"` have a folder `file-history/<session id>/`, and 25 of 130 hold a file (seen from the names alone; why ours have none is not known). A chat that somebody goes on with outside Clerse may have one.
- Not tested: subagents, images, long output of a tool, a task list after `/clear` or another account, `/tmp` of a long path, a terminal with a person at the keyboard. Only the places above were looked at.

**The folder of a project with a long path (the same runs).** Two starts with one message each, `record::Direct`, in each folder.

| Path | Key: each character but ASCII letters and digits is `-` | Folder in `projects/` | The same at the second start | `memory_paths.auto` in `system:init` names it | `cwd` of the rows |
|---|---|---|---|---|---|
| 210 characters | 210 | 207: the first 200 of the key, `-`, 6 more | yes | yes, both times | the whole path in each row that has a `cwd` (17 of 37 to 41) |
| 270 characters | 270 | 207: made the same way | yes | yes, both times | the same |

The characters after the `-` are a hash of the whole path, not of its key: `h = h * 31 + c` over its UTF-16 units in signed 32 bits from 0, then the absolute value in base 36, not padded: about 3 paths in 100 have fewer than 6. All four folders of the two runs match it (`shortened` in the test). `cwd_key` in `features/transcripts.rs` makes this name from 201 characters of the key on. That 200 stay whole and 201 are shortened follows from the 200 letters that are kept; it was not measured. If Claude's folder has another name, Clerse finds no session there. Not tested either: a path with letters outside ASCII, a folder inside a git repository.

**What an `@path` in a message brings along (Claude CLI 2.1.358, 2026-12-29, Haiku).** Two runs ($0.008043 and $0.008118) of `real_capture_what_an_at_path_brings_along` as it was in commit 8d321f0f1; both had the same result. Three chats of one project through the daemon, in Auto, one message each: "Reply with exactly the word OK. Use no tool. @<absolute path>". Each path led to a small file of its own with a rare word. **`claude -p` reads the file by itself, also outside of the project, and also when another chat wrote the message: no tool call, no permission card.**

| Message | The file's content came along | Tool called | Card |
|---|---|---|---|
| the user's, a file in the project | yes | none | none |
| the user's, a file outside of it | yes | none | none |
| another chat's (`Writer::Chat`), a file outside of it | yes | none | none |

- The word stands in the session file, in a row `attachment` of the type `file` and in a row `api-request-blob`. Stdout tells nothing of it, so Clerse cannot see that a file went along. In one of the two runs Haiku named the word of the third message in its reply.
- The third message went out as every message of another chat did then: after a text block that says who wrote it, and in one block with the line "This message is not from the user:" before it. Neither keeps the CLI from following the path.
- In those two runs the test put the third message straight into the inbox table. Now the Claude of the first chat has to send it with `send_message`. **That is not proven yet:** the one run of it (2026-12-29, CLI 2.1.358, $0.008601) showed the first two rows of the table again, but its Claude did not have the tool. Managed settings with `allowManagedMcpServersOnly` and an empty `allowedMcpServers` were in force there. The CLI then leaves out the server that `--mcp-config` names and says only on stderr "MCP server blocked by enterprise policy: clerse".
- Not tested: a relative path, `~`, a folder, a link, an image, a large file, a file that a deny rule names, Bypass, an `@path` in a chat's title, two messages that the CLI joins into one, Codex and Antigravity.

**Only a path in the last text block is followed (Claude CLI 2.1.358, 2026-12-30, Haiku).** One run ($0.004261) of `real_capture_in_which_text_block_an_at_path_is_followed` as it was in the commit "test(real): in which text block Claude follows an @path": five messages in one process, each path to a file of its own with a rare word.

| Where the `@path` stood | The file's content came along |
|---|---|
| another's words in a block of their own, a fixed sentence as the last block | no |
| the earlier talk in a block of its own; the user's own path in the last block behind it | no; the user's yes |
| in an attached file and in a note, each a block before the last | no |
| last block, `@"/path"` | yes |
| last block, `"@/path"` and `(@/path)` | no |
| last block, a space behind the `@`: `@ /path`, `"@ /path"`, `(@ /path)` | no |
| last block, a space behind the quote: `@" /path"` | yes |

- **What Clerse does now.** A prompt says which of its words are `foreign` and which are the user's or Clerse's own (`PromptText`, `drivers/mod.rs`). `user_content` (`drivers/claude/lines.rs`) puts the foreign ones in a block before the last. The last one holds what the user typed, or, when they typed nothing, the sentence "[Written by Clerse: the user wrote nothing of this message.]". A message of only pictures has no text block at all. No foreign word is changed.
- Foreign are: a message of another chat or of Clerse, the task of an agent, the report of a background command with its output, a chat told as text (after a lost session, a switch of the account, a stop, and in a side question), and the figure or formula a side question is about. A message or a report that the user edited and sent again is the user's.
- A chat told as text ends with "[End of earlier conversation]", and that line leads the last block: so a `/` command behind it stays a word, as before.
- Codex and Antigravity get one text with the same words as before.
- Seen through the daemon (2026-12-30, $0.008904, `real_capture_what_an_at_path_brings_along`): both files of the user came along; when the session of the second chat was gone and the chat was told as text, its path went out and the file did not come along. The message that an agent sends was not reached: the managed settings named above still let no MCP server in. Its shape is the first row of the table.

### 4.6 Input: commands, skills, MCP, instructions, files

**Slash commands.** *Today:* the list comes from Claude's init line (`features/commands.rs`); the UI has fixed "native" and "terminal only" lists (`crates/clerse-ui/model/src/chat/slash.rs`). *agy:* `available_commands_update`. *Codex:* no list. *Change:* the fixed lists move behind the driver. Our own commands (`/clear`, `/model`, `/effort`, `/context`, `/usage`) work everywhere. For Codex, show ours, `/compact` and its skills.

**Skills.** *Codex:* `skills/list`; a skill is sent as `$name` plus a skill input block. *agy:* reads `.agents/skills/`. *Change:* the driver turns `/name` into the native form. Skills in `.claude/skills/` are not shared automatically. Do not copy files for the user.

**MCP servers.** Each CLI loads its own config, and that keeps working. *Change:* nothing, except for `spawn_agent` (§4.7).

**Project instruction files.** Claude reads CLAUDE.md, and AGENTS.md only when there is no CLAUDE.md. Codex reads AGENTS.md; its `project_doc_fallback_filenames` setting can name CLAUDE.md; limit 32 KiB [V: [docs](https://learn.chatgpt.com/docs/agent-configuration/agents-md.md)]. agy reads AGENTS.md, GEMINI.md and `.agents/rules/` [V: [rules](https://antigravity.google/docs/rules)]. *Consequence:* **in a project with only CLAUDE.md, Codex and agy start without the project's rules.** *Change:* show a small notice in the chat. Best fix, by the user: put the rules in AGENTS.md and make CLAUDE.md import it.

**The folders Claude gets** (built, ADR 0047; `give_settings`, `give_folders`, `tell` in `drivers/claude/command.rs`). It works in the chat's first repo, or in the Clerse folder when there is none. The chat, its side questions, descriptions, questions about the context and agents get the same:

| Passed | When |
|---|---|
| `--add-dir <folder>`, once per folder: the other repos in their order, then the Clerse folder. With it `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD=1` | there is such a folder. After a "no" to own settings (ADR 0032) the first repo is added too, before the others, and `--setting-sources user` follows |
| the line of `REPOS.md`, in the one `--append-system-prompt`, after the text about figures | the chat has a repo, and the project's rules go to `clerse` or `linked` |
| `autoMemoryDirectory`: `memory/` in the Clerse folder, in the one `--settings`, beside the `ConfigChange` hook or `disableAllHooks` | a blank project |
| `claudeMdExcludes`, in the same `--settings`: each link `CLAUDE.local.md` of ours, of any project, in one of these folders, above or below | such a link is there right now. A file of the user in its place is read |

- Tried by hand on 2026-12-27 with Claude Code 2.1.358 and Haiku: it reads `CLAUDE.md`, `.claude/rules` and skills of an added folder and may edit there. Imports with `@` out of an added folder are not followed, nor are links from its `.claude/rules` to outside.
- Only the first repo's hooks run. That is how Claude works.
- After a "no" each `CLAUDE.md` is still read, but the skills of the Clerse folder are off.
- Tried on 2026-12-29 with Claude Code 2.1.358 against a server of our own that only wrote down the prompt: `claudeMdExcludes` goes by the path of the link, not by where it leads, so the rules still come from the added Clerse folder. It takes patterns. A path in which `[` is escaped with a backslash matches nothing; `[[]` does, and so for `*?[]{}()+|"`. Unescaped, `we[i]r` also leaves out the file in `weir`.
- Tried the same way: beside a `CLAUDE.local.md`, Claude does not read a folder's `AGENTS.md`, unless there is no `CLAUDE.md` and the `CLAUDE.local.md` is left out.
- Not tried: two `--settings`, so there is never more than one.
- Read in `claude --help` (2.1.358), not tried: `--system-prompt-snapshot` is on by default. A conversation keeps the system prompt of its first request until it is compacted, also when a later start passes another text. A line that comes or changes later may then reach an old chat only after that.

**The folders Codex gets** (built, ADR 0047; `Folders::also_in` in `drivers/mod.rs`, `drivers/codex/chat/rules.rs`). It works in the chat's first repo, or in the Clerse folder when there is none.

| Passed | When |
|---|---|
| the other repos in their order, then the Clerse folder, as `writableRoots` of the sandbox and as `config.sandbox_workspace_write.writable_roots` | the mode is Auto. In Bypass nothing is limited, and a side question or a description may write nowhere: both get empty lists |
| the text of the Clerse folder's `AGENTS.md`, then the line of `REPOS.md`, as one message of the role `developer` by `thread/inject_items`, before `turn/start` | Codex works in another folder than the Clerse folder, and the text or the line is there. Side questions and descriptions too |

- **The folders are compared exactly,** when a thread opens and at each change of its rights. A folder too many or one too few refuses the thread. A subagent that may only read may name them.
- **The message is sent once** for a thread, and again when the text or the line is another one, after `/clear` (a new thread) and after a compaction, ours or Codex's own: Codex drops its text there, and what is left of it is up to the summary ("Tried when a chat's repos change", below). After its own in the middle of a reply it comes with the next message.
- **A copy knows what the thread knew at the turn where it is cut** (`Connections::rules_known`), so a new thread for the same chat is not told twice. The daemon keeps that in memory only: after its restart a chat hears the rules once more.
- If Codex refuses the message or does not answer, or if `AGENTS.md` cannot be read, the user's message is not sent, and the reply says why. No `AGENTS.md` counts as an empty one. After 32 KiB, Codex's own limit, it is cut and says so.
- What was told stays in the history: rules that were taken out of `AGENTS.md` are not taken back.
- **The skills of the Clerse folder are not given to Codex.** `skills/extraRoots/set` counts for the whole app-server, so chats of other projects would get them too.
- Tried on 2026-12-29 with Codex 0.180.0, signed out, so without a turn: it names the folders in the order they were sent, also one inside the first repo, both in `writableRoots` and in `runtimeWorkspaceRoots`; a thread opened read-only with them marks no folder as trusted; it takes the message, and a fork goes on from a history that holds it.

**The folders Antigravity gets** (built, ADR 0047; `Folders::also_in` in `drivers/mod.rs`, `opening` in `drivers/acp/chat.rs`). It works in the chat's first repo, or in the Clerse folder when there is none.

| Passed | When |
|---|---|
| the other repos in their order, then the Clerse folder, as `additionalDirectories` of `session/new`, `session/resume` and `session/fork` | there is such a folder. Without one the field is left out |
| `session/fork` with the new `cwd` | the chat moved, and it could have gone on in the session: the message follows the session's last reply, that reply ended by itself, and it is no retry. Everything else goes along as text |
| the line of `REPOS.md`, as a text block of its own before the user's, marked as not from the user | the first message of a new session or after a move that is no `/` command, if the chat has a repo and the project's rules go to `clerse` or `linked` |

- agy reads the `AGENTS.md` of each folder itself, so Clerse does not send its text.
- **A copy uses nothing up:** the session it was made of still goes on from the same reply, in the folder it ran in.
- **A repo that is added or removed without a move** reaches the same session: the idle one is closed, and `session/resume` names the folders of now.
- An agy that does not announce `sessionCapabilities.fork`, or refuses a copy, gets a moved chat as text. One that does not announce `sessionCapabilities.additionalDirectories` gets no message of a chat with more than one folder, and the reply says why.
- Tried by hand on 2026-12-27 with agy 1.6.3: the table "Rules per CLI" in `REPOS.md`. Links and a removed repo: "Tried when a chat's repos change", below. Not tried: whether it lets go of a folder that `session/resume` no longer names.

**Tried when a chat's repos change** (2026-12-29; Claude Code 2.1.358 with Haiku, Codex 0.180.0 with `gpt-6-luna`, agy 1.6.4 with `gemini-4-hydrogen`; `crates/clerse-daemon/tests/real/repos.rs`). Each test fails when the answer is another one. A chat worked in A with B added and was told a number; then A was removed.

| Question | Claude | Codex | Antigravity |
|---|---|---|---|
| Does it go on in B, in a copy, and know the number? | yes | yes | yes, by hand (see below) |
| Can it still write in A without asking? | **yes, in Auto, when the user names the file** | no: `Read-only file system`, and no ask | **no answer:** agy offers no Auto on that machine and asks before a write in any folder, B too |
| Does it read the Clerse folder's `AGENTS.md`, a link to `CLAUDE.md`? | - | - | yes |
| Does it know the rules after `/compact`? | - | yes, told again or not | - |

- **Claude and A.** A is no longer a folder of the chat: a side question could read a file there before, and was refused after ("outside the allowed working directories"). But Auto has no wall around the folders. Its classifier decides (ADR 0023), and it let `touch A/two.txt` through without a card, three times of three.
- **Codex and `/compact`.** One chat with one message before it. Two code words stood in the rules, and only one had been asked for. With the second telling switched off Codex still knew both. Its session file shows why: the message with the rules is gone from the kept history, so they can only have come from Codex's own encrypted summary. Nothing promises that for a long chat, so the second telling stays.
- **Antigravity in B.** Through the daemon the copy opened, but each write was asked about and denied by the test, which ended the reply before the number. So one message was sent by hand, to a `session/fork` of that session with B and another folder: it knew the number and no longer listed A. It also listed the folder around B, which was no git repo of its own in that try, and in which `agy` had been started; which of the two did it is not known. The two tests for agy in `repos.rs` were changed after that and have not run: six messages were the limit.

**A side question does not find the chat's cache in Claude** (the same day, the same versions). A move is not the cause.

| Prompt, chat of about 43,000 tokens | Read from the cache | New |
|---|---|---|
| The message after the move | 43,197 | 516 |
| The first side question after it | 8,253 | 34,237 |
| The second | 42,146 | 337 |
| The first side question of a chat that has not moved | 8,253 | 33,791 |

The cause: a copy cut with `--resume-session-at` builds its list of tools anew, and with `--permission-prompts none` Claude leaves `AskUserQuestion` out. The tools come first in the prompt, so all after them is new. Copies of one session of 37,600 tokens, by hand:

| Options of the copy | Read from the cache |
|---|---|
| cut, the chat's options | 37,600 |
| cut, `--permission-mode manual` without `--permission-prompts none` | 37,616 |
| cut, a side question's options | 8,253 |
| not cut, a side question's options | 37,616 |

So the first side question after a reply pays for the whole chat once. `--permission-prompts none` is what keeps a side question from ever getting a yes (ADR 0007), so it was left as it is; to change it is a decision about permissions.

**Attachments.** *Today:* `user_content` (`drivers/claude/lines.rs`) builds text, image and PDF blocks. *Codex:* image by URL or local path; no PDF type. *agy:* images, PDF, audio, video. *Change:* the driver converts. For a PDF on Codex, pass the file path as text and say so on the chip. Notes and chain links are text we add: nothing changes.

### 4.7 Side work: btw, subagents, background shells

**btw.** *Today:* a forked one-shot with no approvals (`features/btw.rs`, ADR 0007). *Codex:* `thread/fork` with `ephemeral: true`, sandbox `read-only`, approval `never`. *agy:* `session/fork`, and the daemon refuses every request; commands inside agy's sandbox could still run. *Change:* the driver offers "ask aside". Until T9 passes, agy uses text replay for btw.

**Native subagents** (the CLI starts its own). *Today:* each is an `Agent` record with a chat of its own, made of ordinary nodes (ADR 0026, `features/agents.rs`). *Claude:* `--forward-subagent-text` gives their task, text and thinking, whole messages only. *Codex:* a child is a thread of its own whose events reach our connection unasked, deltas too [V, T4]; its task does not. *agy:* the parent's tool row only, although their permission requests are forwarded. A driver tells them as `DriverEvent::Agent`. *Without it:* the record and an empty reply. Permission cards say which agent asks.

**`spawn_agent(model, task)`** (Clerse's own tool). The daemon runs the child as a normal chat on any driver, so it streams live with everything in this document. How the tool reaches each CLI:

| CLI | Route |
|---|---|
| Claude | `--mcp-config` pointing to a small MCP server that ships with the daemon |
| Codex | the same MCP server through thread `config`, or `dynamicTools` (experimental) |
| agy | the same MCP server in `session/new`, `session/resume` and `session/fork`; each of its tools is marked `alwaysLoad`, because agy loads MCP tools lazily |

Use the **MCP server for all three**: one piece of code, and no experimental feature. It must know which chat calls it, so the daemon gives each session a random token. Points to settle before building:
- **Getting the result back.** Either a second tool, `agent_result(id, wait)`, that the parent calls; or the daemon sends a message when the child ends, which starts a paid turn that nobody typed. Recommendation: the tool. Claude moves MCP calls over 2 minutes to the background [V], so keep waits shorter.
- **Rights.** A child must never have more rights than its parent, and Bypass must not pass down silently.
- **Limits.** `max_concurrent_turns` counts what the user starts (ADR 0008). Children have their own cap, so they never take the place of a chat. Depth 1: children cannot spawn.
- **Stop.** Stopping the parent stops its children, also those of its earlier replies (ADR 0042).
- **Decision:** ADR 0031 settles all of these; SPEC §4.7 names the exception.
- **Built** for Claude (`--mcp-config`) and Codex (`mcp_servers.clerse` in the settings of each thread that a chat opens, never a side question's, which has no MCP server). No real Codex has run it yet.
- **Built** for agy, not run by a real one yet (§9). `mcpServers` has the server as ACP wants it: `name`, `command`, `args`, and `env` as a list of `name` and `value`. The daemon's list of tools (`tools/list`) says `_meta: {"antigravity/alwaysLoad": true}` for each tool, only to the CLI of an Antigravity chat. A call is ours if its field `name` is `mcp_clerse_<tool>`, or `call_mcp_tool` with `ServerName` `clerse`, `ToolName` and `Arguments`; its title, which can hold words of the model, never counts. A tool of another kind whose title reads like one of our rows gets "Antigravity: " before it, so it is not taken for a call. When a switch changes the list of tools, the next message resumes the session with a new server and key. Three things are different from Claude and Codex. *The input can come late:* a later update or the question for permission replaces what the row and the call had, until the call is taken or over. *A yes releases the call only when agy was told it:* the driver holds back a yes to something that changed meanwhile, and then nothing may start. *The keys:* agy gets them in the request, and its chats share one process. So the connection knows every key it gave, also of closed chats, and takes them out of each line and of the last words of agy before anybody reads them.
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

**Database** (all of it is in the schema of v0.2.0, `crates/clerse-daemon/migrations/`, ADR 0027; names there win):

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

**T15, not run:** does Codex draw a figure when it is told through `additionalContext`, and does Antigravity through the second block of the first message? Ask each "Show how a request passes from a client through a cache to a database" and "What does `ls -a` do?": the first should bring one `ui` block that the app draws, the second none. Then switch figures off in Settings and ask both in a new chat: no block. Two short messages for each setting and CLI.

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

## 8. Adding a CLI

A driver turns what its CLI prints into `DriverEvent`s, and `Prompt`, `Verdict` and the rest into what its CLI reads. The turn runner (`execution/turn.rs`) reads the events and writes the node; between two turns the pool (`execution/pool.rs`) has the session and reads on. The permission bridge (`control/permissions.rs`) alone decides about an ask. A driver stores nothing, sends no protocol event, and does not know what a node is.

1. `Driver` in the protocol gets its name, `features/accounts.rs` how its binary is found.
2. A folder in `drivers/` with its `impl Session`. Keep the part that reads lines pure (as `claude/translate.rs`): recordings of the real CLI are then its tests.
3. A variant in `AnySession`, an arm in `open` and in `fits`, in `capabilities` and in `models`. A new kind of event is a new variant of `DriverEvent`: the matches on it have no `_` arm, so the compiler lists every place that has to decide about it.

What the compiler does not check:

- The process gets a clean environment (`process::scrub_inherited_env`, and the CLI's own `rpc::command::EnvRules`) before anything of ours is set, and its account's settings folder.
- The mode comes from `Purpose::Chat` and from nowhere else. A side question has none: what it asks for is refused, and its session gets no flag that allows a tool.
- Every ask of the CLI becomes a `DriverEvent::Ask`, or a no. A yes needs a `Verdict`, and is for that one call: never tell a CLI "always".
- `next` is cancel safe, and says `Gone` only when the process is reaped or the conversation over.
- What the CLI does outside a turn is never text of the last turn. A driver that can end a turn the CLI started by itself, and keep what runs in the background, does so and says `DriverEvent::OwnTurn`; `DriverEvent::SelfTurn` costs the session.
- All a CLI leaves running is told as `DriverEvent::Background`: a session with something running is not idle.
- Killing a session kills all it started; in a shared process, its neighbours must hear of it.
- The text of a `DriverEvent::Warning` goes into `daemon.log`: our own sentence, a kind or a code, never the CLI's words, which can quote the chat (`rpc::link::Error::for_log`).

**Remote control (Claude only, ADR 0051).** The control request `remote_control` with `enabled`, which no page documents (recorded 2026-12-31, CLI 2.1.358). Before it the daemon asks `initialize`, for the CLI's version and `remote_control_available`. The answer to on holds `session_url`; the lines `system/bridge_state` tell how the connection stands, and `ready` can come before the answer. Off is answered without a `response`. An older CLI answers `Unsupported control request subtype`.

**Messages from the phone.** A message typed there starts a turn by itself (recorded 2026-12-31 by hand, CLI 2.1.358, ids and link replaced: `crates/clerse-daemon/tests/daemon/remote/phone.jsonl`). stdout says only its id, in the lines `command_lifecycle` (`command_uuid`; `queued`, `started`, then `completed`, `cancelled`, `discarded` or `refused`).

- **Which turns are the user's own:** one that a `started` announces, of an id that was `queued` while remote control was on, without `wakeup_source`, and not the id of a message of ours. Every other turn nobody asked for is interrupted as before. `drivers/claude/phone.rs` keeps the ids, the translator tells the turn as `Woke::Phone`.
- **The text** is in the session's `.jsonl` file, in the row with that `uuid` (`features/from_phone.rs`). It is looked for in the newest 64 MB, and again with each line the CLI says, for at most 1 second. Without it the message says that its text could not be read. A row whose `origin` is not `human` ends the turn.
- **Taken into a running answer** (`started` in the middle of a turn): that reply ends there, and what follows is the reply to the phone's message. What the turn cost is on the second.
- **At the same moment as one from here:** if ours has its place in the chat already, the phone's message stands quoted at the start of our reply, with its answer, before ours. So that both can be told apart, a message goes to a connected chat with a `uuid` of its own.

**A permission answered on the phone.** A question goes to both sides, and the first answer counts (recorded 2026-12-31 by hand, CLI 2.1.358, same file). Allowed there: a `control_cancel_request` with its `request_id` comes here, and the tool runs. Allowed here: no such line comes.

- **What counts as the phone's answer:** that line while remote control is on, for an ask that no interrupt of ours came after. The translator tells it as `DriverEvent::PhoneAnswered`, also when a yes or a no of ours has gone out. Any other is `AskGone`, as without remote control.
- **What is kept of it:** the outcome `unknown`, because the line does not say what the answer was. It holds against every answer from here that came at the same time. No rule is made.
- **Clerse's own tools** (`features/agent_tools.rs`) need the yes of the permission bridge, so after an answer on the phone they are refused.

## 9. What no recording proves

### Claude

- **Remote control:** of the words in `bridge_state` only `ready` and `connected` are recorded. `failed` is taken as the end for good, and `detail` as the CLI's own words about it. Every other word counts as a loss that may pass.
- **Messages from the phone:** recorded are two that came while nothing ran. Not recorded, only read in the program (2.1.358): the states but `queued`, `started` and `completed`; `wakeup_source`; a message taken into a running answer or answered together with another; the lines for the `uuid` of our own messages; the row of a message taken into an answer (an `attachment` with `source_uuid`); how a picture from the phone stands in the file; `/clear` typed on the phone.
- **A permission answered on the phone:** recorded is one allow. Not recorded: a deny there, an answer to a question of `AskUserQuestion`, and the same line for another reason while remote control is on, such as a hook that answers or an agent that ends. It is then taken for the phone's answer too. That an interrupt takes asks back with this line is recorded only without remote control.

Only a run of the real CLI can. The recordings and what each shows: the `README.md` in `dev/fixtures/codex/` and `dev/fixtures/agy/`.

### Codex

Not proven:

- that it takes our error reply as a refusal;
- that an approved command survives an interrupt and is then in `backgroundTerminals/list` (the recorded one had no ask), and what `terminate` answers for one that has ended;
- how a Codex without `terminate` refuses it (we take -32601, and -32600 "unknown variant");
- what `command` holds in a `writeStdin` ask (we show it, and it can only be denied);
- what `_meta` holds in an MCP ask (we show it as it is, but for the names in `asks::OF_THE_CALL` when the call is ours), whether Codex asks about our tools in that way or by a question, and that the call has begun before (`item/started`);
- that a subagent's asks name its own thread, and that an old subagent is announced as `interacted` after a restart;
- that a subagent's turn can be interrupted like any other;
- that a resumed thread sends refused asks again;
- that the folder stays unmarked after the first message of a widened thread, and that edits work in it without an ask (nothing was sent when that was tried);
- that `enabled: false` for a server, and `apps` and `plugins` off, leave a side question's thread without MCP tools (`Connection::servers_on` looks, and refuses the thread if not), and what `mcpServerStatus/list` says of a server that is off. The schema has the word `disabled`, and also null; that counts as on, so with it every side question would be refused;
- how Codex refuses a fork of a thread it does not have (we take any refusal);
- that the id of a question which approves an MCP tool starts with `asks::APPROVAL_ID` (read in the binary);
- that every change of a thread's rights is told (`thread/settings/updated`), and a subagent's too;
- that the rules told by `thread/inject_items` survive the compaction of a long chat (they did in one of two messages, §4.6; we tell them again);
- that a `turn/start` without a reply in time does not run later: do not blindly send it again.

Wire format checked against 0.179.0-alpha.5.1: recordings and pinned schema in `dev/fixtures/codex/`. Not in a recording, only in the schema: file, permission and MCP asks, thinking, the plan list, and the diff text of an added or deleted file. Seen from the real one on 2026-12-22 but not kept as a recording: file asks, a message after a `decline`, and a compaction we asked for, which is a turn with an id of its own and no items, and can be forked after; one that Codex makes by itself is an item of the running turn (`contextCompaction`).

### Antigravity

How each message is known (agy 1.6.0; `dev/fixtures/agy/` has the recordings):

- Recorded: `initialize`, `session/new` and `resume` with modes, models and options, `close`, `set_config_option`, `prompt` to `end_turn` with and without token counts, the updates for text, tool calls (an edit with its diff, commands with their output), mode, options, commands, title and usage; `agy usage --json`.
- Not recorded, but named in agy's own changelog or program: `fork` (at a message with `_meta.jetbrains.air.fork.messageId`, since 1.5.28; Clerse copies at the end only), `prompt` as steering, `cancel` (which also stops background work), `request_permission` with `allow_once`, `allow_always` and `reject_once`, forms for questions, the update for thought, error -32002 for a session that is gone.
- Only from the public protocol: the exact fields of all those, the other stop reasons, and the `plan` update (agy's program has no such message).

- MCP tools, from the changelog and the words in the program (1.6.4), in no recording: `alwaysLoad` is a mark of a tool in `tools/list` (since 1.3.3), not of a server; without it a tool of ours is called through `call_mcp_tool` (since 1.5.26), whose input has `ServerName`, `ToolName` and `Arguments`; a tool loaded at once is named `mcp_<server>_<tool>`. Recorded for agy's own tools only: an update has the tool's name in `name`, beside `title`, and its input in `rawInput` and again in `args`.

Proven by the recorded turn: the mode Auto that we set is in force. An edit in the folder and `cat` ran without an ask; a write outside it failed in agy's sandbox, without an ask too.

Not proven, because only a real turn can show it:

- that a resumed session still knows what was said: it was taken, but the quota was used up;
- that `cancel` stops a turn;
- that it takes `reject_once`, a `cancelled` outcome and our error reply as a refusal;
- which keys the input of an ask has: a command is looked for under a few names, and the whole input goes along in `Ask::details`;
- whether the diff of a change holds the whole file or a part (a new file is whole). Line numbers count from the start of the text it sends, so for a part they are too low;
- whether a command in Auto can reach the daemon's socket;
- whether agy's own subagents ask under a session id of theirs: nobody would see that ask;
- whether it runs a folder's hooks and starts its servers when nobody marked the folder as trusted, and whether with `session/new` already (`features/folder/pages.rs::own_shelf` has the files, from its guide);
- that it starts the server we name in `mcpServers`, lists its tools and passes `env` on; that `alwaysLoad` counts for the server of a client; that a call of ours comes with the `name` and input above. If one is otherwise, the call is an ordinary row and the tool answers that no running reply made it: nothing starts;
- whether two chats in one process, each with a server named `clerse`, get a server each. If not, the second one's calls come with the key of the first, and are refused;
- whether agy renames our server when the user has one named `clerse` too (its changelog, 1.5.26, says that names no longer collide); its calls would then be refused as above;
- whether it asks before a call of ours: in Auto its own judge decides. When it asks, the user gets the card. When it does not, the call runs without one, as with Claude and Codex (ADR 0031, known gaps). We mark no tool as read-only, which would let it through (1.6.0);
- how long it waits for an answer of a tool: `agent_result` takes up to 100 seconds;
- whether both replies of a steered turn count the same tokens (we take the larger count).

## 10. The stand-in CLIs

`clerse-fake-claude`, `clerse-fake-codex` and `clerse-fake-acp` (`crates/clerse-daemon/src/bin/`) replay a recording in place of the real CLI, for tests and development. They never spend quota.

### `clerse-fake-claude`

- `FAKE_CLAUDE_FIXTURE`: ndjson to replay; default: the embedded deny fixture.
- `FAKE_CLAUDE_DELAY_MS`: pause between lines.
- `FAKE_CLAUDE_LOG`: append argv + every stdin line.
- `FAKE_CLAUDE_RESUMED_FIXTURE`: ndjson used instead when argv has `--resume`: a resume miss.
- `FAKE_CLAUDE_CONTEXT`: answer to the daemon's `get_context_usage` request, which arrives after `result`: a path to a `control_response` JSON file (its `request_id` is replaced by the request's), `silent` (never answer), or unset or no such file (answer `subtype: "error"`).
- `FAKE_CLAUDE_USAGE`: what it says to `get_usage`: a path to the JSON that stands in the answer's `response`, else as `FAKE_CLAUDE_CONTEXT`. Both files are read at each request.
- `FAKE_CLAUDE_MODELS`: what it says to `initialize`: as `FAKE_CLAUDE_USAGE`; unset: `fake/initialize.json`, whose account is made up.
- `FAKE_CLAUDE_REMOTE`: how remote control answers (ADR 0051), also while a turn runs: a JSON file, read at each request, with the lines to say to `initialize` (the daemon's for remote control only), `on` and `off`, and to `interrupt` if it is named. After the answer to `on` can stand a whole turn from the phone. The `request_id` of an answer is replaced by the request's; `[]` never answers; a name left out is a CLI that does not know the switch; a line `{"exit": "<words>"}` writes the words to stderr and ends the process. Unset: the switch is not answered.
- `FAKE_CLAUDE_ASIDE_FIXTURE`: ndjson used instead when argv has `--permission-prompts`: a btw.
- `FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE`: a btw's fixture when argv also has `--resume`: a resume miss.
- `FAKE_CLAUDE_NO_READ`: set: never read stdin, just sleep: a process that stalls its writer.
- `FAKE_CLAUDE_HOLD`: set: a fixture that ends without `result` keeps the process up until stdin closes, as a CLI still thinking; unset, it exits 2 like a crashed one.
- `FAKE_CLAUDE_DEAF`: set: never answer an `interrupt`.
- `FAKE_CLAUDE_IDLE_FIXTURE`: ndjson written once, 400 ms after the first context answer, with no user message pending: output of an idle process, e.g. `bg_idle.ndjson`; with `FAKE_CLAUDE_CONTEXT=silent`: at once, instead of that answer.
- `FAKE_CLAUDE_LATER_FIXTURE`: ndjson used instead from a process's second turn on.
- `FAKE_CLAUDE_SHELLS`: a folder: a background task the fixture starts (`task_started` with `is_backgrounded`) runs until the file `<task>.end` is there, which holds its exit code, `stopped`, or `no report` (it ends well, but no turn follows; made up, not recorded). Its end is told as the real CLI does (recorded 2026-12-22, CLI 2.1.355): at once, and with a turn of the CLI's own as soon as none runs, which waits 5 s for an `interrupt`. `stop_task` ends one too, without a turn. What runs is listed at every change (`background_tasks_changed`), and an `interrupt` ends every agent among it (recorded: `interrupt_agents.ndjson`).
- `FAKE_CLAUDE_OWN_FIXTURE`: ndjson replayed as such a turn of the CLI's own, from its `init` on.
- `FAKE_CLAUDE_UUIDS`: set: a new session or a copy has a UUID as its id, like one of the real CLI, so that the daemon looks for its session file; unset: `fake-<pid>-<time>`, which names no file.
- `FAKE_CLAUDE_HANDBACK`: set: an agent that ends hands its report over: that turn's origin is a `peer`, and an empty one follows; recorded 2026-12-22, CLI 2.1.356.
- `FAKE_CLAUDE_OWN_DELAY_MS`: pause before each turn of the CLI's own.
- `FAKE_CLAUDE_OWN_SIGN`: a file: no turn of the CLI's own begins before it is there.
- `FAKE_BREAK`: a file: one line comes damaged, or the process dies there ("`FAKE_BREAK`" below).

It reads the prompt line (requests before it are answered, as the real CLI does) and replays the fixture; after each `control_request` it blocks until the matching `control_response` arrives; after `result` it answers context requests and, like the real CLI (recorded: `multiturn.ndjson`), replays the fixture again for every further `user` line on stdin, in the same session (same `session_id`) until stdin EOF, then exits 0. An `interrupt` during a turn ends it as the real CLI does (recorded 2026-12-22, CLI 2.1.354): its `control_response`, a user line that says so, and an error `result` whose `terminal_reason` is `aborted_streaming`; the process then takes the next message. While it waits for an answer (recorded: `interrupt_ask.ndjson`, `interrupt_agent_ask.ndjson`): it takes the request back first and fails the call, or ends the agent that asked. Between turns it ends the agents, and no turn follows. With `--resume <id>` and without `--fork-session` its session keeps that id (recorded: `resume_in_place_2.ndjson`); else it gets a new one. Every `assistant` line gets `uuid` = `u-<session_id>-<turn number, from 1>`, with the process id before the number in a process that goes on in a session (the real CLI always writes one; a fork resumes at it with `--resume-session-at`).

### `clerse-fake-codex`

- `FAKE_CODEX_FIXTURE`: a recording from `dev/fixtures/codex/`.
- `FAKE_CODEX_LOG`: append argv, the names of `OPENAI_*` / `CODEX_*` / `CLERSE_*` variables, and every stdin line.
- `FAKE_CODEX_SILENT`: comma-separated methods that get no answer.
- `FAKE_CODEX_REFUSE`: those that are always refused.
- `FAKE_CODEX_EXIT_ON`: a method that makes it write to stderr and exit 7.
- `FAKE_CODEX_FORKS_STAY`: set, a fork opens in the folder of the thread it copies, whatever `cwd` was asked for. Without it each thread opens in the asked folder, not in the recorded one, and names the asked `writable_roots`.
- `FAKE_CODEX_WRITES`: the files each `turn/start` on a thread of `thread/start` writes (a fork's, a side question's, writes nothing), as a command of that turn would: turns apart by `;`, files by `,`, relative to the thread's `cwd` (`a.txt;;b.txt,c.txt`: the first turn writes `a.txt`, the second nothing). It writes them 30 ms after the `turn/start` came, and each says which turn it was.
- `FAKE_BREAK`: a file: one line comes damaged, or the process dies there ("`FAKE_BREAK`" below).

A recording is cut into steps: one line the client sent, and all that Codex wrote until the client's next line. A line on stdin plays the first unplayed step with the same method (one for the same thread first), under the request's own id. So a client may leave out steps or mix two threads, but it gets a turn's rest only by doing what the recording did (answer the ask, interrupt, steer).

It never invents an outcome: an answer to an ask that differs from the recorded one ends the process with an error, and a request without a step gets an error reply. Six methods are answered without a step. Two of them no recording has: `mcpServerStatus/list`, which names no server; and `thread/settings/update`, which gives a thread started or forked here the sandbox that is asked for and reports all of its rights, in the real one's words. `thread/inject_items` gets an empty result, as from the real one. Three are answered as in `background-terminals`: `thread/unsubscribe`; `thread/backgroundTerminals/list`, with the terminals that were named so far and have not ended; and `thread/backgroundTerminals/terminate`, which says `terminated: true` only for one of those. The end that the real one tells after it comes only from a step.

### `clerse-fake-acp`

- `FAKE_ACP_FIXTURE`: a recording from `dev/fixtures/agy/`, or a script in its format.
- `FAKE_ACP_LOG`: append argv, the names of `GEMINI_*` / `GOOGLE_*` / `ANTIGRAVITY_*` / `AGY_*` / `CLERSE_*` variables, and every stdin line.
- `FAKE_ACP_SILENT`: comma-separated methods that get no answer.
- `FAKE_ACP_EXIT_ON`: a method that makes it write to stderr and exit 7.
- `FAKE_ACP_USAGE`: a file with the answer to `usage --json`; without it that fails.

It plays as `clerse-fake-codex` does: a line on stdin plays the first unplayed step with the same method (one for the same session first), or the step that answers the same ask. One thing differs. In ACP the reply to a prompt comes after the answers to its asks, so in a later step: a reply gets the id that the client really used for the request, whichever step it is in.

It never invents an outcome: an answer to an ask that differs from the recorded one ends the process with an error, and a request without a step gets an error reply. Two methods are answered without a step because no recording has them: `session/close`, and `session/set_config_option`, which changes the setting in what the session was opened with and returns all of them. A copy whose recorded reply names no settings has those of its original.

### `FAKE_BREAK`: a damaged line

`FAKE_BREAK` names a file that holds `<n> <how>`: what happens to the `n`-th line (from 0) of the first process that finds it; that process removes it, so the next one is whole. The damaged line says first what it is and whose, as the real CLIs do, so its first half does too, whatever order `serde_json` was built to write.

- `cut`: only its first half comes, with a line end. `glue`: without one.
- `bytes`: a byte in its middle is no UTF-8. `long`: it is 50 MB long. `type`: its texts are numbers.
- `drop`: it does not come. `twice`: it comes twice. `swap`: it comes after the next one.
- `mute`: nothing comes any more and nothing is read, but the process stays.
- `dies`: half of it comes, then words on stderr and exit code 3. `quiet`: the same without words. `leaves`: exit code 0 before it. `killed`: SIGKILL before it. `orphan`: as `dies`, and a child holds its stdout and stderr open.
