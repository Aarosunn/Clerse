CREATE TABLE event_changes (
    what       TEXT    PRIMARY KEY, -- kind and ids of a thing, such as `node:412`; no words
    project_id INTEGER NOT NULL,    -- the canvas it belongs to, 0 for none
    n          INTEGER NOT NULL,    -- the number of its last change
    at         INTEGER NOT NULL     -- when that was, unix ms
) WITHOUT ROWID;
CREATE INDEX event_changes_by_project ON event_changes(project_id, n);
