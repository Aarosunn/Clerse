CREATE TABLE folder_answers (
    path        TEXT NOT NULL, -- links resolved
    driver      TEXT NOT NULL,
    answer_json TEXT NOT NULL,
    PRIMARY KEY (path, driver)
);

INSERT INTO folder_answers (path, driver, answer_json)
SELECT p.path, substr(s.key, length('folder_') + 1), s.value_json
FROM settings s JOIN projects p ON s.scope = 'project:' || p.id
WHERE s.key IN ('folder_claude', 'folder_antigravity');

DELETE FROM settings WHERE key IN ('folder_claude', 'folder_antigravity');
