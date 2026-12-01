-- A btw turned into a branch (V010-SPEC 5): the user node of the branch's first turn.
ALTER TABLE asides ADD COLUMN branch_node_id INTEGER NULL REFERENCES nodes(id);
