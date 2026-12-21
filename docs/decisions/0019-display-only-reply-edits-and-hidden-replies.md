# ADR 0019 — Display-only reply edits and hidden replies
Date: 2026-12-19 · Status: accepted (overnight run 3, P7/P8) ·
Extends: SPEC §4.2 ("Own the message DAG in SQLite"), ADR 0005

## Context
Users sometimes want to collapse a noisy assistant reply or trim/rewrite how a reply reads on screen without mutating the conversation history that Claude's session already saw. The UX page (`docs/artifact/ux.html`) provides Hide/Unhide and Edit on finished assistant replies as purely visual overrides.

## Decision
- **New RPC: `reply.update {node_id, hidden?, display_text?}`.** Applies only to finished (`status != streaming`), visible assistant nodes (`bad_request` for user nodes or streaming replies, `not_found` for unknown or deleted nodes). `display_text` is trimmed and capped at 1,000,000 characters; `""` clears it back to the original reply. Emits `node_updated` when changed.
- **Stored in `NodeContent` (no migration).** `content.hidden: bool` (omitted when `false`) and `content.display_text: Option<String>` (omitted when `None`) live alongside `content.text` in `nodes.content_json`.
- **Original `content.text` and Claude's session are never mutated.** Both Claude's live/resumed transcript and the daemon's resume-miss text replay continue to read `content.text`. Clients render `display_text.as_deref().unwrap_or(&text)` and collapse the reply when `hidden` is `true`.
- **SPEC §4.2 impact.** Preserves the immutability of sent conversation history (SPEC §4.2, ADR 0005) while storing user presentation overrides in SQLite so they survive restarts and stay consistent across clients.

## Consequences
- Zero risk of desynchronizing the SQLite DAG from Claude's JSONL transcript cache or breaking prompt caching.
- Any future client automatically respects hidden replies and display edits by reading `NodeContent`.
