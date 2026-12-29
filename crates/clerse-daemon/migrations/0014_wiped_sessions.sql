CREATE TABLE wiped_sessions (
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    config_dir TEXT    NULL,             -- the login folder that holds it
    session_id TEXT    NOT NULL,
    cwd        TEXT    NOT NULL,         -- where the session ran
    wiped_at   INTEGER NOT NULL,
    UNIQUE (account_id, session_id)
);
