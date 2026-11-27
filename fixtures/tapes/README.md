# Daemon socket tapes

Recorded NDJSON socket sessions (format: top of `crates/clerse-tape/src/lib.rs`) for UI work without a live `claude`.
- `stream-allow.ndjson`: one turn, Write permission answered `allow`. `deny.ndjson`: same, answered `deny`. `ask.ndjson`: AskUserQuestion answered per PROTOCOL.md. `fork.ndjson`: one turn, then a second turn from a new draft under its reply.
- Recorded with `clerse-tape record` between `clerse-tape drive` and the real `clerse-daemon`, which ran `clerse-fake-claude` (fixtures `deny`/`ask`, `FAKE_CLAUDE_DELAY_MS=40`) on a private socket and data dir. The `allow` fixture has no permission prompt, so the allow tapes replay the `deny` fixture.
- Paths were sanitized to `/home/user/code/demo`. Play one: `clerse-tape play fixtures/tapes/fork.ndjson --listen /tmp/c.sock`.
- Never hand-edit; re-record.
