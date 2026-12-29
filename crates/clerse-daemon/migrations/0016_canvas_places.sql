ALTER TABLE canvas_chats ADD COLUMN number INTEGER NULL CHECK (number BETWEEN 1 AND 5);
ALTER TABLE canvas_chats ADD COLUMN place INTEGER NULL -- 0 middle, 1 top, 2 right, 3 bottom, 4 left
    CHECK (place BETWEEN 0 AND 4) CHECK ((place IS NULL) = (number IS NULL));
CREATE UNIQUE INDEX canvas_chats_by_number ON canvas_chats(project_id, number) WHERE number IS NOT NULL;
CREATE UNIQUE INDEX canvas_chats_by_place ON canvas_chats(project_id, place) WHERE place IS NOT NULL;

WITH RECURSIVE
branches(id, made_at) AS MATERIALIZED (
    SELECT id, content_json ->> '$.branch_of' FROM nodes
    WHERE parent_id IS NULL AND coalesce(content_json ->> '$.branch_head', 0)
      AND content_json ->> '$.detached_from' IS NULL),
inside(chat, id) AS (
    SELECT chat_id, chat_id FROM canvas_chats
    UNION SELECT i.chat, n.id FROM inside i JOIN nodes n ON n.parent_id = i.id
    UNION SELECT i.chat, n.id FROM inside i JOIN nodes n ON coalesce(n.resend_of, n.id) = +i.id
    UNION SELECT i.chat, b.id FROM inside i JOIN branches b ON b.made_at = i.id),
newest(chat, id) AS (SELECT chat, max(id) FROM inside GROUP BY chat)
UPDATE canvas_chats SET used_at = max(used_at, n.created_at)
FROM newest w JOIN nodes n ON n.id = w.id WHERE w.chat = chat_id;
