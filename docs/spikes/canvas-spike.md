# Canvas spike: which layer the real canvas is built on
Date: 2026-11-27 · Code: `spikes/canvas/` (standalone crate, throwaway, kept for mining) · Verdict: **thin viewport on upstream gpui 0.2.2**

Target: a node that is a real window (folder tab, own scrolling body, focusable text input), boxy lines
from anchors inside scrolled bodies, zoom that scales text, 60 fps pan/zoom with 30 windows.
Registry paths are under `~/.cargo/registry/src/index.crates.io-*/`.

## 1. bezel-canvas 0.2.30 (now 0.2.31): FAIL (not on upstream gpui)
Tried: source read and dependency resolution next to `gpui = "0.2.2"` (`cargo tree`, no build).
- **Forked GPUI, not swappable.** `bezel-canvas-0.2.30/Cargo.toml:259-262` depends on `gpui` renamed from
  `bezel-gpui 0.3.25` (a zed fork, `0.3.30+zed.e4a373`). Next to upstream gpui, cargo resolves **two GPUIs**
  (`bezel-gpui v0.3.30` and `gpui v0.2.2`) plus 36 `bezel-*` crates. A gpui 0.2.2 `Entity` cannot be a node:
  the renderer type `Paint = Rc<dyn Fn(&Node, Look, &mut Window, &mut App) -> AnyElement>` (`src/kind.rs:170`)
  takes bezel-gpui's `Window`/`App`/`AnyElement`. Swapping means porting 11 bezel crates.
- **Keymap would eat ours.** `src/view/keys.rs:45-85` binds tab, enter, backspace, delete, arrows, shift-arrows,
  escape, shift-1/2, ctrl-z/c/v/x/d/a/=/- in its key context (`src/view/mod.rs:493`). j/k/f are free, but
  Esc/Enter/arrows, which we need, are taken.
- Zoom scales by hand (`render_text(..., zoom, ...)`, `src/kind.rs:878`); the wheel pans and zooms the whole view (`view/mod.rs` `.on_scroll`).
- Not measured: fps, input in a node (it fails the gpui criterion first). Matches ADR 0002's source read.

## 2. gpui-flow: FAIL (node is not a window); gpui-node-graph: FAIL (fork)
`pacifio/gpui-flow` @ `cfa5787` (2026-03-23, React-Flow style, the one SPEC §7.1 describes). Not on crates.io.
- **GPUI:** `gpui = { git = zed }`, unpinned HEAD; examples are macOS-only (`gpui_macos`). Against gpui 0.2.2,
  `cargo check --lib` gives **46 errors, all mechanical**: 45× `Pixels::as_f32` (absent in 0.2.2), 1× `on_pinch`.
  Ported with 56 changed lines (`spikes/canvas/gpui-flow-probe/port-to-gpui-0.2.2.diff`): this criterion passes after the port.
- **Node as window, probed through gpui's test platform** (`gpui-flow-probe/clerse_probe.rs`; node = our own
  entity with a scrolling body and a focusable input). Printed results:
  - Wheel over the node body: body offset -60 px **and** viewport y 0 → -60. Both scroll; the root's
    `on_scroll_wheel` pans unconditionally (`src/graph.rs:1031`). FAIL "body scrolls independently".
  - Press in the input, then drag 50 px: input focused = true, **node moves 100 → 150**: the node wrapper's
    `on_mouse_down` always starts a node drag (`src/graph.rs:226`). Text selection is impossible. FAIL.
  - Zoom 1.0 → 0.5: node body width 300 px → **300 px**. `flow_to_screen` (`src/types.rs:273`) moves
    positions only; content never scales. FAIL for our design (text must scale).
  - Keys: only backspace/delete (when the graph is focused) and super-z/a are handled (`src/graph.rs:964`).
    j/k/f reach us. PASS.
- Fixing it means forking `graph.rs` (1.1k lines), and its extras don't fit us: bezier/smooth-step
  edges between handles, culling. We need boxy lanes from anchors inside bodies. fps not measured: it fails first.
