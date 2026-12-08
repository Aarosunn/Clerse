# Experiment to run: native resume vs pasted transcript vs compact (noted 2026-11-29)

Status: run 2026-11-30 (run 6), results at the end. Raw data: `target/run-notes/run6/exp/`, interpretation: `target/run-notes/run6/exp-interpretation.md` (both now in the run-notes backup `~/Backups/clerse/run-notes-2026-12-07.tar.zst`). Post-v0 idea from the owner: let Clerse "modify" a chat's history (drop redundant tool calls,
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

## Results (run 6, 2026-11-30, claude 2.1.332; real cost ≈ $2.9 total incl. follow-ups)
Flags for every run: `-p --output-format stream-json --verbose --setting-sources project --strict-mcp-config`,
env scrubbed. Cache TTL on this account is 1h, so costs are warm-cache figures unless stated.

**Exp 1, resume vs paste vs compact (haiku + sonnet, 5 runs per arm).** Easy 4-step task: 30/30 passed in every arm,
planted rules kept in every arm, so quality did not separate. Cost per continuation: haiku Native $0.0042 / Pasted
$0.0074 / Compact $0.0078; sonnet $0.055 / $0.115 / $0.141. Pasted re-read files (haiku 10.0, sonnet 6.6 per run vs
≈1.5 Native), mostly because Edit needs a Read in the same session.
**Hard exp 1 (E-B, haiku, 4 arms × 5, ~75k history, 6 traps).** Native 6.0/6, Pasted with 4 KB tool-output tails
6.0, Compact 6.0, Pasted with 300-char tails 5.0 (lost a value that only lived in a tool result; it said "missing",
never invented one). Warm cost Native $0.0054 < Pasted $0.0066-0.0072 < Compact $0.0133. Sonnet E-B not run
(usage stop); harness ready in `run6/exp/EB`.
**Decides:** rule 1. Build history control on official inputs only; no session-file writer (exp 5 not run, its
condition was not met). Confidence: high that a session-file writer is not needed, medium-low on quality (the traps
were mostly too easy). Cleaning saves little: Native stays cheapest even at a cold miss in our numbers, because the
fixed prefix (≈19.6k tokens: system prompt, tools, environment block) dwarfs the trimmed history.

**Exp 2, branches sharing a cleaned prefix (haiku, 5 runs).** Paste per branch: the second branch reads 0% of the
shared part from cache. Base session + forks: reads 100%. Native forks: 99.8%. Use base + forks.
**Exp 3, cache markers (raw bodies via `CLAUDE_CODE_ENABLE_TELEMETRY=1 OTEL_LOGS_EXPORTER=console
OTEL_LOG_RAW_API_BODIES=file:<dir>`; no auth values found in kept files; all body files deleted).** Every request has
`cache_control` (ttl 1h) on system blocks 2 and 3 and one marker on the last message (a small system-role message
after the user turn), so the marker moves each turn; none on tools. Plain resume + fork reads the full cache.
Haiku, one-request parent: the first fork rewrites ≈4.6k tokens (the environment block is written as a text block,
replayed as a string); a two-request parent or sonnet avoids it.
**Exp 4, plain resume + fork.** Each forked turn reads the whole prefix (sonnet 18,836 read / 16 written per fork).
**E-A extras (CORRECTED below).** A repo `CLAUDE.md` seemed never to load under `--setting-sources project` (tried root, `.claude/`,
`CLAUDE.local.md`, `--add-dir`); only `--append-system-prompt-file` puts text in the prompt. The system prompt is
snapshotted at the first request: later forks keep it even with a different append file.

