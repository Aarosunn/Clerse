# gpui 0.2.2, patched for Clerse

Copy of the crates.io release `gpui 0.2.2` (Apache-2.0, see LICENSE-APACHE) used through
`[patch.crates-io]` in the workspace `Cargo.toml`. The `examples/` directory and the
`[[example]]` entries of `Cargo.toml` were left out; nothing else differs except what is listed here.

Input and text:

- `src/interactive.rs`: `PinchEvent` (position, `delta` = scale change since the last event,
  modifiers, phase) and `PlatformInput::Pinch`, after upstream gpui's API of the same name.
- `src/window.rs`: `dispatch_event` tracks the pointer and modifiers of a pinch like a wheel event.
- `src/platform/linux/wayland/client.rs`: binds `zwp_pointer_gestures_v1` when the compositor
  offers it, gets the seat pointer's pinch gesture, and turns its begin / update / end into
  `PinchEvent`s for the window under the pointer.
- `src/platform/linux/wayland/client.rs`: modifier and key events that come before a keymap are ignored
  (0.2.2 unwraps the missing keymap and panics; a headless seat without a keyboard sends modifiers only).
- `src/platform/linux/wayland/clipboard.rs`, `src/platform.rs`: files copied in a file manager are read as files
  (`ClipboardEntry::ExternalPaths`, upstream's name, from `text/uri-list`), with their text after them.
  0.2.2 reads the text alone. Not on X11.
- `src/taffy.rs`: two float literals typed `f32` (rustc's `float_literal_f32_fallback` warning, which
  a path dependency no longer has capped).
- `src/elements/text.rs`: no-wrap `text_ellipsis` text is cut at prepaint, against its box's final
  width. In 0.2.2 it kept the layout of the first, unconstrained measure, so in a flex row it was
  clipped without the "…" (cutting inside the measure instead leaves whatever the last sizing probe
  asked for). Drop with a release that ellipsizes in flex rows.
  The line it was measured with is used again if that is the whole one, else a kept part shaped it twice.
  The width is that of the box before it is rounded to pixels, so a label that just fits is not cut when a zoom rests.
- `src/text_system/line.rs`: backgrounds, underlines and strikes stand under the words in centred and right-aligned text
  too, in each of its rows. 0.2.2 ends a background where it would in left-aligned text, and begins all three at the left
  edge after a wrap.
- `src/marks.rs` (new), `src/elements/div.rs`, `src/window.rs`: `debug_selector` names elements in every
  build once `on_marks` has set a listener, which gets each drawn frame's names, boxes and opacities (0.2.2 keeps
  them in test builds only). `CLERSE_UI_MAP` uses it so scripts find buttons by name. Without a
  listener no name is made. A layer keeps its marks and
  passes them on from where it stands. `Window::with_mark` names what a `canvas` paints itself; without a
  size the name only stands in the path of those inside it.

Start (release, busy machine: 165 to 82 ms from process start to the first picture given to the screen):

- `src/platform/linux/text_system.rs`: the system's fonts are read on a thread, and join the app's own
  when a text needs a family or a character those lack (`take_system_fonts`). 0.2.2 reads them all first.
- `src/platform/linux/wayland/client.rs`: the GPU is opened on a thread beside the rest of the set-up.
- `src/platform/blade/{blade_context,blade_renderer}.rs`: the shaders are parsed on that thread, and compiled
  side by side while the first frame is laid out (`Compiling`).
- `src/platform/linux/wayland/window.rs`: a window begins opaque with server decorations, as `Window::new` asks
  for right after. It began transparent, so the shaders were compiled twice.

Drawing (why and how: the head of `src/layer.rs`; measured by `dev/scripts/tools/perf.sh`, guarded
by `dev/scripts/tools/perf-gate.sh`):

- `src/layer.rs` (new): `AnyView::cached` keeps what the view painted as a layer that later frames
  only place again, at another position too. In 0.2.2 a cached view was drawn anew whenever it
  moved. `Window::cached_view_place` (new, public) says where one stands since.
  A view notified while the frame is drawn, by a view around it, is drawn in that frame
  (`WindowInvalidator::take_view`), not a frame later: the app's bars get what they show this way.
