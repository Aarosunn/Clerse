CREATE TABLE folder_answers (
    path        TEXT NOT NULL, -- links resolved
    driver      TEXT NOT NULL,
    answer_json TEXT NOT NULL,
    unresolved  INTEGER NOT NULL DEFAULT 0, -- 1: from before this table, so `path` is as its workspace names it
    PRIMARY KEY (path, driver)
);

INSERT INTO folder_answers (path, driver, answer_json, unresolved)
SELECT p.path, substr(s.key, length('folder_') + 1), s.value_json, 1
FROM settings s JOIN projects p ON s.scope = 'project:' || p.id
WHERE s.key IN ('folder_claude', 'folder_antigravity');

DELETE FROM settings WHERE key IN ('folder_claude', 'folder_antigravity');
