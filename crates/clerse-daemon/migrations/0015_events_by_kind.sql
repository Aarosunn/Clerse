-- The inbox's "Decided" list (V010-SPEC 9) reads permission events back from the event log,
-- which also holds every text delta: index by kind so that read never scans the deltas.
CREATE INDEX events_by_kind ON events(kind, created_at);
