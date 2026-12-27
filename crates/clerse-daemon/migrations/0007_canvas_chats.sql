CREATE TABLE canvas_chats (
    chat_id    INTEGER PRIMARY KEY REFERENCES nodes(id) ON DELETE CASCADE, -- the chat's root
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE, -- whose canvas; the chat keeps its own folder
    pinned     INTEGER NOT NULL DEFAULT 0,
    used_at    INTEGER NOT NULL DEFAULT 0 -- when it was shown last; a newer message counts too
);
CREATE INDEX canvas_chats_by_project ON canvas_chats(project_id);
