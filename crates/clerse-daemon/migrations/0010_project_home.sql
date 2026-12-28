ALTER TABLE projects ADD COLUMN home TEXT NULL; -- its own folder, links resolved
CREATE UNIQUE INDEX projects_by_home ON projects(home);
ALTER TABLE projects ADD COLUMN rules_go TEXT NOT NULL DEFAULT 'repo' -- clerse | linked | repo
    CHECK (rules_go = 'repo' OR home IS NOT NULL);
