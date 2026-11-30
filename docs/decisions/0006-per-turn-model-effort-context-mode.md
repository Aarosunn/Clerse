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
