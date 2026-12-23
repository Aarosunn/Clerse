CREATE TABLE permission_requests (
    id           INTEGER PRIMARY KEY,
    request_id   TEXT    NOT NULL,
    request_json TEXT    NOT NULL,
    outcome      TEXT    NULL,
    reason       TEXT    NULL,
    resolved_at  INTEGER NULL
);
CREATE INDEX permission_requests_by_request ON permission_requests(request_id);
CREATE INDEX permission_requests_by_resolved ON permission_requests(resolved_at)
    WHERE resolved_at IS NOT NULL;

INSERT INTO permission_requests (id, request_id, request_json)
    SELECT id, json_extract(payload_json, '$.request_id'), json_remove(payload_json, '$.event')
    FROM events WHERE kind = 'control_request';
UPDATE permission_requests SET (outcome, reason, resolved_at) = (
    SELECT json_extract(r.payload_json, '$.outcome'), json_extract(r.payload_json, '$.reason'),
           json_extract(r.payload_json, '$.resolved_at')
    FROM events r
    WHERE r.kind = 'permission_resolved' AND r.id > permission_requests.id
      AND json_extract(r.payload_json, '$.request_id') = permission_requests.request_id
      AND json_extract(r.payload_json, '$.outcome') IS NOT NULL
      AND json_extract(r.payload_json, '$.resolved_at') IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM permission_requests later
          WHERE later.request_id = permission_requests.request_id
            AND later.id > permission_requests.id AND later.id < r.id)
    ORDER BY r.id DESC LIMIT 1);
