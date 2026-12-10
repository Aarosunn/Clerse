-- The window rule and the line walks look up a node's children once per node on the line
-- (`window_children`, `line_tip`, the recursive subtree CTEs), and every turn looks up its
-- session's cost base by `claude_session_id`. Without these indexes each lookup scans the whole
-- `nodes` table under the store lock (BR1: 19 s for `window_head` on a 2000-node chat).
CREATE INDEX nodes_by_parent ON nodes(parent_id);
CREATE INDEX nodes_by_session ON nodes(claude_session_id);