- `src/layer.rs` (`Placement`, `CachedView::scale_at`), `src/scene/layers.rs` (`ScenePlace`): while a zoom moves
  (`with_glyph_zoom`), a cached view whose lengths only follow the rem size is placed larger or smaller, not rendered.
  It is rendered when its glyph pictures are to be of another size, every 15%, when it changes, when the zoom begins and at rest. Edges of
  boxes are drawn on whole pixels, and a line of 1 px keeps its width. Each zoom step rendered every window that
  shows: 1,327 elements laid out for 12 of them, now 299 as a mean over a zoom by hand. A wheel that scrolls renders such
  a view first: what it can be scrolled by is in px of its render.
- `src/window.rs` (`between_pixels`), `src/taffy.rs` (`exact_bounds`), `src/elements/div.rs` (scroll offset): while a zoom
  moves nothing is rounded to device pixels in the layout, only box edges where they are drawn. Each render at a new size
  rounded each text its own way: at scale 1.5 letters were up to 4.6 px from their place, and jumped by up to 3.8.
- `src/style.rs` (`border_room`, `line_height_in_pixels`), `src/elements/text.rs` (`whole_at_default_rem`): at another rem
  size than 16 px, the room of a border, a line height and the width of a text are those at 16 px in proportion, not whole
  pixels again. Else what is below or beside them moves against the rest in a zoom.
  At 16 px one thing differs from 0.2.2: a text as wide as whole pixels has just those, where 0.2.2 took the error of `f32`
  (0.00002 px) for one more; so a few labels stand 1 px further left. With 0.2.2's rule at 16 px alone they would hop by that
  pixel whenever a zoom starts from 100% or ends there.
- `src/scene.rs`, `src/scene/layers.rs` (new): a `Scene` holds the layers in it by reference;
  `finish` sorts the primitives of the frame itself and merges the layers' sorted ones into them
  run by run: copied as a block, then moved, cut and faded where they are. Renderers read `scene.drawn` where they read `scene` before
  (macOS and Windows adapted, not compiled here). `paint_operations` and `replay` are gone.
- `src/elements/live.rs` (new): `live(paint)`, an element that paints in every frame, also in those
  that keep the layer it is in, at its place in the drawing order (`Scene::reserve`).
  When only such elements ask for the next frame, that frame is the last one with only them painted
  again (`Window::draw_live`; the frame keeps the rest of its scene apart, `Frame::still`). A chat
  that works or waits has moving marks all the time, and each step of one rendered the root view.
  One that lies whole under an opaque quad drawn later (`Scene::covers`) asks for no frame: the Hub over the canvas
  kept the mark of a new chat moving, 7-9 % of a core (`src/layer.rs`, `rest_covered_painters`).
- `src/elements/kept.rs` (new): `kept(id, within, shows, draw)`, an element as large as its content
  that is laid out once and then only placed again, in a cached view that is rendered again too
  (`AnyView::cached` needs a size known beforehand). Its layer's key (`LayerKey`, `Fit`): what it
  `shows`, text style, rem size, scale, glyph zoom, its exact width and height, and its place
  between two device pixels, by which taffy rounds what is in it. For this, layers inside a layer
  are taken over as well (they were rendered with it), `DispatchTree::nodes_in_view` finds their
  nodes, and a kept part takes its lines of text along (`LineLayouts`, `TakenLines`).
  Such a part is laid out in the frame around it, then painted into its layer. What the layout used
  (element states, entities) goes on the layer's list too (`Window::noting_use`), and a state goes
  when it is on no list any more (`ElementStateBox::held`). Else the next frame, which only places
  the layer, drops them: a press, a scroll position or the focus was lost.
  A reply that grows laid out all of its paragraphs again for each word, a scroll all that show.
- `src/bounds_tree.rs`: a flat tree over the boxes in the order they are painted. 0.2.2 puts each box beside the one it
  enlarges least, which makes a chain of lines painted from top to bottom: 1,000 lines of code went through 4.1 million
  nodes, now 66,000. The drawing orders are the same: one more than the highest of what a box overlaps. Many small boxes at
  random places cost about five times what they did; nothing we paint is like that.
- `src/text_system/line_layout.rs`: which lines belong to a kept part is looked up in a set, not in a list.
- `src/scene/orders.rs`: `insert_span` gives a layer as many draw orders as it has.
  The blur of a layer's shadow is over what was drawn before and under what comes later, as in a
  browser (`Scene::drop_shadows`); 0.2.2 goes by the box alone, as a single shadow still does.
- `src/scene/orders.rs` (new), `Window::join_quads`: a quad that asks for it takes the draw order of the quads under it, if
  it overlaps nothing else; the quads of one order are drawn as they were painted. With `paint_quad` it is one
  later: a window's scrollbar, over the (empty) strip of its outline, cut the two paths of the mark into two batches.
