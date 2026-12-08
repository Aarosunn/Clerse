-- H1 port batch: the new Hub (artifact menu.js) has no Trash and no star. A trashed workspace or
-- chat becomes archived (Archive is soft too: nothing is deleted); the star is dropped.
UPDATE projects SET state = 'archived' WHERE state = 'trashed';
ALTER TABLE projects DROP COLUMN starred;
ALTER TABLE projects DROP COLUMN trashed_at;

-- Chat flags live in the root node's content_json (migration 0006 note), so rewrite the JSON.
-- SQLite does not promise that `AND` evaluates left to right, so the JSON reads are guarded by
-- CASE: a row whose content_json is not JSON is skipped instead of failing the migration.
UPDATE nodes
   SET content_json = json_set(content_json, '$.state', 'archived')
 WHERE CASE WHEN json_valid(content_json)
            THEN json_extract(content_json, '$.state') = 'trashed' END;
UPDATE nodes
   SET content_json = json_remove(content_json, '$.starred', '$.trashed_at')
 WHERE CASE WHEN json_valid(content_json)
            THEN json_type(content_json, '$.starred') IS NOT NULL
                 OR json_type(content_json, '$.trashed_at') IS NOT NULL END;
