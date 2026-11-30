-- Persistent sessions (docs/PROGRESS.md P1, ADR 0009): the uuid of the last assistant message a
-- node's turn produced. A continued live process appends many nodes to one session, so a fork
-- needs `--resume SID --resume-session-at <uuid>` to cut the history at its node.
ALTER TABLE nodes ADD COLUMN last_message_uuid TEXT NULL;
