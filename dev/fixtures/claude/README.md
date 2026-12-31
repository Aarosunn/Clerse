# dev/fixtures/claude

Real `claude` stdout (stream-json, one JSON value per line), sanitized. Never hand-edited
(CLAUDE.md): re-record instead. `clerse-fake-claude` replays them; parser and daemon tests read
them (`crates/clerse-daemon/src/drivers/claude/tests.rs`, `tests/daemon/`).

## How a fixture is made

- **Recorder**: the real-tier capture tests in `crates/clerse-daemon/tests/real/captures.rs`
  (helpers in `record.rs`). Each capture is one `RealRun` (`run.rs`): gated by `CLERSE_REAL=1`,
  every `claude` process capped at $1 through `dev/scripts/real/claude-capped.sh`, one row per run in
  `docs/status/cost-ledger.csv`, refused if spent + reserve could pass $50.
- **Two routes**: through the daemon (`client::run_daemon`: the daemon's own argv, env scrub and
  permission bridge), or `record::Direct` for a flag the daemon cannot pass yet: the daemon's chat
  argv (`record::chat_args`, checked against the daemon's real spawn by the free test
  `the_recorders_argv_is_the_daemons`) with another `--permission-mode` or extra flags, env
  scrubbed by `clerse_daemon::scrub_claude_env`.
