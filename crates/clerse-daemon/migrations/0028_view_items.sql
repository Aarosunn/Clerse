-- A View holds exactly one item (V010-SPEC 4): a stored View with several tabs becomes one View
-- per tab (the first keeps the id), and each keeps the rows that record what was sent of it.
-- `place_json` = a loose View's rect (NULL = inside its chat's Views window).
CREATE TABLE views_new (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    node_id    INTEGER NULL REFERENCES nodes(id),
    linked_id  INTEGER NULL REFERENCES nodes(id),
    state      TEXT    NOT NULL,          -- open | minimised | hidden | closed
    item_json  TEXT    NOT NULL,          -- one ViewItem
    place_json TEXT    NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER NULL,
    split_of   INTEGER NOT NULL           -- the old View's id; dropped below
);
INSERT INTO views_new
SELECT id, project_id, node_id, linked_id, state, json_extract(tabs_json, '$[0]'), NULL,
       created_at, updated_at, deleted_at, id
FROM views WHERE json_array_length(tabs_json) > 0 ORDER BY id;
INSERT INTO views_new (project_id, node_id, linked_id, state, item_json, created_at, updated_at,
                       deleted_at, split_of)
SELECT v.project_id, v.node_id, v.linked_id, v.state, t.value, v.created_at, v.updated_at,
       v.deleted_at, v.id
FROM views v, json_each(v.tabs_json) t WHERE t.key > 0 ORDER BY v.id, t.key;
UPDATE attachments SET view_id = COALESCE(
    (SELECT n.id FROM views_new n
     WHERE n.split_of = attachments.view_id
       AND json_extract(n.item_json, '$.title') = attachments.name
     ORDER BY n.id LIMIT 1),
    view_id)
WHERE view_id IS NOT NULL;
DROP TABLE views;
ALTER TABLE views_new RENAME TO views;
ALTER TABLE views DROP COLUMN split_of;
CREATE INDEX views_by_project ON views(project_id);
