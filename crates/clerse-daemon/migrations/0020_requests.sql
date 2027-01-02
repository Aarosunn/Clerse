CREATE TABLE requests (
    id     INTEGER PRIMARY KEY,         -- the client's
    method TEXT    NOT NULL,
    what   BLOB    NOT NULL,            -- SHA-256 over the setting requests_secret and the rest of the request
    state  TEXT    NOT NULL,            -- begun, done, refused, dropped
    code   TEXT    NULL,                -- ErrorCode, when refused
    made   TEXT    NULL,                -- ids of what came of it, as JSON: numbers only
    n      INTEGER NOT NULL UNIQUE,     -- of the one row of numbers that events have too
    at     INTEGER NOT NULL
);
CREATE INDEX requests_by_time ON requests(at);
