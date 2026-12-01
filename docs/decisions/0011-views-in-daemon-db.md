# ADR 0011 — Views are stored in the daemon's database
Date: 2026-11-30 · Status: accepted for `v0.1` (owner reviews the branch) · Spec: `docs/V010-SPEC.md` section 4, backend item 6

v0.1.0 has one window type, the View: a floating window with tabs (diff, file, output, note, image, progress). The
collection panel lists every View of a chat with its state, and Read mode places them next to the turn they belong to.
Both must survive a restart of the daemon and of the UI, and a chat can run while no UI is attached.

## Decision
- Views live in SQLite next to the DAG (new migration): a View row (chat, linked chat or none, the node/turn it was made
  at, state: open / minimised / hidden / closed, soft-delete mark) and its ordered tab rows (kind, title, a reference
  to the source: tool call id, file path, attachment, or the note text). Ids are SQLite integers, timestamps unix-ms.
- Content is referenced, not copied, where the DAG already has it (a diff or output tab points at the tool call in the
  node). Notes and user images are stored as their own data.
- The daemon creates the Views Claude opens (an edit -> diff tab, a read/write -> file tab, a command -> output tab) as
  part of the turn, so they exist even when no UI is attached; the UI creates user Views over the socket. New protocol
  messages (list / create / update / delete-restore) go protocol type -> test -> `docs/PROTOCOL.md`.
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
