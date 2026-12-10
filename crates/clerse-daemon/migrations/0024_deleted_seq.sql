-- Order soft deletions against node creation without the wall clock (R-C6). The window rule
-- (`forked_off` in `data/store/clear.rs`) asks whether a deleted sibling still existed when a
-- node was made. Comparing `deleted_at` with `created_at` breaks when the clock steps backwards
-- or both fall in one millisecond. `deleted_seq` is the highest node id when the node was
-- deleted: a node with an id up to it was made before the deletion, a higher one after.
ALTER TABLE nodes ADD COLUMN deleted_seq INTEGER NULL;

-- Rows deleted before this migration: the newest node made no later than the deletion, which
-- keeps the old reading (a tie counts as made before). This trusts the clock the column replaces,
-- so it is exactly as right as the old comparison and no safer: after a clock step back, a fork
-- made before the deletion can get a `deleted_seq` below its id and count as made after it (the
-- continuation). The second fallback (every node counts as made before) runs only when no node at
-- all, not even the chat's root, has `created_at <= deleted_at`, which almost never happens.
UPDATE nodes
SET deleted_seq = COALESCE(
    (SELECT MAX(m.id) FROM nodes m WHERE m.created_at <= nodes.deleted_at),
    (SELECT MAX(id) FROM nodes)
)
WHERE deleted_at IS NOT NULL;
