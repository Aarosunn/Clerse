# Experiment to run: native resume vs pasted transcript vs compact (noted 2026-11-29)

Status: not run. Post-v0 idea from the owner: let Clerse "modify" a chat's history (drop redundant tool calls,
status lines, unused skills/MCP; apply owner edits to replies) and send the cleaned history at the next cache
miss, when the full history is paid at full price anyway.

## Question
How much worse does Claude continue a task from a pasted, cleaned transcript than from a native resume, and how
does it compare with `/compact`?

## Setup
One task with a clear pass/fail (for example: a small multi-step code change in a throwaway repo, stopped halfway).
Continue it three ways from the same point, several runs each:

| Arm | How |
|---|---|
| Native | `claude -p --resume <id> --fork-session` |
| Pasted | Fresh session; first user message = the cleaned transcript as text, then the same next prompt |
| Compact | Resume, run `/compact`, then the same next prompt |

Optional fourth arm: a session file written by us and resumed (undocumented format; only if Pasted is clearly worse).

## Measure
- Task result: pass/fail, and steps forgotten or redone.
- Files re-read that were already in the history (lost trust in quoted tool results).
- Earlier instructions still followed (plant one early, for example a naming rule).
- Tokens: input, cache read, cache write, output; number of turns.

## Rules
- Throwaway repo and a separate `CLAUDE_CONFIG_DIR` data folder; cheap model first (haiku), then the default model.
- Uses real quota: a spike, not a test. Keep it out of `cargo test`.
- One run per arm proves nothing: at least 5 runs each before drawing a conclusion.

## Decides
- Pasted about as good as Native: build history cleaning on official inputs only (no session-file writing).
- Pasted clearly worse, Compact fine: clean less, lean on compaction.
- Both poor: test the fourth arm; that path needs an ADR (it touches the claude driver).

## Second experiment: branches sharing a cleaned prefix, with the cache markers confirmed
Question: when two branches share a cleaned prefix, does the second one read it from cache?

| Arm | How |
|---|---|
| Paste per branch | Each branch = fresh session, one message "cleaned shared part + own turns + prompt" |
| Base session + forks | Send the cleaned shared part once as a new session (short reply), then each branch = `--resume <base> --fork-session` + "own turns + prompt" |
| Control | Two native forks of the original session (today's behaviour) |

Measure, on the second branch of each arm: `cache_read_input_tokens` vs the shared part's size.

Confirm the cache markers, not only infer them: run with Claude Code's own telemetry switch
`OTEL_LOG_RAW_API_BODIES=file:<dir>` (v2.1.111+; needs telemetry on with a console or logs exporter: check the
monitoring docs for the exact variables). In the saved request bodies, record where `cache_control` sits (which
blocks, which TTL) in each arm, and after a resume + fork.
- First check that the saved files hold no login token or auth header; if they do, stop and delete them.
- The files hold the whole conversation: scratch directory only, experiments only, never in normal Clerse runs.
- Also record: does a plain resume + fork turn (what the daemon does every turn) get a full cache read?

## Verified facts (2026-11-29, claude 2.1.332, haiku, one run each)
- File checkpoints are OFF by default in `claude -p`; `CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=1` turns them on.
- Rewind works in `-p` with that variable set, two ways:
  - stdin: `{"type":"control_request","request_id":"r1","request":{"subtype":"rewind_files","user_message_id":"<uuid>"}}`
    (`"dry_run":true` lists the files without changing them). The uuid is the one we put on the user message.
  - CLI: `claude -p --resume <session> --rewind-files <uuid>` with no prompt.
- Rewind restores Edit-tool changes only (Write not tested); Bash changes stay. The model is not told about the rewind.
- `/compact [instructions]` sent as a user message works; a `system` `compact_boundary` event reports
  `pre_tokens` / `post_tokens`.
- A `PreCompact` hook can block compaction (exit 2) or add instructions (stdout, exit 0). Only the manual trigger
  was run; `auto` is not verified. A blocked compaction still ends with `result` `is_error: false`: read
  `compact_result` / `compact_error` on the `system` `status` event.
