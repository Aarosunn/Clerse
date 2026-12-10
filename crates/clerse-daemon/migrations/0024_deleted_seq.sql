-- Order soft deletions against node creation without the wall clock (R-C6). The window rule
-- (`forked_off` in `data/store/clear.rs`) asks whether a deleted sibling still existed when a
-- node was made. Comparing `deleted_at` with `created_at` breaks when the clock steps backwards
-- or both fall in one millisecond. `deleted_seq` is the highest node id when the node was
-- deleted: a node with an id up to it was made before the deletion, a higher one after.
ALTER TABLE nodes ADD COLUMN deleted_seq INTEGER NULL;

-- Rows deleted before this migration: the newest node made no later than the deletion, which
-- keeps the old reading (a tie counts as made before). If none qualifies (the clock stepped
-- back), every node counts as made before it, so a doubtful fork stays a window of its own.
UPDATE nodes
SET deleted_seq = COALESCE(
    (SELECT MAX(m.id) FROM nodes m WHERE m.created_at <= nodes.deleted_at),
    (SELECT MAX(id) FROM nodes)
)
WHERE deleted_at IS NOT NULL;
