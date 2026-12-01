-- The btw's own `claude` session (ADR 0007 amendment): `aside.branch` resumes it instead of
-- asking again. NULL for btws from before (they ran with --no-session-persistence).
ALTER TABLE asides ADD COLUMN claude_session_id TEXT NULL;