- `src/text_system/font_features.rs`: the default is one shared empty list. 0.2.2 allocates a new one for every
  `Window::text_style`, so for each text and each layer in every frame.
- `src/window.rs`: element states live in the window, not in the frame, and go when a frame that
  could have used them did not; hit tests, mouse listeners and cursor styles go through
  the layers; `reuse_prepaint`, `reuse_paint` and their index types are gone. `src/element.rs`:
  `GlobalElementId` is a shared slice, cheap to clone.
- `src/key_dispatch.rs`: `reuse_subtree` leaves out nodes that hold nothing.
- `src/platform/blade/{blade_renderer.rs,shaders.wgsl}`, `src/scene.rs` (`Path::drawn_area`,
  `copied_areas`): a path is drawn and copied within its bounds rounded out to whole pixels. At the
  bounds themselves every soft pixel whose middle lies outside was lost: a line was soft on one side
  and cut on the other. Areas that then share a pixel are copied as one. Not done for macOS and Windows.
- `src/platform/blade/{blade_renderer.rs,shaders.wgsl}`: what the vertices of a path have in common (colour, bounds,
  clip) goes to the GPU once per path. 0.2.2 works it out and sends it with every vertex: a fifth of a pan over 20 tiles.
- `src/scene.rs` (`path_pictures`), `src/platform/blade/blade_renderer.rs`: batches of paths that share no pixel are painted
  into the intermediate picture together, before the window's own pass begins. 0.2.2 leaves that pass for each batch, and
  clears and resolves a picture as large as the window. Not done for macOS and Windows.
- `src/scene.rs`: a `PathVertex` has no mask of its own; no renderer read it.
- `src/platform/blade/blade_renderer.rs` (`draw_paths_to_intermediate`): the intermediate pictures of paths are initialised when
  they are made. 0.2.2 does it in every frame that has a path, a barrier each.
- `src/text_system.rs`, `src/text_system/line_layout.rs`: each layer keeps the line layouts of its
  last render (`LineLayouts`), so other frames need not carry them along.
- `src/text_system/line_layout.rs` (`breaks_before`): a line breaks where a browser breaks it: after
  its indent too, not before each ASCII sign (`Context<Self>` | `) {`) nor a no-break space, and
  one space hangs over.
  Public: the theme's `long_rows` counts by it the lines a text wraps to, without laying it out.
- `Cargo.toml` (`unicode-segmentation`, which cosmic-text has too), `src/text_system/line_layout.rs`
  (`LineLayout::graphemes`): a line never breaks inside a character made of several (a family, a flag, a
  letter with its accent). 0.2.2 broke before each of its parts.
- `src/text_system/line_layout.rs`, `src/platform.rs` (`scales_with_font_size`): a line that is
  missing only at this font size is the last frame's line, scaled. A zoom changes the size of all
  text each frame, and shaping it again was most of such a frame.
- `src/text_system/line_layout.rs` (`FrameCache::wrapped_lines`): a wrapped line is found by its text, whatever width it was
  wrapped to, and only wrapped again for another. 0.2.2 shapes it again for each new width: all text of a window, in each
  frame in which it is resized.
- `Cargo.toml`, `src/platform/linux/text_system.rs`: cosmic-text's `shape-run-cache` is on, and
  trimmed by the amount of text shaped (`TRIM_WORDS_AFTER`). Without it every word and space of a
  line made its own shaping plan each time the line changed: a paragraph being written cost more
  with each word it had.
- `Cargo.toml` (`unicode-script`, which cosmic-text has too), `src/platform/linux/missing_glyphs.rs`
  (new), `src/platform/linux/text_system.rs`: which font has a character that the font asked for
  lacks, or that none has it, is found once and remembered (bounded). cosmic-text shaped each word
  with such a character in every installed font: 200 lines with an escape code stood still for 20 s.
  The glyphs are the same.
- `src/window.rs` (`with_glyph_zoom`), `src/layer.rs`: while a zoom moves, glyphs are drawn from
  pictures of one size, scaled, instead of new ones for every frame.
  `src/platform/blade/shaders.wgsl` (`tile_sample_range`): a scaled sprite samples only its own
  tile; before, slivers of the glyph beside it in the atlas showed. A letter is drawn at least a pixel wide and high, around its
  middle and as much paler (`vs_mono_sprite`), and a pixel shows the mean of what it spans of a larger picture (`sprite_shade`):
  dashes, full stops and colons fell between two pixels for single frames. None of this is done in the shaders
  of macOS (`src/platform/mac/shaders.metal`) and Windows.
  `src/text_system.rs`,
  `src/draw_counters.rs`: counts the pictures made.
