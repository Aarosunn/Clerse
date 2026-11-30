-- Side questions ("btw") and their answers (ADR 0007). Not DAG nodes: nothing in `nodes` refers to them.
CREATE TABLE asides (
    id           INTEGER PRIMARY KEY,
    project_id   INTEGER NOT NULL REFERENCES projects(id),
    node_id      INTEGER NULL REFERENCES nodes(id),
    status       TEXT    NOT NULL,          -- streaming | done | error
    question     TEXT    NOT NULL,
    content_json TEXT    NOT NULL,          -- NodeContent
    plan_base    TEXT    NULL,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
CREATE INDEX asides_by_project ON asides(project_id);
