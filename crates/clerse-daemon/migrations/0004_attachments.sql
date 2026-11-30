-- Attachments of user messages (images, text files, diffs, notes). `data` is stored exactly as the
-- client sent it (base64 for images, UTF-8 text otherwise); refs (never the bytes) live in the
-- user node's content_json.
CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    kind       TEXT    NOT NULL,
    name       TEXT    NOT NULL,
    media_type TEXT    NULL,
    size       INTEGER NOT NULL,
    data       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
