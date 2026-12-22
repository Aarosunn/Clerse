-- Clerse v0.2.0. One fresh schema (ADR 0027): nothing of a v0.1.0 database is read, its file
-- (`clerse.db`) is left alone. `PRAGMA user_version` counts the migrations that ran; append the
-- next one as 0002, never edit a released file.
--
-- Ids are SQLite integers, times are unix ms UTC, enums are the protocol's snake_case names.
-- "Soft" rows carry `deleted_at` and stay until `purge_deleted`.

-- Marks the file as ours, so another program's database (or a v0.1.0 one) is refused, not used.
PRAGMA application_id = 0x436C7273; -- "Clrs"

-- One login of one CLI. Never a secret: `config_dir` is only handed to the CLI, never opened.
-- Row 1 is the user's own `claude`, as found on this machine.
CREATE TABLE accounts (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    driver     TEXT    NOT NULL,          -- claude
    name       TEXT    NOT NULL,
    bin        TEXT    NULL,              -- NULL: the driver's own way to find its CLI
    config_dir TEXT    NULL,              -- NULL: the CLI's default folder
    usage_json TEXT    NULL               -- last reported limits (`AccountUsage` windows)
);
INSERT INTO accounts (id, driver, name) VALUES (1, 'claude', 'Claude');

CREATE TABLE collections (
    id         INTEGER PRIMARY KEY AUTOINCREMENT, -- never reused: an undo may still name one
    name       TEXT    NOT NULL,
    sort_order INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
CREATE UNIQUE INDEX collections_live_name ON collections(name) WHERE deleted_at IS NULL;
INSERT INTO collections (id, name, sort_order) VALUES (1, 'Inbox', 0);

CREATE TABLE projects (
    id            INTEGER PRIMARY KEY,
    path          TEXT    NOT NULL UNIQUE,
    name          TEXT    NOT NULL,
    created_at    INTEGER NOT NULL,
    collection_id INTEGER NOT NULL DEFAULT 1 REFERENCES collections(id),
    state         TEXT    NOT NULL DEFAULT 'active', -- active | archived
    restored_at   INTEGER NULL
);

-- The conversation DAG. Append only: a retry adds a sibling, which stands in the old one's place.
CREATE TABLE nodes (
    id                INTEGER PRIMARY KEY,
    project_id        INTEGER NOT NULL REFERENCES projects(id),
    parent_id         INTEGER NULL REFERENCES nodes(id),
    -- The reply above it until `/clear` cut it loose (ADR 0015): its context goes on from there.
    -- On the first attempt, for all of them.
    made_from         INTEGER NULL REFERENCES nodes(id),
    role              TEXT    NOT NULL,    -- user | assistant
    status            TEXT    NOT NULL,    -- draft | streaming | done | error
    content_json      TEXT    NOT NULL,    -- NodeContent
    account_id        INTEGER NOT NULL DEFAULT 1 REFERENCES accounts(id), -- who ran the turn
    claude_session_id TEXT    NULL,        -- the CLI's own session id, in that account
    last_message_uuid TEXT    NULL,        -- resume point: where a fork of the session may start
    session_epoch     INTEGER NOT NULL DEFAULT 0, -- `/clear` epoch (ADR 0015)
    -- A retry or an edit: the first attempt at the same message (ADR 0024). One attempt stands
    -- in the message's place (`nodes_standing`), the others are `replaced`.
    resend_of         INTEGER NULL REFERENCES nodes(id),
    replaced          INTEGER NOT NULL DEFAULT 0,
    -- On every node of an agent's own chat (ADR 0026): not listed among the project's chats.
    agent_id          INTEGER NULL REFERENCES agents(id),
    x                 REAL    NOT NULL DEFAULT 0,
    y                 REAL    NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    deleted_at        INTEGER NULL,        -- a deleted node hides its whole subtree
    -- The highest node id when it was deleted: orders the deletion against node creation
    -- without the wall clock (window rule 4, `data/store/clear.rs`).
    deleted_seq       INTEGER NULL
);
CREATE INDEX nodes_by_project ON nodes(project_id);
CREATE INDEX nodes_by_parent ON nodes(parent_id);
-- The few that run: asked for after each change of a node.
CREATE INDEX nodes_running ON nodes(project_id, created_at) WHERE status = 'streaming';
CREATE INDEX nodes_by_session ON nodes(claude_session_id);
CREATE INDEX nodes_by_agent ON nodes(agent_id) WHERE agent_id IS NOT NULL;
CREATE INDEX nodes_by_first_attempt ON nodes(COALESCE(resend_of, id));
CREATE UNIQUE INDEX nodes_standing ON nodes(COALESCE(resend_of, id)) WHERE replaced = 0;

CREATE TABLE events (
    id           INTEGER PRIMARY KEY,
    node_id      INTEGER NULL,
    kind         TEXT    NOT NULL,
    payload_json TEXT    NOT NULL,
    created_at   INTEGER NOT NULL
);
CREATE INDEX events_by_kind ON events(kind, created_at);

CREATE TABLE settings (
    scope      TEXT NOT NULL,              -- global | project:<id> | chat:<id> | window:<id> | node:<id>
    key        TEXT NOT NULL,
    value_json TEXT NOT NULL,
    PRIMARY KEY (scope, key)
);

CREATE TABLE views (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    node_id    INTEGER NULL REFERENCES nodes(id),
    linked_id  INTEGER NULL REFERENCES nodes(id),
    state      TEXT    NOT NULL,           -- open | minimised | hidden | closed
    item_json  TEXT    NOT NULL,           -- ViewItem
    place_json TEXT    NULL,               -- where it was, for a closed one
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
CREATE INDEX views_by_project ON views(project_id);

CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    kind       TEXT    NOT NULL,
    name       TEXT    NOT NULL,
    media_type TEXT    NULL,
    size       INTEGER NOT NULL,           -- decoded bytes
    data       TEXT    NOT NULL,           -- text, or base64 for an image
    created_at INTEGER NOT NULL,
    view_id    INTEGER NULL                -- the linked View it carries
);

CREATE TABLE asides (
    id                INTEGER PRIMARY KEY,
    project_id        INTEGER NOT NULL REFERENCES projects(id),
    node_id           INTEGER NULL REFERENCES nodes(id), -- asked from
    status            TEXT    NOT NULL,    -- streaming | done | error | internal (a one-shot's cost)
    question          TEXT    NOT NULL,
    content_json      TEXT    NOT NULL,
    account_id        INTEGER NOT NULL DEFAULT 1 REFERENCES accounts(id),
    claude_session_id TEXT    NULL,
    fork_node_id      INTEGER NULL,        -- the reply its session was forked from
    branch_node_id    INTEGER NULL REFERENCES nodes(id), -- the branch made of it
    deny_note         INTEGER NOT NULL DEFAULT 0, -- 0 nothing owed | 1 owed | 2 taken
    deny_note_node    INTEGER NULL,        -- the user node that took it
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    deleted_at        INTEGER NULL
);
CREATE INDEX asides_by_project ON asides(project_id);

CREATE TABLE plans (
    node_id    INTEGER PRIMARY KEY REFERENCES nodes(id),
    tasks_json TEXT    NOT NULL,
    note       TEXT    NULL,
    updated_at INTEGER NOT NULL
);

-- "Allow always" answers (ADR 0012, 0025). The driver is part of the rule: the same tool name
-- means something else on another CLI.
CREATE TABLE allow_rules (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects(id),
    driver     TEXT    NOT NULL,
    tool       TEXT    NOT NULL,
    kind       TEXT    NOT NULL, -- what the tool does (ToolKind)
    created_at INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
CREATE UNIQUE INDEX allow_rules_live ON allow_rules(project_id, driver, tool)
    WHERE deleted_at IS NULL;

CREATE TABLE window_epochs (
    window_head   INTEGER PRIMARY KEY REFERENCES nodes(id),
    session_epoch INTEGER NOT NULL DEFAULT 0,
    cleared_at    INTEGER NOT NULL
);

-- CLI sessions a `/clear` replaced; their transcripts go after the retention time.
CREATE TABLE replaced_sessions (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id  INTEGER NOT NULL DEFAULT 1 REFERENCES accounts(id),
    config_dir  TEXT    NULL,              -- the account's folder at the `/clear`: it holds it
    session_id  TEXT    NOT NULL,
    cwd         TEXT    NOT NULL,
    replaced_at INTEGER NOT NULL,
    UNIQUE (account_id, session_id)
);
CREATE INDEX replaced_sessions_by_time ON replaced_sessions(replaced_at);

-- Child chats: agents a reply started, by a tool call (ADR 0026).
CREATE TABLE agents (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id     INTEGER NOT NULL REFERENCES projects(id),
    chat_id        INTEGER NOT NULL REFERENCES nodes(id), -- first message of the chat it is in
    parent_node_id INTEGER NOT NULL REFERENCES nodes(id), -- the reply that started it
    tool_call_id   TEXT    NOT NULL,       -- its tool call in that reply
    child_node_id  INTEGER NULL REFERENCES nodes(id), -- first message of its own chat, if it has one
    native_id      TEXT    NULL,           -- the CLI's id for it
    status         TEXT    NOT NULL,       -- running | done | failed | stopped
    info_json      TEXT    NOT NULL,       -- the rest of `Agent`
    started_at     INTEGER NOT NULL,
    ended_at       INTEGER NULL,
    UNIQUE (parent_node_id, tool_call_id)
);
CREATE INDEX agents_by_chat ON agents(chat_id);

-- Commands left running in the background by a reply (ADR 0026). Row P6 fills it.
CREATE TABLE shells (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id     INTEGER NOT NULL REFERENCES projects(id),
    chat_id        INTEGER NOT NULL REFERENCES nodes(id), -- first message of the chat it is in
    parent_node_id INTEGER NOT NULL REFERENCES nodes(id), -- the reply that started it
    tool_call_id   TEXT    NOT NULL,       -- its tool call in that reply
    native_id      TEXT    NULL,           -- the CLI's id for it
    command        TEXT    NOT NULL,
    title          TEXT    NOT NULL,       -- the CLI's few words for it
    status         TEXT    NOT NULL,       -- running | done | failed | stopped
    exit_code      INTEGER NULL,
    output_file    TEXT    NULL,           -- where the CLI writes its output
    tail           TEXT    NOT NULL DEFAULT '', -- the end of the output, kept when it ended
    waited         INTEGER NOT NULL DEFAULT 0, -- 1: its turn still ran when it ended
    told           INTEGER NOT NULL DEFAULT 0, -- 1: the CLI has the result, or gets it next
    tell_waits     INTEGER NOT NULL DEFAULT 0, -- 1: told, but only once the running turn ends
    started_at     INTEGER NOT NULL,
    ended_at       INTEGER NULL,
    UNIQUE (parent_node_id, tool_call_id)
);
CREATE INDEX shells_by_chat ON shells(chat_id);
