# ADR 0002 — Canvas: plain GPUI, not bezel-canvas
Date: 2026-11-26 · Status: accepted (pending owner review)

## Context
The old SPEC §7.1 (`git show 338b7a0f:docs/spec/SPEC.md`) names `bezel-canvas` 0.2.30 first. v0 needs a read-only view of auto-laid-out cards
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
Upstream `gpui = "0.2.2"` and the old SPEC §7.5's fallback: absolutely positioned `div()` cards in a
clipped, pannable/zoomable container plus one `canvas()` element painting the edges. Layout
(`state::layout`) and camera-follow are pure, unit-tested functions; the canvas is two render fns.

## Consequences
- No minimap / fit-view / drag for free (out of v0 scope, §6.2); no culling yet (`ponytail:` noted).
- gpui 0.2.2 pulls `xattr 0.2` (via `zed-async-tar`), which does not compile against libc ≥ 0.2.190;
  `Cargo.lock` pins `libc 0.2.189` and `mio 1.2.0` until upstream gpui updates.

## Update 2026-11-27: spike evidence (UI rebuild)
A throwaway spike (standalone crate, since deleted) tried each library against: a node that is a real window (folder tab, own scrolling body, focusable input), boxy lines from anchors inside scrolled bodies, zoom that scales text, 60 fps pan/zoom with 30 windows. Verdict: thin viewport on upstream gpui 0.2.2, as decided above.

| Candidate | Result | Deciding evidence |
|---|---|---|
| bezel-canvas 0.2.30 | fail | built on a GPUI fork (`bezel-gpui`): cargo resolves two GPUIs + 36 bezel crates, so a gpui 0.2.2 view cannot be a node; its keymap takes Esc, Enter and the arrows |
| gpui-flow (pacifio) | fail | ported to 0.2.2 (56 lines), then probed: wheel over a node scrolls the body *and* pans; dragging inside the input moves the node; zoom moves positions but never scales content |
| gpui-node-graph | fail | on another GPUI fork; own key bindings. Its `with_rem_size` zoom trick is reused |
| thin viewport | pass | every spike criterion (interactive node, independent scroll, typing, keys, zoom, fps), proven by a gpui test (wheel, drag, click, type, Esc) plus headless runs; 30 windows pan + zoom at 16.9 ms median with LOD. Not built in the spike: lane routing, culling |

Findings worth keeping:
- bezel-canvas also binds tab, enter, backspace, arrows, escape and ctrl-z/c/v/x in its key context, so the keys we need are taken.
- gpui-flow needs 56 lines to compile on 0.2.2 (`Pixels::as_f32`, `on_pinch`); its root pans on every wheel event and its node wrapper starts a drag on every mouse-down. Fixing that means forking its 1.1k-line `graph.rs`.
- Pointer events were proven with gpui's test platform (`TestAppContext::simulate_event`); headless sway has no pointer. Keyboard was proven headless with `wtype`. (2026-12-08: it has one now, a virtual pointer device from `dev/scripts/lib/virtual-pointer.py`, driven by `SHOT_POINTER` in `dev/scripts/shot.sh` and by `dev/scripts/e2e-fake.sh`.)
- Frame cost (headless, 30 windows x 10 messages, release): pan only 12 ms CPU; zoom with full text 29-33 ms CPU (every zoom gives a new font size, so gpui's line-layout and glyph caches miss); with LOD below 60% zoom 11 ms; with the rem rounded to 0.5 px 8 ms. Cost is proportional to element count (gpui rebuilds the tree each frame), so: probes only where lines start, one painted element per LOD body, cull off-screen windows. `AnyView::cached` does not help pan (its key includes bounds).
- gpui 0.2.2 facts: `Window::with_rem_size` must run inside element phases (a custom `Element`, not `render`); `PathBuilder::cubic_bezier_to` takes (to, ctrl_a, ctrl_b); paths are 4x MSAA on Linux; `Pixels.0` is private (`f32::from(px)`); `#[gpui::test]` breaks under `use gpui::*`.
- Traps: the clamp-rect probe must sit outside the scroll container; lines paint on top of windows (routing behind needs last frame's anchors).

### Thin viewport rules
- **Zoom** = sizes in rems + one custom element that overrides the rem size for the world subtree (`Window::with_rem_size`). No per-element maths. Rescale scroll offsets on zoom change; round the rem to 0.5 px while animating.
- **Pan** = one px offset on the world container. Each window stops wheel and mouse-down propagation.
- **Windows** = one `Entity` each, own `ScrollHandle`, own text input with its own `FocusHandle`.
- **Keys** = app bindings in key context `"Canvas && !TextInput"`, so letters go to a focused input.
- **Anchors** = tiny `canvas()` probes that record their bounds in prepaint; the line layer is the world's last child, so it reads them in the same frame. The clamp probe sits outside the scroll container.
- **Lines** = `PathBuilder::stroke` with `line_to` + `arc_to`; tab and popout shapes = `PathBuilder::fill` (4x MSAA).
- **Perf** = cull off-screen windows; a thread builds only the messages near its view (`chat/window/heights.rs`), the rest stand as blanks of their measured height outside the view; the rem is quantised so zoom steps reuse gpui's line and glyph caches. Amended 2026-12-20 (owner): the low-zoom body of grey bars is gone; text is real text at every zoom (ADR 0022).
- **Anchor fallback** = a culled window has no probes. Its links then use the layout rect: the source point is the window edge at the message's last measured offset, else the edge's vertical middle; the target is always the window's layout rect. No link disappears because an end is off screen.
- **Lines never cross windows.** `route` runs lines in the gutters between window columns; the test checks every segment against every window rect except the two it joins.
- **Custom maths is confined to** `layout.rs` and `route.rs` (pure, tested) and the zoom element. Swapping the canvas layer later means replacing `views/canvas.rs` only.

Open: frame times were measured headless (CPU ms is the portable number), not on the Intel iGPU; lane routing and culling were not built in the spike.
