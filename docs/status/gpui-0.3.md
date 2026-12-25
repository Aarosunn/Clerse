# Clerse on gpui 0.3.0: where the port stands

Branch `gpui-0.3`, from `cruise` at 57463af7. The copy is in `crates/vendor/gpui-0.3`; its `CLERSE.md` lists our changes.
The old copy stays in `crates/vendor/gpui` to compare with. The app moves only if 0.3.0 is at least as fast and as light.

NUMBERS

## The patches of 0.2.2, one by one

"Ported": works as in 0.2.2, and the app's tests of it pass unless listed under "What fails".

| Patch of 0.2.2 | On 0.3.0 |
|---|---|
| Layers: cached views placed again, scaled in a zoom, faded, clipped (`layer.rs`, `scene/layers.rs`) | ported |
| `kept` and `live` elements, element states in the window, lines taken with a kept part | ported |
| Flat bounds tree, orders of a layer, shadows under what comes later | ported, with 0.3.0's order by kind |
| `join_quads` | ported; 0.3.0 lets boxes share an order anyway |
| Line cache by text at any size and width, `breaks_before`, `graphemes` | ported, in place of 0.3.0's line cache |
| Nothing rounded in the layout, edges where they are drawn; `border_room`, `line_height_in_pixels`, `whole_at_default_rem`, `layout_fraction`, `exact_*` | ported |
| Glyph pictures of one size in a zoom, thin letters, `tile_sample_range` | ported to the wgpu shaders |
| `pattern_dots` | ported |
| Focus, press, release, tooltip draw their view only | ported |
| `drop_image`, `take_asset`, `Image::free` | the last two ported; 0.3.0 keeps a dropped picture until no frame shows it |
| System fonts on a thread, missing glyphs looked up once, `forget_shaped` | ported |
| `on_quiet`, room of frames freed at rest | ported |
| Motion clock, `hold_motion`, marks, draw counters, test helpers | ported |
| Scroll handle: ends, `exact_height_of_item`, `set_room_above`, whole device pixels | ported |
| Keys before a keymap | ported; 0.3.0 still ends the app there |
| The GPU opened on a thread, shaders compiled beside the first frame, window opaque from the start | not ported, see start-up |
| `Triangles`, `Path::of_triangles`, `path_pictures`, path vertices, path textures, `drawn_area` | gone: outlines are filled on the GPU, no triangles |
| Pinch, files from the clipboard, `ExternalPaths`, file drag that leaves | 0.3.0 has it |
| Ellipsis in a flex row, icu line ends | 0.3.0 cuts at the right width; our rule for line ends is put back |
| Assets notify every view, tooltips that go, `DeferredDraw::rem_size`, cheap `GlobalElementId`, empty `FontFeatures`, embedded fonts in place, atlas textures in use, `reuse_subtree` | 0.3.0 has it |
| cosmic-text's `shape-run-cache` and its trimming | not needed: our line cache holds the lines, and there is no cache to trim |
| Six picture formats | the eight `ImageFormat` names now, 0.3.0 builds 15 |
| taffy: two measurements less, a cache that forgets | 0.16.1 has the first two; the third was not compared line by line |

## New in this copy

See "Only here" in the `CLERSE.md` of the copy: Vulkan tried alone, boxes not cut in five, line heights with their fraction.
In the app: grey letters (`main.rs`), because 0.3.0 takes the desktop's word and drew coloured edges.

FAILS

## Stand-ins

None is left that draws without its cache: layers, `kept` and `live` are the real ones since 5b16d2ba.

## Known gaps

- macOS and Windows: not looked at, not compiled. Their renderers do not know layers, dots or the shading of small letters.
- After a panic the app also ends with a segfault, as wgpu's surface outlives the Wayland display.
- gpui's own tests (`dev/scripts/test/gpui.sh`) still run on the 0.2.2 copy. In the new one those of `scene/layers.rs` and the
  ones that read what we removed do not compile yet.
- X11: compiled, never started.
