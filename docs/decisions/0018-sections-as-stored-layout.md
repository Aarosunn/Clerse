# ADR 0018 — Chat sections as stored canvas layout
Date: 2026-12-19 · Status: accepted (overnight run 3, P1/P4) ·
Amends: ADR 0002 / ADR 0011 (canvas layout storage)

## Context
Previously `CanvasLayout` stored only `camera` and a flat list of free-standing `WindowPlacement` rectangles (`chat`, `branch`, `view`). The UX page (`docs/artifact/ux.html`) organizes each chat into a tiled **section** on the canvas: the chat column beside a binary-split tile tree (`TileTree`) of open branches and one Views window, which itself tiles that chat's Views cards (`views_tree`), plus memory of where folded/closed tiles return (`away`, `views_away`) and section flags (`flipped`, `folded`, `views_open`, `views_folded`, `views_name`).

## Decision
- **Store sections in `CanvasLayout.sections` (`project:<id>/canvas_layout`).** Each chat that has been arranged or moved has at most one `SectionLayout` keyed by `root: NodeId`, stored whole via `canvas.set` and read back via `canvas.get` in the existing `settings` table (no new SQLite table or migration).
- **Structural validation only.** The daemon validates finite coordinates, positive section and chat widths (`w`, `h`, `chat_w > 0`), `views_name` length (`<= 80` chars, no control characters), split shares strictly in `(0, 1)`, at most 4096 sections/windows, at most 256 tiles per tree or away list, and no duplicate tiles in a tree. The daemon does **not** check that referenced `root`, `Branch(NodeId)`, or `ViewId` exist: clients reconcile on load by dropping gone tiles and placing new ones.
- **Backwards compatibility.** `CanvasLayout.windows` remains accepted so older databases and clients still load cleanly (a legacy `chat` placement seeds a section's initial position when `sections` has no entry for that root).
- **SPEC §4.2 / §4.5 impact.** Keeps the daemon UI-agnostic (SPEC §5.1): layout is opaque validated client geometry stored per project, while conversation state remains in the SQLite DAG.

## Consequences
- Section tiling, fold state, and Views window names survive client restarts and reconnects without coupling the daemon's DAG queries to UI tiling rules.
- Because `canvas.set` replaces the whole layout without broadcasting an event, a single client's layout changes stay cheap and local; multi-client live layout sync is deferred.
