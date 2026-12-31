# gpui 0.3.0, patched for Clerse

Copies of three crates.io releases of version 0.3.0 (Apache-2.0, see each LICENSE-APACHE), used through
`[patch.crates-io]` in the workspace `Cargo.toml`: `gpui`, `gpui_platform_linux`, `gpui_renderer_wgpu`; and of `wgpu-hal`
31.0.1 (MIT or Apache-2.0, without its examples). The other `gpui_*` crates come from crates.io as they are. taffy is not patched: 0.3.0 asks for 0.16.1.

What each patch is for is told in `crates/vendor/gpui/CLERSE.md` (0.2.2); here is where it is now and what differs. How far
the port is, its numbers and what fails: `docs/status/gpui-0.3.md`.

## Taken over

- `gpui/src/layer.rs`, `scene/layers.rs`, `elements/{kept,live}.rs`, `view.rs`, `window.rs`, `key_dispatch.rs`: cached views
  are layers, finished scenes that are placed again with a shift, a scale, an opacity and a clip. Element states live in the
  window. `reuse_prepaint`, `reuse_paint` and what 0.3.0 kept between frames for them are gone.
  `Window::view_place_in_this_draw` says where a view stands in the draw that is going on, for a popup beside it.
- `gpui/src/bounds_tree.rs`: 0.3.0's own tree, with `max_order_in`, `insert_span` and `insert_at` for the layers. Not our flat one.
- `gpui/src/text_system/line_layout.rs`: lines per layer, a line of another size or width taken from the last one,
  `breaks_before`, `graphemes`. This replaces 0.3.0's own cache of lines.
- `gpui/src/{marks,motion_clock,quiet,draw_counters}.rs`, `color.rs` (`pattern_dots`), `style.rs` (`border_room`,
  `line_height_in_pixels`), `taffy.rs` (nothing rounded in the layout), `elements/text.rs` (`whole_at_default_rem`),
  `scene.rs` (`Path::{moved,resized,corners}`), `ScrollHandle`'s additions, `App::take_asset`, `Image::free`.
- `gpui/src/text_system/line.rs`: backgrounds, underlines and strikes stand under the words in centred and right-aligned rows.
- `gpui/src/app/test_context.rs`: the helpers of the app's tests.
- `gpui_renderer_wgpu/src/missing_glyphs.rs`, `cosmic_text_system.rs`: the font of a missing character is looked up once;
  the system's fonts are read on a thread; `forget_shaped`.
- `gpui_renderer_wgpu/src/shaders*.wgsl`: `pattern_dots`; letters scaled in a zoom (`sprite_shade`, `tile_sample_range`), marked by
  `SpriteAnimationId::LETTER`.
- `gpui_platform_linux/src/linux/wayland/{client,window}.rs`: keys and modifiers before a keymap are ignored; a window begins
  opaque with server decorations.
- `gpui_platform_linux/src/linux/{wayland,x11}/clipboard.rs`, `platform.rs` (`files_in`): files copied on the clipboard
  (`text/uri-list`) are read as `ExternalPaths`, with their text after them.

## Only here

- `gpui_renderer_wgpu/src/wgpu_renderer.rs` (`create_context`): Vulkan is tried alone, OpenGL only when it fails. With both,
  NVIDIA's EGL, LLVM and Gallium were loaded: 80 MB. Where no driver has a device file (`chip_in`), Vulkan on the CPU is taken at
  once; with a chip in the computer never before OpenGL was tried. Where the app picked one driver (`VK_LOADER_DRIVERS_SELECT`) its
  failure is the window's error: as the window opens, the app starts again with all of them (`clerse-ui/src/app/gpu.rs`); an open
  window that lost its chip tries the same driver again with each frame.
- `gpui_renderer_wgpu/src/checks.rs`: wgpu's messages reach the log, and `CLERSE_GPU_CHECKS=<file>` draws with every check there is.
  `CLERSE_GPU_MEMORY=<file>` writes what the allocator holds after each frame that changed it, for `dev/scripts/tools/gpu-mem.sh`.
