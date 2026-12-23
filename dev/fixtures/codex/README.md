# dev/fixtures/codex

Real `codex app-server` sessions (0.179.0-alpha.5.1, 2026-12-21, model gpt-6-luna), sanitized. Never
hand-edited: re-record instead. `clerse-fake-codex` replays them; the driver's tests read them
(`crates/clerse-daemon/src/drivers/codex/tests.rs`, `process_tests.rs` beside it, `crates/clerse-daemon/tests/daemon/codex_chats.rs`).

One JSON object per line: `dir` (`send` = the client's line, `recv` = Codex's) and `msg`, the message
itself. Codex leaves out `"jsonrpc"`.

| File | Shows |
|---|---|
| `models-limits.jsonl` | `model/list` (9 models), `account/rateLimits/read` |
| `approvals-edit.jsonl` | six turns on one thread: text; a command inside the sandbox; an ask allowed; an ask declined; a file edit (no ask); a refused plan request |
| `subagent-question.jsonl` | a subagent, whose thread's messages arrive unasked; a question as an `agentMessage` with `questions`; plan mode (plain text); a resume; a fork refused for lack of `excludeTurns` |
| `fork.jsonl` | an ephemeral read-only fork at an older turn |
| `interrupt-steer.jsonl` | an interrupt during `sleep 41`, whose terminal lives on until `backgroundTerminals/clean`; its `item/completed` comes after the next `turn/start`; then a steer |
| `background-terminals.jsonl` | 2026-12-22, two turns that leave commands running (read-only sandbox, approval `never`; it begins with the first `turn/start`): output during and after a turn, though never the first line; one that ends by itself (`failed`, exit 3, with all its output); `backgroundTerminals/list`; `terminate`, after which its `item/completed` comes at once (`failed`, exit -1) and the others go on; `thread/unsubscribe`, which ended none (seen from outside: the process lived on 10 s later). Closing stdin after the last line ended Codex (exit 0) and every command |
| `question.jsonl` | 2026-12-23, model gpt-6.2-sol, with `features.default_mode_request_user_input=true`; it begins with the first `turn/start`. Three turns with a question that Codex waits for (`item/tool/requestUserInput`), for which it sends no item: one answered, two for which the time ran out (with Clerse's words of that day). Kept by a tee that leaves out the pieces of a text, `account/rateLimits/updated` and `mcpServer/startupStatus/updated`: the whole texts are in `item/completed` |
| `resume-badmodel.jsonl` | a resume in a new process; a model that does not exist |

Not recorded: thinking, a plan list, asks for files,
permissions, MCP servers and subagents. The driver follows the schema
there. `thread/settings/update` was seen with the real one on 2026-12-22 (signed out, no turn), but is in
no file here; the fake answers it in the same words.

## Sanitizer

`dev/scripts/tools/codex-fixtures.py <raw-dir>` writes the files; `--check` checks what is committed
(both fail on an email, a home folder, a real id, a token, this machine's or user's name). Ids are
numbers (the same id is the same number in every file) and the home folder is `/home/user`: the first
recorder did that itself, for `background-terminals` and `question` the script does. The script then drops:
- messages the driver never reads and that tell about the account or its config: `account/updated`,
  `config/read`, `mcpServer/startupStatus/updated`, `remoteControl/status/changed`, `skills/changed`,
  `thread/readState/changed`, `turn/moderationMetadata`;
- the account's fields in kept messages (plan, credits, resets, experiments, access programmes), git and
  content hashes, and Codex's own plan-mode prompt. The usage
  windows stay: they were at 0 %.

## `schema/`

The JSON Schema of the messages the driver uses, as exported by that version. After a Codex update,
`dev/scripts/tools/codex-schema.sh <path of codex>` exports them again and names those that differ;
read them, then widen `TESTED` in `drivers/codex/command.rs`.
