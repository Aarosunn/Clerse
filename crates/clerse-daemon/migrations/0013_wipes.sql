CREATE TABLE wipes (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id  INTEGER NOT NULL UNIQUE REFERENCES nodes(id) ON DELETE CASCADE,
    heir_id  INTEGER NOT NULL UNIQUE REFERENCES nodes(id) ON DELETE CASCADE,
    wiped_at INTEGER NOT NULL
);

CREATE TABLE wipe_branches (
    wipe_id       INTEGER NOT NULL REFERENCES wipes(id) ON DELETE CASCADE,
    branch_id     INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    parent_id     INTEGER NULL REFERENCES nodes(id) ON DELETE CASCADE,
    made_from     INTEGER NULL REFERENCES nodes(id) ON DELETE SET NULL,
    detached_from INTEGER NULL,
    docked        INTEGER NOT NULL,
    off_canvas    INTEGER NOT NULL,
    on_a_canvas   INTEGER NOT NULL,
    PRIMARY KEY (wipe_id, branch_id)
);

CREATE TABLE wipe_cards (
    wipe_id   INTEGER NOT NULL REFERENCES wipes(id) ON DELETE CASCADE,
    view_id   INTEGER NOT NULL REFERENCES views(id) ON DELETE CASCADE,
    node_id   INTEGER NULL REFERENCES nodes(id) ON DELETE CASCADE,
    linked_id INTEGER NULL REFERENCES nodes(id) ON DELETE CASCADE,
    pinned_to INTEGER NULL REFERENCES nodes(id) ON DELETE SET NULL,
    PRIMARY KEY (wipe_id, view_id)
);