- `src/platform.rs`, `src/interactive.rs`: an input handler and a mouse event can be moved by an
  offset. `src/app/entity_map.rs`, `src/app.rs`: a view that is not rendered still counts as having
  read its entities.
- `src/window.rs`, `src/elements/{div,text}.rs`: a focus change, a press, a release and a tooltip
  draw the view they are in again; in 0.2.2 each drew every view of the window again (`refresh`).
  So a cached view may only show the focus of its own elements.
- `src/elements/{div,text}.rs`: a tooltip goes when its element moves or goes away, and a press or a
  scroll also cancels one that has not come yet. In 0.2.2 it was checked against the place its
  element had at the hover, so it could float over nothing until the pointer moved.
- `src/window.rs`: files dragged over the window that leave it draw it again, so no view goes on showing where they
  would drop. `src/interactive.rs`: `ExternalPaths` can be made by the app's tests.
- `src/window.rs`: `use_asset` draws every view again that asked for the asset while it loaded, not
  only the first; the others were drawn by chance in 0.2.2, whenever they moved.
- `src/platform/blade/blade_atlas.rs`: a removed texture takes its waiting uploads with it, and is destroyed
  (`free_removed`, called by `blade_renderer.rs`) only when the GPU has finished the last frame that shows it. In
  0.2.2 an image dropped (`App::drop_image`) before its upload made the next frame panic, and one dropped while a
  frame with it was on the GPU could hang the GPU, and with it the app. `Window::drop_image` (`src/window.rs`)
  also asks for a draw, because a window that is not dirty presents its last scene again after input, and
  that scene may name the texture. Cached views are kept: whoever drops an image a view shows notifies the view.
  The place of an image dropped from a texture that others keep is used again; 0.2.2 never did, so one emoji could
  hold 4 MB in which nothing else was left.
- `src/platform.rs` (`Image::free`), `src/elements/img.rs`, `src/app.rs` (`take_asset`): lets go of an image given
  as bytes. 0.2.2 keeps every one decoded, in memory and in the atlas, until the app ends; `remove_asset` forgets
  the first and leaks the second.
- `src/color.rs` and the three shader files: `pattern_dots`, a background of round dots, so that
  the canvas's grid is one quad (macOS and Windows not compiled here).
