# 0021: Text deltas are not written to the event log

Deviation from the old SPEC §5.2 ("persists events rows for replay"; `git show 338b7a0f:docs/spec/SPEC.md`): `assistant_delta` and `aside_delta`
are sent to subscribers but get no `events` row. All other events are logged as before.

Why: a row per token was one SQLite write transaction per token (809 rows and a 4 MB WAL for one
4000-token turn), and the table grew without bound. Nothing reads delta rows: `inbox.list` reads
only the permission events.

What a replay loses: nothing durable. The whole text is in the node (or aside) row, written at the
end of each text block, on tool calls, when the turn ends and on a clean shutdown; the
`node_updated` event logs it too. A daemon crash mid-block loses that block's text from the row,
as it did before for every read of the node (`Store::append_live_text`).
A running aside has no in-memory overlay: `aside.get` / `aside.list` show its text as of the
last save (block end or tool call); its deltas carry the rest.
