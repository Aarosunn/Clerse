# ADR 0002 — Canvas: plain GPUI, not bezel-canvas
Date: 2026-11-26 · Status: accepted (pending owner review)

## Context
SPEC §7.1 names `bezel-canvas` 0.2.30 first. v0 needs a read-only view of auto-laid-out cards
driven entirely by our own modal keys (j/k, f, y/n/a/d…), plus straight 1px edges (§7.5).

## Tried
Read `bezel-canvas` source (time-boxed). It is a full JSON Canvas mindmap editor: its view owns
focus and binds its own keymap in its key context (`enter` = add sibling, `tab` = add child,
`backspace` = remove, arrows = select/nudge, undo/redo); node bodies go through its `Kinds`
renderer, its theme (`bezel-theme`), fonts and markdown stack; and it pulls a forked GPUI
(`bezel-gpui`) plus ~10 companion crates with frequent breaking releases. Using it would mean
mirroring our `Node` tree into a JSON Canvas document on every delta and suppressing most of its
editing model, all to draw boxes we already lay out ourselves.

## Decision
Upstream `gpui = "0.2.2"` and SPEC §7.5's fallback: absolutely positioned `div()` cards in a
clipped, pannable/zoomable container plus one `canvas()` element painting the edges. Layout
(`state::layout`) and camera-follow are pure, unit-tested functions; the canvas is two render fns.

## Consequences
- No minimap / fit-view / drag for free (out of v0 scope, §6.2); no culling yet (`ponytail:` noted).
- gpui 0.2.2 pulls `xattr 0.2` (via `zed-async-tar`), which does not compile against libc ≥ 0.2.190;
  `Cargo.lock` pins `libc 0.2.189` and `mio 1.2.0` until upstream gpui updates.
