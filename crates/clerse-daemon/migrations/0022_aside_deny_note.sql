-- 1 = the CLI denied tool calls in this btw (`--permission-prompts none`) and the branch made from
-- it still owes its first turn the one-time note that tools now go through normal approval.
-- 2 = that first turn took it (a later branch resumed from the btw sets it back to 1).
-- 0 = no denials, or `aside.branch` re-asked instead of resuming the btw.
ALTER TABLE asides ADD COLUMN deny_note INTEGER NOT NULL DEFAULT 0;
