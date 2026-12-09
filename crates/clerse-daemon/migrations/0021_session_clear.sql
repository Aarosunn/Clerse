-- /clear per chat/branch window (C21d, ADR 0015):
-- - `nodes.session_epoch`: the window epoch this node was created in (0 before any clear;
--   increments on each `chat.clear` of its window; branches inherit their parent's epoch).
-- - `window_epochs`: current `session_epoch` of each window that has been cleared at least once,
--   keyed by its window head node (chat root or branch head).
-- - `replaced_sessions`: sessions replaced by `chat.clear`, retained for 7 days before the daemon
--   sweep unlinks their CLI JSONL transcripts.
ALTER TABLE nodes ADD COLUMN session_epoch INTEGER NOT NULL DEFAULT 0;

CREATE TABLE window_epochs (
    window_head   INTEGER PRIMARY KEY REFERENCES nodes(id),
    session_epoch INTEGER NOT NULL DEFAULT 0,
    cleared_at    INTEGER NOT NULL
);

CREATE TABLE replaced_sessions (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  TEXT    NOT NULL UNIQUE,
    cwd         TEXT    NOT NULL,
    replaced_at INTEGER NOT NULL
);
CREATE INDEX replaced_sessions_by_time ON replaced_sessions(replaced_at);
