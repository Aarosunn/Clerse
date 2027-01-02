CREATE TABLE terminals (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    folder     TEXT    NOT NULL,
    name       TEXT    NULL,
    shell      TEXT    NOT NULL UNIQUE,
    opened_at  INTEGER NOT NULL,
    closed_at  INTEGER NULL
);
CREATE INDEX terminals_by_project ON terminals(project_id);