- `emojiiii/gpui-flow` (also "gpui-flow"): built on `longbridge/gpui-fast` + `gpui-kit` forks. FAIL.
- `ignition-is-go/gpui-node-graph`: `gpui = gpui-unofficial =1.16.1` (a republished fork), 13.7k-line
  `lib.rs`, binds its own delete/select-all/cancel/undo keys (`lib.rs:240-269`). FAIL on GPUI. Its
  `NodeScaleElement` (`lib.rs:1845`, `with_rem_size`) is the zoom trick adopted below.

## 3. Thin viewport on gpui 0.2.2: PASS (with LOD + rem quantization for zoom)
~1.4k lines incl. the test: `canvas.rs` (viewport, windows, lines), `input.rs` (text input), `shapes.rs` (paths), `main.rs`.
Each window is its own `Entity<ThreadWindow>` with its own `ScrollHandle` and an `Entity<TextInput>` with its
own `FocusHandle`, absolutely positioned in a world `div` that is offset by the pan.

| Criterion | Result | How it was proven |
| --- | --- | --- |
| Zoom scales everything, text crisp | PASS | `canvas-overview.png` (42%), `canvas-zoomed.png` (115%) |
| Pan: keys, wheel and drag on empty canvas | PASS | arrows bound; test `wheel_drag_click_type_escape` |
| Wheel over a window scrolls only its body | PASS | same test; fails if the stop-propagation line is removed (mutant run) |
| Input: click/`f` focuses, typing, Esc → canvas | PASS | test plus headless `wtype` run (`canvas-zoomed.png`: "j and k typed here") |
| App keys j/k/f not eaten, and not stealing text | PASS | test; with context `"Canvas"` instead of `"Canvas && !TextInput"` the typed text loses f/j/k (mutant run) |
| Lines follow scroll; clamp to edge when out of view | PASS | test asserts anchor delta == scroll delta, same frame; `canvas-scrolled-clamp.png` |
| Folder tab slant and popout fillets, anti-aliased | PASS | every screenshot; 4x MSAA paths |
| 60 fps, 30 windows, pan + zoom | PASS with LOD; FAIL without | table below |

Pointer events: headless sway's seat has no pointer capability (`swaymsg -t get_seats` → `capabilities: 0`),
so `seat cursor` commands never reach clients. Pointer paths are proven with gpui's test platform
(`TestAppContext::simulate_event`, real hit-testing and dispatch). Keyboard was also proven headless with `wtype`.

### FPS (headless sway 1600×1000, release, 30 windows × 10 messages, 6 s programmatic animation)
Frame = `request_animation_frame` delta. CPU = our render start → end of the lines paint (layout + prepaint + paint).

| Run | Frame median / p95 / worst | CPU median |
| --- | --- | --- |
| pan only, zoom 1.0 (30 full windows, no culling) | 16.6 / 18.1 / 25.8 ms | 12.2 ms |
| pan + zoom 0.30–0.55, full text | 41.2 / 50.7 / 59.7 ms | 33.0 ms |
| pan + zoom 0.30–0.55, **LOD** (bars below 60%) | **16.9 / 19.5 / 22.6 ms** | 11.0 ms |
| zoom 0.6–1.0, full text, exact rem | 33.3 / 38.0 / 42.9 ms | 28.9 ms |
| zoom 0.6–1.0, full text, **rem rounded to 0.5 px** | **16.8 / 20.2 / 26.2 ms** | 8.1 ms |

Why: (1) every new zoom gives a new font size, so gpui's per-size line-layout and glyph caches miss and
300 paragraphs reshape each frame. Quantizing the rem bounds the number of sizes. (2) gpui rebuilds the whole
element tree every frame. A `perf` profile of the pan run is all generic per-element cost: taffy layout,
`Style::refine`/`to_taffy`, `Div` drop, ~30% libc memcpy/malloc. So cost ∝ element count: probes only where
lines start, the LOD body is **one** `canvas()` painting quads, and the real version should cull off-screen windows.
`AnyView::cached` does not help pan: its cache key includes bounds (`gpui-0.2.2/src/view.rs:209`). It does help
streaming into one window while the others stay put.
Honesty: headless wlroots, compositor-paced at 60 Hz (so 16.7 ms is the floor), GPU not pinned (perf shows
NVIDIA libs), Raptor Lake laptop. CPU ms is the portable number. Re-measure on a real session before tuning.

