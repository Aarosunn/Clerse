CREATE TABLE messages (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    window_head  INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    writer       TEXT    NOT NULL,           -- owner | chat | clerse
    from_chat    INTEGER NULL,               -- the writer's window head; it may be gone
    from_reply   INTEGER NULL,
    about        TEXT    NULL,               -- a note is stored once per window and thing
    goes_along   INTEGER NOT NULL DEFAULT 0,
    state        TEXT    NOT NULL DEFAULT 'waiting', -- waiting | sent | removed
    options_json TEXT    NOT NULL DEFAULT '{}',      -- TurnOptions
    text         TEXT    NOT NULL,
    created_at   INTEGER NOT NULL,
    changed_at   INTEGER NOT NULL,
    node_id      INTEGER NULL REFERENCES nodes(id) ON DELETE SET NULL -- what it became
);
CREATE INDEX messages_by_window ON messages(window_head, state);
CREATE INDEX messages_by_node ON messages(node_id) WHERE node_id IS NOT NULL;
CREATE UNIQUE INDEX messages_once ON messages(window_head, about) WHERE about IS NOT NULL;

CREATE TABLE message_attachments (
    attachment_id INTEGER PRIMARY KEY REFERENCES attachments(id) ON DELETE CASCADE,
    message_id    INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE
);
CREATE INDEX message_attachments_by_message ON message_attachments(message_id);

CREATE TABLE inboxes (
    window_head  INTEGER PRIMARY KEY REFERENCES nodes(id) ON DELETE CASCADE,
    receives     INTEGER NOT NULL DEFAULT 1,
    paused       TEXT    NULL,               -- row | stopped | failed | restart
    error        TEXT    NULL,
    in_row       INTEGER NOT NULL DEFAULT 0, -- taken or written since the user's last word
    opened_after INTEGER NULL                -- the reply whose stop or failure the user has passed over
);