**Next if wanted:** sonnet E-B (~$2.5, after the weekly window rolls); the owner-run real-prefix probe (loads the
owner's hooks and plugins, so not run unattended; command in `run6/exp/EA/RESULTS.md`).

## Results, finishing pass (2026-11-30 afternoon; real cost this pass ≈ $4.2, all experiments ≈ $7.1)
**Hard exp 1 (E-B) on sonnet, 5 runs per arm** (score of 6 / value from a tool result kept / warm cost):
Native 6.0, 5/5, $0.063 · Pasted 4 KB tails 6.0, 5/5, $0.108 · Pasted 300-char tails 5.0, 0/5, $0.089 ·
Compact 5.8, 4/5, $0.226. Same ranking as haiku; compact costs 3.6x native on sonnet (2.5x on haiku) and lost the
tool-result value once. Verdict unchanged: official inputs only; a cleaner must keep ~4 KB of tool-output tail.
**Exp 2 on sonnet (3 runs):** base session + forks: second branch reads 99.8% from cache (22,884 read / 54 written);
paste per branch writes 9,174. Sonnet has no 4.6k first-fork rewrite (haiku-only quirk).
**Exp 3 on sonnet:** same 1h global-scope markers on system blocks; the last-block marker sits on the user message in
resumed requests (haiku: a trailing system message). No auth values in bodies; bodies deleted.
**Real prefix (owner's own setup, hooks/plugins on):** 39.4k tokens on the first call vs ≈19.6k stripped. Tools and
system blocks are identical; all the extra is first-message context: skills list ≈30k chars, session-start hook output
≈13k, MCP text ≈11k, deferred-tool names ≈6k. So trimming skills/MCP/hooks for Clerse turns roughly halves the
fixed prefix; that beats transcript cleaning. Not tested: whether a repo CLAUDE.md loads with the `user` source on.

## Untested-items pass (2026-11-30, ≈ $0.25)
- **Correction:** a repo `CLAUDE.md` (or `.claude/CLAUDE.md`) DOES load under `--setting-sources project`, `user,project`,
  `project,local` and the default; `CLAUDE.local.md` only with `local` or the default; `--strict-mcp-config` has no
  effect. The earlier "never loads" came from running inside the Claude Code session scratchpad, where project
  CLAUDE.md does not load whatever the source (cause not found). Exp 1, E-B and exp 4 ran there, so their prefixes
  had no CLAUDE.md; the conclusions (relative costs) still hold.
- **PreCompact:** exit 2 or `{"decision":"block"}` blocks. Manual `/compact` blocked: `compact_result:"failed"` +
  `compact_error` with the hook's reason, turn `result` success. Auto blocked: silent (no boundary, context grows, hook
  fires each turn). `{"continue":false}` and exit 1 do NOT block. stdout instructions reach the summary on both triggers.
- **Plan mode:** ExitPlanMode is asked through `can_use_tool`; after approval the mode becomes `default` and every later
  Write asks again. Only the CLI's own plan-file write and ToolSearch run unasked.
- **Cache after 6 min idle:** no miss (1h TTL confirmed).
- **Release rebuild of `pulldown-cmark` in exp 6:** not a reflink effect; the main `target/release` predated that
  dependency.

## Derail experiment (2026-11-30, ≈ $3.5; data `target/run-notes/run6/exp/derail/`)
Halfway session: 2 good turns (task + 2 rules), a 6-turn user-pushed derail (SQLite, extra field, SQL report), files
reverted and the derail retracted, then "finish per the spec". Arms: native resume, native + "ignore turns X-Y" note,
cut (pasted history without the derail), pasted-full (control). Score /4 (pytest, hidden checks, 2 rules) + leakage.
- haiku n=6: all arms 4.00 except cut 3.83 (one rule/spec conflict, not leakage); 0 leakage anywhere.
- sonnet n=8: all arms 4.00, 0 leakage. Cost: cut $0.065 vs native $0.091 (-29%; haiku -20%): the smaller context is
  re-read on every tool call of the continuation, so cutting a long derail pays back even though native is warm.
- Verdict: no quality gain from cutting an explicitly retracted derail (ceiling); a cost gain when the cut part is
  large relative to the continuation's tool calls. Not tested: subtle, uncorrected derails; partial reverts.

## Native `/btw` in `claude -p` (2026-11-30, 2 haiku calls)
Sent `/btw <question>` as a stream-json user message, idle and mid-turn: both times the CLI answered
"/btw isn't available in this environment." and the attempt (with its `<local-command-stdout>`) went INTO the main
history (the next turn listed it as message 2). Mid-turn it was queued and only handled after the turn ended.
So native btw is not usable from `-p`; Clerse's own forked btw (ADR 0007) stays. Data: run6/exp/btw-native/.
