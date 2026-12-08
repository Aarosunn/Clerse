# ADR 0011 — Views are stored in the daemon's database
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Spec: `docs/spec/V010-SPEC.md` section 4, backend item 6

v0.1.0 has one window type, the View: a floating window with tabs (diff, file, output, note, image, progress). The
collection panel lists every View of a chat with its state, and Read mode places them next to the turn they belong to (Read mode cut 2026-12-07).
Both must survive a restart of the daemon and of the UI, and a chat can run while no UI is attached.

## Decision
- Views live in SQLite next to the DAG (new migration): a View row (chat, linked chat or none, the node/turn it was made
  at, state: open / minimised / hidden / closed, soft-delete mark) and its ordered tab rows (kind, title, a reference
  to the source: tool call id, file path, attachment, or the note text). Ids are SQLite integers, timestamps unix-ms.
- Content is referenced, not copied, where the DAG already has it (a diff or output tab points at the tool call in the
  node). Notes and user images are stored as their own data.
- The daemon creates the Views Claude opens (an edit -> diff tab, a read/write -> file tab, a command -> output tab) as
  part of the turn, so they exist even when no UI is attached; the UI creates user Views over the socket. New protocol
  messages (list / create / update / delete-restore) go protocol type -> test -> `docs/spec/PROTOCOL.md`.
- What was last sent to the chat per linked View (for "append when missing or changed", spec item 7) is stored too.
- Window geometry (position, size, tiling) is canvas layout, stored with the per-project canvas layout (spec item 9),
  not on the View row.

## Why not the UI
- The UI is a client that can restart or be absent (SPEC §2, §5: the daemon owns state). A UI-side file would split the
  source of truth and lose Views created while the UI was closed.

No SPEC §4 decision changes: §4.2 ("our SQLite DAG is the source of truth") is extended to Views, not changed.

## Costs and risks
- One more migration (one-way, like the rest); the live DB is backed up before v0.1 first runs on it.
- A View that points at a node later soft-deleted must render as "gone", not crash.

## As built (run 7 P2c)
- Migration 0013: one `views` row per View with its tabs as one JSON array (`tabs_json`), not tab rows: tabs are
  always read and written whole (a tab drag is one `view.update` per View). `linked_id` = the chat/branch window's node
  whose context gets the View; `node_id` = the turn it was made at.
- Clients create every View (`view.create`), including the ones for Claude's diffs/files/outputs: the spec opens a View
  when the user clicks a tool row, so the daemon does not create Views as part of a turn (the third bullet above is
  not built). Revisit if Views must appear while no UI is attached.
- Image tabs keep their base64 inline (`view.list` carries it). Ceiling: many large screenshots make `view.list` big;
  move them to the attachments table then.
- Soft delete for every View (notes included); `Store::purge_deleted` purges deleted Views and unlinks Views from
  purged branches.
- Linked View -> context (item 7): what a chat was sent per linked View is not a separate table. The daemon tags the
  attachments it adds with `view_id` (migration 0014) and compares a View's current rendering with the newest tagged
  attachments on the new message's ancestor chain. Per path, not per chat: a fork from before the send gets it again.
- review-p2 fix: the persisted `view_updated` event (the `events` log) leaves out image tabs' `data`; the bytes stay
  in the View's own row and in the live event clients receive. A state or link change no longer copies every image
  into the log.
