CREATE TABLE attachments_new (
    id         INTEGER PRIMARY KEY AUTOINCREMENT, -- never reused: an edit of a saved prompt deletes some
    project_id INTEGER NOT NULL REFERENCES projects(id),
    kind       TEXT    NOT NULL,
    name       TEXT    NOT NULL,
    media_type TEXT    NULL,
    size       INTEGER NOT NULL,           -- decoded bytes
    data       TEXT    NOT NULL,           -- text, or base64 for an image
    created_at INTEGER NOT NULL,
    view_id    INTEGER NULL                -- the linked View it carries
);
INSERT INTO attachments_new (id, project_id, kind, name, media_type, size, data, created_at, view_id)
    SELECT id, project_id, kind, name, media_type, size, data, created_at, view_id FROM attachments;
DROP TABLE attachments;
ALTER TABLE attachments_new RENAME TO attachments;

CREATE TABLE saved_prompts (
    id          INTEGER PRIMARY KEY AUTOINCREMENT, -- never reused: an undo may still name one
    window_head INTEGER NOT NULL REFERENCES nodes(id),
    sort_order  INTEGER NOT NULL,           -- in its window, removed ones included
    version     INTEGER NOT NULL DEFAULT 1, -- counts the edits of text and attachments
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER NULL,
    text        TEXT    NOT NULL
);
CREATE INDEX saved_prompts_by_window ON saved_prompts(window_head);

CREATE TABLE saved_prompt_attachments (
    attachment_id   INTEGER PRIMARY KEY REFERENCES attachments(id) ON DELETE CASCADE,
    saved_prompt_id INTEGER NOT NULL REFERENCES saved_prompts(id)
);
CREATE INDEX saved_prompt_attachments_by_prompt ON saved_prompt_attachments(saved_prompt_id);
