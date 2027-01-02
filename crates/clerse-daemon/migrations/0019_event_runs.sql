CREATE TABLE event_runs (
    run     TEXT    PRIMARY KEY, -- 32 hex digits, one for each start of the daemon
    first_n INTEGER NOT NULL,
    up_to   INTEGER NOT NULL,    -- no number above it was given
    last_n  INTEGER NULL         -- only after an orderly end
);