- `gpui/src/arena.rs` (`force_clear`): an empty arena is left as it is. 0.3.0 made a new flag for it at the end of each update.
- `gpui_renderer_wgpu/build.rs`: an index past the end of a buffer is cut to its last entry (naga's `Restrict`), which wgpu does and
  naga alone does not. `shaders_storage.wgsl`: `curve_count` ends at the end of the list.
- `gpui_platform_linux/src/linux/wayland/client.rs`: a seat may say that it has no keymap; the old one, its modifiers and
  its compose state go then, and a key that is held repeats no longer. 0.3.0 logged an error and kept them.
- `gpui/src/window.rs` (`draw`): when the atlas lost its letters, layers are drawn again too, as they name them.
- `gpui/src/text_system/line_layout.rs` (`breaks_before`): no line ends inside a Greek, Hebrew, Arabic or Hindi word.
- `gpui_renderer_wgpu/build.rs`: the shaders are compiled to SPIR-V when the crate is built, and handed to Vulkan as they are.
  wgpu parsed the WGSL at each start and kept the parsed module (1.2 MB). OpenGL still gets the WGSL. wgpu checks nothing
  inside SPIR-V: an entry point it is not told of refuses the pipeline, and the window stays black.
- `gpui_renderer_wgpu/src/wgpu_renderer.rs` (`create_pipelines`): one thread for each pipeline, so this copy does not run in a
  browser. No pipeline for coloured letters, as the app draws grey ones.
- `wgpu-hal/src/vulkan/command.rs`: command buffers are taken 2 at a time, not 16. The driver holds 9 KB for each: 3 MB.
- `gpui/src/window.rs`: a rounded box is one primitive. 0.3.0 cuts it into its inside and four strips, and a scaled layer puts the
  edges of each on whole pixels by itself. `style.rs`: a border is painted in the four clipped parts of 0.2.2.
- `gpui/src/path_builder.rs` (`parted_at`), `shaders.wgsl` (`add_curve_winding`): a line that parts a path from the next one gives each
  pixel to one of the two as a whole. 0.3.0 smooths every path by itself, so what is behind shone through between the slices of a
  many-coloured mark, and a small one lost up to a fifth of its colour. In 0.2.2 paths of one draw order shared a picture.
- `gpui/src/scene.rs` (`Primitive::ordered_by`): the blur of a shadow does not count for what lies over what, as in 0.2.2. With it the
  shadow of a window's body fell on the tab above.
- `gpui/src/window.rs` (`is_hovered`), `elements/div.rs`: hover follows the pointer only. In 0.3.0 a key ends every hover until the
  pointer moves again, and draws the whole window for it.
- `gpui/src/elements/div.rs` (`on_hover`): what moves under a pointer at rest is told so when it is painted, as in 0.3.0, but not while
  a button is down in the window.
- `gpui/src/text_system/line_layout.rs` (`copy_noted_lines`): a kept part takes the lines of text that kept its measurement, too.
- `gpui/src/window.rs` (`untouched_for`, `animate_after_input`), `layer.rs` (`live_waits`): a live painter can come to rest in a window
  that nobody touches, and is run again at the next input. That input has to wake the platform, as a window at rest gets no frames
  in 0.3.0. Also in the copy of 0.2.2.
- Picture formats: bmp, gif, ico, jpeg, png, pnm, tiff, webp, which are the names in `ImageFormat`. 0.3.0 builds 15.
- `gpui/src/elements/text.rs`: the height of a line keeps its fraction. 0.3.0 rounds it to device pixels, so that text is
  not as high as the layout around it reckons (`long_rows` asked for a frame forever).

## No longer needed

The path patches (outlines are filled on the GPU), taffy's, pinches, access of views that are not rendered, assets that
notify each view, tooltips that go with their element, `DeferredDraw::rem_size`, the shared `GlobalElementId`, atlas textures
in use, embedded fonts read in place, one shared empty `FontFeatures`. 0.3.0 has them.
