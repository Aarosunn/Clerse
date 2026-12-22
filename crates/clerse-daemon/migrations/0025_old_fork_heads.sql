-- Window marks for direct forks made before they existed (R-F3, ADR 0013). Before 123fb26 a
-- `turn.send` beside an existing child made an unmarked fork: it is a window of its own only
-- through rule 4 (`forked_off` in `data/store/clear.rs`), which needs its older candidate sibling
-- to still be in `nodes`. `purge_deleted` hard-deletes soft-deleted rows, and with that sibling gone
-- the fork would become its parent's continuation, inheriting its Auto / Bypass and `/clear`
-- epoch. Mark every user child that rule 4 classifies as forked off today a window head in Ask, as
-- if it were made today; `purge_deleted` runs the same statement before it deletes (new data).
--
-- The SELECT reads `settings`, the table it inserts into: SQLite evaluates it in full before the
-- first insert, so every fork is classified as the data stands now (marking one fork cannot turn
-- a later sibling into a continuation). An existing mark is kept: this never loosens a mode.
-- An unsent draft ranks after every sent sibling.
INSERT OR IGNORE INTO settings (scope, key, value_json)
SELECT 'window:' || n.id, 'permission_mode', '"ask"'
FROM nodes n
WHERE n.parent_id IS NOT NULL
  AND n.role = 'user'
  AND json_extract(n.content_json, '$.resend_of') IS NULL
  AND EXISTS (
      -- An older candidate sibling that still existed when `n` was made.
      SELECT 1 FROM nodes s
      WHERE s.parent_id = n.parent_id
        AND json_extract(s.content_json, '$.resend_of') IS NULL
        AND NOT EXISTS (
            SELECT 1 FROM settings m
            WHERE m.scope = 'window:' || s.id AND m.key = 'permission_mode'
        )
        AND CASE WHEN s.deleted_seq IS NULL
            THEN (s.status = 'draft', s.id) < (n.status = 'draft', n.id)
            ELSE s.status != 'draft' AND s.id < n.id AND s.deleted_seq >= n.id END
  );
