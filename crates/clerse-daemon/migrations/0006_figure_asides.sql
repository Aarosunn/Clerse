CREATE TABLE nodes_new (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id        INTEGER NOT NULL REFERENCES projects(id),
    parent_id         INTEGER NULL REFERENCES nodes(id),
    made_from         INTEGER NULL REFERENCES nodes(id),
    role              TEXT    NOT NULL,
    status            TEXT    NOT NULL,
    content_json      TEXT    NOT NULL,
    account_id        INTEGER NOT NULL DEFAULT 1 REFERENCES accounts(id),
    claude_session_id TEXT    NULL,
    last_message_uuid TEXT    NULL,
    session_epoch     INTEGER NOT NULL DEFAULT 0,
    resend_of         INTEGER NULL REFERENCES nodes(id),
    replaced          INTEGER NOT NULL DEFAULT 0,
    agent_id          INTEGER NULL REFERENCES agents(id),
    x                 REAL    NOT NULL DEFAULT 0,
    y                 REAL    NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    deleted_at        INTEGER NULL,
    deleted_seq       INTEGER NULL
);
INSERT INTO nodes_new (
    id, project_id, parent_id, made_from, role, status, content_json, account_id,
    claude_session_id, last_message_uuid, session_epoch, resend_of, replaced, agent_id, x,
    y, created_at, updated_at, deleted_at, deleted_seq)
    SELECT id, project_id, parent_id, made_from, role, status, content_json, account_id,
    claude_session_id, last_message_uuid, session_epoch, resend_of, replaced, agent_id, x,
    y, created_at, updated_at, deleted_at, deleted_seq FROM nodes;
DROP TABLE nodes;
ALTER TABLE nodes_new RENAME TO nodes;
CREATE INDEX nodes_by_project ON nodes(project_id);
CREATE INDEX nodes_by_parent ON nodes(parent_id);
CREATE INDEX nodes_by_session ON nodes(claude_session_id);
CREATE INDEX nodes_by_agent ON nodes(agent_id) WHERE agent_id IS NOT NULL;
CREATE INDEX nodes_by_first_attempt ON nodes(COALESCE(resend_of, id));
CREATE UNIQUE INDEX nodes_standing ON nodes(COALESCE(resend_of, id)) WHERE replaced = 0;

CREATE TABLE views_new (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    node_id    INTEGER NULL REFERENCES nodes(id),
    linked_id  INTEGER NULL REFERENCES nodes(id),
    state      TEXT    NOT NULL,
    item_json  TEXT    NOT NULL,
    place_json TEXT    NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
INSERT INTO views_new (
    id, project_id, node_id, linked_id, state, item_json, place_json, created_at,
    updated_at, deleted_at)
    SELECT id, project_id, node_id, linked_id, state, item_json, place_json, created_at,
    updated_at, deleted_at FROM views;
DROP TABLE views;
ALTER TABLE views_new RENAME TO views;
CREATE INDEX views_by_project ON views(project_id);

CREATE TABLE asides_new (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id        INTEGER NOT NULL REFERENCES projects(id),
    node_id           INTEGER NULL REFERENCES nodes(id),
    status            TEXT    NOT NULL,
    question          TEXT    NOT NULL,
    content_json      TEXT    NOT NULL,
    account_id        INTEGER NOT NULL DEFAULT 1 REFERENCES accounts(id),
    claude_session_id TEXT    NULL,
    fork_node_id      INTEGER NULL,
    branch_node_id    INTEGER NULL REFERENCES nodes(id),
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    deleted_at        INTEGER NULL,
    view_id           INTEGER NULL REFERENCES views(id) ON DELETE SET NULL
);
INSERT INTO asides_new (
    id, project_id, node_id, status, question, content_json, account_id, claude_session_id,
    fork_node_id, branch_node_id, created_at, updated_at, deleted_at)
    SELECT id, project_id, node_id, status, question, content_json, account_id, claude_session_id,
    fork_node_id, branch_node_id, created_at, updated_at, deleted_at FROM asides;
DROP TABLE asides;
ALTER TABLE asides_new RENAME TO asides;
CREATE INDEX asides_by_project ON asides(project_id);