- `src/scene.rs`, `Path::moved`, `Path::resized`: a path cut into triangles once is painted at another place or size without lyon
  (the theme's `shapes::kept`), and all of them share its triangles (`Arc`, with a scale and a shift applied when they go to the GPU).
  `Path::corners`: where they stand, for the theme's tests.
- `src/path_builder.rs` (`Triangles`), `src/scene.rs` (`Path::of_triangles`): the triangles of an outline by the numbers of its
  points, which fill it again after the points have moved, until one turns over. The theme's moving mark was cut by lyon in
  every frame, a third of the CPU of an app at rest; now about once a second.
- `src/taffy.rs`: `layout_bounds` rounds each edge by where it stands in the whole tree. taffy 0.9 rounds a size so,
  but a place only within its parent; so two boxes that touch overlapped by a pixel, or left one between them, where
  their parent stands between two pixels (seen as lines between the tinted rows of a diff). taffy 0.15 does the same as
  we do: with it this can go. taffy's own rounding is off.
- `src/window.rs` (`DeferredDraw::rem_size`): what is `deferred` is prepainted and painted at the rem size it was laid
  out at. In 0.2.2 it got the window's, so on a zoomed canvas a popup's corners and scrollbar kept their size at 100 %.
- `src/elements/div.rs`: what scrolls is drawn scrolled by whole device pixels (the offset itself keeps its fraction).
  Else text and kept layers, which snap to pixels, move against boxes, which do not.
  A wheel stops at the ends as it comes (`scroll_max`), not at the next draw: in 0.2.2 the notches past an end that came
  between two frames were taken from the next ones back.
  `ScrollHandle::scroll_to_item` goes by the bounds of the frame being drawn. 0.2.2 took those of the last one, so in the
  first frame of a list, which has none, it did nothing and was forgotten.
  `ScrollHandle::exact_height_of_item`: an item's height with its margins, not rounded, for a blank in its place.
  `ScrollHandle::set_room_above`: room above the items that the layout does not know of. Positions are added up in `f32`; under
  a blank a million px tall they were off by up to 1/16 px, otherwise for each height, so a chat jumped by a pixel while it
  measured what is above and laid out all that shows again.
- `src/taffy.rs`, `src/window.rs`: `Window::layout_fraction`, how far an element stands between two device pixels.
  `long_rows` lays out only the rows that show, in a tree of their own, and needs it to round them as the whole
  column would be.
- `Cargo.toml`: `image` is built with the six picture formats `ImageFormat` names, not with its default list (AVIF,
  EXR and more; 35 crates fewer). `crates/clerse-ui/model/tests/picture_formats.rs` loads one of each.
- `src/draw_counters.rs` (new), `Window::draw_counters`: how many views were rendered or reused,
  elements laid out, lines shaped and primitives painted since the window opened; in builds for tests also
  the batches they are drawn in.
- `src/app/test_context.rs`: `VisualTestContext::scene` (the painted primitives as text),
  `pressables` (all that shows a pointing hand, for tests that press every control) and
  `next_frame` (a sixtieth of a second passes) and `frame_now` (none does), `simulate_scale` (the desktop's scale),
  `simulate_events` (several before the next frame), `cursor_style`,
  `glyphs` (where each letter is drawn and how much of it shows, by what the shader does worked out again in Rust; with real fonts by `TestAppContext::use_text_system`).
- `src/motion_clock.rs` (new), `motion_now`: the time animations run on (`src/elements/animation.rs` and all of
  the app's own). `Instant::now()` in the app; in a `#[gpui::test]` the test dispatcher's time (`src/test.rs`
  sets it), so motion and timers move together, by `advance_clock` only.
  A press, or a wheel over a scaled view, draws the window before it is handled
  (`settle_layer_under_pointer`): in that draw the clock stands at the time of the frame that shows
  (`hold_motion`, `Window::drawn_at`), and what steps by frames asks `motion_held`. A glide went on in it, and
  the press hit what that brought under the pointer, which nobody had seen yet.

Checks (`docs/DEVELOPING.md`, "Graphics chips"):

- `src/platform/blade/checks.rs` (new), `blade_context.rs`, `blade_renderer.rs`: `CLERSE_GPU_CHECKS=<file>` draws with the Vulkan
  validation layer and writes what it finds, and each frame; `CLERSE_GPU_MEMORY=<file>` writes each buffer and texture and
  what blade's allocator holds of the driver by then.

Memory (`dev/scripts/tools/perf.sh`, `ui_rss_kb`):

- `src/quiet.rs` (new), `App::on_quiet`, `src/arena.rs` (`Arena::free`): a window that has stopped drawing (a tick a
  second aside) frees the room its frames were made in (layout tree, the list of elements, the lists of the frame before), and tells the app.
- `src/platform/blade/blade_renderer.rs` (`PathPictures`), `src/quiet.rs` (`wait_for_still`), `src/platform.rs`
  (`free_drawing_room`): the two intermediate pictures of paths, 20 bytes for each pixel of the window (32 MB at 1600 x 1000), are
  made by the first frame with a path and go 2 s after the last frame. 0.2.2 keeps them as long as the window. The price:
  the first frame after such a rest makes them anew (the canvas draws itself every 15 s for the ages of its chats). A window
  with a moving mark keeps them. Not on macOS and Windows.
- `src/window.rs` (`untouched_for`, `animate_after_input`), `src/layer.rs` (`live_waits`): a live painter can come to rest in a
  window that nobody touches, and is run again at the next input. The mark of an empty chat does, after 15 s: until then it
  has the whole window presented in every frame, and the pictures above kept.
- `src/platform/linux/text_system.rs`: fonts that are part of the program are read where they are, not copied.
  `forget_shaped` (also `src/platform.rs`, `src/text_system.rs`): cosmic-text's cache of shaped texts has no end; it is
  emptied when the window has stopped drawing.

These have no upstream counterpart to wait for (Zed's gpui, looked at 2026-12-21, still keys a
cached view on its position). gpui is not a member of the workspace, so its own tests do not run
with ours: `dev/scripts/test/gpui.sh` (part of `just check`) runs them in a copy inside the build
folder, with an empty `[workspace]` table in its `Cargo.toml`. What the app relies on is tested in `crates/clerse-ui/tests/layers.rs`.

Why (pinch): gpui 0.2.2 ignores Wayland pointer gestures, so a two-finger touchpad pinch reached the
app as nothing (Hyprland does not turn pinches into ctrl + wheel). Drop the patch once a gpui
release delivers pinch on Wayland.