- **Approvals**: none, in every capture. Every `can_use_tool` is denied ("real-tier recording:
  not approved"). No capture needed an approval: the subagent's spawn and its Glob/Read inside
  the project were never asked.
- **Run one**: `CLERSE_REAL=1 cargo test -p clerse-daemon --test real real_capture_subagent --
  --ignored --nocapture`.
- **Raw stdout** is kept in `.target/tmp/fixture-raw/` (build dir, never committed; it holds the
  unsanitized text), with the run's project path beside it (`<name>.cwd`), so a fixture can be
  re-sanitized after a rule change without spending again. Run exactly:
  `CLERSE_SANITIZE=1 cargo test -p clerse-daemon --test real sanitize_committed_fixtures --
  --ignored` (it also re-sanitizes every committed file in place). Rewritten lines are printed
  with sorted keys by the sanitizer itself, so the output does not depend on which serde_json
  features a build unifies (`preserve_order`); keep to this `-p` invocation anyway.
- **Scratch project**: an empty `proj` dir in the run's temp dir, written as
  `/tmp/clerse-fixture-proj` (its transcript key as `-tmp-clerse-fixture-proj`).
- **Left on the recording machine**: the run's temp dir is deleted, but the CLI keeps each
  session's transcript under `~/.claude/projects/-tmp-clerse-real-*`. That is outside the repo;
  the recorder does not delete it.

## Sanitizer (`crates/clerse-daemon/tests/real/fixture.rs`)

The free check `committed_fixtures_hold_no_personal_data` fails if any file here (this one too)
has: this machine's `$HOME`, or `$USER` or its host name as a word; a home dir other than
`/home/user`; an MCP tool name (the `mcp` + `__` prefix); an email; a key that may name the
account (containing organization, account or email, `org_id`, or ending in `uuid` other than the
CLI's message ids); a token-looking string (a provider key prefix from `CREDENTIAL_PREFIXES`, the
o-auth word in any case, a run of 40+ chars mixing case and digits, or 40+ hex chars with a
digit; signature and base64 blobs are exempt; `msg_…`, `toolu_…` ids and uuids are short enough;
this file cannot spell those words out); or anything the sanitizer would still change. Each file
must also be a fixed point of `sanitize`. Neither the check nor the sanitizer reads `~/.claude`.

`sanitize` works line by line. An unchanged line is kept byte for byte; a changed line is
re-serialized with sorted keys and every number as recorded (its own JSON reader parses floats
with Rust's correctly rounded parser; serde_json's default one can be one ULP off, and its
`float_roundtrip` feature would change float parsing for the whole workspace's tests). Non-JSON
lines are kept as they are. Rules:

- **Paths**: the run's project becomes `/tmp/clerse-fixture-proj`; `$HOME` and any other home
  dir become `/home/user`; `messaging_socket_path` becomes `/run/user/1000/cc-socks/0.sock`
  (it holds a pid).
- **Credentials**: `credential_expires_at` is removed.
- **Hook lines are dropped** (`system` subtypes `hook_started`, `hook_response`, …): they name
  the user's hooks and carry their exit codes and output. Nothing in Clerse reads them.
- **Config echo**, in `system` and `control_response` lines only: `mcp_servers`, `mcpTools`,
  `mcpInstructions` are emptied and any list entry with an MCP name is dropped.
- **Built-in names (the rule)**: `slash_commands`, `terminal_slash_commands` and `skills` keep
  only the names in the committed built-in list for the capture's CLI version
  (`crates/clerse-daemon/tests/real/claude-commands-<version>.txt`, else the newest list), and
  `agents` only that list's agents. A list is made from the recordings, never by hand: its
  `[commands]` are exactly the names and aliases that version's `commands_changed` lines mark
  `builtin: true`, which the free test `the_builtin_lists_are_the_recorded_marks` checks. A
  capture on a new CLI version fails that test until its list is committed (then re-sanitize
  from the raw capture). `commands` keeps the `builtin: true` entries the list names;
  `skillFrontmatter` keeps `source: "built-in"`; `plugins` keeps `path: "builtin"`;
  `memoryFiles` keeps only `type: "Project"` entries.
- **Context sizes** (the `get_context_usage` answer): a category for something dropped carries
  only what is kept: `mcp_*` categories 0, `custom_agents`, `memory_files` and `skills` the
  tokens of the kept entries (and `skills.totalSkills`/`includedSkills` their count); `gridRows`
  squares follow their category; `messageBreakdown.attachmentsByType` entries named `mcp_*` or
  `hook_*` are 0. A ToolSearch result's `tool_use_result.total_deferred_tools` is 0 (it counts
  the user's MCP tools).
- **Rate limits**: a `rate_limit_event` keeps its shape (every key; `status` and
  `rateLimitType` as recorded) with placeholder values: `utilization` 0.5 (0.95 when its
  window's `status` is `allowed_warning`, 1.0 when `rejected`), `resetsAt` 1800000000 for
  `five_hour` and other windows, 1800604800 for `seven_day`, `surpassedThreshold` 0.9,
  `overageStatus` `rejected`, `overageDisabledReason` `redacted`, `isUsingOverage` and
  `overageEnabled` false. The message and the `result` of a reached limit (`api_error:
  "usage_limit_reached"`) get the same values, and of their text only what was hit and "resets 8am
  (UTC)" stay: the CLI writes the machine's time zone there, and after it what else the account can
  spend.
- **Left alone**: ids; the context answer's aggregates (`totalTokens`, `percentage`,
  `apiUsage`), `slashCommands` counts and the other attachment sizes: sizes of a mix of the CLI's
  and the user's config, with no names in them; `apiKeySource: "none"`.

## The fixtures

Cost is the CLI's own `total_cost_usd` (cumulative per session) from the file's `result` lines.

### CLI 2.1.358 (2026-12-25, Haiku)

Made by `real_capture_resume_in_place` (`Direct`, four sequential processes in one scratch project,
each ended before the next started): `--resume <id>` without `--fork-session` and without
`--resume-session-at`.

| fixture | cost | shows |
|---|---|---|
| `resume_in_place_1` | 0.004436 | Clerse args (`auto`) + `--name "First name"`: creates `<id>.jsonl`, remembers PINEAPPLE, writes `custom-title` (`customTitle`) and `agent-name` (`agentName`) rows |
| `resume_in_place_2` | 0.004674 (0.000238 its turn) | Clerse args + `--resume <id> --name "br-First name"`: same `session_id`, appends to `<id>.jsonl` with `parentUuid` = step 1's last uuid, updates name rows to `br-First name`, remembers BANANA |
| `resume_in_place_3` | 0.006051 (0.001377 its turn) | minimal args (`-p`, stream-json, `--verbose`, `--model haiku`, `--resume <id>`): same `session_id`, appends to `<id>.jsonl` chained to step 2's last uuid, recalls PINEAPPLE and BANANA, remembers CHERRY, keeps `br-First name` |
| `resume_in_place_4` | 0.006415 (0.000364 its turn) | Clerse args + `--resume <id>`: same `session_id`, appends to `<id>.jsonl` chained to step 3's last uuid, recalls PINEAPPLE, BANANA and CHERRY |

### CLI 2.1.358 (2026-12-27, Haiku)

Made by the recorder above (`Direct`), one run each. What the session files held is in `docs/spec/DRIVERS.md`, section 4.5.

`real_capture_resume_after_a_stop`: a chat of the daemon whose second reply was stopped, then three processes with the
minimal args and `--resume <id>`, without `--fork-session`. The first and the third are kept.

| fixture | cost | shows |
|---|---|---|
| `resume_after_stop` | 0.001717 | the first message after the stopped reply: same `session_id`, knows PINEAPPLE and "forty-two", the last whole number it wrote. The total has its own turn only |
| `resume_after_kill` | 0.002079 (0.000362 its turn) | the first message after a process that was killed (SIGKILL) while it wrote: same `session_id`, knows PINEAPPLE and what it was asked before the kill |

`real_capture_compact`: one process with the daemon's chat argv, seven turns. The copies and the resume after it are not kept.

| fixture | cost | shows |
|---|---|---|
| `compact` | 0.007802 (0.000897 `/compact`) | four short exchanges, `/compact`, two messages, all in one session. `/compact`: `status` twice, an init, `compact_boundary` with both sizes and the ids of what was kept, the summary and "Compacted" as `user` lines, a result with an empty text; no `assistant` line. The next turn remembers WALNUT, the last one knows it and PINEAPPLE |

### CLI 2.1.356 (2026-12-23, Haiku)

Recorded by a probe of the v0.2.0 run with the daemon's flags (`--permission-mode auto`), five messages in
one process, in a project whose `.claude/settings.json` had `"ask": ["Bash(python3 *)"]`. The file is that
process's stdout after `sanitize`.

| fixture | cost | shows |
|---|---|---|
| `ask_rule` | 0.009145 | sent: a yes to each request. `python3 -c 'print(1)'` alone asks with the type `rule` and `projectSettings`. `touch a.txt && python3 -c 'print(1)'` and `echo hi \| python3 -c 'print(2)'` ask with the type `subcommandResults` and name no rule, no part and no source. `ls` and `ls; touch b.txt` ask nothing |

`usage_limit` is the stdout of another process of that run, started by the daemon itself for a message in a
chat: the account's 5-hour limit was reached, which nobody had planned. Also after `sanitize`.

| fixture | cost | shows |
|---|---|---|
| `remote_phone` | 0 | remote control on, then two messages typed on the phone: each is only `command_lifecycle` lines with its `command_uuid` (`queued`, `started`, after the result `completed`), its result has `origin.kind: "human"`; the ask in the second was answered on the phone (`control_cancel_request`). Last a message sent on stdin without a `uuid`, which has neither. Recorded 2026-12-31 by hand with 2.1.358, ids and link replaced; the texts of the messages are in no line |
| `usage_limit` | 0 | a `rate_limit_event` with the status `rejected`, a `<synthetic>` message with `error: rate_limit`, `api_error: usage_limit_reached` and the limit in `api_error_params`, then a result with `is_error: true`, `subtype: "success"`, `api_error_status: 429` and the same text; last the answer to the daemon's question about the context |

The probe of `ask_rule` ran the last two commands with python3 in a project without the rule: no request for either
(not kept as a fixture, nothing in it asks).

### CLI 2.1.355 (2026-12-22, Haiku)

Recorded by the same probe as the 2.1.354 ones below, one process per file. "Sent" names what was
written to its stdin besides the first message.

| fixture | cost | shows |
|---|---|---|
| `interrupt_ask` | 0.006200 | sent: an interrupt while its own Write request was open; the file ends with that turn, the probe went on with a message, which was answered. The request is taken back (`control_cancel_request`), the call fails, the turn ends `aborted_tools`; the file was not written; the background `sleep` and the process go on |
| `interrupt_agent_ask` | 0.007806 | sent: a message while the Bash request of a background agent was open, an interrupt at that turn's init, and 3 s later a yes to the request. The request is taken back and the agent ends (`killed`, `stopped`) before the turn does (`aborted_streaming`); the yes did nothing and got no line. The process stayed up until the probe closed its stdin 50 s later |
| `interrupt_agents` | 0.014264 | sent: an interrupt at the init of the turn the CLI starts for the end of one of three background agents, 5 s later a yes to the request the first one waited with. The interrupt ends both others, the one that asks and the one whose `sleep 80` runs (`killed`, `stopped`, the command too), before the turn does (`aborted_streaming`); the yes did nothing. `background_tasks_changed` lists what is still open before each turn |
| `own_turn_interrupted` | 0.007346 | sent: an interrupt at the init of the turn the CLI starts for an agent's end, 5 s later a message. The turn ends with its `origin`; the message is answered, and the agent's answer is known |
| `own_turn_first` | 0.005454 | sent: a message as a background `sleep` ended. The CLI's own turn comes first, with its `origin`, then ours without one |
| `not_logged_in` | 0 | a message sent with an empty config folder: nobody is signed in there. No request goes out; a `<synthetic>` message with `error: authentication_failed`, then a result with `is_error: true`, `subtype: "success"`, no `api_error_status`, and the text "Not logged in · Please run /login" |

The two below come from other probes (daemon-like argv; the second one's log
had both directions, with `<redacted>` for the signatures of thoughts: only the lines received are here).

| fixture | cost | shows |
|---|---|---|
| `moved_to_background` | 0.002283 | nothing sent. A foreground `sleep 20` with a timeout of 3 s. When it is up, `background_tasks_changed` and its one `task_started`, with `is_backgrounded: true`; then the call's result ("was moved to the background", `backgroundTaskId`) and the turn's end. No `task_updated` says that it moved. Its end and the CLI's own turn for it come as for a command that began there |
| `agent_nested_ask` | 0.014514 | sent: a yes, 3 s after the request. An agent in the background starts one of its own in the foreground, after the turn's `result`; that one asks for a Bash call. The request has the inner agent's `agent_id`; the yes is heard, the call runs, both agents end, the CLI's own turn follows |

### CLI 2.1.354 (2026-12-22, Haiku)

Recorded by the v0.2.0 run's own probe, not by the recorder above: `claude` in stream-json mode,
`--permission-mode default` as its init says, one process per file, `interrupt` written to its stdin
while it worked. Its log had both directions with times and `<redacted>` for some values; these files
are the lines received, unchanged but for `sanitize`. `interrupt_text` ends after the second turn;
the probe went on with mode and model changes.

| fixture | cost | shows |
|---|---|---|
| `interrupt_text` | 0.006334 (0.005548 the stopped turn) | interrupted while it counted; asked in the next turn for the last number it wrote, it knows |
| `interrupt_tool` | 0.003880 (0.003115 the stopped turn) | interrupted in a foreground `sleep 47`: the tool fails, the process of the tool is gone, the next turn works |
| `subagent_forwarded` | 0.006773 | thinking, then a Haiku subagent with `--forward-subagent-text` and nothing interrupted: its task and its answer are whole `user` and `assistant` lines with its `parent_tool_use_id`, no deltas. The turn's own `usage` has 0 five-minute cache tokens, `modelUsage` has 21,489, those of the subagent's message: its cost is in the turn's |

### CLI 2.1.339 (2026-12-08, Haiku unless named)

| fixture | route and flags | cost | shows |
|---|---|---|---|
| `subagent` | daemon chat turn (`--permission-mode manual`, stdio bridge, `--tools` allowlist) | 0.011148 | a general-purpose subagent on haiku: TaskCreate, Glob, Read, TaskUpdate |
| `mode_auto` | Direct, `--permission-mode auto` | 0.007713 | a Write and a Bash with no control_request |
| `mode_plan` | daemon turn with `permission_mode: plan` (`--permission-mode plan --model haiku`) | 0.127040 | plan mode answers on Sonnet |
| `session_clear` | Direct, manual: a turn, then the literal `/clear`, then a question | 0.008804 (4390 + 4414 micro-dollars, two sessions) | `/clear` in `-p` mode |
| `session_resumed` | Direct, manual, `--resume <session_clear's first session> --fork-session` | 0.005206 (0.000816 for its turn) | the fork remembers |
| `session_fresh` | Direct, manual | 0.003897 | a fresh session does not |
| `model_haiku`, `model_sonnet`, `model_opus`, `model_fable` | Direct, manual, `--model <alias>`, prompt `/model` | 0 each | the alias each init reports |
| `model_fable_turn` | Direct, manual, `--model fable`, a one-word turn | 0.505104 | the API accepts `fable` |
| `tasks_chat` | daemon chat turn | 0.006917 | TaskCreate and TaskUpdate, never asked |
| `tasks_btw` | daemon btw on that turn (`aside.ask`: `--permission-prompts none`, forks the chat's session, same task list) | 0.003601 | TaskUpdate in a btw, never asked |

### Older captures (sanitized by earlier recorders)

| fixture | CLI | shows |
|---|---|---|
| `allow`, `deny`, `ask`, `resume` | 2.1.332 | Bash allowed; Write denied; AskUserQuestion as a `can_use_tool`; a `--resume` turn |
| `multiturn`, `fork_at` | not kept (init reduced) | two turns in one live process (cumulative totals); `--resume-session-at` fork |
| `api_error` | not kept | `--model no-such-model`: `is_error: true`, `api_error_status` 404 |
| `gone`, `gone_uuid` | not kept | `--resume` of a missing session / uuid |
| `attach`, `aside_A`, `aside_deny` | not kept | image attachment; btw with the chat's tool list; btw Write denied by the CLI |
| `bg_idle`, `plan` | 2.1.332 | a parked process woken by a background shell; plan mode writes its plan file unasked |
| `plan_tasks`, `btw_tasks`, `btw_fork_notasks` | 2.1.333 | Task tools in a chat; btw with and without `CLAUDE_CODE_TASK_LIST_ID` |
| `context_usage.json` | not kept | the `get_context_usage` control_response |

### CLI 2.1.355 (2026-12-22, Haiku)

Made by the recorder above (`Direct`, `--permission-mode auto`), `real_capture_background_agent` and
`real_capture_agent_of_an_agent`. Nothing was asked.

| fixture | cost | shows |
|---|---|---|
| `agent_background` | 0.004946 (0.002849 its turn) | an agent with `run_in_background`: `task_started` has `is_backgrounded: true`, its call is answered at once ("Async agent launched"), and all its lines but that come after the turn's `result`. The end of its own command is a `task_notification` too, with that command's tool id. Then the CLI starts two turns by itself: one with the agent's report (`result.origin.kind: "peer"`, `handback: true`), whose cost has what the agent spent after the first `result`, and an empty one (`origin.kind: "task-notification"`, 0 turns, no cost) |
| `agent_nested` | 0.009774 | an agent that starts an agent (`spawn_depth: 2`): the inner one's lines have the inner call's id as `parent_tool_use_id`, and that call comes before its `task_started` |

In both an agent gives its answer with a tool, `SubagentHandback {message}`, and writes no text; the
result of the call that started it only says that the report was delivered.

## Findings on CLI 2.1.339

**(a) Subagent stream** (`subagent`)
- The init's `tools` lists `Task`, but the call is a top-level `tool_use` named `Agent`, input
  `{description, subagent_type: "general-purpose", model: "haiku", run_in_background: false,
  prompt}`.
- The subagent's own lines are `user`/`assistant` lines whose `parent_tool_use_id` is that call's
  id (13 here): first its prompt as a `user` text line, then one `assistant` line per tool call
  (`message.model: "claude-haiku-5-5"`), then a `user` `tool_result` line per call. No
  `stream_event` deltas for the subagent. Its four first calls (ToolSearch, Glob, Read, Read) all
  arrived before their four results.
- Lifecycle, as top-level `system` lines: `task_started` (`task_id`, `run_id`, `tool_use_id`,
  `description`, `subagent_type`, `is_backgrounded: false`, `spawn_depth: 1`,
  `task_type: "local_agent"`, `prompt`); one `task_progress` per subagent tool call, written just
  before that call's `assistant` line (`description` such as "Reading a.txt", `usage`
  `{total_tokens, tool_uses, duration_ms}`, `last_tool_name`); `task_updated`
  (`patch: {status: "completed", end_time}`); `task_notification` (`status: "completed"`,
  `summary`, `output_file`, `usage`).
- The spawn's result line carries `tool_use_result` with `agentType`, `resolvedModel:
  "claude-haiku-5-5"`, `toolsUsed`, `totalDurationMs`, `totalTokens`, `totalToolUseCount`,
  `toolStats`, `usage`. No effort is reported anywhere (the init has
  `per_turn_effort_active: true`).
- The subagent can use the Task tools (it created and completed task #1). Nothing was asked:
  no control_request for the spawn, Glob, Read or the Task tools under `manual`.
- The subagent's own words are not among its lines without `--forward-subagent-text`
  (`subagent_forwarded` has it).

**(b) Permission modes** (`mode_auto`, `mode_plan`)
- `--permission-mode auto`: init `permissionMode: "auto"` (not mapped to `acceptEdits`). A Write
  of `probe.txt` and a Bash `cat probe.txt` ran with no control_request (the file existed
  afterwards): auto skips the permission bridge for these.
- `--permission-mode plan` with `--model haiku`: init `permissionMode: "plan"`. The init says
  `model: "claude-haiku-5-5"`, but the reply's `message.model` is `claude-sonnet-5-5` and
  `modelUsage` has only Sonnet. Two samples (`mode_plan` on 2.1.339 and `plan` on 2.1.332):
  plan mode answered on Sonnet with `--model haiku`. Plan mode with `--model sonnet`, `opus` or
  `fable` is untested. A one-word reply cost $0.127 (31,749 cache-creation tokens on Sonnet).
- The daemon's `--permission-mode manual` reads back as `permissionMode: "default"`.

**(c) Sessions and `/clear`** (`session_*`)
- Fresh: one init with a new `session_id`; asked for the code word, it answers NONE.
- `--resume S --fork-session` after S's process exited: a new `session_id` (not S), and it
  remembers (PINEAPPLE). Its `total_cost_usd` (0.00520582) includes the source session's
  (0.00438981; output tokens 76 = 66 + 10), as `per_turn_cost` assumes.
- A btw forked from a live chat does not: `tasks_btw`'s total (0.00360085) is below
  `tasks_chat`'s (0.00691687), so it is the btw's own turn only. The daemon does not need to know which:
  it takes `model_usage_since_last_result`, the turn's own cost in both. Without that field
  `per_turn_cost` subtracts the chat's total, and takes a total below it as unknown.
- The literal `/clear` sent as a user message in `-p` stream-json mode: after the previous
  `result` comes a `conversation_reset` line (`trigger: "clear"`, `new_conversation_id`,
  `user_message_uuid`, `timestamp`), a `system:background_tasks_changed` (`tasks: []`), a
  `system:init` with a new `session_id`, and a `result` with `result: ""`,
  `local_command: "clear"`, `num_turns: 0`, `total_cost_usd: 0` in the new session. The next
  message gets another init (same new id) and has no memory (NONE). `new_conversation_id` is
  not the new `session_id`.
- The new session's totals start again from 0, so a process's spend is the sum of each
  session's last total. The ledger's `process_cost` (and `dev/scripts/lib/realrun.py`) add the
  total before each `conversation_reset`, so a process that clears is never undercounted.
- If the daemon ever sends a literal `/clear`, `per_turn_cost`'s base must reset at the new
  session id.
- Files: the transcript dir held `<S1>.jsonl` and `memory` before `/clear`; after it, `<S1>.jsonl`
  is still there and `<S2>.jsonl` is added. Nothing was deleted. No control_request.

**(d) `--model` aliases** (`model_*`)
- init `model`: haiku is `claude-haiku-5-5`, sonnet `claude-sonnet-5-5`, opus `claude-opus-5-5`,
  fable `claude-fable-5-2`.
- `/model` is answered locally, with no model call: a synthetic `assistant` line
  (`model: "<synthetic>"`) and a `result` with `local_command: "model"`, `total_cost_usd: 0`, and
  text such as "Current model: `Fable 5.2` (effort: low)", then the usage line: "Available:
  sonnet, opus, haiku, fable, best, sonnet[1m], opus[1m], fable[1m], opusplan, default, or a
  full model ID." Default effort shown: haiku medium, sonnet medium, opus xhigh, fable low.
- The API accepts `fable` (`model_fable_turn`): a one-word turn answered OK from
  `message.model: "claude-fable-5-2"`, `is_error: false`. It cost $0.505104: 31,558
  cache-creation tokens on Fable (`costUSD` in `modelUsage`), far more than the cents expected.
  Budget any real Fable test accordingly.
- `/cost` (an alias of the built-in `usage`) is local and free too, but it prints the account's
  usage (reset times in the local time zone, request counts, top MCP servers): recorded once,
  not committed.

**(e) Task tools under the daemon's flags** (`tasks_chat`, `tasks_btw`)
- Chat (`manual` + `--permission-prompt-tool stdio`): ToolSearch (`select:TaskCreate,TaskUpdate`),
  TaskCreate ("Task #1 created successfully: probe"), TaskUpdate; zero control_requests.
- Btw (`manual` + `--permission-prompts none`, forked from the chat, same task list):
  ToolSearch, TaskUpdate ("Updated task #1 status"); zero control_requests.
- The Task tools are deferred: the model loads them with ToolSearch first (`tool_reference`
  results).

**Also seen on 2.1.339**
- Without the sanitizer, the init lists the user's MCP servers and tools, plugin-namespaced
  skills and agents, and non-built-in plugins with their paths; `commands_changed` lines list
  every command with its description.
- New on most lines: `written_at`. New init fields: `per_turn_effort_active`,
  `memory_paths.auto`, `messaging_socket_path`.

**Not recorded**: the answer to the control request `initialize`, from which Clerse reads the models. It tells who is
signed in, so it does not belong here. `clerse-fake-claude` answers with a made-up one
(`crates/clerse-daemon/src/bin/fake/initialize.json`).

**Still unknown**: whether a describe tool can be offered without changing the `--tools`
allowlist (ADR 0010: the btw's cache prefix); writes after a plan is approved; plan mode's model
with `--model` other than haiku; Bypass (never run for real: fake-claude only).
