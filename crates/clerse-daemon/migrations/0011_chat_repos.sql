CREATE TABLE chat_repos (
    chat_id  INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE, -- the chat's root
    path     TEXT NOT NULL, -- links resolved
    position INTEGER NOT NULL, -- the agent works in the lowest
    PRIMARY KEY (chat_id, path)
);

INSERT INTO chat_repos (chat_id, path, position)
SELECT n.id, p.path, 0
FROM nodes n JOIN projects p ON p.id = n.project_id
WHERE n.parent_id IS NULL AND n.resend_of IS NULL AND n.agent_id IS NULL
  AND NOT (coalesce(n.content_json ->> '$.branch_head', 0)
           AND n.content_json ->> '$.detached_from' IS NULL)
  AND p.path IS NOT p.home;
