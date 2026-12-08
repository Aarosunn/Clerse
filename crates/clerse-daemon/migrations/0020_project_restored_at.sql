-- H8a fix: when a workspace was last brought back from Archive by adding its folder again or by
-- a message sent in it (unix ms, UTC; NULL = never). The Hub's Recent counts it as activity, so
-- a restored canvas goes to the top. An archive's undo (`project.update`) does not set it.
ALTER TABLE projects ADD COLUMN restored_at INTEGER;
