# Recordings of `agy acp`

Lines a real `agy` wrote and read, in the format of `dev/fixtures/codex/` (`dir` `send` = the client,
`recv` = agy; `t` = seconds since the start). Never hand-edited: re-record instead. `clerse-fake-acp`
replays them; the driver's tests read them directly.

- `startup.jsonl` (agy 1.6.0, 2026-12-21): `initialize`, `session/new` with its modes, models and
  settings, and the two updates that follow at once (commands, context 0).

- `turn.jsonl` (agy 1.6.0, 2026-12-22; no `t`): a whole turn in mode `auto`, from `initialize` to
  `session/close`. Our driver sets mode, model, effort and the mode again (4 `session/set_config_option`),
  then agy writes `fruit.txt`, runs `cat fruit.txt`, and runs `touch ../outside.txt`, which its own
  sandbox holds back without asking (exit code 1, with a hint to `BypassSandbox`). No card in it.
- `quota.jsonl` (same day, the same session resumed in a new process): `session/resume`, the same
  settings, and a prompt that finds the quota used up. agy says so in an ordinary message and ends with
  `end_turn`, but without `usage`: that is all that tells it from an answer.
- `usage.json` (agy 1.6.0, 2026-12-22): what `agy usage --json` wrote, as it was. The fake says it with
  `FAKE_ACP_USAGE`.

Taken out by the scripts that copied them: the recorder's notes, the account's plan (`_meta` of the
`session/new` and `session/resume` replies), and the project's path (now `/tmp/clerse-fixture/proj`, also
where agy cut it between two pieces of text, and in the tool title `File ../proj/fruit.txt`). The session
id was replaced. The recorder of `startup.jsonl` announced `subagents` too, which our driver does not.

**Not recorded**: an answer after `session/resume`, a stopped turn, a card, a form, thinking, a plan,
subagents. `docs/spec/DRIVERS.md` §9 lists what is proven.
