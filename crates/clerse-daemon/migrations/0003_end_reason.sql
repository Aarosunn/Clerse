-- Backfill `content.end` for turns that ended before the field existed. This is the one place a
-- string match on `content.error` is right: it converts old text once, so clients never match it.
UPDATE nodes SET content_json = json_set(content_json, '$.end', CASE
    WHEN status = 'done' THEN 'completed'
    WHEN json_extract(content_json, '$.error') = 'cancelled' THEN 'cancelled'
    WHEN json_extract(content_json, '$.error') = 'daemon restarted mid-turn' THEN 'daemon_restarted'
    WHEN json_extract(content_json, '$.error') LIKE 'failed to start %' THEN 'spawn_failed'
    WHEN json_extract(content_json, '$.error') LIKE 'claude exited without a result%' THEN 'crashed'
    WHEN json_extract(content_json, '$.error') LIKE 'turn task failed%' THEN 'internal'
    ELSE 'cli_error' END)
WHERE role = 'assistant' AND status IN ('done', 'error');
