-- Workspace star, collection and soft archive/trash (docs/plans/backend-run5-ports.md item 4).
-- Chat flags live in the root node's content_json (no migration). Nothing is ever deleted.
ALTER TABLE projects ADD COLUMN starred    INTEGER NOT NULL DEFAULT 0;
ALTER TABLE projects ADD COLUMN collection TEXT    NULL;
ALTER TABLE projects ADD COLUMN state      TEXT    NOT NULL DEFAULT 'active';  -- active | archived | trashed
ALTER TABLE projects ADD COLUMN trashed_at INTEGER NULL;
