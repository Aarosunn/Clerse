# ADR 0017 — A View holds exactly one item
Date: 2026-12-19 · Status: accepted (overnight run 3, P2/P3/P6/V1/V26) ·
Supersedes: the tabbed-View storage part of ADR 0011 (SQLite ownership and soft delete stay)

## Context
ADR 0011 stored each View as a floating window holding an ordered array of tabs (`tabs_json`), with clients managing tab strips, tab dragging, tear-off, and merging. The UX page (`docs/artifact/ux.html`) instead models each View as a single card holding one item (a diff, file, output, note, image, progress card, or checklist) that tiles inside its chat's Views window (or stands loose on the canvas).

## Decision
- **One View = one item (`View.item: ViewItem`).** The `tabs` array is replaced by a single `item` field on `View`, plus `ViewKind::List` for user checklists and an optional `place: Option<ViewPlace>` (`{x, y, w, h}`) for loose Views outside their chat's Views window (`None` = tiled inside its chat's Views window).
- **Deduplication by identity.** `view.create` returns the existing live (non-deleted, non-closed) View of the same chat/branch when the item represents the same thing: `diff`, `file`, or `output` with content matching on `(kind, path.unwrap_or(title))`, replacing its item when newer content arrives (e.g. a later edit of the same file); `progress` matching once per chat/branch while keeping its user-edited text. Notes, lists, images, and empty cards are each their own View.
- **Migration 0028 (`0028_view_items.sql`).** Existing tabbed Views are split into one View per tab (the first tab keeps the original `id`; empty `tabs_json` rows are dropped; soft-deleted Views stay soft-deleted). `attachments.view_id` rows that record what was sent to Claude for linked Views are re-pointed to the split View whose item title matches.
- **Loose placement on `View`, tiled layout in `CanvasLayout`.** `view.update` accepts `place` (make loose at `{x, y, w, h}`, `w > 0, h > 0`) or `tile: true` (return to the chat's Views window). Tiling order inside the Views window lives in `SectionLayout.views_tree` (ADR 0018).
- **SPEC §4.2 impact.** Extends §4.2 ("own the data in SQLite") without changing DAG ownership: Views remain daemon-owned rows referencing DAG tool calls by `(node_id, tool_use_id)` where available.

## Consequences
- No tab-strip state, tab merge/tear-off RPCs, or per-tab active index in the protocol or daemon.
- Linked-View context delivery (`features/views.rs::linked_context`) maps 1:1 from `ViewId` to one attachment, simplifying seen-state tracking across forks and restarts.
- Migration 0028 is one-way, like all prior migrations.
