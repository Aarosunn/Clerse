CREATE TABLE schedules (
    id          INTEGER PRIMARY KEY AUTOINCREMENT, -- never reused: a message may still name one
    window_head INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    text        TEXT    NOT NULL,
    when_json   TEXT    NOT NULL,           -- When
    zone        TEXT    NULL,               -- of its local time, as IANA names it
    next_at     INTEGER NULL,
    missed_at   INTEGER NULL,               -- when it was due and not sent
    created_at  INTEGER NOT NULL,
    CHECK (next_at IS NOT NULL OR missed_at IS NOT NULL)
);
CREATE INDEX schedules_by_window ON schedules(window_head);

ALTER TABLE messages ADD COLUMN schedule_id INTEGER NULL; -- the schedule that sent it; it may be gone
