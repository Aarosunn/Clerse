-- H2a port batch: collections become rows (artifact menu.js COLLECTIONS, hub-spec 1): named,
-- ordered, empty ones allowed. The Inbox is row 1 (clerse_protocol::INBOX), always first, never
-- deleted or moved. Every workspace is in exactly one collection.
--
-- `id` is AUTOINCREMENT so an id is never handed out twice: a client's stale id (an undo entry)
-- can never reach a collection made later. Delete is soft so a restore keeps the id; deleted
-- rows are kept for good (a restore needs them; one small row per deleted collection). Names are
-- unique among live rows only.
--
-- `sort_order` orders every row, deleted ones too: 0, 1, 2 ... with no gaps, the Inbox at 0. A
-- delete or restore leaves it as it is, so a restored collection comes back between the
-- neighbours it had, in whatever order deletes are undone; only a move renumbers. The list index
-- the protocol calls `position` is the rank among live rows (data/store/collections.rs).
CREATE TABLE collections (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT    NOT NULL,
    sort_order INTEGER NOT NULL,
    deleted_at INTEGER NULL
);
CREATE UNIQUE INDEX collections_live_name ON collections(name) WHERE deleted_at IS NULL;
INSERT INTO collections (id, name, sort_order) VALUES (1, 'Inbox', 0);

-- Each distinct free-text collection (trimmed, case kept) becomes a row, in the order its first
-- workspace (lowest id) named it. Empty and NULL mean the Inbox, and so does the text "Inbox".
-- TRIM strips spaces only, unlike Rust's str::trim, but every value was written trimmed by
-- project.update's str::trim, so TRIM here is a guard, not the rule.
INSERT INTO collections (name, sort_order)
SELECT name, ROW_NUMBER() OVER (ORDER BY first_project)
  FROM (SELECT TRIM(collection) AS name, MIN(id) AS first_project
          FROM projects
         WHERE TRIM(collection) NOT IN ('', 'Inbox')
         GROUP BY TRIM(collection))
 ORDER BY first_project;

-- Migrations run with foreign keys off (Store::open), which is what lets a NOT NULL REFERENCES
-- column with a default be added; the runner checks every key before this commits.
ALTER TABLE projects ADD COLUMN collection_id INTEGER NOT NULL DEFAULT 1 REFERENCES collections(id);
UPDATE projects
   SET collection_id = (SELECT c.id FROM collections c WHERE c.name = TRIM(projects.collection))
 WHERE TRIM(collection) <> '';
ALTER TABLE projects DROP COLUMN collection;
