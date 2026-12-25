# gpui 0.3.0, patched for Clerse

Copies of three crates.io releases of version 0.3.0 (Apache-2.0, see each LICENSE-APACHE), used through
`[patch.crates-io]` in the workspace `Cargo.toml`: `gpui`, `gpui_platform_linux`, `gpui_renderer_wgpu`. The other `gpui_*`
crates come from crates.io as they are. taffy is not patched: 0.3.0 asks for 0.16.1.

What each patch is for is told in `crates/vendor/gpui/CLERSE.md` (0.2.2); here is where it is now and what differs. How far
the port is, its numbers and what fails: `docs/status/gpui-0.3.md`.

## Taken over

- `gpui/src/layer.rs`, `scene/layers.rs`, `elements/{kept,live}.rs`, `view.rs`, `window.rs`, `key_dispatch.rs`: cached views
  are layers, finished scenes that are placed again with a shift, a scale, an opacity and a clip. Element states live in the
  window. `reuse_prepaint`, `reuse_paint` and what 0.3.0 kept between frames for them are gone.
- `gpui/src/bounds_tree.rs`: the flat tree over the painted boxes, with 0.3.0's order by kind of primitive.
- `gpui/src/text_system/line_layout.rs`: lines per layer, a line of another size or width taken from the last one,
  `breaks_before`, `graphemes`. This replaces 0.3.0's own cache of lines.
- `gpui/src/{marks,motion_clock,quiet,draw_counters}.rs`, `color.rs` (`pattern_dots`), `style.rs` (`border_room`,
  `line_height_in_pixels`), `taffy.rs` (nothing rounded in the layout), `elements/text.rs` (`whole_at_default_rem`),
  `scene.rs` (`Path::{moved,resized,corners}`), `ScrollHandle`'s additions, `App::take_asset`, `Image::free`.
- `gpui/src/app/test_context.rs`: the helpers of the app's tests.
- `gpui_renderer_wgpu/src/missing_glyphs.rs`, `cosmic_text_system.rs`: the font of a missing character is looked up once;
  the system's fonts are read on a thread; `forget_shaped`.
- `gpui_renderer_wgpu/src/shaders*.wgsl`: `pattern_dots`; letters scaled in a zoom (`sprite_shade`, `tile_sample_range`), marked by
  `SpriteAnimationId::LETTER`.
- `gpui_platform_linux/src/linux/wayland/client.rs`: keys and modifiers before a keymap are ignored.

## Only here

- `gpui_renderer_wgpu/src/wgpu_renderer.rs` (`create_context`): Vulkan is tried alone, OpenGL only when it fails. With both,
  NVIDIA's EGL, LLVM and Gallium were loaded: 80 MB.
- `gpui/src/window.rs` (`insert_quad`): a rounded box stays one while a zoom moves. 0.3.0 cuts it into its inside and four strips,
  and a scaled layer puts the edges of each on whole pixels by itself.
- `gpui/src/elements/text.rs`: the height of a line keeps its fraction. 0.3.0 rounds it to device pixels, so that text is
  not as high as the layout around it reckons (`long_rows` asked for a frame forever).

## No longer needed

The path patches (outlines are filled on the GPU), taffy's, pinches, access of views that are not rendered, assets that
notify each view, tooltips that go with their element, `DeferredDraw::rem_size`, the shared `GlobalElementId`, atlas textures
in use, embedded fonts read in place, files from the clipboard, one shared empty `FontFeatures`. 0.3.0 has them.