## 4. Recommendation and the exact gpui 0.2.2 APIs to use
Build the canvas on plain gpui 0.2.2, as ADR 0002 decided; this spike confirms it with evidence. No library
gives a node that is a full window plus our zoom and lines; each would need forking.

- **Zoom:** all canvas sizes in rems (`rems(design_px / 16.)`); one custom `Element` wrapping the world that
  calls `Window::with_rem_size(Some(px(16. * zoom)), ..)` in `request_layout`, `prepaint` *and* `paint`
  (`window.rs:1851`, pub, but debug-asserts it runs inside element phases, so it can't be called from `render`).
  Child views see the zoom via `window.rem_size()` in their `render` (that's how LOD is chosen). What breaks:
  scroll offsets are px, so rescale every `ScrollHandle::set_offset(offset * ratio)` when zoom changes;
  `px()` values (`border_1`, cursor width) don't scale; text reshapes per size → round rem to 0.5 px
  while animating, snap exact at rest. Hit-testing needs nothing: layout itself is zoomed.
- **Pan:** px offset on the world container. Canvas root: `on_scroll_wheel` (ctrl = zoom about the cursor) and
  `on_mouse_down/move/up` drag. Each window's outer div must call `cx.stop_propagation()` in
  `on_scroll_wheel` and `on_mouse_down`: the div scroll listener does not stop propagation (`div.rs:2417`).
- **Keys:** app bindings in context `"Canvas && !TextInput"`. `Not` checks the whole context stack
  (`keymap/context.rs:284`), so letters reach the input while it is focused; `escape` in `"Canvas"` refocuses the canvas.
- **Input:** adapt `examples/input.rs`: `EntityInputHandler` on the input entity, plus a custom element that shapes
  with `text_system().shape_line` in prepaint and calls `window.handle_input(&focus, ElementInputHandler::new(..))`
  in paint (`window.rs:3400`). Click-to-focus is automatic for `track_focus` elements (`div.rs:2025`).
- **Anchors:** zero-size-cost `canvas(|bounds, ..| registry.insert(key, bounds), ..)` probes (absolute, `size_full`)
  inside the message or icon. Prepaint bounds are screen space, already scrolled and zoomed. Measured **same frame**:
  the lines element is the world's last child, so its prepaint/paint run after every window's. Clear the registry
  in the canvas `render`. Trap (hit in this spike, now under test): the clamp-rect probe must sit *outside* the
  `overflow_y_scroll` div, because children of a scroll container move with the scroll. Lines paint on top of windows.
  To route behind windows, paint them earlier from last frame's anchors, which is one frame late.
- **Lines:** `PathBuilder::stroke(px(w * zoom).max(1px))`, `line_to` plus `arc_to(radii, 0, false, sweep, to)` for
  the rounded right angles, `Window::paint_path(path, color)` (`window.rs:2860`). 2.5 px #8C8985 and 1.75 px #86503F.
- **Tab / popout:** `PathBuilder::fill()` with `arc_to` and `cubic_bezier_to`. Its argument order is **(to, ctrl_a,
  ctrl_b)**, not lyon's. Paths are 4x MSAA on Linux by default (`blade_renderer.rs:1012`, `ZED_PATH_SAMPLE_COUNT`;
  the renderer itself warns about an amdgpu/radv bug at :441). Body radius 0/14/14/14 is plain `rounded_tr/rounded_b`.
- **Perf rules:** LOD below ~60% zoom (one painted element per body); cull off-screen windows; probes only on
  anchored messages; `request_animation_frame` for camera animation.
- Small 0.2.2 facts: `Pixels.0` is private (use `f32::from(px)`); `#[gpui::test]` breaks under `use gpui::*`
  (it shadows `#[test]`, causing infinite recursion).

## Open questions
- The selected tab's outline stroke and the body's top fade are not done (cosmetic; same path tools).
- Lines end on one point per target; per-branch lanes (no overlaps) need a small router, not a library.
- fps on the real desktop, and on the Intel iGPU, are unmeasured.
