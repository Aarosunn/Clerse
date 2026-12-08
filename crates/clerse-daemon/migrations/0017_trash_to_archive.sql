-- H1 port batch: the new Hub (artifact menu.js) has no Trash and no star. A trashed workspace or
-- chat becomes archived (Archive is soft too: nothing is deleted); the star is dropped.
UPDATE projects SET state = 'archived' WHERE state = 'trashed';
ALTER TABLE projects DROP COLUMN starred;
ALTER TABLE projects DROP COLUMN trashed_at;

-- Chat flags live in the root node's content_json (migration 0006 note), so rewrite the JSON.
UPDATE nodes
   SET content_json = json_set(content_json, '$.state', 'archived')
 WHERE json_valid(content_json) AND json_extract(content_json, '$.state') = 'trashed';
UPDATE nodes
   SET content_json = json_remove(content_json, '$.starred', '$.trashed_at')
 WHERE json_valid(content_json)
   AND (json_type(content_json, '$.starred') IS NOT NULL
        OR json_type(content_json, '$.trashed_at') IS NOT NULL);
