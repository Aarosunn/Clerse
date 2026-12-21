# ADR 0005 — Retry and edit-and-resend are sibling turns; a sent node is never rewritten
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Plan: `backend-retry-timing.md` (a), in git history before 2026-12-20 (tag `pre-cleanup-2026-12-20`, `docs/archive/plans/`)

> Superseded in part by ADR 0016 (2026-12-09): the canvas no longer draws older attempts as branch windows;
> the attempts of a message are one message with a `‹ n/N ›` switcher. The data rule below is unchanged.

## Context
The UI wants Retry (a failed or unwanted reply) and Edit-and-resend (a user message with new text). Both ask a sent
user message again. SPEC §4.2: the DAG is append-only rows with a `parent_id`; a fork is "a new row". A failed or
stopped turn may already have run tools that changed files (branches share the working directory, SPEC §4.3), so
the record of what ran must stay.

## Decision
- One op: `turn.resend {node_id, prompt?}` (`node_id` = a sent user node). It **always creates a new sibling turn**:
  a new user node under the same parent (a new root if the original is a root), then its assistant reply.
- `prompt` omitted = retry (same text); given = edit-and-resend. The new user node carries
  `content.resend_of = node_id`, so every client can tell "second attempt" from "deliberate fork".
- The original user node, its reply, partial text and tool calls are never changed or deleted.
- It works on any sent user node, failed or not, so "regenerate" needs no extra rule.
- The new turn resumes the **parent assistant's** session with `--resume <id> --fork-session`
  (unchanged `plan_resume`); the failed attempt's own session is never resumed. A parent that is itself `error`
  falls back to the existing replay-as-text path; a root starts fresh.
- Replace-in-place is rejected: it would rewrite history that already ran tools, and nothing is gained on the CLI side.

## Owner questions (plan), calls made
1. Sibling, not replace.
2. `resend_of` is a field in `content_json`, visible to every client, not UI-only settings.
3. The op allows retry of a good reply too; the UI decides where to offer it.
4. The resume-miss fallback (re-run without `--resume` when the parent transcript is gone) was NOT part of this work; run 6 added it (`content.resume_fallback`, recorded in `dev/fixtures/claude/gone.ndjson`): a `--resume` turn whose `result` is an error saying "No conversation found" before any output is run once more without `--resume`, history replayed as text.

## Consequences
- Migration: none (old rows have no `resend_of`).
- A retried turn's cost shows the parent session's cumulative total until the per-turn cost fix lands (same release).
- A client that lays out the new user node as an ordinary branch shows the retry in its BRANCHES column; it should
  read `resend_of` to put the new attempt in the old one's place.
- When persistent sessions land (`PROGRESS.md` P1), a resend of turn k must cut at the last message of turn k-1
  (`--resume-session-at`); nothing here blocks that.
