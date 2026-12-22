# Recordings of `agy acp`

Lines a real `agy` wrote and read, in the format of `dev/fixtures/codex/` (`dir` `send` = the client,
`recv` = agy; `t` = seconds since the start). Never hand-edited: re-record instead. `clerse-fake-acp`
replays them; the driver's tests read them directly.

- `startup.jsonl` (agy 1.6.0, 2026-12-21): `initialize`, `session/new` with its modes, models and
  settings, and the two updates that follow at once (commands, context 0).

Taken out by the script that copied it: the recorder's notes, the account's plan (`_meta` of the
`session/new` reply), and the project's path (now `/tmp/clerse-fixture/proj`). The session id was replaced.
The recorder announced `subagents` too, which our driver does not.

**No recording has a prompt**: the account had no quota left. What a turn looks like is known only
from the protocol and from agy's own changelog; `drivers/acp/mod.rs` lists what is proven.
