CREATE TABLE canvas_chats (
    chat_id    INTEGER PRIMARY KEY REFERENCES nodes(id) ON DELETE CASCADE, -- the chat's root
    project_id INTEGER NOT NULL REFERENCES projects(id), -- whose canvas; the chat keeps its own folder
    pinned     INTEGER NOT NULL DEFAULT 0,
    used_at    INTEGER NOT NULL
);
CREATE INDEX canvas_chats_by_project ON canvas_chats(project_id);

INSERT INTO canvas_chats (chat_id, project_id, used_at)
    WITH RECURSIVE below(root, id) AS (
        SELECT id, id FROM nodes WHERE parent_id IS NULL AND agent_id IS NULL AND resend_of IS NULL
        UNION SELECT b.root, n.id FROM nodes n JOIN below b ON n.parent_id = b.id)
    SELECT b.root, r.project_id, MAX(n.created_at)
    FROM below b JOIN nodes n ON n.id = b.id JOIN nodes r ON r.id = b.root
    WHERE NOT (coalesce(r.content_json ->> '$.branch_head', 0)
               AND r.content_json ->> '$.detached_from' IS NULL)
    GROUP BY b.root;
