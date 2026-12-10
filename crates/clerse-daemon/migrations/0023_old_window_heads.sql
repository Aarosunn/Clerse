-- Window marks for branches made before they existed (R-C6, ADR 0013). Since 123fb26 every
-- branch, fork, retry and btw branch head gets `window:<id>/permission_mode = "ask"` when it is
-- made. An older `branch.create` branch is listed only in its project's `ui.fork_heads` setting
-- (written by the UI), and an older unsent branch is an unmarked non-root draft. Without a mark,
-- such a branch made from its parent's newest reply is that reply's only child, so the daemon
-- took it for the continuation of the parent's window: it ran in the parent's Auto / Bypass and
-- `/clear` epoch. Mark each one a window head in Ask, as if it were made today. An existing mark
-- (a mode the user already picked for that branch) is kept.
INSERT OR IGNORE INTO settings (scope, key, value_json)
SELECT 'window:' || n.id, 'permission_mode', '"ask"'
FROM nodes n
WHERE n.parent_id IS NOT NULL
  AND (
      n.status = 'draft'
      OR n.id IN (SELECT branch_node_id FROM asides WHERE branch_node_id IS NOT NULL)
      OR EXISTS (
          -- A malformed value is skipped, never fatal (it would stop the daemon starting).
          SELECT 1 FROM settings s,
               json_each(CASE WHEN json_valid(s.value_json) THEN s.value_json ELSE '[]' END) j
          WHERE s.scope = 'project:' || n.project_id
            AND s.key = 'ui.fork_heads'
            AND j.type = 'integer'
            AND j.value = n.id
      )
  );
