-- Views (V010-SPEC 4, ADR 0011): floating windows with tabs, kept across restarts. `node_id` = the
-- turn it was made at; `linked_id` = the chat/branch whose context gets it (NULL = unlinked).
-- Tabs are one JSON array (ViewTab[]): always read and written whole. Soft delete like asides.
CREATE TABLE views (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    node_id    INTEGER NULL REFERENCES nodes(id),
    linked_id  INTEGER NULL REFERENCES nodes(id),
    state      TEXT    NOT NULL,          -- open | minimised | hidden | closed
    tabs_json  TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
CREATE INDEX views_by_project ON views(project_id);
