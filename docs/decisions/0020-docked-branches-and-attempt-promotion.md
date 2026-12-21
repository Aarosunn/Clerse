# ADR 0020 — Docked branches and promoting attempts to branches
Date: 2026-12-19 · Status: accepted (overnight run 3, P9/P10) ·
Extends: SPEC §4.2 ("Own the message DAG in SQLite"), ADR 0016

## Context
ADR 0016 grouped retry/edit attempts (`resend_of`) under one message with a `‹ n/N ›` switcher while keeping deliberate branches as separate tiled windows. The UX page (`docs/artifact/ux.html`) adds two bridges between the two representations:
1. A deliberate branch can be **docked** onto its parent message's switcher (folding it out of the section's tile tree without deleting it) and undocked back to a tile later.
2. An individual retry/edit **attempt** in a `resend_of` group (2+ attempts) can be **promoted** into its own branch window without duplicating its turns.

## Decision
- **Persisted branch docking (`branch.dock {node_id, docked}`).** Resolves `node_id` to its window head and persists `content.docked: bool` (omitted when `false`) in `nodes.content_json` (no migration), emitting `node_updated` when changed. Refused (`bad_request`) for root chats and `resend_of` attempts. When `chat.clear` detaches visible branches as standalone roots (ADR 0015), `content.docked` is cleared to `false`.
- **Zero-copy attempt promotion (`branch.promote {node_id}`).** Operates on any sent, non-streaming user node in a `resend_of` group of 2+ visible attempts:
  - Promoting attempt 2+ clears its `resend_of`, re-points any sibling attempts that referenced it to the group's canonical original, and marks it as a branch window head (when non-root).
  - Promoting attempt 1 (the original) hands its continuation slot to the next sibling attempt (clearing that sibling's `resend_of` and unmarking it as a window head), re-points remaining siblings to the new original, and marks the promoted node as a branch window head.
  - Emits `node_updated` for every modified node. Refused with `bad_request` for drafts, assistant nodes, or sole attempts, and `busy` while a turn streams in the attempt's subtree.
- **SPEC §4.2 impact.** Keeps both operations zero-copy DAG metadata updates in SQLite: no rows or transcripts are duplicated.

## Consequences
- Docking state survives restarts and stays consistent across clients.
- Users can turn an exploratory retry into a full branch (or fold a finished branch back into the switcher) without losing session continuity or history.
