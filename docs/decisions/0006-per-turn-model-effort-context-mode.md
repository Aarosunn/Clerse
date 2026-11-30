# ADR 0006 — Per-turn model and effort, context usage, per-turn permission mode
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Plan: `docs/plans/backend-context-mode-model.md` (called "ADR 0005" there; 0005 was taken by retry/edit)

Amends ADR 0004 D9 ("the model picker edits `global/model`") and ADR 0004 B1 ("permission mode is always `manual`").
No SPEC §4 decision changes.

## 1. Model and effort per turn (changes ADR 0004 D9)
- `turn.send` takes optional `model` and `effort` beside `prompt` (`TurnOptions`, flattened). Old clients send none.
- Model precedence: the turn's `model`, then the `global/model` setting, then the CLI's own default. Effort: the
  turn's `effort`, else no `--effort` flag (the CLI and the user's own settings decide).
- `effort` is a closed enum, the CLI's words: `low medium high xhigh max`. `model` is a string, validated in one place
  (`check_model`): 1-100 characters, no whitespace or control characters, must not start with `-`. The same check runs
  on `settings.set global/model` and on the stored setting at turn start (it reached argv unchecked before).
- The explicit choice is stored on the sent **user** node (`content.model`, `content.effort`). The assistant node keeps
  the model the CLI reported. No daemon-side thread state: a client shows a thread's choice from the nearest ancestor
  user node and resends it. A fork inherits that way. `turn.resend` reuses the original's choice.
- Calls made on the plan's owner questions: (1) `global/model` stays the default for new threads: yes. (2) forks
  inherit: yes. (3) global default effort: no. (4) fixed model aliases in the UI, no `list_models`: yes.
- UNVERIFIED (needs a real run): that `--model` on `--resume --fork-session` switches the model; that `--effort` is
  honoured on a resumed session; that every model accepts every level.

## 2. Context usage (first host to CLI control request)
- After a **successful** `result` the daemon writes `{"type":"control_request","request_id":"clerse-ctx-<node>",
  "request":{"subtype":"get_context_usage","detail":"summary"}}` to the turn's own `claude` process and keeps it open
  for up to 3 s (`context::ANSWER_WAIT_SECS`). `summary` because the CLI's default `full` makes token-count API calls on
  every turn end. The turn is already saved and the one-turn slot already free, so a slow or missing answer costs only
  the snapshot; two `claude` processes may overlap briefly (the old one is idle).
- The raw answer (minus `gridRows`, capped at 256 KB) is stored per assistant node in the existing `settings` table
  (scope `node:<id>`, key `context_usage`): no migration, primary-key lookup. A finished node's context never changes
  (children fork the session), so a snapshot is never invalidated. `context.usage` normalises it into `ContextUsage`
  on every read, so the normaliser can improve without re-recording. Upgrade path: a table, if pruning is ever needed.
- Calls made on the plan's owner questions: `summary` precision is enough; an idle process lingering up to 3 s is
  acceptable; settings-table storage now. The zero-prompt probe and one haiku recording are the lead's (see the run
  report): until then **everything about the CLI side is UNVERIFIED** (that `-p` answers after `result`, the envelope,
  the inner field names, the messages row id) and the daemon tests run on a plan-quoted fake shape
  (`crates/clerse-daemon/tests/unverified/get_context_usage.json`), not a recording.
- If the CLI never answers: `context.usage` returns `null` and the UI keeps its header-only meter.
- Test change: tests that read "the last stdin line" as the prompt now skip the context request line.
