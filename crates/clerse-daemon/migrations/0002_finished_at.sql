-- Backfill `content.finished_at` for turns that ended before the field existed: the last write
-- of a finished assistant node is its result or its failure. A node found `streaming` at startup
-- ("daemon restarted mid-turn") has no known end time, so it stays empty. Tool times: not backfilled.
UPDATE nodes SET content_json = json_set(content_json, '$.finished_at', updated_at)
WHERE role = 'assistant' AND status IN ('done', 'error')
  AND coalesce(json_extract(content_json, '$.error'), '') != 'daemon restarted mid-turn';
