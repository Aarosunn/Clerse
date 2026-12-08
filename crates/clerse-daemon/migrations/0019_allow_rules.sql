-- Always-allowed tools (H7b, ADR 0012): `permission.respond allow_always` adds a row per
-- (workspace, tool); every later request for that tool in that workspace is allowed without
-- asking. They used to live in the daemon's memory until it restarted. Removal is soft
-- (`allow_rule.delete` / `.restore`): a removed row keeps its id and created_at for the undo, and
-- only live rows are unique, so the tool can be allowed again while a removed row exists.
CREATE TABLE allow_rules (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    tool       TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
CREATE UNIQUE INDEX allow_rules_live ON allow_rules(project_id, tool) WHERE deleted_at IS NULL;
