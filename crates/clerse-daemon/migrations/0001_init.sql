-- v0 schema: SPEC §5.2 plus `status` on nodes (ADR 0001 #3) and `updated_at` (CLAUDE.md guardrail).
CREATE TABLE projects (
    id         INTEGER PRIMARY KEY,
    path       TEXT    NOT NULL UNIQUE,
    name       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE nodes (
    id                INTEGER PRIMARY KEY,
    project_id        INTEGER NOT NULL REFERENCES projects(id),
    parent_id         INTEGER NULL REFERENCES nodes(id),
    role              TEXT    NOT NULL,          -- user | assistant
    status            TEXT    NOT NULL,          -- draft | streaming | done | error
    content_json      TEXT    NOT NULL,
    claude_session_id TEXT    NULL,
    x                 REAL    NOT NULL DEFAULT 0,
    y                 REAL    NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);
CREATE INDEX nodes_by_project ON nodes(project_id);

-- Every event the daemon emitted, for replay and debugging.
CREATE TABLE events (
    id           INTEGER PRIMARY KEY,
    node_id      INTEGER NULL,
    kind         TEXT    NOT NULL,
    payload_json TEXT    NOT NULL,
    created_at   INTEGER NOT NULL
);

CREATE TABLE settings (
    scope      TEXT NOT NULL,
    key        TEXT NOT NULL,
    value_json TEXT NOT NULL,
    PRIMARY KEY (scope, key)
);
