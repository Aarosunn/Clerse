-- 1 = the CLI denied tool calls in this btw (`--permission-prompts none`) and the branch made from
-- it still owes its first turn the one-time note that tools now go through normal approval.
-- Cleared when that turn takes it, or when `aside.branch` re-asks instead of resuming the btw.
ALTER TABLE asides ADD COLUMN deny_note INTEGER NOT NULL DEFAULT 0;
