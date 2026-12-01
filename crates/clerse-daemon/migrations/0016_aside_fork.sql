-- The reply whose session a btw forked, fixed at ask time (review-p2): `aside.branch` hangs the
-- branch there, not at whatever reply finished later. NULL = nothing was forked (or an older btw).
ALTER TABLE asides ADD COLUMN fork_node_id INTEGER NULL REFERENCES nodes(id);
