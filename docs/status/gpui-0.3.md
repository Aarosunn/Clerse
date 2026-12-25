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
| The GPU opened on a thread | not ported: wgpu needs the window first, and all before it takes 3 ms |
| Shaders compiled beside the first frame | differently: compiled to SPIR-V when the app is built, eight pipelines on threads |
| Window opaque from the start | ported |
| `Triangles`, `Path::of_triangles`, `path_pictures`, path vertices, path textures, `drawn_area` | gone: outlines are filled on the GPU, no triangles |
| Pinch, files from the clipboard, `ExternalPaths`, file drag that leaves | 0.3.0 has it |
| Ellipsis in a flex row, icu line ends | 0.3.0 cuts at the right width; our rule for line ends is put back |
| Assets notify every view, tooltips that go, `DeferredDraw::rem_size`, cheap `GlobalElementId`, empty `FontFeatures`, embedded fonts in place, atlas textures in use, `reuse_subtree` | 0.3.0 has it |
| cosmic-text's `shape-run-cache` and its trimming | not needed: our line cache holds the lines, and there is no cache to trim |
| Six picture formats | the eight `ImageFormat` names now, 0.3.0 builds 15 |
| taffy: two measurements less, a cache that forgets | 0.16.1 has the first two; the third was not compared line by line |

## New in this copy

See "Only here" in the `CLERSE.md` of the copy: Vulkan tried alone, shaders compiled at build time, fewer command buffers in
`wgpu-hal`, boxes not cut in five, line heights with their fraction, hover that follows the pointer only.
In the app: grey letters (`main.rs`), because 0.3.0 takes the desktop's word and drew coloured edges.

## What fails

All tests of `clerse-theme` and `clerse-ui` on 616824f1: 2299 run, 2292 pass, 7 fail. Two of the seven are settled in 30f90a89
(see "Changed tests"). The other five need a decision, none was skipped or loosened:

- `clerse-theme mark::tests::the_triangles_of_a_moving_body_fill_it_and_the_idle_ones_last`: what it checks is gone, 0.3.0 has no
  triangles. The body of the test is a panic that says so, since the code it called no longer exists.
- `app::memory::tests::shaped_lines_are_forgotten`: watches cosmic-text's cache of words, which 0.3.0 leaves switched off.
- `layers_tests::dropping_an_image_draws_the_window_again_from_its_layers`: wants a third draw. 0.3.0 keeps the picture until no
  frame shows it, so none is needed.
- `workbench::tests::unsent::a_window_that_would_lose_its_text_says_so_before_it_closes` and
  `workbench::tests::notes::the_last_words_in_a_note_are_there_in_the_next_app`: the scheduler of 0.3.0's tests stops when another
  thread wakes a task, and our `Keeper` writes on a thread. Only in tests. `cx.executor().allow_parking()` would allow it, but it
  also allows tests to wait for real time.

## Changed tests

- `zoom_places.rs`: `MEAN_OF_ROUNDING_AT_REST` is gone. It took back that 0.2.2 rounds letters down at rest; 0.3.0 rounds to the
  nearest pixel. The limits are the same.
- `the_wheel_while_a_tab_is_held_scrolls_the_chat_under_it`: looks for the label of the lone tab in its second round. 0.2.2 never
  forgot the names of earlier frames, so the test found a tab that was no longer drawn.
- `the_box_is_21_px_for_one_row_63_for_three_and_stops_at_110`: the box has a parent, as in the app. 0.3.0 stretches the root of a
  window to the window.

## Stand-ins

None is left that draws without its cache: layers, `kept` and `live` are the real ones since 5b16d2ba.

## Known gaps

- macOS and Windows: not looked at, not compiled. Their renderers do not know layers, dots or the shading of small letters.
- After a panic the app also ends with a segfault, as wgpu's surface outlives the Wayland display.
- gpui's own tests (`dev/scripts/test/gpui.sh`) still run on the 0.2.2 copy. In the new one those of `scene/layers.rs` and the
  ones that read what we removed do not compile yet.
- X11: compiled, never started.
