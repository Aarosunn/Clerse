CREATE TABLE tool_outputs (
    node_id      INTEGER NOT NULL REFERENCES nodes(id),
    tool_call_id TEXT    NOT NULL,
    output       TEXT    NOT NULL,
    PRIMARY KEY (node_id, tool_call_id)
);
