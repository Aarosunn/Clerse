-- Plans (ADR 0010): built by the daemon from TaskCreate / TaskUpdate in each turn's stream. One row
-- per node whose turn (or btw) changed the plan; the plan at any node is the row of its nearest
-- ancestor-or-self, so every branch keeps its own. `note`: btw changes the chat was not told yet.
CREATE TABLE plans (
    node_id    INTEGER PRIMARY KEY REFERENCES nodes(id),
    tasks_json TEXT    NOT NULL,          -- PlanTask[]
    note       TEXT    NULL,
    updated_at INTEGER NOT NULL
);
