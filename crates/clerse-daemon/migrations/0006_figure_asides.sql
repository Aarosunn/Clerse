ALTER TABLE asides ADD COLUMN view_id INTEGER NULL REFERENCES views(id) ON DELETE SET NULL;
ALTER TABLE asides ADD COLUMN told TEXT NULL; -- what the daemon put before the question
